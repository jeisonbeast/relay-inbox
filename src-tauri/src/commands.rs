//! The surface the UI talks to. Every command hops to a blocking thread because IMAP, SMTP and
//! SQLite are all synchronous.

use crate::error::{Error, Result};
use crate::mail::model::*;
use crate::mail::sanitize::Options;
use crate::mail::smtp::FilePart;
use crate::mail::{ics, imap_client as imapc, links, parse, remote_images, smtp, unsubscribe};
use crate::state::{AppState, Lane};
use crate::watch;
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;

type St<'a> = State<'a, Arc<AppState>>;

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| Error::msg(format!("Background task failed: {e}")))?
}

// ---------- changes that can wait for Bridge ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageRef {
    folder: String,
    uid: u32,
}

/// A change to the mailbox. When Bridge cannot be reached the change is applied to the local
/// cache, written to the outbox and replayed as soon as the connection is back.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Pending {
    Flag { folder: String, uids: Vec<u32>, flag: String, value: bool },
    Move { folder: String, uids: Vec<u32>, dest: String },
    Copy { folder: String, uids: Vec<u32>, dest: String },
    Delete { folder: String, uids: Vec<u32> },
    #[serde(rename_all = "camelCase")]
    Send { outgoing: Box<Outgoing>, replied_to: Option<MessageRef>, draft: Option<MessageRef> },
}

fn apply_remote(s: &AppState, account: &str, p: &Pending) -> Result<()> {
    match p {
        Pending::Flag { folder, uids, flag, value } => s.with_session(account, Lane::Ui, |sess| imapc::store_flag(sess, folder, uids, flag, *value)),
        Pending::Move { folder, uids, dest } => s.with_session(account, Lane::Ui, |sess| imapc::move_messages(sess, folder, uids, dest)),
        Pending::Copy { folder, uids, dest } => s.with_session(account, Lane::Ui, |sess| imapc::copy_messages(sess, folder, uids, dest)),
        Pending::Delete { folder, uids } => s.with_session(account, Lane::Ui, |sess| imapc::delete_messages(sess, folder, uids)),
        Pending::Send { outgoing, replied_to, draft } => {
            let acc = s.account(account)?;
            let files = collect_files(s, account, &outgoing.attachments)?;
            let message = smtp::build(&acc, outgoing, files, false)?;
            smtp::send(&acc, &s.password(account)?, &message)?;

            // The mail is out. Housekeeping below must not turn a successful send into an error.
            if !acc.files_sent_itself() {
                // Bcc is stripped from what goes out, so the filed copy is built separately
                // when there is one to remember.
                let bytes = if outgoing.bcc.is_empty() {
                    message.formatted()
                } else {
                    collect_files(s, account, &outgoing.attachments)
                        .and_then(|files| smtp::build_sent_copy(&acc, outgoing, files, &message))
                        .map(|copy| copy.formatted())
                        .unwrap_or_else(|_| message.formatted())
                };
                let _ = s.with_session(account, Lane::Ui, |sess| {
                    match imapc::list_folders(sess, acc.layout())?.into_iter().find(|f| f.kind == "sent") {
                        Some(sent) => imapc::append(sess, &sent.path, &bytes, false),
                        None => Ok(()),
                    }
                });
            }
            if let Some(r) = replied_to {
                let _ = s.store.set_flag(account, &r.folder, &[r.uid], "answered", true);
                let _ = s.with_session(account, Lane::Ui, |sess| imapc::store_flag(sess, &r.folder, &[r.uid], "answered", true));
            }
            if let Some(d) = draft {
                let _ = s.with_session(account, Lane::Ui, |sess| imapc::delete_messages(sess, &d.folder, &[d.uid]));
                let _ = s.store.remove(account, &d.folder, &[d.uid]);
            }
            Ok(())
        }
    }
}

fn apply_local(s: &AppState, account: &str, p: &Pending) -> Result<()> {
    match p {
        Pending::Flag { folder, uids, flag, value } => s.store.set_flag(account, folder, uids, flag, *value),
        Pending::Move { folder, uids, .. } | Pending::Delete { folder, uids } => s.store.remove(account, folder, uids),
        Pending::Copy { .. } | Pending::Send { .. } => Ok(()),
    }
}

/// A queued message the server refused must not vanish: put it in Drafts so it can be fixed
/// and sent again.
fn rescue_to_drafts(s: &AppState, account: &str, outgoing: &Outgoing) -> Result<()> {
    let acc = s.account(account)?;
    // A file that has been moved or deleted since must not cost the person the message itself.
    let files = collect_files(s, account, &outgoing.attachments).unwrap_or_default();
    let bytes = smtp::build(&acc, outgoing, files, true)?.formatted();
    s.with_session(account, Lane::Ui, |sess| {
        let drafts = imapc::list_folders(sess, acc.layout())?
            .into_iter()
            .find(|f| f.kind == "drafts")
            .ok_or_else(|| Error::msg("This account has no Drafts folder."))?;
        imapc::append(sess, &drafts.path, &bytes, true)
    })
}

/// Replay queued changes in the order they were made. Stops at the first sign Bridge is still
/// away. A change the server rejects outright is dropped so it cannot block the ones behind
/// it; a rejected message is moved to Drafts first. Returns (replayed, rejected).
fn flush(s: &AppState, account: &str) -> Result<(u32, u32)> {
    let (mut done, mut rejected) = (0, 0);
    for (id, payload) in s.store.outbox(account)? {
        let Ok(pending) = serde_json::from_str::<Pending>(&payload) else {
            s.store.outbox_remove(id)?;
            rejected += 1;
            continue;
        };
        match apply_remote(s, account, &pending) {
            Ok(()) => {
                s.store.outbox_remove(id)?;
                done += 1;
            }
            // A message that cannot go out because the outgoing server is away stays queued,
            // and the rest carries on: reading mail must not wait for sending it. (If the
            // incoming server is away too, the next step finds that out by itself.)
            Err(Error::BridgeOffline) if matches!(pending, Pending::Send { .. }) => continue,
            Err(Error::BridgeOffline) => return Err(Error::BridgeOffline),
            Err(_) => {
                if let Pending::Send { outgoing, .. } = &pending {
                    // If even the rescue fails, leave it queued rather than lose the message.
                    match rescue_to_drafts(s, account, outgoing) {
                        Ok(()) => {}
                        Err(Error::BridgeOffline) => return Err(Error::BridgeOffline),
                        Err(_) => {
                            rejected += 1;
                            continue;
                        }
                    }
                }
                s.store.outbox_remove(id)?;
                rejected += 1;
            }
        }
    }
    Ok((done, rejected))
}

/// Do it now, or queue it when Bridge is away. Returns true when it was queued.
fn run_or_queue(s: &AppState, account: &str, p: Pending) -> Result<bool> {
    // Earlier queued changes go first so things happen in the order the user did them.
    let waiting = !s.store.outbox(account)?.is_empty();
    let outcome = if waiting {
        match flush(s, account) {
            Ok(_) => apply_remote(s, account, &p),
            Err(e) => Err(e),
        }
    } else {
        apply_remote(s, account, &p)
    };
    match outcome {
        Ok(()) => {
            apply_local(s, account, &p)?;
            Ok(false)
        }
        Err(Error::BridgeOffline) => {
            apply_local(s, account, &p)?;
            s.store.outbox_push(account, &serde_json::to_string(&p).map_err(|e| Error::msg(e.to_string()))?)?;
            Ok(true)
        }
        Err(e) => Err(e),
    }
}

// ---------- accounts ----------

#[tauri::command]
pub async fn accounts_list(state: St<'_>) -> Result<Vec<Account>> {
    let s = state.inner().clone();
    blocking(move || s.store.accounts()).await
}

fn normalise(mut a: Account) -> Result<Account> {
    a.username = a.username.trim().to_string();
    a.host = a.host.trim().to_string();
    a.addresses = a.addresses.iter().map(|x| x.trim().to_lowercase()).filter(|x| x.contains('@')).collect();
    if a.addresses.is_empty() && a.username.contains('@') {
        a.addresses.push(a.username.to_lowercase());
    }
    if a.addresses.is_empty() {
        return Err(Error::msg("Add at least one email address for this account."));
    }
    if a.name.trim().is_empty() {
        a.name = a.addresses[0].clone();
    }
    if a.host.is_empty() {
        if !a.is_bridge() {
            return Err(Error::msg("Enter the incoming mail server, for example imap.example.com."));
        }
        a.host = "127.0.0.1".into();
    }
    // A picture is kept small by the app; anything else in this field is dropped.
    if !(a.avatar.is_empty() || a.avatar == "badge" || (a.avatar.starts_with("data:image/") && a.avatar.len() <= 400_000)) {
        a.avatar.clear();
    }
    a.smtp_host = a.smtp_host.trim().to_string();
    if a.smtp_host == a.host {
        a.smtp_host.clear();
    }
    if a.smtp_security == a.security {
        a.smtp_security.clear();
    }
    let hosts = format!("{} {}", a.host, a.smtp_host).to_lowercase();
    if ["outlook.", "office365.", "hotmail.", "live.com"].iter().any(|m| hosts.contains(m)) {
        return Err(Error::msg("Microsoft only lets mail apps in through its own sign-in window, and no longer accepts a password or app password for Outlook, Hotmail or Microsoft 365. Relay Inbox does not have that sign-in yet."));
    }
    // Drop signatures for addresses that were removed, and empty ones.
    let addresses = a.addresses.clone();
    a.signatures = a
        .signatures
        .into_iter()
        .map(|(k, v)| (k.trim().to_lowercase(), v))
        .filter(|(k, v)| addresses.contains(k) && !v.trim().is_empty())
        .collect();
    Ok(a)
}

/// Check the IMAP login without saving anything.
#[tauri::command]
pub async fn account_test(state: St<'_>, input: AccountInput) -> Result<u32> {
    let s = state.inner().clone();
    blocking(move || {
        let account = normalise(input.account)?;
        let password = if input.password.is_empty() { s.password(&account.id)? } else { input.password };
        let mut sess = imapc::connect(&account, &password)?;
        let count = sess.list(Some(""), Some("*"))?.len() as u32;
        let _ = sess.logout();
        smtp::check(&account, &password)?;
        Ok(count)
    })
    .await
}

#[tauri::command]
pub async fn account_save(app: AppHandle, state: St<'_>, input: AccountInput) -> Result<Account> {
    let s = state.inner().clone();
    blocking(move || {
        let mut account = normalise(input.account)?;
        let is_new = account.id.is_empty();
        if is_new {
            account.id = uuid::Uuid::new_v4().to_string();
        }
        if is_new && input.password.is_empty() {
            return Err(Error::msg("Enter the password for this account."));
        }
        let password = if input.password.is_empty() { s.password(&account.id)? } else { input.password.trim().to_string() };

        // Refuse to save settings that do not work, for receiving or for sending.
        let mut sess = imapc::connect(&account, &password)?;
        let _ = sess.logout();
        smtp::check(&account, &password)?;

        s.set_password(&account.id, &password)?;
        s.store.save_account(&account)?;
        s.drop_sessions(&account.id);
        watch::start(&app, &s, &account.id);
        Ok(account)
    })
    .await
}

