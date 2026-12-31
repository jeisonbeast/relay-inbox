//! Push for new mail. One small thread per account sits in IMAP IDLE on the inbox and tells
//! the UI the moment something changes, instead of waiting for the next poll.

use crate::mail::imap_client;
use crate::state::AppState;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};

/// IDLE is re-issued this often. Short enough that stopping a watcher is quick, long enough to
/// be free on a loopback connection.
const IDLE_WINDOW: Duration = Duration::from_secs(20);

pub fn start(app: &AppHandle, state: &Arc<AppState>, account: &str) {
    stop(state, account);
    let stop_flag = Arc::new(AtomicBool::new(false));
    state.watchers.lock().insert(account.to_string(), stop_flag.clone());
    let (app, state, account) = (app.clone(), state.clone(), account.to_string());
    let _ = std::thread::Builder::new().name("mail-push".into()).spawn(move || run(app, state, account, stop_flag));
}

pub fn stop(state: &AppState, account: &str) {
    if let Some(flag) = state.watchers.lock().remove(account) {
        flag.store(true, Ordering::Relaxed);
    }
}

/// Sleep in small steps so a stop request is noticed. Returns true when asked to stop.
fn nap(stop: &AtomicBool, seconds: u64) -> bool {
    for _ in 0..seconds * 4 {
        if stop.load(Ordering::Relaxed) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    stop.load(Ordering::Relaxed)
}

fn run(app: AppHandle, state: Arc<AppState>, account_id: String, stop: Arc<AtomicBool>) {
    loop {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        // The account was removed: nothing left to watch.
        let Ok(account) = state.account(&account_id) else { return };
        let session = state.password(&account_id).and_then(|password| imap_client::connect(&account, &password));
        let Ok(mut session) = session else {
            // Bridge is closed or still starting. Try again shortly.
            if nap(&stop, 15) {
                return;
            }
            continue;
        };
        if session.select("INBOX").is_ok() {
            // Connected (again): let the UI catch up on whatever happened meanwhile.
            let _ = app.emit("mail-changed", &account_id);
            loop {
                if stop.load(Ordering::Relaxed) {
                    let _ = session.logout();
                    return;
                }
                match imap_client::idle(&mut session, IDLE_WINDOW) {
                    Ok(true) => {
                        let _ = app.emit("mail-changed", &account_id);
                    }
                    Ok(false) => {}
                    Err(_) => break,
                }
            }
        }
        if nap(&stop, 10) {
            return;
        }
    }
}
