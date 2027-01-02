//! Everything that talks IMAP: to Bridge for Proton, or straight to any other mail server.

use super::model::{Account, Folder, Layout, MessageSummary};
use super::parse::{self, Flags};
use super::store::Store;
use crate::error::{Error, Result};
use imap::types::{Fetch, Flag};
use imap_proto::types::NameAttribute;
use std::collections::{HashMap, HashSet};

pub type Session = imap::Session<imap::Connection>;

const SUMMARY_QUERY: &str = "(UID FLAGS INTERNALDATE RFC822.SIZE BODY.PEEK[HEADER] BODY.PEEK[TEXT]<0.3072>)";

pub fn is_local(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

/// How long to wait for the server before giving up. Without these a connection that died
/// quietly (the laptop slept, the VPN dropped) would leave the app waiting for ever.
const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
/// While the connection is being set up a silent server almost always means a wrong port or
/// security setting, so the answer should come quickly.
const SETUP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
const IO_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(90);

fn offline(_: std::io::Error) -> Error {
    Error::BridgeOffline
}

/// Open the socket with time limits on connecting, reading and writing.
fn open_socket(host: &str, port: u16) -> Result<std::net::TcpStream> {
    use std::net::ToSocketAddrs;
    let mut last = None;
    for addr in (host, port).to_socket_addrs().map_err(offline)? {
        match std::net::TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(tcp) => {
                tcp.set_read_timeout(Some(SETUP_TIMEOUT)).map_err(offline)?;
                tcp.set_write_timeout(Some(SETUP_TIMEOUT)).map_err(offline)?;
                let _ = tcp.set_nodelay(true);
                return Ok(tcp);
            }
            Err(e) => last = Some(e),
        }
    }
    Err(last.map(offline).unwrap_or(Error::BridgeOffline))
}

/// One CRLF-terminated line, read a byte at a time so nothing past it is swallowed before
/// the connection is handed to TLS.
fn read_line(tcp: &mut std::net::TcpStream) -> Result<String> {
    use std::io::Read;
    let mut line = Vec::with_capacity(128);
    let mut byte = [0u8; 1];
    while line.len() < 8192 {
        if tcp.read(&mut byte).map_err(offline)? == 0 {
            return Err(Error::BridgeOffline);
        }
        line.push(byte[0]);
        if byte[0] == b'\n' {
            break;
        }
    }
    Ok(String::from_utf8_lossy(&line).into_owned())
}

/// Building a TLS connector loads the system's trusted certificates, which is slow enough to
/// notice when several connections open at start. One of each kind is built and kept.
fn connector(relaxed: bool) -> Result<native_tls::TlsConnector> {
    static STRICT: std::sync::OnceLock<native_tls::TlsConnector> = std::sync::OnceLock::new();
    static RELAXED: std::sync::OnceLock<native_tls::TlsConnector> = std::sync::OnceLock::new();
    let slot = if relaxed { &RELAXED } else { &STRICT };
    if let Some(found) = slot.get() {
        return Ok(found.clone());
    }
    let built = native_tls::TlsConnector::builder()
        .danger_accept_invalid_certs(relaxed)
        .danger_accept_invalid_hostnames(relaxed)
        .build()
        .map_err(|e| Error::Imap(e.to_string()))?;
    Ok(slot.get_or_init(|| built).clone())
}

/// Bridge serves a self-signed certificate on the loopback interface, so certificate checks are
/// relaxed there and only there. Any other host gets normal verification.
pub fn connect(account: &Account, password: &str) -> Result<Session> {
    use std::io::Write;
    let host = account.host.as_str();
    let mut tcp = open_socket(host, account.imap_port)?;
    let starttls = account.security != "ssl";
    if starttls {
        // Greeting, then ask for encryption before anything private is said.
        let greeting = read_line(&mut tcp)?;
        if !greeting.starts_with("* ") {
            return Err(Error::Imap("The server did not answer like a mail server. Check the port and security setting.".into()));
        }
        tcp.write_all(b"a0 STARTTLS\r\n").map_err(offline)?;
        loop {
            let line = read_line(&mut tcp)?;
            if line.starts_with("a0 OK") {
                break;
            }
            if line.starts_with("a0 ") {
                return Err(Error::Imap("The server does not offer STARTTLS on this port. Try SSL/TLS on port 993.".into()));
            }
        }
    }
    let tls = connector(is_local(host))?;
    let stream = tls.connect(host, tcp).map_err(|e| match e {
        native_tls::HandshakeError::Failure(e) => Error::Imap(format!("Could not set up a secure connection: {e}")),
        native_tls::HandshakeError::WouldBlock(_) => Error::BridgeOffline,
    })?;
    let socket = stream.get_ref().try_clone().map_err(offline)?;
    let connection: imap::Connection = Box::new(stream);
    let mut client = imap::Client::new(connection);
    if !starttls {
        client.read_greeting().map_err(|e| match e {
            imap::Error::Io(_) | imap::Error::ConnectionLost => Error::BridgeOffline,
            other => Error::Imap(other.to_string()),
        })?;
    }
    // Set up: from here on, slow answers (a search over a big mailbox) get more patience.
    socket.set_read_timeout(Some(IO_TIMEOUT)).map_err(offline)?;
    socket.set_write_timeout(Some(IO_TIMEOUT)).map_err(offline)?;
    client.login(&account.username, password).map_err(|(e, _)| match e {
        imap::Error::No(_) | imap::Error::Bad(_) => Error::BadCredentials,
        other => other.into(),
    })
}