#[tauri::command]
pub async fn account_delete(state: St<'_>, account: String) -> Result<()> {
    let s = state.inner().clone();
    blocking(move || {
        watch::stop(&s, &account);
        s.drop_sessions(&account);
        s.forget_password(&account);
        s.store.delete_account(&account)
    })
    .await
}

// ---------- folders ----------

#[tauri::command]
pub async fn folders(state: St<'_>, account: String) -> Result<Vec<Folder>> {
    let s = state.inner().clone();
    blocking(move || {
        let layout = s.account(&account)?.layout();
        let folders = s.with_session(&account, Lane::Folders, |sess| imapc::list_folders(sess, layout))?;
        // Remembered so the sidebar is there the moment the app opens next time.
        let _ = s.store.set_setting(&format!("folders:{account}"), &serde_json::to_string(&folders).unwrap_or_default());
        if layout == crate::mail::model::Layout::Gmail {
            // Label chips are worked out from these, since Gmail's labels have no common prefix.
            let labels: Vec<(String, String)> = folders.iter().filter(|f| f.kind == "label").map(|f| (f.path.clone(), f.name.clone())).collect();
            let _ = s.store.set_label_folders(&account, &labels);
        }
        Ok(folders)
    })
    .await
}

/// The folder list as it was last seen, without asking the server. Empty the first time.
#[tauri::command]
pub async fn folders_cached(state: St<'_>, account: String) -> Result<Vec<Folder>> {
    let s = state.inner().clone();
    blocking(move || Ok(s.store.setting(&format!("folders:{account}"))?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default())).await
}

#[tauri::command]
pub async fn folder_create(state: St<'_>, account: String, kind: String, name: String) -> Result<String> {
    let s = state.inner().clone();
    blocking(move || {
        let name = name.trim().trim_matches('/').to_string();
        if name.is_empty() {
            return Err(Error::msg("Give it a name first."));
        }
        if s.account(&account)?.is_bridge() {
            let prefix = if kind == "label" { "Labels" } else { "Folders" };
            let path = imapc::encode_name(&format!("{prefix}/{name}"));
            s.with_session(&account, Lane::Ui, |sess| imapc::create_mailbox(sess, &path))?;
            return Ok(path);
        }
        // Elsewhere folders sit at the top level, and "/" in the name means a subfolder.
        s.with_session(&account, Lane::Ui, |sess| {
            let path = imapc::encode_name(&name.replace('/', &imapc::delimiter(sess)));
            imapc::create_mailbox(sess, &path)?;
            Ok(path)
        })
    })
    .await
}

#[tauri::command]
pub async fn folder_rename(state: St<'_>, account: String, path: String, name: String) -> Result<String> {
    let s = state.inner().clone();
    blocking(move || {
        let name = name.trim().trim_matches('/').to_string();
        if name.is_empty() {
            return Err(Error::msg("Give it a name first."));
        }
        let bridge = s.account(&account)?.is_bridge();
        let to = s.with_session(&account, Lane::Ui, |sess| {
            let sep = if bridge { "/".to_string() } else { imapc::delimiter(sess) };
            let decoded = imapc::decode_name(&path);
            let to = match decoded.rsplit_once(sep.as_str()) {
                Some((parent, _)) => format!("{parent}{sep}{name}"),
                None => name.clone(),
            };
            let to = imapc::encode_name(&to);
            imapc::rename_mailbox(sess, &path, &to)?;
            Ok(to)
        })?;
        s.store.forget_folder(&account, &path)?;
        Ok(to)
    })
    .await
}

#[tauri::command]
pub async fn folder_delete(state: St<'_>, account: String, path: String) -> Result<()> {
    let s = state.inner().clone();
    blocking(move || {
        s.with_session(&account, Lane::Ui, |sess| imapc::delete_mailbox(sess, &path))?;
        s.store.forget_folder(&account, &path)
    })
    .await
}

// ---------- message lists ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncResult {
    messages: Vec<MessageSummary>,
    total: u32,
    new_uids: Vec<u32>,
    /// Changes made offline that the server refused when they were replayed just now.
    rejected: u32,
}

/// What is already cached; returns immediately so the list is never empty while syncing.
#[tauri::command]
pub async fn messages_cached(state: St<'_>, account: String, folder: String, limit: u32) -> Result<Vec<MessageSummary>> {
    let s = state.inner().clone();
    blocking(move || s.store.list(&account, &folder, limit)).await
}

#[tauri::command]
pub async fn sync_folder(state: St<'_>, account: String, folder: String, limit: u32) -> Result<SyncResult> {
    let s = state.inner().clone();
    blocking(move || {
        // Changes made offline have to reach the server before we believe what it tells us.
        let (_, rejected) = flush(&s, &account)?;
        let outcome = s.with_session(&account, Lane::Background, |sess| imapc::sync_folder(sess, &s.store, &account, &folder, limit))?;
        Ok(SyncResult { messages: s.store.list(&account, &folder, limit)?, total: outcome.total, new_uids: outcome.new_uids, rejected })
    })
    .await
}

