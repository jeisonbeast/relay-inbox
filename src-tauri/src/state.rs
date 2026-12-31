use crate::error::{Error, Result};
use crate::mail::imap_client::{self, Session};
use crate::mail::model::Account;
use crate::mail::store::Store;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;

const KEYCHAIN_SERVICE: &str = "Relay Inbox";

/// Separate connections per account, so background syncing never makes opening a message wait.
#[derive(Clone, Copy)]
pub enum Lane {
    /// Opening messages and acting on them.
    Ui,
    /// Syncing the folder on screen.
    Background,
    /// Housekeeping: Sent and label folders, kept fresh for conversations and label chips.
    Aux,
    /// The folder list and its unread counts. On its own connection so that counting many
    /// folders never holds up the message list.
    Folders,
    /// Downloading message bodies ahead of time, so opening a message needs no network.
    Bodies,
}

pub struct AppState {
    pub store: Store,
    sessions: Mutex<HashMap<String, Arc<Mutex<Option<Session>>>>>,
    /// One stop flag per account that has a push (IDLE) watcher running.
    pub watchers: Mutex<HashMap<String, Arc<std::sync::atomic::AtomicBool>>>,
    /// Closing the window hides it to the tray instead of quitting.
    pub close_to_tray: std::sync::atomic::AtomicBool,
    /// Set by the tray's Quit so the close handler lets the app exit.
    pub quitting: std::sync::atomic::AtomicBool,
    /// The built-in WireGuard tunnel, while it is up.
    pub vpn: Mutex<Option<crate::vpn::Tunnel>>,
}

impl AppState {
    pub fn new(store: Store) -> Self {
        Self {
            store,
            sessions: Mutex::new(HashMap::new()),
            watchers: Mutex::new(HashMap::new()),
            close_to_tray: std::sync::atomic::AtomicBool::new(false),
            quitting: std::sync::atomic::AtomicBool::new(false),
            vpn: Mutex::new(None),
        }
    }

    pub fn account(&self, id: &str) -> Result<Account> {
        self.store.account(id)?.ok_or_else(|| Error::msg("That account no longer exists."))
    }

    pub fn password(&self, id: &str) -> Result<String> {
        // The live tests run where there is no system keychain.
        #[cfg(test)]
        if let Ok(p) = std::env::var("RELAYINBOX_TEST_PASS") {
            return Ok(p);
        }
        match keyring::Entry::new(KEYCHAIN_SERVICE, id)?.get_password() {
            Ok(p) => Ok(p),
            Err(keyring::Error::NoEntry) => Err(Error::msg("The Bridge password for this account is missing. Open Settings > Accounts and enter it again.")),
            Err(e) => Err(e.into()),
        }
    }

    pub fn set_password(&self, id: &str, password: &str) -> Result<()> {
        Ok(keyring::Entry::new(KEYCHAIN_SERVICE, id)?.set_password(password)?)
    }

    pub fn forget_password(&self, id: &str) {
        if let Ok(entry) = keyring::Entry::new(KEYCHAIN_SERVICE, id) {
            let _ = entry.delete_credential();
        }
    }

    pub fn drop_sessions(&self, id: &str) {
        self.sessions.lock().retain(|key, _| !key.starts_with(&format!("{id}:")));
    }

    /// Run `f` on a live session, connecting first if needed. Bridge gets restarted and laptops
    /// go to sleep, so a dead connection is replaced once before giving up.
    pub fn with_session<T>(&self, id: &str, lane: Lane, f: impl Fn(&mut Session) -> Result<T>) -> Result<T> {
        let account = self.account(id)?;
        let key = format!("{id}:{}", match lane { Lane::Ui => "ui", Lane::Background => "bg", Lane::Aux => "aux", Lane::Folders => "folders", Lane::Bodies => "bodies" });
        let slot = self.sessions.lock().entry(key).or_default().clone();
        let mut guard = slot.lock();

        let mut attempt = 0;
        loop {
            attempt += 1;
            if guard.is_none() {
                *guard = Some(imap_client::connect(&account, &self.password(id)?)?);
            }
            let outcome = f(guard.as_mut().expect("session was just set"));
            if let Some(sess) = guard.as_mut() {
                imap_client::drain(sess);
            }
            match outcome {
                Ok(v) => return Ok(v),
                Err(Error::BridgeOffline) if attempt == 1 => *guard = None,
                Err(e) => {
                    if !matches!(e, Error::Msg(_)) {
                        // Do not reuse a connection that may be in an odd state.
                        if let Some(mut s) = guard.take() {
                            let _ = s.logout();
                        }
                    }
                    return Err(e);
                }
            }
        }
    }
}