pub fn decode_name(raw: &str) -> String {
    utf7_imap::decode_utf7_imap(raw.to_string())
}

pub fn encode_name(name: &str) -> String {
    utf7_imap::encode_utf7_imap(name.to_string())
}

fn classify(path: &str, attrs: &[NameAttribute], delimiter: &str, layout: Layout) -> (&'static str, String) {
    let bridge = layout == Layout::Bridge;
    // Servers other than Bridge mark their special folders with these attributes.
    let special = attrs.iter().find_map(|a| match a {
        NameAttribute::Sent => Some("sent"),
        NameAttribute::Drafts => Some("drafts"),
        NameAttribute::Trash => Some("trash"),
        NameAttribute::Junk => Some("spam"),
        NameAttribute::Archive => Some("archive"),
        NameAttribute::All => Some("all"),
        NameAttribute::Flagged => Some("starred"),
        _ => None,
    });
    let decoded = decode_name(path);
    if path.eq_ignore_ascii_case("INBOX") {
        return ("inbox", "Inbox".into());
    }
    if bridge {
        if let Some(rest) = decoded.strip_prefix("Folders/") {
            return ("folder", rest.to_string());
        }
        if let Some(rest) = decoded.strip_prefix("Labels/") {
            return ("label", rest.to_string());
        }
    }
    let by_name = match decoded.to_lowercase().as_str() {
        "sent" | "sent mail" | "sent items" | "sent messages" => Some("sent"),
        "drafts" | "draft" => Some("drafts"),
        "trash" | "deleted items" | "deleted messages" | "bin" => Some("trash"),
        "spam" | "junk" | "junk mail" | "junk email" | "bulk mail" | "bulk" => Some("spam"),
        "archive" | "archives" => Some("archive"),
        "all mail" => Some("all"),
        "starred" => Some("starred"),
        _ => None,
    };
    if let Some(kind) = special.or(by_name) {
        let name = match kind {
            "sent" => "Sent",
            "drafts" => "Drafts",
            "trash" => "Trash",
            "spam" => "Spam",
            "archive" => "Archive",
            "all" => "All Mail",
            _ => "Starred",
        };
        return (kind, name.to_string());
    }
    if bridge {
        return ("other", decoded);
    }
    // Anywhere else every remaining mailbox is one of the person's own folders. Show nesting
    // with "/" whatever the server uses, and leave Gmail's "[Gmail]" container out of the name.
    let mut name = if delimiter.is_empty() || delimiter == "/" { decoded } else { decoded.replace('/', "-").replace(delimiter, "/") };
    for prefix in ["[Gmail]/", "[Google Mail]/"] {
        if let Some(rest) = name.strip_prefix(prefix) {
            name = rest.to_string();
        }
    }
    // On Gmail these are labels: one message can carry several and still be in the inbox.
    (if layout == Layout::Gmail { "label" } else { "folder" }, name)
}

/// The character this server puts between a folder and its subfolder.
pub fn delimiter(sess: &mut Session) -> String {
    sess.list(Some(""), Some(""))
        .ok()
        .and_then(|names| names.iter().find_map(|n| n.delimiter().map(str::to_string)))
        .unwrap_or_else(|| "/".into())
}

static STATUS_COUNTS: std::sync::LazyLock<(regex::bytes::Regex, regex::bytes::Regex)> = std::sync::LazyLock::new(|| {
    (regex::bytes::Regex::new(r"(?i)\bMESSAGES (\d+)").unwrap(), regex::bytes::Regex::new(r"(?i)\bUNSEEN (\d+)").unwrap())
});

/// (total, unread) for a folder. The library's own `status()` hands the numbers to a side
/// channel and returns zeros, so the reply is read directly.
fn folder_counts(sess: &mut Session, path: &str) -> Result<(u32, u32)> {
    let reply = sess.run_command_and_read_response(format!("STATUS {} (MESSAGES UNSEEN)", quote(path)))?;
    let number = |re: &regex::bytes::Regex| {
        re.captures(&reply)
            .and_then(|c| std::str::from_utf8(&c[1]).ok()?.parse::<u32>().ok())
            .unwrap_or(0)
    };
    Ok((number(&STATUS_COUNTS.0), number(&STATUS_COUNTS.1)))
}