/// Keep folders that are not on screen fresh enough for conversations (Sent) and label chips
/// (every label folder). Runs on its own connection.
#[tauri::command]
pub async fn sync_background(state: St<'_>, account: String, folders: Vec<String>, limit: u32) -> Result<()> {
    let s = state.inner().clone();
    blocking(move || {
        for folder in &folders {
            // One odd folder should not stop the rest; only give up when Bridge itself is gone.
            if let Err(Error::BridgeOffline) = s.with_session(&account, Lane::Aux, |sess| imapc::sync_folder(sess, &s.store, &account, folder, limit)) {
                return Err(Error::BridgeOffline);
            }
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn thread(state: St<'_>, account: String, thread_id: String, folder: String, drafts_folder: Option<String>) -> Result<Vec<MessageSummary>> {
    let s = state.inner().clone();
    blocking(move || s.store.thread(&account, &thread_id, &folder, drafts_folder.as_deref())).await
}

#[tauri::command]
pub async fn search_local(state: St<'_>, account: String, folder: Option<String>, query: String) -> Result<Vec<MessageSummary>> {
    let s = state.inner().clone();
    blocking(move || s.store.search(&account, folder.as_deref(), query.trim(), 200)).await
}

#[tauri::command]
pub async fn search_server(state: St<'_>, account: String, folder: String, query: String) -> Result<Vec<MessageSummary>> {
    let s = state.inner().clone();
    blocking(move || {
        let uids = s.with_session(&account, Lane::Ui, |sess| imapc::search(sess, &s.store, &account, &folder, &query))?;
        let mut found = s.store.by_uids(&account, &folder, &uids)?;
        found.sort_by_key(|m| std::cmp::Reverse(m.date));
        Ok(found)
    })
    .await
}

#[tauri::command]
pub async fn contacts(state: St<'_>, account: String, query: String) -> Result<Vec<Contact>> {
    let s = state.inner().clone();
    blocking(move || s.store.suggest(&account, query.trim(), 8)).await
}

// ---------- reading ----------

fn raw_message(s: &AppState, account: &str, folder: &str, uid: u32) -> Result<Vec<u8>> {
    raw_message_on(s, account, folder, uid, Lane::Ui)
}

fn raw_message_on(s: &AppState, account: &str, folder: &str, uid: u32, lane: Lane) -> Result<Vec<u8>> {
    if let Some(raw) = s.store.body(account, folder, uid)? {
        return Ok(raw);
    }
    if let Some(raw) = s.store.body_elsewhere(account, folder, uid)? {
        s.store.put_body(account, folder, uid, &raw)?;
        return Ok(raw);
    }
    let raw = s.with_session(account, lane, |sess| imapc::fetch_raw(sess, folder, uid))?;
    s.store.put_body(account, folder, uid, &raw)?;
    Ok(raw)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn message(
    state: St<'_>,
    account: String,
    folder: String,
    uid: u32,
    load_images: bool,
    clean_links: bool,
    proxy: Option<String>,
    // How long to wait for pictures before answering with what has arrived.
    wait_ms: Option<u64>,
    // The person asked to try failed pictures again.
    retry: Option<bool>,
    // Getting a message ready before it is opened: it does not count as read, and it never
    // takes the connection that opening a message uses.
    peek: Option<bool>,
    // Hand pictures to the window one by one under this address instead of packing them into
    // the message. See `remote_images::by_ticket`.
    picture_base: Option<String>,
    // With `picture_base`: start fetching the pictures now rather than when the window asks.
    fetch_now: Option<bool>,
) -> Result<MessageDetail> {
    let s = state.inner().clone();
    blocking(move || {
        let peek = peek.unwrap_or(false);
        let raw = raw_message_on(&s, &account, &folder, uid, if peek { Lane::Bodies } else { Lane::Ui })?;
        let first_open = !peek && s.store.mark_opened(&account, &folder, uid)?;
        let mut detail = parse::detail(&raw, &folder, uid, Options { load_images, clean_links })?;
        detail.account = account;
        if let Some(proxy) = proxy.as_deref().map(str::trim).filter(|p| !p.is_empty() && load_images) {
            // From here on the window is told not to fetch anything itself, so a proxy that is
            // down means blank pictures, never a direct connection to the sender.
            detail.images_proxied = true;
            let allowed = remote_images::picture_bases();
            let base = picture_base.as_deref().filter(|b| allowed.iter().any(|a| a == b));
            match (base, remote_images::client(proxy)) {
                (Some(base), _) => {
                    let (html, sources) = remote_images::by_ticket(&detail.html, base, proxy, fetch_now.unwrap_or(!peek), retry.unwrap_or(false));
                    detail.html = html;
                    detail.picture_sources = sources;
                }
                (None, Ok(client)) => {
                    let wait = std::time::Duration::from_millis(wait_ms.unwrap_or(2500).min(10_000));
                    let inlined = remote_images::inline(&detail.html, &client, wait, retry.unwrap_or(false));
                    detail.html = inlined.html;
                    detail.images_failed = inlined.failed;
                    detail.images_pending = inlined.pending;
                }
                (None, Err(_)) => {
                    let blanked = remote_images::inline_with(&detail.html, |_| None);
                    detail.html = blanked.html;
                    detail.images_failed = blanked.failed;
                }
            }
        }
        if first_open {
            // Count what was blocked once per message, the first time it is read.
            let p = &detail.privacy;
            let _ = s.store.add_privacy(p.trackers.len() as u32, p.cleaned_links, p.blocked_images, 0, 1);
        }
        Ok(detail)
    })
    .await
}

/// A message that was prepared ahead has now really been read. Counts what was blocked in
/// it, the first time only.
#[tauri::command]
pub async fn message_opened(state: St<'_>, account: String, folder: String, uid: u32, clean_links: bool) -> Result<()> {
    let s = state.inner().clone();
    blocking(move || {
        if !s.store.mark_opened(&account, &folder, uid)? {
            return Ok(());
        }
        if let Some(raw) = s.store.body(&account, &folder, uid)? {
            let p = parse::detail(&raw, &folder, uid, Options { load_images: false, clean_links })?.privacy;
            let _ = s.store.add_privacy(p.trackers.len() as u32, p.cleaned_links, p.blocked_images, 0, 1);
        }
        Ok(())
    })
    .await
}

/// The addresses the window can try for asking this app for pictures, best first.
#[tauri::command]
pub fn picture_bases() -> Vec<String> {
    remote_images::picture_bases()
}

/// Bodies larger than this are fetched when opened, not ahead of time.
const PREFETCH_MAX_BYTES: u32 = 4 * 1024 * 1024;
/// Total room for downloaded bodies before the oldest are dropped.
const BODY_CACHE_BYTES: i64 = 1024 * 1024 * 1024;

/// Download the bodies of the newest messages in a folder, so that opening one of them needs
/// no trip to the server. Runs on its own connection and in small batches, so it never holds
/// up reading. Returns how many were downloaded.
fn prefetch(s: &AppState, account: &str, folder: &str, limit: u32) -> Result<u32> {
    let wanted = s.store.uids_without_body(account, folder, limit.min(500), PREFETCH_MAX_BYTES)?;
    let mut done = 0u32;
    for batch in wanted.chunks(8) {
        let mut ask = Vec::new();
        for uid in batch {
            match s.store.body_elsewhere(account, folder, *uid)? {
                Some(raw) => {
                    s.store.put_body(account, folder, *uid, &raw)?;
                    done += 1;
                }
                None => ask.push(*uid),
            }
        }
        for (uid, raw) in s.with_session(account, Lane::Bodies, |sess| imapc::fetch_raw_many(sess, folder, &ask))? {
            s.store.put_body(account, folder, uid, &raw)?;
            done += 1;
        }
    }
    if done > 0 {
        s.store.prune_bodies(BODY_CACHE_BYTES)?;
    }
    Ok(done)
}

#[tauri::command]
pub async fn prefetch_bodies(state: St<'_>, account: String, folder: String, limit: u32) -> Result<u32> {
    let s = state.inner().clone();
    blocking(move || prefetch(&s, &account, &folder, limit)).await
}

#[tauri::command]
pub async fn message_headers(state: St<'_>, account: String, folder: String, uid: u32) -> Result<String> {
    let s = state.inner().clone();
    blocking(move || Ok(parse::raw_headers(&raw_message(&s, &account, &folder, uid)?))).await
}

/// Save the message exactly as it arrived (.eml), openable in any mail program.
#[tauri::command]
pub async fn message_save_eml(state: St<'_>, account: String, folder: String, uid: u32, path: String) -> Result<()> {
    let s = state.inner().clone();
    blocking(move || {
        std::fs::write(path, raw_message(&s, &account, &folder, uid)?)?;
        Ok(())
    })
    .await
}

fn safe_file_name(name: &str) -> String {
    let cleaned: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    let cleaned = cleaned.trim().trim_matches('.').to_string();
    if cleaned.is_empty() { "attachment".into() } else { cleaned }
}

#[tauri::command]
pub async fn attachment_save(state: St<'_>, account: String, folder: String, uid: u32, index: usize, path: String) -> Result<()> {
    let s = state.inner().clone();
    blocking(move || {
        let data = parse::attachment(&raw_message(&s, &account, &folder, uid)?, index)?;
        std::fs::write(path, data.bytes)?;
        Ok(())
    })
    .await
}

/// Write the attachment to a temp folder and hand it to the system's default app.
/// File types that run code when opened. Double-clicking one of these in a mail program is
/// how most mail-borne malware gets started, so they can be saved but are never launched.
const RUNNABLE: &[&str] = &[
    "exe", "msi", "msix", "appx", "bat", "cmd", "com", "scr", "pif", "cpl", "ps1", "psm1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta",
    "lnk", "url", "reg", "jar", "jnlp", "iso", "img", "vhd", "vhdx", "dll", "sys", "application", "gadget", "msc", "inf", "scf",
    "app", "command", "sh", "bash", "zsh", "csh", "ksh", "run", "bin", "desktop", "appimage", "deb", "rpm", "pkg", "dmg", "workflow", "action", "scpt", "applescript",
    "py", "pyw", "rb", "pl", "php", "docm", "dotm", "xlsm", "xltm", "xlam", "pptm", "potm", "ppam", "sldm",
];

pub fn is_runnable(name: &str) -> bool {
    let lower = name.trim().trim_end_matches('.').to_lowercase();
    lower.rsplit('.').next().is_some_and(|ext| lower.contains('.') && RUNNABLE.contains(&ext))
}

#[tauri::command]
pub async fn attachment_open(app: AppHandle, state: St<'_>, account: String, folder: String, uid: u32, index: usize) -> Result<()> {
    let s = state.inner().clone();
    let path: PathBuf = blocking(move || {
        let data = parse::attachment(&raw_message(&s, &account, &folder, uid)?, index)?;
        let name = safe_file_name(&data.name);
        if is_runnable(&name) {
            return Err(Error::msg(format!("{name} is a kind of file that can run programs, so Relay Inbox will not open it. If you trust the sender, save it and open it yourself.")));
        }
        let dir = std::env::temp_dir().join("RelayInbox").join(format!("{uid}-{index}"));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(name);
        std::fs::write(&path, data.bytes)?;
        Ok(path)
    })
    .await?;
    app.opener().open_path(path.to_string_lossy(), None::<&str>).map_err(|e| Error::msg(format!("Could not open the file: {e}")))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentPayload {
    name: String,
    mime: String,
    base64: String,
}

/// The attachment's bytes for the built-in preview.
#[tauri::command]
pub async fn attachment_data(state: St<'_>, account: String, folder: String, uid: u32, index: usize) -> Result<AttachmentPayload> {
    let s = state.inner().clone();
    blocking(move || {
        let data = parse::attachment(&raw_message(&s, &account, &folder, uid)?, index)?;
        if data.bytes.len() > 40 * 1024 * 1024 {
            return Err(Error::msg("This file is too large to preview. Open or save it instead."));
        }
        Ok(AttachmentPayload { name: data.name, mime: data.mime, base64: base64::engine::general_purpose::STANDARD.encode(data.bytes) })
    })
    .await
}

#[tauri::command]
pub fn print_window(window: tauri::WebviewWindow) -> Result<()> {
    window.print().map_err(|e| Error::msg(format!("Could not open the print dialog: {e}")))
}

// ---------- actions ----------

#[tauri::command]
pub async fn set_flag(state: St<'_>, account: String, folder: String, uids: Vec<u32>, flag: String, value: bool) -> Result<bool> {
    let s = state.inner().clone();
    blocking(move || run_or_queue(&s, &account, Pending::Flag { folder, uids, flag, value })).await
}

#[tauri::command]
pub async fn mark_all_read(state: St<'_>, account: String, folder: String) -> Result<()> {
    let s = state.inner().clone();
    blocking(move || {
        let uids = s.with_session(&account, Lane::Ui, |sess| imapc::unseen_uids(sess, &folder))?;
        if uids.is_empty() {
            return Ok(());
        }
        s.store.set_flag(&account, &folder, &uids, "seen", true)?;
        s.with_session(&account, Lane::Ui, |sess| imapc::store_flag(sess, &folder, &uids, "seen", true))
    })
    .await
}

#[tauri::command]
pub async fn move_messages(state: St<'_>, account: String, folder: String, uids: Vec<u32>, dest: String) -> Result<bool> {
    let s = state.inner().clone();
    blocking(move || run_or_queue(&s, &account, Pending::Move { folder, uids, dest })).await
}

/// Undo a move: find the messages in the folder they went to and bring them back.
#[tauri::command]
pub async fn undo_move(state: St<'_>, account: String, from: String, to: String, message_ids: Vec<String>) -> Result<u32> {
    let s = state.inner().clone();
    blocking(move || s.with_session(&account, Lane::Ui, |sess| imapc::move_back(sess, &from, &to, &message_ids))).await
}

/// Used for labels: on Bridge, copying into Labels/X applies the label.
#[tauri::command]
pub async fn copy_messages(state: St<'_>, account: String, folder: String, uids: Vec<u32>, dest: String) -> Result<bool> {
    let s = state.inner().clone();
    blocking(move || {
        let queued = run_or_queue(&s, &account, Pending::Copy { folder, uids, dest: dest.clone() })?;
        if !queued {
            // Refresh the label folder so the chip shows up straight away.
            let _ = s.with_session(&account, Lane::Ui, |sess| imapc::sync_folder(sess, &s.store, &account, &dest, 200));
        }
        Ok(queued)
    })
    .await
}

/// Take a label off a message, wherever the message is being viewed from.
#[tauri::command]
pub async fn remove_label(state: St<'_>, account: String, label: String, message_id: String) -> Result<()> {
    let s = state.inner().clone();
    blocking(move || {
        let uids = s.with_session(&account, Lane::Ui, |sess| imapc::uids_by_message_id(sess, &label, &message_id))?;
        if !uids.is_empty() {
            s.with_session(&account, Lane::Ui, |sess| imapc::delete_messages(sess, &label, &uids))?;
        }
        // Clear whatever the cache thinks is in the label, including stale rows.
        let cached = s.store.uids_by_message_id(&account, &label, message_id.trim_matches(['<', '>']))?;
        s.store.remove(&account, &label, &cached)?;
        s.store.remove(&account, &label, &uids)
    })
    .await
}

/// Expunge from the folder. In Trash and Spam this deletes for good; in a label folder it only
/// takes the label off.
#[tauri::command]
pub async fn delete_messages(state: St<'_>, account: String, folder: String, uids: Vec<u32>) -> Result<bool> {
    let s = state.inner().clone();
    blocking(move || run_or_queue(&s, &account, Pending::Delete { folder, uids })).await
}

/// How far emptying a folder has got.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Emptied {
    deleted: u32,
    left: u32,
}

/// Delete the next batch of a folder's messages for good and say how many are left. The
/// window calls this until nothing is left, which lets it show progress and stop cleanly, and
/// keeps each request to the server short: deleting thousands of messages in one go can take
/// a server (Proton Mail Bridge above all) minutes, with nothing to show for it meanwhile.
/// Runs on its own connection so reading mail carries on.
#[tauri::command]
pub async fn empty_folder_step(state: St<'_>, account: String, folder: String, batch: u32) -> Result<Emptied> {
    let s = state.inner().clone();
    blocking(move || empty_step(&s, &account, &folder, batch)).await
}

fn empty_step(s: &AppState, account: &str, folder: &str, batch: u32) -> Result<Emptied> {
    let uids = s.with_session(account, Lane::Aux, |sess| imapc::all_uids(sess, folder))?;
    let take = uids.len().min(batch.clamp(1, 500) as usize);
    // Oldest first, so what is still listed at the top while this runs is what goes last.
    let now = &uids[..take];
    if !now.is_empty() {
        s.with_session(account, Lane::Aux, |sess| imapc::delete_messages(sess, folder, now))?;
        s.store.remove(account, folder, now)?;
    }
    let left = (uids.len() - take) as u32;
    if left == 0 {
        s.store.forget_folder(account, folder)?;
    }
    Ok(Emptied { deleted: take as u32, left })
}

// ---------- offline queue ----------

#[tauri::command]
pub async fn outbox_count(state: St<'_>) -> Result<u32> {
    let s = state.inner().clone();
    blocking(move || s.store.outbox_count()).await
}

#[derive(Serialize)]
pub struct FlushResult {
    done: u32,
    rejected: u32,
}

#[tauri::command]
pub async fn outbox_flush(state: St<'_>, account: String) -> Result<FlushResult> {
    let s = state.inner().clone();
    blocking(move || flush(&s, &account).map(|(done, rejected)| FlushResult { done, rejected })).await
}

// ---------- send later ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Scheduled {
    id: i64,
    account: String,
    /// Seconds since 1970.
    at: i64,
    subject: String,
    to: Vec<String>,
}

/// Hold the message until `at` (seconds since 1970). It goes out the next time the app looks
/// at the queue after that moment, so the app has to be running.
#[tauri::command]
pub async fn send_later(state: St<'_>, account: String, outgoing: Outgoing, replied_to: Option<MessageRef>, draft: Option<MessageRef>, at: i64) -> Result<()> {
    let s = state.inner().clone();
    blocking(move || {
        let acc = s.account(&account)?;
        if at <= chrono::Utc::now().timestamp() {
            return Err(Error::msg("Pick a time that has not passed yet."));
        }
        // Catch a bad address or a missing attachment now, not at three in the morning.
        let files = collect_files(&s, &account, &outgoing.attachments)?;
        smtp::build(&acc, &outgoing, files, false)?;
        let pending = Pending::Send { outgoing: Box::new(outgoing), replied_to, draft: None };
        s.store.outbox_push_at(&account, &serde_json::to_string(&pending).map_err(|e| Error::msg(e.to_string()))?, at)?;
        // The scheduled copy is now the only one, or the draft could be sent a second time by hand.
        if let Some(d) = draft {
            let _ = s.with_session(&account, Lane::Ui, |sess| imapc::delete_messages(sess, &d.folder, &[d.uid]));
            let _ = s.store.remove(&account, &d.folder, &[d.uid]);
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn scheduled_list(state: St<'_>) -> Result<Vec<Scheduled>> {
    let s = state.inner().clone();
    blocking(move || {
        Ok(s.store
            .scheduled()?
            .into_iter()
            .filter_map(|(id, account, at, payload)| match serde_json::from_str::<Pending>(&payload).ok()? {
                Pending::Send { outgoing, .. } => Some(Scheduled { id, account, at, subject: outgoing.subject.clone(), to: outgoing.to.clone() }),
                _ => None,
            })
            .collect())
    })
    .await
}

/// Take a scheduled message back. It is put in Drafts so nothing typed is lost.
#[tauri::command]
pub async fn scheduled_cancel(state: St<'_>, id: i64) -> Result<()> {
    let s = state.inner().clone();
    blocking(move || {
        let Some((_, account, _, payload)) = s.store.scheduled()?.into_iter().find(|row| row.0 == id) else {
            return Err(Error::msg("That message has already been sent."));
        };
        if let Ok(Pending::Send { outgoing, .. }) = serde_json::from_str::<Pending>(&payload) {
            rescue_to_drafts(&s, &account, &outgoing)?;
        }
        s.store.outbox_remove(id)
    })
    .await
}

// ---------- snooze ----------

/// Bring snoozed messages back to the inbox as unread. Returns how many were found.
#[tauri::command]
pub async fn wake_snoozed(state: St<'_>, account: String, from: String, message_ids: Vec<String>) -> Result<u32> {
    let s = state.inner().clone();
    blocking(move || s.with_session(&account, Lane::Ui, |sess| imapc::wake(sess, &from, "INBOX", &message_ids))).await
}

// ---------- auto-reply ----------

/// Answer new mail with the away message. Skips machines, lists and anyone already answered
/// within `days`. Returns how many replies went out.
#[tauri::command]
pub async fn auto_reply(state: St<'_>, account: String, folder: String, uids: Vec<u32>, subject: String, body: String, days: u32) -> Result<u32> {
    let s = state.inner().clone();
    blocking(move || auto_reply_now(&s, &account, &folder, &uids, &subject, &body, days)).await
}

fn auto_reply_now(s: &AppState, account: &str, folder: &str, uids: &[u32], subject: &str, body: &str, days: u32) -> Result<u32> {
    let acc = s.account(account)?;
    let own: Vec<String> = acc.addresses.iter().map(|a| a.to_lowercase()).collect();
    let headers = s.with_session(account, Lane::Aux, |sess| imapc::fetch_headers(sess, folder, uids))?;

    let key = format!("autoreplied:{account}");
    let mut answered: std::collections::HashMap<String, i64> = s.store.setting(&key)?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    let now = chrono::Utc::now().timestamp();
    let window = i64::from(days.max(1)) * 86_400;
    answered.retain(|_, when| now - *when < window);

    let mut sent = 0;
    for (_, header) in headers {
        let Some(target) = crate::mail::autoreply::target(&header, &own) else { continue };
        if answered.contains_key(&target.to) {
            continue;
        }
        let subject = if subject.trim().is_empty() { format!("Automatic reply: {}", target.subject) } else { subject.trim().to_string() };
        let escaped = body.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\n', "<br>");
        let outgoing = Outgoing {
            from: String::new(), to: vec![target.to.clone()], cc: vec![], bcc: vec![], subject, html: escaped, text: body.to_string(),
            in_reply_to: (!target.message_id.is_empty()).then(|| target.message_id.clone()),
            references: if target.message_id.is_empty() { vec![] } else { vec![target.message_id.clone()] },
            attachments: vec![],
        };
        let Ok(mut message) = smtp::build(&acc, &outgoing, vec![], false) else { continue };
        smtp::mark_automatic(&mut message);
        // Remember the sender before sending: a failed send must not turn into a retry storm.
        answered.insert(target.to.clone(), now);
        s.store.set_setting(&key, &serde_json::to_string(&answered).unwrap_or_default())?;
        match smtp::send(&acc, &s.password(account)?, &message) {
            Ok(()) => sent += 1,
            Err(Error::BridgeOffline) => return Err(Error::BridgeOffline),
            Err(_) => {}
        }
    }
    Ok(sent)
}

// ---------- composing ----------

fn collect_files(s: &AppState, account: &str, attachments: &[OutgoingAttachment]) -> Result<Vec<FilePart>> {
    let mut files = Vec::new();
    for a in attachments {
        if let Some(path) = &a.path {
            let p = PathBuf::from(path);
            let bytes = std::fs::read(&p).map_err(|e| Error::msg(format!("Could not read {}: {e}", p.display())))?;
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "attachment".into());
            let mime = mime_guess::from_path(&p).first_or_octet_stream().to_string();
            files.push(FilePart { name, mime, bytes });
        } else if let Some(src) = &a.source {
            let data = parse::attachment(&raw_message(s, account, &src.folder, src.uid)?, src.index)?;
            files.push(FilePart { name: data.name, mime: data.mime, bytes: data.bytes });
        } else if let Some(file) = &a.data {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(file.base64.as_bytes())
                .map_err(|_| Error::msg(format!("Could not read the attachment {}.", file.name)))?;
            let mime = if file.mime.trim().is_empty() { mime_guess::from_path(&file.name).first_or_octet_stream().to_string() } else { file.mime.clone() };
            files.push(FilePart { name: safe_file_name(&file.name), mime, bytes });
        }
    }
    Ok(files)
}

/// Returns true when Bridge was unreachable and the message was queued to go out later.
#[tauri::command]
pub async fn send_message(state: St<'_>, account: String, outgoing: Outgoing, replied_to: Option<MessageRef>, draft: Option<MessageRef>) -> Result<bool> {
    let s = state.inner().clone();
    blocking(move || {
        // Catch a bad address now instead of when the queue is replayed.
        let acc = s.account(&account)?;
        smtp::build(&acc, &Outgoing { attachments: vec![], ..outgoing.clone() }, vec![], false)?;
        run_or_queue(&s, &account, Pending::Send { outgoing: Box::new(outgoing), replied_to, draft })
    })
    .await
}

/// Store the draft in the Drafts folder and return the UID it got, so the next autosave can
/// replace it.
#[tauri::command]
pub async fn save_draft(state: St<'_>, account: String, outgoing: Outgoing, drafts_folder: String, replace: Option<u32>) -> Result<Option<u32>> {
    let s = state.inner().clone();
    blocking(move || {
        let acc = s.account(&account)?;
        let files = collect_files(&s, &account, &outgoing.attachments)?;
        let message = smtp::build(&acc, &outgoing, files, true)?;
        let id = smtp::message_id_of(&message);
        let bytes = message.formatted();
        let uid = s.with_session(&account, Lane::Ui, |sess| imapc::append_tracked(sess, &drafts_folder, &bytes, true, &id))?;
        if let Some(old) = replace.filter(|old| Some(*old) != uid) {
            let _ = s.with_session(&account, Lane::Ui, |sess| imapc::delete_messages(sess, &drafts_folder, &[old]));
            let _ = s.store.remove(&account, &drafts_folder, &[old]);
        }
        Ok(uid)
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileInfo {
    path: String,
    name: String,
    size: u64,
}

#[tauri::command]
pub async fn file_info(paths: Vec<String>) -> Result<Vec<FileInfo>> {
    blocking(move || {
        Ok(paths
            .into_iter()
            .filter_map(|path| {
                let meta = std::fs::metadata(&path).ok()?;
                if !meta.is_file() {
                    return None;
                }
                let name = PathBuf::from(&path).file_name()?.to_string_lossy().into_owned();
                Some(FileInfo { path, name, size: meta.len() })
            })
            .collect())
    })
    .await
}

/// Answer a calendar invitation. `response` is accepted, tentative or declined.
#[tauri::command]
pub async fn invite_reply(state: St<'_>, account: String, from: String, folder: String, uid: u32, response: String) -> Result<()> {
    let s = state.inner().clone();
    blocking(move || {
        let acc = s.account(&account)?;
        let (invite, text) = parse::invite(&raw_message(&s, &account, &folder, uid)?).ok_or_else(|| Error::msg("This message has no invitation to answer."))?;
        if invite.organizer_email.is_empty() {
            return Err(Error::msg("The invitation does not say who organised it, so there is nobody to answer."));
        }
        let (partstat, word) = match response.as_str() {
            "accepted" => ("ACCEPTED", "Accepted"),
            "tentative" => ("TENTATIVE", "Tentative"),
            "declined" => ("DECLINED", "Declined"),
            _ => return Err(Error::msg("Unknown response.")),
        };
        let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let reply = ics::reply(&text, &from, &acc.display_name, partstat, &stamp).ok_or_else(|| Error::msg("The invitation could not be read."))?;
        let who = if acc.display_name.trim().is_empty() { from.clone() } else { acc.display_name.trim().to_string() };
        let note = format!("{who} has {} the invitation: {}", word.to_lowercase(), invite.summary);
        let subject = format!("{word}: {}", invite.summary);
        let message = smtp::build_calendar_reply(&acc, &from, &invite.organizer_email, &subject, &note, reply)?;
        smtp::send(&acc, &s.password(&account)?, &message)
    })
    .await
}

// ---------- contacts book ----------

#[tauri::command]
pub async fn book_list(state: St<'_>, query: String) -> Result<Vec<BookContact>> {
    let s = state.inner().clone();
    blocking(move || s.store.book(query.trim())).await
}

#[tauri::command]
pub async fn book_save(state: St<'_>, contact: BookContact) -> Result<()> {
    let s = state.inner().clone();
    blocking(move || {
        let email = contact.email.trim();
        if !email.contains('@') || email.contains(char::is_whitespace) {
            return Err(Error::msg("Enter a valid email address."));
        }
        s.store.save_contact(&contact).map_err(|e| match e {
            Error::Db(rusqlite::Error::SqliteFailure(f, _)) if f.code == rusqlite::ErrorCode::ConstraintViolation => {
                Error::msg("Another contact already uses that address.")
            }
            other => other,
        })
    })
    .await
}

#[tauri::command]
pub async fn book_delete(state: St<'_>, id: i64) -> Result<()> {
    let s = state.inner().clone();
    blocking(move || s.store.delete_contact(id)).await
}

/// Parse vCard text (what Proton, Google and Apple export) into name/address pairs.
pub fn parse_vcards(text: &str) -> Vec<BookContact> {
    let mut out = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    for raw in text.lines() {
        if let Some(rest) = raw.strip_prefix(' ').or_else(|| raw.strip_prefix('\t')) {
            if let Some(last) = lines.last_mut() {
                last.push_str(rest);
                continue;
            }
        }
        lines.push(raw.trim_end().to_string());
    }
    let (mut name, mut note, mut emails): (String, String, Vec<String>) = Default::default();
    let unescape = |v: &str| v.replace("\\n", " ").replace("\\,", ",").replace("\\;", ";").replace("\\\\", "\\");
    for line in lines {
        let Some((head, value)) = line.split_once(':') else { continue };
        // Apple prefixes properties with a group, e.g. "item1.EMAIL;type=INTERNET".
        let key = head.split(';').next().unwrap_or("").rsplit('.').next().unwrap_or("").to_ascii_uppercase();
        match key.as_str() {
            "BEGIN" => {
                name.clear();
                note.clear();
                emails.clear();
            }
            "FN" => name = unescape(value).trim().to_string(),
            "N" if name.is_empty() => {
                let parts: Vec<&str> = value.split(';').collect();
                name = format!("{} {}", parts.get(1).unwrap_or(&""), parts.first().unwrap_or(&"")).trim().to_string();
            }
            "EMAIL" => {
                let email = value.trim().to_lowercase();
                if email.contains('@') && !emails.contains(&email) {
                    emails.push(email);
                }
            }
            "NOTE" => note = unescape(value).trim().to_string(),
            "END" => {
                for email in emails.drain(..) {
                    out.push(BookContact { id: 0, name: name.clone(), email, note: note.clone() });
                }
            }
            _ => {}
        }
    }
    out
}

#[tauri::command]
pub async fn book_import(state: St<'_>, path: String) -> Result<u32> {
    let s = state.inner().clone();
    blocking(move || {
        let text = String::from_utf8_lossy(&std::fs::read(path)?).into_owned();
        let found = parse_vcards(&text);
        if found.is_empty() {
            return Err(Error::msg("No contacts with an email address were found in that file."));
        }
        for c in &found {
            s.store.save_contact(c)?;
        }
        Ok(found.len() as u32)
    })
    .await
}

#[tauri::command]
pub async fn book_export(state: St<'_>, path: String) -> Result<u32> {
    let s = state.inner().clone();
    blocking(move || {
        let escape = |v: &str| v.replace('\\', "\\\\").replace(',', "\\,").replace(';', "\\;").replace('\n', "\\n");
        let book = s.store.book("")?;
        let mut out = String::new();
        for c in &book {
            let name = if c.name.is_empty() { &c.email } else { &c.name };
            out.push_str(&format!("BEGIN:VCARD\r\nVERSION:3.0\r\nFN:{}\r\nEMAIL;TYPE=INTERNET:{}\r\n", escape(name), c.email));
            if !c.note.is_empty() {
                out.push_str(&format!("NOTE:{}\r\n", escape(&c.note)));
            }
            out.push_str("END:VCARD\r\n");
        }
        std::fs::write(path, out)?;
        Ok(book.len() as u32)
    })
    .await
}

// ---------- privacy ----------

#[tauri::command]
pub fn inspect_link(url: String) -> LinkReport {
    links::inspect(&url)
}

/// Follow a click-tracking link to its destination. Goes through the VPN or proxy when one
/// is given, like everything else the app fetches on the person's behalf.
#[tauri::command]
pub async fn resolve_link(url: String, proxy: Option<String>) -> Result<LinkReport> {
    blocking(move || links::resolve(&url, proxy.as_deref())).await
}

#[tauri::command]
pub fn open_external(app: AppHandle, url: String) -> Result<()> {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:") || lower.starts_with("tel:")) {
        return Err(Error::msg("Only web, mail and phone links can be opened."));
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| Error::msg(format!("Could not open the link: {e}")))
}

#[tauri::command]
pub async fn unsubscribe_one_click(state: St<'_>, url: String) -> Result<()> {
    let s = state.inner().clone();
    blocking(move || {
        unsubscribe::one_click(&url)?;
        let _ = s.store.add_privacy(0, 0, 0, 1, 0);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn unsubscribe_mailto(state: St<'_>, account: String, from: String, mailto: String) -> Result<()> {
    let s = state.inner().clone();
    blocking(move || {
        let (to, subject, body) = unsubscribe::parse_mailto(&mailto).ok_or_else(|| Error::msg("The unsubscribe address in this message is not valid."))?;
        let acc = s.account(&account)?;
        let out = Outgoing {
            from,
            to: vec![to],
            cc: vec![],
            bcc: vec![],
            subject,
            html: body.clone(),
            text: body,
            in_reply_to: None,
            references: vec![],
            attachments: vec![],
        };
        let message = smtp::build(&acc, &out, vec![], false)?;
        smtp::send(&acc, &s.password(&account)?, &message)?;
        let _ = s.store.add_privacy(0, 0, 0, 1, 0);
        Ok(())
    })
    .await
}

/// Check a proxy address and report the IP address the outside world sees through it.
#[tauri::command]
pub async fn proxy_test(proxy: String) -> Result<String> {
    blocking(move || remote_images::exit_ip(&remote_images::client(&proxy)?)).await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedReport {
    /// A first request to a site: name lookup, connection, secure handshake and the answer.
    first_ms: u32,
    /// The same request again over the connection that is now open: about one round trip.
    round_trip_ms: u32,
    /// Megabits per second over a 2 MB download.
    mbps: f32,
    ip: String,
}

/// Measure the VPN or proxy from inside the app, so "it feels slow" becomes numbers.
#[tauri::command]
pub async fn proxy_speed(proxy: String) -> Result<SpeedReport> {
    blocking(move || {
        let client = remote_images::client(&proxy)?;
        let began = std::time::Instant::now();
        let ip = remote_images::exit_ip(&client)?;
        let first_ms = began.elapsed().as_millis() as u32;
        let began = std::time::Instant::now();
        remote_images::exit_ip(&client)?;
        let round_trip_ms = began.elapsed().as_millis() as u32;
        let began = std::time::Instant::now();
        let bytes = client
            .get("https://speed.cloudflare.com/__down?bytes=2000000")
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.bytes())
            .map_err(|e| Error::msg(format!("The download test did not finish: {e}")))?
            .len();
        let secs = began.elapsed().as_secs_f32().max(0.001);
        Ok(SpeedReport { first_ms, round_trip_ms, mbps: (bytes as f32 * 8.0 / 1_000_000.0) / secs, ip })
    })
    .await
}

// ---------- built-in VPN ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VpnStatus {
    connected: bool,
    /// The local SOCKS5 port the app's own traffic uses while the tunnel is up.
    port: u16,
    server: String,
    has_config: bool,
}

fn vpn_state(s: &AppState) -> VpnStatus {
    let has_config = s.password(crate::vpn::KEYCHAIN_ID).is_ok_and(|c| !c.trim().is_empty());
    match s.vpn.lock().as_ref() {
        Some(t) => VpnStatus { connected: true, port: t.port, server: t.server.clone(), has_config },
        None => VpnStatus { connected: false, port: 0, server: String::new(), has_config },
    }
}

#[tauri::command]
pub async fn vpn_status(state: St<'_>) -> Result<VpnStatus> {
    let s = state.inner().clone();
    blocking(move || Ok(vpn_state(&s))).await
}

/// Bring the tunnel up. With a config it is checked, connected and only then saved to the
/// keychain; without one the saved config is used.
#[tauri::command]
pub async fn vpn_connect(state: St<'_>, config: Option<String>) -> Result<VpnStatus> {
    let s = state.inner().clone();
    let given = config.map(|c| c.trim().to_string()).filter(|c| !c.is_empty());
    let (text, parsed) = {
        let s = s.clone();
        let given = given.clone();
        blocking(move || {
            let text = match given {
                Some(text) => text,
                None => s.password(crate::vpn::KEYCHAIN_ID).map_err(|_| Error::msg("Paste a WireGuard config first."))?,
            };
            let parsed = crate::vpn::parse(&text)?;
            Ok((text, parsed))
        })
        .await?
    };
    if let Some(old) = s.vpn.lock().take() {
        old.stop();
    }
    let tunnel = crate::vpn::start(parsed).await?;
    *s.vpn.lock() = Some(tunnel);
    if given.is_some() {
        let s = s.clone();
        blocking(move || s.set_password(crate::vpn::KEYCHAIN_ID, &text)).await?;
    }
    let s2 = s.clone();
    remote_images::forget_failures();
    blocking(move || Ok(vpn_state(&s2))).await
}

#[tauri::command]
pub async fn vpn_disconnect(state: St<'_>, forget: bool) -> Result<VpnStatus> {
    let s = state.inner().clone();
    if let Some(old) = s.vpn.lock().take() {
        old.stop();
    }
    remote_images::forget_failures();
    blocking(move || {
        if forget {
            s.forget_password(crate::vpn::KEYCHAIN_ID);
        }
        Ok(vpn_state(&s))
    })
    .await
}

/// Whether Docker is there to run the container-based VPN: "missing", "stopped" or "ready".
#[tauri::command]
pub async fn docker_status() -> Result<String> {
    blocking(|| Ok(crate::terminal::docker_status().to_string())).await
}

/// Open a terminal that starts the VPN container with these settings, walking the person
/// through anything that is missing.
#[tauri::command]
pub async fn vpn_terminal(env: Vec<(String, String)>) -> Result<()> {
    blocking(move || crate::terminal::run_vpn_container(&env)).await
}

// ---------- site icons ----------

/// Icons for sender domains: remembered ones at once, and up to a handful of new ones
/// fetched (through the proxy when one is given). Domains without an icon are left out.
#[tauri::command]
pub async fn sender_icons(state: St<'_>, domains: Vec<String>, proxy: Option<String>) -> Result<std::collections::HashMap<String, String>> {
    use crate::mail::favicon;
    let s = state.inner().clone();
    blocking(move || {
        let mut out = std::collections::HashMap::new();
        let mut missing = Vec::new();
        for domain in domains.iter().map(|d| d.trim().to_lowercase()).filter(|d| favicon::usable(d) && !favicon::is_mailbox_provider(d)) {
            match s.store.favicon(&domain)? {
                Some(data) if !data.is_empty() => {
                    out.insert(domain, data);
                }
                Some(_) => {}
                None => missing.push(domain),
            }
        }
        missing.sort();
        missing.dedup();
        if !missing.is_empty() {
            let client = favicon::client(proxy.as_deref())?;
            for domain in missing.into_iter().take(12) {
                let data = favicon::fetch(&client, &domain).unwrap_or_default();
                s.store.set_favicon(&domain, &data)?;
                if !data.is_empty() {
                    out.insert(domain, data);
                }
            }
        }
        Ok(out)
    })
    .await
}

/// The icon a website shows for itself, for use as an account's picture.
#[tauri::command]
pub async fn site_icon(host: String, proxy: Option<String>) -> Result<String> {
    use crate::mail::favicon;
    blocking(move || {
        let host = host.trim().to_lowercase();
        if !favicon::usable(&host) {
            return Err(Error::msg("That is not a website address."));
        }
        let client = favicon::client(proxy.as_deref())?;
        favicon::fetch_from(&client, &format!("https://{host}/")).ok_or_else(|| Error::msg(format!("{host} did not offer an icon that could be used.")))
    })
    .await
}

#[tauri::command]
pub async fn sender_icons_clear(state: St<'_>) -> Result<()> {
    let s = state.inner().clone();
    blocking(move || s.store.clear_favicons()).await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrivacyStats {
    all_time: PrivacyTotals,
    last30: PrivacyTotals,
}

#[tauri::command]
pub async fn privacy_stats(state: St<'_>) -> Result<PrivacyStats> {
    let s = state.inner().clone();
    blocking(move || {
        let since = (chrono::Local::now() - chrono::Duration::days(30)).format("%Y-%m-%d").to_string();
        Ok(PrivacyStats { all_time: s.store.privacy_totals("")?, last30: s.store.privacy_totals(&since)? })
    })
    .await
}

// ---------- settings and housekeeping ----------

#[tauri::command]
pub async fn settings_get(state: St<'_>) -> Result<Option<String>> {
    let s = state.inner().clone();
    blocking(move || s.store.setting("ui")).await
}

#[tauri::command]
pub async fn settings_set(state: St<'_>, value: String) -> Result<()> {
    let s = state.inner().clone();
    blocking(move || {
        // The window's close button reads this without going through the UI.
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&value) {
            s.close_to_tray.store(v.get("closeToTray").and_then(|b| b.as_bool()).unwrap_or(false), Ordering::Relaxed);
        }
        s.store.set_setting("ui", &value)
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheStats {
    messages: u64,
    bytes: u64,
}

#[tauri::command]
pub async fn cache_stats(state: St<'_>) -> Result<CacheStats> {
    let s = state.inner().clone();
    blocking(move || s.store.cache_stats().map(|(messages, bytes)| CacheStats { messages, bytes })).await
}

#[tauri::command]
pub async fn cache_clear(state: St<'_>) -> Result<()> {
    let s = state.inner().clone();
    blocking(move || {
        remote_images::forget_all();
        s.store.clear_cache()
    })
    .await
}

/// Show the unread count on the tray icon and the taskbar or dock.
#[tauri::command]
pub fn set_unread(app: AppHandle, count: u32) {
    crate::shell::show_unread(&app, count);
}

pub fn data_file(app: &AppHandle) -> std::result::Result<PathBuf, Box<dyn std::error::Error>> {
    let dir = app.path().app_data_dir()?;
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join("mail.db"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_vcards_from_different_exporters() {
        let text = "BEGIN:VCARD\r\nVERSION:4.0\r\nFN:Ana Li\r\nitem1.EMAIL;TYPE=INTERNET:Ana@Example.com\r\nEMAIL:ana.li@work.example\r\nNOTE:Met at the\r\n  conference\r\nEND:VCARD\r\nBEGIN:VCARD\r\nN:Okafor;Maya;;;\r\nEMAIL;PREF=1:maya@example.org\r\nEND:VCARD\r\nBEGIN:VCARD\r\nFN:No Address\r\nEND:VCARD\r\n";
        let found = parse_vcards(text);
        assert_eq!(found.len(), 3);
        assert_eq!((found[0].name.as_str(), found[0].email.as_str()), ("Ana Li", "ana@example.com"));
        assert_eq!(found[0].note, "Met at the conference");
        assert_eq!(found[1].email, "ana.li@work.example");
        assert_eq!((found[2].name.as_str(), found[2].email.as_str()), ("Maya Okafor", "maya@example.org"));
    }

    /// Needs a real server, like the round trip in imap_client.rs:
    ///   RELAYINBOX_TEST_USER=... RELAYINBOX_TEST_PASS=... cargo test live_offline_queue -- --ignored
    /// Needs an SMTP server on 127.0.0.1:1025 beside the IMAP one. Sends a real message as an
    /// ordinary (non-Bridge) account and checks the copy filed in Sent.
    #[test]
    #[ignore]
    fn live_send_files_a_copy() {
        let (Ok(user), Ok(_), Ok(_)) = (std::env::var("RELAYINBOX_TEST_USER"), std::env::var("RELAYINBOX_TEST_PASS"), std::env::var("RELAYINBOX_TEST_SMTP")) else {
            return eprintln!("RELAYINBOX_TEST_SMTP not set, skipping");
        };
        let s = AppState::new(crate::mail::store::Store::in_memory());
        let mut account = Account {
            id: "o".into(), name: "O".into(), display_name: "Olive Tester".into(), username: user.clone(), host: "localhost".into(),
            imap_port: 1143, smtp_port: 1025, security: "starttls".into(), addresses: vec![user.clone()], signature: String::new(), signatures: Default::default(),
            provider: "other".into(), smtp_host: "127.0.0.1".into(), smtp_security: String::new(), avatar: String::new(),
        };
        s.store.save_account(&account).unwrap();
        let sent_count = |s: &AppState| {
            s.with_session("o", Lane::Ui, |sess| Ok(imapc::list_folders(sess, crate::mail::model::Layout::Plain)?.into_iter().find(|f| f.kind == "sent").map(|f| f.total).unwrap_or(0))).unwrap()
        };
        let stamp = chrono::Utc::now().timestamp();
        let outgoing = Outgoing {
            from: user.clone(), to: vec!["someone@example.org".into()], cc: vec![], bcc: vec!["hidden@example.org".into()],
            subject: format!("Send test {stamp}"), html: "<p>Hello <b>there</b></p>".into(), text: "Hello there".into(),
            in_reply_to: None, references: vec![], attachments: vec![],
        };

        let before = sent_count(&s);
        let queued = run_or_queue(&s, "o", Pending::Send { outgoing: Box::new(outgoing.clone()), replied_to: None, draft: None }).unwrap();
        assert!(!queued, "the server is up, so it goes out now");
        assert_eq!(sent_count(&s), before + 1, "a copy is filed in Sent on servers that do not do it themselves");
        let filed = s
            .with_session("o", Lane::Ui, |sess| {
                let sent = imapc::list_folders(sess, crate::mail::model::Layout::Plain)?.into_iter().find(|f| f.kind == "sent").unwrap();
                sess.select(&sent.path)?;
                let newest = sess.uid_search("ALL")?.into_iter().max().unwrap();
                Ok(String::from_utf8_lossy(&imapc::fetch_raw(sess, &sent.path, newest)?).into_owned())
            })
            .unwrap();
        assert!(filed.contains("Bcc: hidden@example.org"), "the filed copy remembers who was blind-copied");
        let went_out = std::fs::read_dir("/tmp/smtp-sink").unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "eml")).max_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok()).unwrap();
        let went_out = std::fs::read_to_string(went_out).unwrap();
        assert!(!went_out.to_lowercase().contains("bcc:"), "what recipients get never names the blind copies");
        let id = |text: &str| text.lines().find(|l| l.to_lowercase().starts_with("message-id:")).map(|l| l.trim().to_string());
        assert_eq!(id(&filed), id(&went_out), "same Message-ID, so replies thread with the filed copy");
        smtp::check(&account, "bridgepass").expect("the outgoing server accepts the sign-in");
        assert!(smtp::check(&account, "wrong").is_err());

        // The same account marked as Gmail leaves filing to the server.
        account.provider = "gmail".into();
        s.store.save_account(&account).unwrap();
        run_or_queue(&s, "o", Pending::Send { outgoing: Box::new(outgoing), replied_to: None, draft: None }).unwrap();
        assert_eq!(sent_count(&s), before + 1);
    }

    /// Needs the SMTP test server. Covers send later, snooze and the auto-reply end to end.
    #[test]
    #[ignore]
    fn live_later_snooze_and_auto_reply() {
        let (Ok(user), Ok(_), Ok(_)) = (std::env::var("RELAYINBOX_TEST_USER"), std::env::var("RELAYINBOX_TEST_PASS"), std::env::var("RELAYINBOX_TEST_SMTP")) else {
            return eprintln!("RELAYINBOX_TEST_SMTP not set, skipping");
        };
        let s = AppState::new(crate::mail::store::Store::in_memory());
        let account = Account {
            id: "l".into(), name: "L".into(), display_name: "Lee Tester".into(), username: user.clone(), host: "127.0.0.1".into(),
            imap_port: 1143, smtp_port: 1025, security: "starttls".into(), addresses: vec![user.clone()], signature: String::new(), signatures: Default::default(),
            provider: "gmail".into(), smtp_host: String::new(), smtp_security: String::new(), avatar: String::new(),
        };
        s.store.save_account(&account).unwrap();
        let stamp = chrono::Utc::now().timestamp();
        let sink = || std::fs::read_dir("/tmp/smtp-sink").map(|d| d.filter_map(|e| e.ok()).filter(|e| e.path().extension().is_some_and(|x| x == "eml")).count()).unwrap_or(0);

        // --- send later: held until due, then sent by the ordinary queue run
        let outgoing = Outgoing {
            from: user.clone(), to: vec!["later@example.org".into()], cc: vec![], bcc: vec![], subject: format!("Later {stamp}"),
            html: "<p>Later</p>".into(), text: "Later".into(), in_reply_to: None, references: vec![], attachments: vec![],
        };
        let payload = serde_json::to_string(&Pending::Send { outgoing: Box::new(outgoing), replied_to: None, draft: None }).unwrap();
        let before = sink();
        s.store.outbox_push_at("l", &payload, stamp + 3600).unwrap();
        assert_eq!(flush(&s, "l").unwrap(), (0, 0), "not due yet, so nothing is sent");
        assert_eq!(sink(), before);
        assert_eq!(s.store.outbox_count().unwrap(), 0, "scheduled mail is not an offline change");
        assert_eq!(s.store.scheduled().unwrap().len(), 1);
        let id = s.store.scheduled().unwrap()[0].0;
        s.store.outbox_remove(id).unwrap();
        s.store.outbox_push_at("l", &payload, stamp - 1).unwrap();
        assert_eq!(flush(&s, "l").unwrap(), (1, 0), "due now");
        assert_eq!(sink(), before + 1);
        assert!(s.store.scheduled().unwrap().is_empty());

        // --- snooze: out of the inbox, then back as unread
        let mid = format!("snooze{stamp}@selftest");
        let raw = format!("From: Dana <dana@client.example>\r\nTo: {user}\r\nSubject: Snooze me {stamp}\r\nMessage-ID: <{mid}>\r\n\r\nhi\r\n");
        let snoozed = imapc::encode_name(&format!("Snoozed {stamp}"));
        let uid = s
            .with_session("l", Lane::Ui, |sess| {
                imapc::create_mailbox(sess, &snoozed)?;
                sess.append("INBOX", raw.as_bytes()).finish()?;
                let uid = imapc::uids_by_message_id(sess, "INBOX", &mid)?[0];
                imapc::store_flag(sess, "INBOX", &[uid], "seen", true)?;
                imapc::move_messages(sess, "INBOX", &[uid], &snoozed)?;
                Ok(uid)
            })
            .unwrap();
        let (moved, back) = s
            .with_session("l", Lane::Ui, |sess| {
                let moved = imapc::wake(sess, &snoozed, "INBOX", std::slice::from_ref(&mid))?;
                Ok((moved, imapc::uids_by_message_id(sess, "INBOX", &mid)?))
            })
            .unwrap();
        assert_eq!(moved, 1);
        assert_eq!(back.len(), 1);
        assert_ne!(back[0], uid, "it is a new arrival in the inbox");
        s.with_session("l", Lane::Ui, |sess| imapc::sync_folder(sess, &s.store, "l", "INBOX", 50)).unwrap();
        assert!(!s.store.by_uids("l", "INBOX", &back).unwrap()[0].seen, "woken mail is unread again");

        // --- auto-reply: a person gets one answer, a newsletter gets none
        let list_mid = format!("news{stamp}@selftest");
        let news = format!("From: News <hello@shop.example>\r\nTo: {user}\r\nSubject: Sale\r\nMessage-ID: <{list_mid}>\r\nList-Unsubscribe: <https://shop.example/u>\r\n\r\nbuy\r\n");
        let news_uid = s
            .with_session("l", Lane::Ui, |sess| {
                sess.append("INBOX", news.as_bytes()).finish()?;
                Ok(imapc::uids_by_message_id(sess, "INBOX", &list_mid)?[0])
            })
            .unwrap();
        let before = sink();
        let uids = [back[0], news_uid];
        assert_eq!(auto_reply_now(&s, "l", "INBOX", &uids, "", "Back on Monday.\nLee", 4).unwrap(), 1);
        assert_eq!(sink(), before + 1);
        assert_eq!(auto_reply_now(&s, "l", "INBOX", &uids, "", "Back on Monday.", 4).unwrap(), 0, "the same person is not answered twice");
        assert_eq!(sink(), before + 1);
        let newest = std::fs::read_dir("/tmp/smtp-sink").unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "eml")).max_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok()).unwrap();
        let reply = std::fs::read_to_string(newest).unwrap();
        assert!(reply.contains("Auto-Submitted: auto-replied"), "{reply}");
        assert!(reply.contains("To: dana@client.example"));
        assert!(reply.contains(&format!("In-Reply-To: <{mid}>")));
        assert!(reply.contains(&format!("Subject: Automatic reply: Snooze me {stamp}")));

        s.with_session("l", Lane::Ui, |sess| {
            imapc::delete_messages(sess, "INBOX", &uids)?;
            imapc::delete_mailbox(sess, &snoozed)
        })
        .unwrap();
    }

    #[test]
    fn account_pictures_are_kept_and_junk_is_dropped() {
        let base = || Account {
            id: String::new(), name: String::new(), display_name: String::new(), username: "me@example.com".into(), host: "imap.example.com".into(),
            imap_port: 993, smtp_port: 465, security: "ssl".into(), addresses: vec![], signature: String::new(), signatures: Default::default(),
            provider: "other".into(), smtp_host: "imap.example.com".into(), smtp_security: "ssl".into(), avatar: String::new(),
        };
        let with = |avatar: &str| normalise(Account { avatar: avatar.into(), ..base() }).unwrap();
        assert_eq!(with("badge").avatar, "badge");
        assert_eq!(with("data:image/png;base64,AAAA").avatar, "data:image/png;base64,AAAA");
        assert_eq!(with("https://example.com/logo.png").avatar, "", "only a picture stored with the account is accepted");
        assert_eq!(with(&format!("data:image/png;base64,{}", "A".repeat(500_000))).avatar, "", "oversized pictures are refused");
        // Same server for both directions is stored as "same as incoming".
        let a = with("");
        assert!(a.smtp_host.is_empty() && a.smtp_security.is_empty());
        assert_eq!(a.addresses, vec!["me@example.com"]);
    }

    #[test]
    fn files_that_run_code_are_recognised() {
        for name in ["invoice.exe", "Invoice.PDF.exe", "run.BAT", "photo.jpg.scr", "macro.docm", "setup.msi", "script.ps1", "disk.iso", "shortcut.lnk", "tool.sh", "App.dmg", "trailing.exe."] {
            assert!(is_runnable(name), "{name}");
        }
        for name in ["invoice.pdf", "photo.jpg", "notes.txt", "report.docx", "sheet.xlsx", "archive.zip", "exe", "README", "song.mp3"] {
            assert!(!is_runnable(name), "{name}");
        }
    }

    #[test]
    #[ignore]
    fn live_bodies_arrive_ahead_and_open_without_the_server() {
        let (Ok(user), Ok(_)) = (std::env::var("RELAYINBOX_TEST_USER"), std::env::var("RELAYINBOX_TEST_PASS")) else {
            return eprintln!("RELAYINBOX_TEST_USER not set, skipping");
        };
        let port: u16 = std::env::var("RELAYINBOX_TEST_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(1143);
        let s = AppState::new(crate::mail::store::Store::in_memory());
        let mut account = Account {
            id: "p".into(), name: "P".into(), display_name: "P".into(), username: user.clone(), host: "127.0.0.1".into(),
            imap_port: port, smtp_port: 1025, security: "starttls".into(), addresses: vec![user], signature: String::new(), signatures: Default::default(), provider: String::new(), smtp_host: String::new(), smtp_security: String::new(), avatar: String::new(),
        };
        s.store.save_account(&account).unwrap();

        // A dozen messages, one of them a heavy newsletter.
        let stamp = chrono::Utc::now().timestamp();
        let block = "<table><tr><td style=\"padding:8px\"><a href=\"https://example.com/a?utm_source=x&id=1\">Read more</a><img src=\"https://example.com/p.png\" width=\"600\"><p>Lorem ipsum dolor sit amet, consectetur adipiscing elit.</p></td></tr></table>\r\n";
        let heavy = block.repeat(800);
        s.with_session("p", Lane::Ui, |sess| {
            for i in 0..12 {
                let body = if i == 0 { heavy.clone() } else { format!("<p>Message {i}</p>") };
                let raw = format!("Subject: Ahead {stamp} {i}\r\nFrom: Sender <s@example.com>\r\nMessage-ID: <ahead{stamp}-{i}@selftest>\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{body}\r\n");
                sess.append("INBOX", raw.as_bytes()).finish()?;
            }
            Ok(())
        })
        .unwrap();
        s.with_session("p", Lane::Ui, |sess| imapc::sync_folder(sess, &s.store, "p", "INBOX", 50)).unwrap();
        let uid_of = |i: usize| s.store.uids_by_message_id("p", "INBOX", &format!("ahead{stamp}-{i}@selftest")).unwrap()[0];

        // The old way, for comparison: the body is fetched when the message is opened.
        let t = std::time::Instant::now();
        raw_message(&s, "p", "INBOX", uid_of(1)).unwrap();
        eprintln!("opening a message that is not on this computer: {:?}", t.elapsed());

        let t = std::time::Instant::now();
        let got = prefetch(&s, "p", "INBOX", 50).unwrap();
        eprintln!("downloaded {got} bodies ahead of time in {:?}", t.elapsed());
        assert!(got >= 11);
        assert!(s.store.uids_without_body("p", "INBOX", 50, PREFETCH_MAX_BYTES).unwrap().is_empty());
        assert_eq!(prefetch(&s, "p", "INBOX", 50).unwrap(), 0, "nothing is downloaded twice");

        // Cut the server off: everything must still open, from this computer alone.
        account.imap_port = 9;
        s.store.save_account(&account).unwrap();
        s.drop_sessions("p");
        for i in 0..12 {
            let t = std::time::Instant::now();
            let raw = raw_message(&s, "p", "INBOX", uid_of(i)).unwrap();
            let read = t.elapsed();
            let t = std::time::Instant::now();
            let detail = parse::detail(&raw, "INBOX", uid_of(i), Options { load_images: false, clean_links: true }).unwrap();
            if i < 2 {
                eprintln!("message {i}: {} KB, read {:?}, prepared {:?}", raw.len() / 1024, read, t.elapsed());
            }
            assert!(detail.subject.starts_with("Ahead"));
        }

        // Downloading ahead is not reading: the first real open is still the first.
        assert!(s.store.mark_opened("p", "INBOX", uid_of(3)).unwrap());
        assert!(!s.store.mark_opened("p", "INBOX", uid_of(3)).unwrap());
    }

    #[test]
    #[ignore]
    fn live_a_message_that_cannot_go_out_does_not_stop_mail_coming_in() {
        let (Ok(user), Ok(_)) = (std::env::var("RELAYINBOX_TEST_USER"), std::env::var("RELAYINBOX_TEST_PASS")) else {
            return eprintln!("RELAYINBOX_TEST_USER not set, skipping");
        };
        let s = AppState::new(crate::mail::store::Store::in_memory());
        // Mail comes in fine; the outgoing server is not there.
        let account = Account {
            id: "q".into(), name: "Q".into(), display_name: "Q".into(), username: user.clone(), host: "127.0.0.1".into(),
            imap_port: 1143, smtp_port: 9, security: "starttls".into(), addresses: vec![user.clone()], signature: String::new(), signatures: Default::default(),
            provider: String::new(), smtp_host: String::new(), smtp_security: String::new(), avatar: String::new(),
        };
        s.store.save_account(&account).unwrap();
        let outgoing = Outgoing {
            from: user, to: vec!["someone@example.org".into()], cc: vec![], bcc: vec![], subject: "Stuck".into(), html: "<p>x</p>".into(), text: "x".into(),
            in_reply_to: None, references: vec![], attachments: vec![],
        };
        let queued = run_or_queue(&s, "q", Pending::Send { outgoing: Box::new(outgoing), replied_to: None, draft: None }).unwrap();
        assert!(queued, "with no outgoing server the message waits");

        let (done, rejected) = flush(&s, "q").expect("a waiting message is not an error");
        assert_eq!((done, rejected), (0, 0));
        assert_eq!(s.store.outbox("q").unwrap().len(), 1, "and it is still waiting, not lost");
        let outcome = s.with_session("q", Lane::Background, |sess| imapc::sync_folder(sess, &s.store, "q", "INBOX", 20)).expect("mail still comes in");
        assert!(outcome.total > 0);
        // Other changes still go through while it waits.
        let uid = s.store.list("q", "INBOX", 1).unwrap()[0].uid;
        let queued = run_or_queue(&s, "q", Pending::Flag { folder: "INBOX".into(), uids: vec![uid], flag: "flagged".into(), value: true }).unwrap();
        assert!(!queued, "a star does not wait behind an unsendable message");
        run_or_queue(&s, "q", Pending::Flag { folder: "INBOX".into(), uids: vec![uid], flag: "flagged".into(), value: false }).unwrap();
    }

    #[test]
    #[ignore]
    fn live_speed_test_through_a_proxy() {
        let Ok(proxy) = std::env::var("RELAYINBOX_TEST_PROXY") else { return eprintln!("RELAYINBOX_TEST_PROXY not set, skipping") };
        let report = tauri::async_runtime::block_on(proxy_speed(proxy)).expect("the speed test runs");
        eprintln!("speed: first {} ms, round trip {} ms, {:.1} Mbit/s, seen as {}", report.first_ms, report.round_trip_ms, report.mbps, report.ip);
        assert!(report.mbps > 0.0 && !report.ip.is_empty());
    }

    #[test]
    #[ignore]
    fn live_emptying_a_folder_in_steps() {
        let (Ok(user), Ok(_)) = (std::env::var("RELAYINBOX_TEST_USER"), std::env::var("RELAYINBOX_TEST_PASS")) else {
            return eprintln!("RELAYINBOX_TEST_USER not set, skipping");
        };
        let s = AppState::new(crate::mail::store::Store::in_memory());
        let account = Account {
            id: "e".into(), name: "E".into(), display_name: "E".into(), username: user.clone(), host: "127.0.0.1".into(),
            imap_port: 1143, smtp_port: 1025, security: "starttls".into(), addresses: vec![user], signature: String::new(), signatures: Default::default(),
            provider: String::new(), smtp_host: String::new(), smtp_security: String::new(), avatar: String::new(),
        };
        s.store.save_account(&account).unwrap();
        let before = s.with_session("e", Lane::Ui, |sess| imapc::all_uids(sess, "Trash")).unwrap().len();
        s.with_session("e", Lane::Ui, |sess| {
            for i in 0..230 {
                let raw = format!("Subject: Rubbish {i}\r\nFrom: a@example.com\r\n\r\nx\r\n");
                sess.append("Trash", raw.as_bytes()).finish()?;
            }
            Ok(())
        })
        .unwrap();
        s.with_session("e", Lane::Background, |sess| imapc::sync_folder(sess, &s.store, "e", "Trash", 1000)).unwrap();
        let total = before + 230;
        let mut deleted = 0;
        let mut rounds = 0;
        let began = std::time::Instant::now();
        loop {
            let step = empty_step(&s, "e", "Trash", 100).unwrap();
            deleted += step.deleted as usize;
            rounds += 1;
            assert_eq!(step.left as usize, total - deleted, "the count of what is left is right after every step");
            if step.left == 0 {
                break;
            }
            assert!(rounds < 50);
        }
        eprintln!("emptied {total} messages in {rounds} steps, {:?}", began.elapsed());
        assert_eq!(deleted, total);
        assert!(s.with_session("e", Lane::Ui, |sess| imapc::all_uids(sess, "Trash")).unwrap().is_empty(), "nothing is left on the server");
        assert!(s.store.list("e", "Trash", 10).unwrap().is_empty(), "and nothing is left in the list");
        assert_eq!(empty_step(&s, "e", "Trash", 100).unwrap().deleted, 0, "emptying an empty folder is fine");
    }

    #[test]
    #[ignore]
    fn live_offline_queue() {
        let (Ok(user), Ok(_)) = (std::env::var("RELAYINBOX_TEST_USER"), std::env::var("RELAYINBOX_TEST_PASS")) else {
            return eprintln!("RELAYINBOX_TEST_USER not set, skipping");
        };
        let port: u16 = std::env::var("RELAYINBOX_TEST_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(1143);
        let s = AppState::new(crate::mail::store::Store::in_memory());
        let mut account = Account {
            id: "q".into(), name: "Q".into(), display_name: "Q".into(), username: user.clone(), host: "127.0.0.1".into(),
            imap_port: port, smtp_port: 1025, security: "starttls".into(), addresses: vec![user], signature: String::new(), signatures: Default::default(), provider: String::new(), smtp_host: String::new(), smtp_security: String::new(), avatar: String::new(),
        };
        s.store.save_account(&account).unwrap();

        let stamp = chrono::Utc::now().timestamp();
        let raw = format!("Subject: Relay Inbox queue test {stamp}\r\nMessage-ID: <q{stamp}@selftest>\r\n\r\nhi\r\n");
        s.with_session("q", Lane::Ui, |sess| Ok(sess.append("INBOX", raw.as_bytes()).finish().map(|_| ())?)).unwrap();
        s.with_session("q", Lane::Ui, |sess| imapc::sync_folder(sess, &s.store, "q", "INBOX", 50)).unwrap();
        let uid = s.store.uids_by_message_id("q", "INBOX", &format!("q{stamp}@selftest")).unwrap()[0];

        // Online: applied at once, nothing queued.
        assert!(!run_or_queue(&s, "q", Pending::Flag { folder: "INBOX".into(), uids: vec![uid], flag: "flagged".into(), value: true }).unwrap());
        assert_eq!(s.store.outbox_count().unwrap(), 0);

        // "Bridge closed": point the account at a port nothing listens on.
        account.imap_port = 9;
        s.store.save_account(&account).unwrap();
        s.drop_sessions("q");
        assert!(run_or_queue(&s, "q", Pending::Flag { folder: "INBOX".into(), uids: vec![uid], flag: "seen".into(), value: true }).unwrap());
        assert!(run_or_queue(&s, "q", Pending::Move { folder: "INBOX".into(), uids: vec![uid], dest: "Archive".into() }).unwrap());
        assert_eq!(s.store.outbox_count().unwrap(), 2);
        assert!(s.store.uids_by_message_id("q", "INBOX", &format!("q{stamp}@selftest")).unwrap().is_empty(), "the list reflects the move straight away");
        assert!(matches!(flush(&s, "q"), Err(Error::BridgeOffline)), "still offline: the queue stays put");
        assert_eq!(s.store.outbox_count().unwrap(), 2);

        // Back online: the queue drains in order and the server ends up where the user left it.
        account.imap_port = port;
        s.store.save_account(&account).unwrap();
        assert_eq!(flush(&s, "q").unwrap(), (2, 0));
        assert_eq!(s.store.outbox_count().unwrap(), 0);
        let (in_inbox, in_archive) = s
            .with_session("q", Lane::Ui, |sess| {
                Ok((imapc::uids_by_message_id(sess, "INBOX", &format!("q{stamp}@selftest"))?, imapc::uids_by_message_id(sess, "Archive", &format!("q{stamp}@selftest"))?))
            })
            .unwrap();
        assert!(in_inbox.is_empty());
        assert_eq!(in_archive.len(), 1);
        s.with_session("q", Lane::Ui, |sess| imapc::sync_folder(sess, &s.store, "q", "Archive", 50)).unwrap();
        let row = s.store.by_uids("q", "Archive", &in_archive).unwrap().remove(0);
        assert!(row.seen && row.flagged, "both flag changes arrived");
        s.with_session("q", Lane::Ui, |sess| imapc::delete_messages(sess, "Archive", &in_archive)).unwrap();
    }

    #[test]
    fn queued_changes_survive_as_json() {
        let p = Pending::Move { folder: "INBOX".into(), uids: vec![4, 5], dest: "Archive".into() };
        let json = serde_json::to_string(&p).unwrap();
        assert!(json.contains("\"kind\":\"move\""));
        assert!(matches!(serde_json::from_str::<Pending>(&json).unwrap(), Pending::Move { uids, .. } if uids == vec![4, 5]));

        let out = Outgoing {
            from: "a@example.com".into(), to: vec!["b@example.com".into()], cc: vec![], bcc: vec![], subject: "s".into(),
            html: "h".into(), text: "t".into(), in_reply_to: None, references: vec![],
            attachments: vec![OutgoingAttachment { path: None, source: None, data: Some(InlineFile { name: "a.txt".into(), mime: "text/plain".into(), base64: "aGk=".into() }) }],
        };
        let p = Pending::Send { outgoing: Box::new(out), replied_to: Some(MessageRef { folder: "INBOX".into(), uid: 9 }), draft: None };
        let json = serde_json::to_string(&p).unwrap();
        assert!(json.contains("\"repliedTo\""));
        assert!(matches!(serde_json::from_str::<Pending>(&json).unwrap(), Pending::Send { replied_to: Some(r), .. } if r.uid == 9));
    }
}