static LIST_STATUS: std::sync::LazyLock<regex::bytes::Regex> =
    std::sync::LazyLock::new(|| regex::bytes::Regex::new(r#"(?m)^\* STATUS (?:"((?:[^"\\]|\\.)*)"|([^\s{(]+)) \(([^)]*)\)"#).unwrap());

/// Counts for every folder in one request, on servers that can do that (LIST-STATUS). Asking
/// folder by folder costs a round trip each, which adds up to seconds with many folders.
fn all_counts(sess: &mut Session) -> HashMap<String, (u32, u32)> {
    let mut out = HashMap::new();
    let able = sess.capabilities().map(|c| c.has_str("LIST-STATUS")).unwrap_or(false);
    if !able {
        return out;
    }
    let Ok(reply) = sess.run_command_and_read_response("LIST \"\" \"*\" RETURN (STATUS (MESSAGES UNSEEN))") else { return out };
    for caps in LIST_STATUS.captures_iter(&reply) {
        let name = match (caps.get(1), caps.get(2)) {
            (Some(quoted), _) => String::from_utf8_lossy(quoted.as_bytes()).replace("\\\"", "\"").replace("\\\\", "\\"),
            (_, Some(atom)) => String::from_utf8_lossy(atom.as_bytes()).into_owned(),
            _ => continue,
        };
        let number = |re: &regex::bytes::Regex| re.captures(&caps[3]).and_then(|c| std::str::from_utf8(&c[1]).ok()?.parse::<u32>().ok()).unwrap_or(0);
        out.insert(name, (number(&STATUS_COUNTS.0), number(&STATUS_COUNTS.1)));
    }
    out
}

/// Drop notices the server sent on the side. Nothing reads them, and left alone they pile up
/// for as long as the connection lives.
pub fn drain(sess: &mut Session) {
    let _ = sess.take_all_unsolicited();
}

pub fn list_folders(sess: &mut Session, layout: Layout) -> Result<Vec<Folder>> {
    let names = sess.list(Some(""), Some("*"))?;
    let mut entries: Vec<(String, &'static str, String)> = Vec::new();
    for n in names.iter() {
        if n.attributes().iter().any(|a| matches!(a, NameAttribute::NoSelect)) {
            continue;
        }
        let (mut kind, name) = classify(n.name(), n.attributes(), n.delimiter().unwrap_or("/"), layout);
        // Two mailboxes can both look like Sent ("Sent" and "Sent Items"). The first keeps the
        // role and the rest stay ordinary folders, or one of them could never be opened.
        if !matches!(kind, "folder" | "label" | "other") && entries.iter().any(|e| e.1 == kind) {
            kind = match layout {
                Layout::Bridge => "other",
                Layout::Gmail => "label",
                Layout::Plain => "folder",
            };
            entries.push((n.name().to_string(), kind, decode_name(n.name())));
            continue;
        }
        entries.push((n.name().to_string(), kind, name));
    }
    drop(names);
    // A role marked by the server beats one guessed from a name, and the loop above is
    // first come first served, so servers that list "Sent" before the real "\Sent" folder are
    // rare enough to live with.

    let known = all_counts(sess);
    let mut folders = Vec::with_capacity(entries.len());
    for (path, kind, name) in entries {
        // A folder that fails STATUS still gets listed, just without counts.
        let (total, unread) = match known.get(&path) {
            Some(counts) => *counts,
            None => match folder_counts(sess, &path) {
                Ok(counts) => counts,
                Err(Error::BridgeOffline) => return Err(Error::BridgeOffline),
                Err(_) => (0, 0),
            },
        };
        folders.push(Folder { path, name, kind: kind.to_string(), total, unread });
    }
    Ok(folders)
}

fn flags_of(f: &Fetch) -> Flags {
    let fl = f.flags();
    Flags {
        seen: fl.iter().any(|x| matches!(x, Flag::Seen)),
        flagged: fl.iter().any(|x| matches!(x, Flag::Flagged)),
        answered: fl.iter().any(|x| matches!(x, Flag::Answered)),
    }
}

fn uid_set(uids: &[u32]) -> String {
    uids.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(",")
}

fn fetch_summaries(sess: &mut Session, folder: &str, uids: &[u32]) -> Result<Vec<MessageSummary>> {
    let mut out = Vec::with_capacity(uids.len());
    for chunk in uids.chunks(100) {
        let fetched = sess.uid_fetch(uid_set(chunk), SUMMARY_QUERY)?;
        for f in fetched.iter() {
            let Some(uid) = f.uid else { continue };
            let header = f.header().unwrap_or(b"");
            let text = f.text().unwrap_or(b"");
            let date = f.internal_date().map(|d| d.timestamp()).unwrap_or(0);
            out.push(parse::summary(folder, uid, header, text, flags_of(f), date, f.size.unwrap_or(0)));
        }
    }
    Ok(out)
}

pub struct SyncOutcome {
    pub total: u32,
    pub new_uids: Vec<u32>,
}

/// Bring the newest `limit` messages of a folder up to date in the cache: new mail is fetched,
/// flags are refreshed and anything deleted elsewhere is dropped.
pub fn sync_folder(sess: &mut Session, store: &Store, account: &str, folder: &str, limit: u32) -> Result<SyncOutcome> {
    let mailbox = sess.select(folder)?;
    let synced_before = match mailbox.uid_validity {
        Some(v) => store.check_uidvalidity(account, folder, v)?,
        None => false,
    };
    let known = store.known_uids(account, folder)?;
    if mailbox.exists == 0 {
        store.remove(account, folder, &known.into_iter().collect::<Vec<_>>())?;
        return Ok(SyncOutcome { total: 0, new_uids: vec![] });
    }

    let first = mailbox.exists.saturating_sub(limit.max(1) - 1).max(1);
    let window = sess.fetch(format!("{first}:{}", mailbox.exists), "(UID FLAGS)")?;
    let mut present = HashSet::new();
    let mut flags = Vec::new();
    let mut missing = Vec::new();
    for f in window.iter() {
        let Some(uid) = f.uid else { continue };
        present.insert(uid);
        if known.contains(&uid) {
            let fl = flags_of(f);
            flags.push((uid, fl.seen, fl.flagged, fl.answered));
        } else {
            missing.push(uid);
        }
    }
    drop(window);

    store.update_flags(account, folder, &flags)?;

    // Cached rows inside the window that the server no longer has were deleted or moved elsewhere.
    if let Some(lowest) = present.iter().min().copied() {
        let gone: Vec<u32> = known.iter().copied().filter(|u| *u >= lowest && !present.contains(u)).collect();
        store.remove(account, folder, &gone)?;
    }

    missing.sort_unstable();
    let fresh = fetch_summaries(sess, folder, &missing)?;
    store.upsert(account, &fresh)?;

    // Only report mail as "new" when we already knew the folder, otherwise the first sync of a
    // big inbox would fire hundreds of notifications. An empty inbox still counts as known.
    let new_uids = if !synced_before { vec![] } else { fresh.iter().filter(|m| !m.seen).map(|m| m.uid).collect() };
    Ok(SyncOutcome { total: mailbox.exists, new_uids })
}

pub fn fetch_raw(sess: &mut Session, folder: &str, uid: u32) -> Result<Vec<u8>> {
    sess.examine(folder)?;
    let fetched = sess.uid_fetch(uid.to_string(), "BODY.PEEK[]")?;
    fetched
        .iter()
        .find_map(|f| f.body().map(|b| b.to_vec()))
        .ok_or_else(|| Error::msg("This message is no longer on the server."))
}

/// Several whole messages in one request. Ones that are gone are simply missing from the answer.
pub fn fetch_raw_many(sess: &mut Session, folder: &str, uids: &[u32]) -> Result<Vec<(u32, Vec<u8>)>> {
    if uids.is_empty() {
        return Ok(vec![]);
    }
    sess.examine(folder)?;
    let fetched = sess.uid_fetch(uid_set(uids), "(UID BODY.PEEK[])")?;
    Ok(fetched.iter().filter_map(|f| Some((f.uid?, f.body()?.to_vec()))).collect())
}

pub fn store_flag(sess: &mut Session, folder: &str, uids: &[u32], flag: &str, on: bool) -> Result<()> {
    sess.select(folder)?;
    let flag = match flag {
        "seen" => "\\Seen",
        "flagged" => "\\Flagged",
        "answered" => "\\Answered",
        other => return Err(Error::msg(format!("Unknown flag {other}"))),
    };
    let op = if on { "+FLAGS.SILENT" } else { "-FLAGS.SILENT" };
    for chunk in uids.chunks(200) {
        sess.uid_store(uid_set(chunk), format!("{op} ({flag})"))?;
    }
    Ok(())
}

fn expunge(sess: &mut Session, uids: &[u32]) -> Result<()> {
    for chunk in uids.chunks(200) {
        sess.uid_store(uid_set(chunk), "+FLAGS.SILENT (\\Deleted)")?;
        // UID EXPUNGE only touches our messages; fall back for servers without UIDPLUS.
        if sess.uid_expunge(uid_set(chunk)).is_err() {
            sess.expunge()?;
        }
    }
    Ok(())
}

pub fn move_messages(sess: &mut Session, folder: &str, uids: &[u32], dest: &str) -> Result<()> {
    sess.select(folder)?;
    for chunk in uids.chunks(200) {
        if sess.uid_mv(uid_set(chunk), dest).is_err() {
            // The library quotes MOVE targets itself but sends COPY targets as written, so
            // names with spaces ("All Mail", most labels) have to be quoted here.
            sess.uid_copy(uid_set(chunk), quote(dest))?;
            expunge(sess, chunk)?;
        }
    }
    Ok(())
}

pub fn copy_messages(sess: &mut Session, folder: &str, uids: &[u32], dest: &str) -> Result<()> {
    sess.select(folder)?;
    for chunk in uids.chunks(200) {
        // See move_messages: COPY targets are not quoted by the library.
        sess.uid_copy(uid_set(chunk), quote(dest))?;
    }
    Ok(())
}

pub fn delete_messages(sess: &mut Session, folder: &str, uids: &[u32]) -> Result<()> {
    sess.select(folder)?;
    expunge(sess, uids)
}

pub fn all_uids(sess: &mut Session, folder: &str) -> Result<Vec<u32>> {
    sess.select(folder)?;
    Ok(sess.uid_search("ALL")?.into_iter().collect())
}

pub fn unseen_uids(sess: &mut Session, folder: &str) -> Result<Vec<u32>> {
    sess.select(folder)?;
    Ok(sess.uid_search("UNSEEN")?.into_iter().collect())
}

/// Append a message. Servers with UIDPLUS (Bridge has it) answer with the UID it was given.
fn append_with_uid(sess: &mut Session, folder: &str, message: &[u8], draft: bool) -> Result<Option<u32>> {
    let mut cmd = sess.append(folder, message);
    cmd.flag(Flag::Seen);
    if draft {
        cmd.flag(Flag::Draft);
    }
    let appended = cmd.finish()?;
    use imap_proto::types::UidSetMember;
    Ok(appended.uids.and_then(|set| {
        set.into_iter()
            .map(|member| match member {
                UidSetMember::Uid(uid) => uid,
                UidSetMember::UidRange(range) => *range.end(),
            })
            .max()
    }))
}

pub fn append(sess: &mut Session, folder: &str, message: &[u8], draft: bool) -> Result<()> {
    append_with_uid(sess, folder, message, draft).map(|_| ())
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Full-text search on the server (Bridge searches decrypted bodies). Results are added to the
/// cache so they open like any other message.
pub fn search(sess: &mut Session, store: &Store, account: &str, folder: &str, query: &str) -> Result<Vec<u32>> {
    sess.select(folder)?;
    // IMAP SEARCH wants ASCII unless a charset is negotiated; strip what cannot be sent safely.
    let safe: String = query.chars().filter(|c| c.is_ascii() && !c.is_ascii_control()).collect();
    if safe.trim().is_empty() {
        return Ok(vec![]);
    }
    let mut uids: Vec<u32> = sess.uid_search(format!("TEXT {}", quote(safe.trim())))?.into_iter().collect();
    uids.sort_unstable_by(|a, b| b.cmp(a));
    uids.truncate(300);

    let known = store.known_uids(account, folder)?;
    let missing: Vec<u32> = uids.iter().copied().filter(|u| !known.contains(u)).collect();
    let fresh = fetch_summaries(sess, folder, &missing)?;
    store.upsert(account, &fresh)?;
    Ok(uids)
}

pub fn create_mailbox(sess: &mut Session, path: &str) -> Result<()> {
    Ok(sess.create(path)?)
}

pub fn delete_mailbox(sess: &mut Session, path: &str) -> Result<()> {
    // Cannot delete the selected mailbox on some servers.
    let _ = sess.examine("INBOX");
    Ok(sess.delete(path)?)
}

pub fn rename_mailbox(sess: &mut Session, from: &str, to: &str) -> Result<()> {
    let _ = sess.examine("INBOX");
    Ok(sess.rename(from, to)?)
}

/// Find a message in a folder by its Message-ID header. Used where the server does not tell us
/// the UID a message got after an append, copy or move.
pub fn uids_by_message_id(sess: &mut Session, folder: &str, message_id: &str) -> Result<Vec<u32>> {
    let id = message_id.trim().trim_matches(['<', '>']);
    if id.is_empty() || !id.is_ascii() {
        return Ok(vec![]);
    }
    sess.select(folder)?;
    let mut uids: Vec<u32> = sess.uid_search(format!("HEADER Message-ID {}", quote(&format!("<{id}>"))))?.into_iter().collect();
    uids.sort_unstable();
    Ok(uids)
}

/// Append and report the UID the message was given.
pub fn append_tracked(sess: &mut Session, folder: &str, message: &[u8], draft: bool, message_id: &str) -> Result<Option<u32>> {
    match append_with_uid(sess, folder, message, draft)? {
        Some(uid) => Ok(Some(uid)),
        // No UIDPLUS: find it again by its Message-ID.
        None => Ok(uids_by_message_id(sess, folder, message_id)?.into_iter().max()),
    }
}

/// Put messages back where they came from. Returns how many were found and moved.
pub fn move_back(sess: &mut Session, from: &str, to: &str, message_ids: &[String]) -> Result<u32> {
    let mut uids = Vec::new();
    for id in message_ids {
        // The newest match is the copy that the move just created.
        if let Some(uid) = uids_by_message_id(sess, from, id)?.into_iter().max() {
            uids.push(uid);
        }
    }
    if uids.is_empty() {
        return Ok(0);
    }
    move_messages(sess, from, &uids, to)?;
    Ok(uids.len() as u32)
}

/// A snoozed message comes back: move it to the inbox and make it unread, so it shows up the
/// way new mail does. Returns how many were found and moved.
pub fn wake(sess: &mut Session, from: &str, inbox: &str, message_ids: &[String]) -> Result<u32> {
    let moved = move_back(sess, from, inbox, message_ids)?;
    for id in message_ids {
        if let Some(uid) = uids_by_message_id(sess, inbox, id)?.into_iter().max() {
            store_flag(sess, inbox, &[uid], "seen", false)?;
        }
    }
    Ok(moved)
}

/// The header block of each message, for decisions that need more than the list shows.
pub fn fetch_headers(sess: &mut Session, folder: &str, uids: &[u32]) -> Result<Vec<(u32, Vec<u8>)>> {
    if uids.is_empty() {
        return Ok(vec![]);
    }
    sess.examine(folder)?;
    let fetched = sess.uid_fetch(uid_set(uids), "(UID BODY.PEEK[HEADER])")?;
    Ok(fetched.iter().filter_map(|f| Some((f.uid?, f.header()?.to_vec()))).collect())
}

/// Wait in IMAP IDLE on the selected mailbox. True when the server reported a change, false
/// when the timeout passed quietly.
pub fn idle(sess: &mut Session, timeout: std::time::Duration) -> Result<bool> {
    use imap::extensions::idle::{stop_on_any, WaitOutcome};
    let outcome = sess.idle().timeout(timeout).keepalive(false).wait_while(stop_on_any)?;
    // A change the server mentions just as a wait ends, or between two waits, used to be
    // thrown away unseen, and the new message then sat unnoticed until the next timed check.
    // Anything it said counts, and a quiet wait ends by asking outright.
    let mut changed = matches!(outcome, WaitOutcome::MailboxChanged) | noticed(sess);
    if !changed {
        sess.noop()?;
        changed = noticed(sess);
    }
    Ok(changed)
}

/// Whether the server has mentioned new, removed or changed messages since last asked.
fn noticed(sess: &mut Session) -> bool {
    use imap::types::UnsolicitedResponse as U;
    sess.take_all_unsolicited().filter(|r| matches!(r, U::Exists(_) | U::Recent(_) | U::Expunge(_) | U::Fetch { .. })).count() > 0
}

/// End-to-end check against a real server. Skipped unless you point it at one:
///
///   RELAYINBOX_TEST_USER=you@proton.me RELAYINBOX_TEST_PASS=bridge-password \
///     cargo test live_round_trip -- --ignored --nocapture
///
/// It only touches messages it creates itself (subject "Relay Inbox self-test ...").
#[cfg(test)]
mod live {
    use super::*;
    use crate::mail::store::Store;

    fn account() -> Option<(Account, String)> {
        let user = std::env::var("RELAYINBOX_TEST_USER").ok()?;
        let pass = std::env::var("RELAYINBOX_TEST_PASS").ok()?;
        let port = std::env::var("RELAYINBOX_TEST_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(1143);
        Some((
            Account {
                id: "test".into(), name: "Test".into(), display_name: "Tester".into(), username: user.clone(),
                host: "127.0.0.1".into(), imap_port: port, smtp_port: 1025, security: "starttls".into(),
                addresses: vec![user], signature: String::new(), signatures: Default::default(), provider: String::new(), smtp_host: String::new(), smtp_security: String::new(), avatar: String::new(),
            },
            pass,
        ))
    }

    #[test]
    fn folders_are_sorted_into_roles_on_any_server() {
        let none: &[NameAttribute] = &[];
        // Bridge keeps people's own mailboxes under Folders/ and Labels/.
        assert_eq!(classify("Folders/Receipts", none, "/", Layout::Bridge), ("folder", "Receipts".into()));
        assert_eq!(classify("Labels/Follow up", none, "/", Layout::Bridge), ("label", "Follow up".into()));
        // Gmail marks its special folders and hides them inside "[Gmail]".
        assert_eq!(classify("[Gmail]/Sent Mail", &[NameAttribute::Sent], "/", Layout::Plain), ("sent", "Sent".into()));
        assert_eq!(classify("[Gmail]/All Mail", &[NameAttribute::All], "/", Layout::Plain), ("all", "All Mail".into()));
        assert_eq!(classify("[Gmail]/Important", none, "/", Layout::Plain).1, "Important");
        // A plain server: names decide, a dot can be the separator, and the rest are folders.
        assert_eq!(classify("Deleted Items", none, ".", Layout::Plain).0, "trash");
        assert_eq!(classify("Clients.Acme", none, ".", Layout::Plain), ("folder", "Clients/Acme".into()));
        assert_eq!(classify("Folders/Receipts", none, "/", Layout::Plain), ("folder", "Folders/Receipts".into()));
        // Gmail: what is left over are labels, not folders.
        assert_eq!(classify("Clients", none, "/", Layout::Gmail), ("label", "Clients".into()));
        assert_eq!(classify("[Gmail]/Sent Mail", &[NameAttribute::Sent], "/", Layout::Gmail).0, "sent");
    }

    /// Gmail, iCloud and the rest use TLS from the first byte (port 993), which takes a
    /// different path through `connect` than Bridge's STARTTLS.
    #[test]
    #[ignore]
    fn live_implicit_tls_and_wrong_settings() {
        let Some((mut account, pass)) = account() else { return eprintln!("RELAYINBOX_TEST_USER not set, skipping") };
        let Ok(port) = std::env::var("RELAYINBOX_TEST_TLS_PORT") else { return eprintln!("RELAYINBOX_TEST_TLS_PORT not set, skipping") };
        let starttls_port = account.imap_port;
        account.imap_port = port.parse().unwrap();
        account.security = "ssl".into();
        let mut sess = connect(&account, &pass).expect("login over implicit TLS");
        assert!(list_folders(&mut sess, Layout::Plain).unwrap().iter().any(|f| f.kind == "inbox"));
        let _ = sess.logout();

        // A wrong password is reported as such, not as a connection problem.
        assert!(matches!(connect(&account, "not-the-password"), Err(Error::BadCredentials)));

        // The wrong security setting for a port must fail quickly with a message, never hang.
        let started = std::time::Instant::now();
        account.security = "starttls".into();
        assert!(connect(&account, &pass).is_err(), "STARTTLS against a TLS-only port");
        account.imap_port = starttls_port;
        account.security = "ssl".into();
        assert!(connect(&account, &pass).is_err(), "TLS against a STARTTLS port");
        // Nothing listening at all.
        account.imap_port = 9;
        assert!(matches!(connect(&account, &pass), Err(Error::BridgeOffline)));
        assert!(started.elapsed() < std::time::Duration::from_secs(40), "took {:?}", started.elapsed());
    }

    /// The one-request counts must agree with asking folder by folder, names with spaces
    /// included, and the timing lines show what each step of loading costs.
    #[test]
    #[ignore]
    fn live_counts_in_one_request_match_and_timing() {
        let Some((account, pass)) = account() else { return eprintln!("RELAYINBOX_TEST_USER not set, skipping") };
        let t = std::time::Instant::now();
        let mut sess = connect(&account, &pass).unwrap();
        eprintln!("timing: connect and sign in        {:>8.1?}", t.elapsed());

        let fast = all_counts(&mut sess);
        assert!(!fast.is_empty(), "this server offers LIST-STATUS");
        let t = std::time::Instant::now();
        let folders = list_folders(&mut sess, Layout::Bridge).unwrap();
        eprintln!("timing: folder list, {} folders    {:>8.1?}", folders.len(), t.elapsed());
        assert!(folders.iter().any(|f| f.path.contains(' ')), "the test mailbox has a folder with a space in its name");
        let t = std::time::Instant::now();
        for f in &folders {
            assert_eq!(folder_counts(&mut sess, &f.path).unwrap(), (f.total, f.unread), "{}", f.path);
            assert!(fast.contains_key(&f.path), "{} was in the one-request answer", f.path);
        }
        eprintln!("timing: the same, one by one       {:>8.1?}", t.elapsed());

        let store = Store::in_memory();
        let t = std::time::Instant::now();
        let out = sync_folder(&mut sess, &store, "t", "INBOX", 200).unwrap();
        eprintln!("timing: first inbox sync, {} mails  {:>8.1?}", out.total, t.elapsed());
        let t = std::time::Instant::now();
        sync_folder(&mut sess, &store, "t", "INBOX", 200).unwrap();
        eprintln!("timing: inbox sync again           {:>8.1?}", t.elapsed());
        let _ = sess.logout();
    }

    /// The same server treated as an ordinary provider instead of Bridge.
    #[test]
    #[ignore]
    fn live_plain_server() {
        let Some((account, pass)) = account() else { return eprintln!("RELAYINBOX_TEST_USER not set, skipping") };
        let mut sess = connect(&account, &pass).expect("login");
        let sep = delimiter(&mut sess);
        assert!(!sep.is_empty());

        let stamp = chrono::Utc::now().timestamp();
        let path = encode_name(&format!("Plain test {stamp}"));
        create_mailbox(&mut sess, &path).expect("create at the top level");
        let folders = list_folders(&mut sess, Layout::Plain).expect("list");
        assert!(folders.iter().any(|f| f.path == path && f.kind == "folder"), "top-level mailboxes are folders: {folders:?}");
        assert!(!folders.iter().any(|f| f.kind == "label" || f.kind == "other"), "no labels or leftovers off Bridge");

        // What sending does on servers that do not file sent mail themselves.
        let sent = folders.iter().find(|f| f.kind == "sent").expect("sent folder").clone();
        let raw = format!("From: a@example.com\r\nTo: b@example.com\r\nSubject: Sent copy {stamp}\r\nMessage-ID: <sent-{stamp}@selftest>\r\n\r\nHello\r\n");
        append(&mut sess, &sent.path, raw.as_bytes(), false).expect("file the sent copy");
        let after = list_folders(&mut sess, Layout::Plain).unwrap().into_iter().find(|f| f.kind == "sent").unwrap();
        assert_eq!(after.total, sent.total + 1);
        assert_eq!(after.unread, sent.unread, "a sent copy is not unread mail");

        delete_mailbox(&mut sess, &path).expect("clean up");
        let _ = sess.logout();
    }

    #[test]
    #[ignore]
    fn live_round_trip() {
        let Some((account, pass)) = account() else { return eprintln!("RELAYINBOX_TEST_USER not set, skipping") };
        let store = Store::in_memory();
        let mut sess = connect(&account, &pass).expect("login");

        let folders = list_folders(&mut sess, Layout::Bridge).expect("list");
        let kind = |k: &str| folders.iter().find(|f| f.kind == k).map(|f| f.path.clone());
        assert!(kind("inbox").is_some(), "no inbox in {folders:?}");
        let archive = kind("archive").expect("archive folder");
        let trash = kind("trash").expect("trash folder");

        // First sync establishes the baseline, so nothing is reported as new.
        sync_folder(&mut sess, &store, "test", "INBOX", 50).expect("first sync");

        let stamp = chrono::Utc::now().timestamp();
        let subject = format!("Relay Inbox self-test {stamp}");
        let raw = format!(
            "From: =?UTF-8?Q?Jos=C3=A9?= <jose@example.com>\r\nTo: {}\r\nSubject: {subject}\r\nMessage-ID: <{stamp}@selftest>\r\nDate: Tue, 1 Dec 2026 10:00:00 +0000\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Hello from the self-test <a href=\"https://example.com/?utm_source=x\">link</a></p>\r\n",
            account.username
        );
        // Appended without \Seen so it counts as new mail.
        sess.append("INBOX", raw.as_bytes()).finish().expect("append");

        let inbox = list_folders(&mut sess, Layout::Bridge).unwrap().into_iter().find(|f| f.kind == "inbox").unwrap();
        assert!(inbox.total >= 1 && inbox.unread >= 1, "folder counts should be real numbers, got {} / {}", inbox.total, inbox.unread);

        let outcome = sync_folder(&mut sess, &store, "test", "INBOX", 50).expect("second sync");
        // The test message carries an old date, so in a busy mailbox it is not among the newest.
        let row = store.list("test", "INBOX", 5000).unwrap().into_iter().find(|m| m.subject == subject).expect("appended message is listed");
        assert_eq!(row.from.name, "Jos\u{e9}");
        assert!(row.preview.contains("Hello from the self-test"), "preview was {:?}", row.preview);
        assert!(!row.seen);
        assert!(outcome.new_uids.contains(&row.uid));

        let body = fetch_raw(&mut sess, "INBOX", row.uid).expect("fetch body");
        let detail = crate::mail::parse::detail(&body, "INBOX", row.uid, crate::mail::sanitize::Options { load_images: false, clean_links: true }).unwrap();
        assert!(detail.html.contains("https://example.com/\""));

        store_flag(&mut sess, "INBOX", &[row.uid], "seen", true).expect("mark read");
        store_flag(&mut sess, "INBOX", &[row.uid], "flagged", true).expect("star");
        sync_folder(&mut sess, &store, "test", "INBOX", 50).unwrap();
        let row = store.by_uids("test", "INBOX", &[row.uid]).unwrap().remove(0);
        assert!(row.seen && row.flagged);

        let found = search(&mut sess, &store, "test", "INBOX", "self-test").expect("search");
        assert!(found.contains(&row.uid));

        move_messages(&mut sess, "INBOX", &[row.uid], &archive).expect("archive");
        sync_folder(&mut sess, &store, "test", "INBOX", 50).unwrap();
        assert!(store.by_uids("test", "INBOX", &[row.uid]).unwrap().is_empty(), "moved message should leave the inbox cache");

        sync_folder(&mut sess, &store, "test", &archive, 50).unwrap();
        let archived = store.list("test", &archive, 50).unwrap().into_iter().find(|m| m.subject == subject).expect("message arrived in archive");

        move_messages(&mut sess, &archive, &[archived.uid], &trash).expect("trash");
        sync_folder(&mut sess, &store, "test", &trash, 50).unwrap();
        let trashed = store.list("test", &trash, 50).unwrap().into_iter().find(|m| m.subject == subject).expect("message arrived in trash");
        delete_messages(&mut sess, &trash, &[trashed.uid]).expect("delete for good");
        let left = sync_folder(&mut sess, &store, "test", &trash, 50).unwrap();
        assert!(store.list("test", &trash, 50).unwrap().iter().all(|m| m.subject != subject), "still {} in trash", left.total);

        // Labels: on Bridge a copy into Labels/X applies the label. Any server can copy.
        sess.append("INBOX", raw.as_bytes()).finish().expect("append again");
        sync_folder(&mut sess, &store, "test", "INBOX", 50).unwrap();
        let again = store.list("test", "INBOX", 5000).unwrap().into_iter().find(|m| m.subject == subject).expect("second copy listed");
        assert_eq!(again.thread_id, format!("{stamp}@selftest"));
        if let Some(label) = folders.iter().find(|f| f.kind == "label").map(|f| f.path.clone()) {
            copy_messages(&mut sess, "INBOX", &[again.uid], &label).expect("apply label");
            sync_folder(&mut sess, &store, "test", &label, 50).unwrap();
            let labelled = store.list("test", "INBOX", 5000).unwrap().into_iter().find(|m| m.uid == again.uid).unwrap();
            assert_eq!(labelled.labels.len(), 1, "label chip should show: {:?}", labelled.labels);
            let in_label = uids_by_message_id(&mut sess, &label, &again.message_id).expect("find in label");
            assert_eq!(in_label.len(), 1);
            delete_messages(&mut sess, &label, &in_label).expect("remove label");
        }

        // Undo: move to the archive, then put it back by Message-ID.
        move_messages(&mut sess, "INBOX", &[again.uid], &archive).expect("archive again");
        assert_eq!(move_back(&mut sess, &archive, "INBOX", std::slice::from_ref(&again.message_id)).expect("undo"), 1);
        let back = uids_by_message_id(&mut sess, "INBOX", &again.message_id).unwrap();
        assert_eq!(back.len(), 1, "message should be back in the inbox");

        // Push: a second connection adds mail while this one waits in IDLE.
        sess.select("INBOX").unwrap();
        let (acc2, pass2) = (account.clone(), pass.clone());
        let pusher = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(400));
            let mut other = connect(&acc2, &pass2).unwrap();
            other.append("INBOX", b"Subject: Relay Inbox self-test push\r\n\r\nping\r\n").finish().unwrap();
            let _ = other.logout();
        });
        assert!(idle(&mut sess, std::time::Duration::from_secs(8)).expect("idle"), "IDLE should wake up on new mail");
        pusher.join().unwrap();
        assert!(!idle(&mut sess, std::time::Duration::from_millis(600)).expect("idle again"), "quiet mailbox should time out");
        let leftovers: Vec<u32> = sess.uid_search("SUBJECT \"Relay Inbox self-test\"").unwrap().into_iter().collect();
        delete_messages(&mut sess, "INBOX", &leftovers).expect("clean up inbox");

        // Moving into a folder whose name has a space must use MOVE, not fall back.
        let spaced = encode_name(&format!("Folders/Self test space {stamp}"));
        create_mailbox(&mut sess, &spaced).expect("create spaced folder");
        sess.append("INBOX", raw.as_bytes()).finish().unwrap();
        let fresh = uids_by_message_id(&mut sess, "INBOX", &format!("{stamp}@selftest")).unwrap();
        sess.select("INBOX").unwrap();
        sess.uid_mv(fresh.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(","), &spaced).expect("MOVE into a name with a space");
        assert_eq!(uids_by_message_id(&mut sess, &spaced, &format!("{stamp}@selftest")).unwrap().len(), fresh.len());
        delete_mailbox(&mut sess, &spaced).expect("delete spaced folder");

        // Folder management
        let path = encode_name(&format!("Folders/Self test {stamp}"));
        create_mailbox(&mut sess, &path).expect("create folder");
        let renamed = encode_name(&format!("Folders/Self test renamed {stamp}"));
        rename_mailbox(&mut sess, &path, &renamed).expect("rename folder");
        assert!(list_folders(&mut sess, Layout::Bridge).unwrap().iter().any(|f| f.path == renamed && f.kind == "folder"));
        delete_mailbox(&mut sess, &renamed).expect("delete folder");

        // Drafts
        if let Some(drafts) = kind("drafts") {
            let uid = append_tracked(&mut sess, &drafts, raw.as_bytes(), true, &format!("{stamp}@selftest")).expect("save draft").expect("draft uid reported");
            sync_folder(&mut sess, &store, "test", &drafts, 50).unwrap();
            let d = store.list("test", &drafts, 50).unwrap().into_iter().find(|m| m.subject == subject).expect("draft saved");
            assert_eq!(d.uid, uid);
            delete_messages(&mut sess, &drafts, &[d.uid]).expect("remove draft");
        }
        let _ = sess.logout();
    }
}
