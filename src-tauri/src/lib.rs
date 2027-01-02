mod terminal;
mod vpn;
mod commands;
mod error;
mod mail;
mod shell;
mod state;
mod watch;

use state::AppState;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::{Manager, WindowEvent};
use tauri_plugin_window_state::StateFlags;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Pictures fetched through the VPN or a proxy are handed to the window under their own
        // address; only addresses this app issued for an opened message are answered.
        .register_asynchronous_uri_scheme_protocol("relaypic", |_ctx, request, responder| {
            let id = request.uri().path().trim_start_matches('/').to_string();
            std::thread::spawn(move || {
                let builder =
                    tauri::http::Response::builder().header("X-Content-Type-Options", "nosniff");
                let response = match mail::remote_images::picture(&id) {
                    Some((bytes, mime)) => builder
                        .status(200)
                        .header("Content-Type", mime)
                        .header("Cache-Control", "private, max-age=86400")
                        .body(bytes),
                    None => builder
                        .status(404)
                        .header("Cache-Control", "no-store")
                        .body(Vec::new()),
                };
                if let Ok(response) = response {
                    responder.respond(response);
                }
            });
        })
        // Opening the app a second time just brings the existing window forward.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| shell::show_main(app)))
        .plugin(
            tauri_plugin_window_state::Builder::default()
                // Whether the window starts hidden is decided below, not remembered.
                .with_state_flags(StateFlags::all() & !StateFlags::VISIBLE)
                // Pop-out windows are short-lived; only the main window's place is worth keeping.
                .with_filter(|label| label == "main")
                .build(),
        )
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--minimized"])))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            let store = mail::store::Store::open(&commands::data_file(app.handle())?)?;
            let background = store
                .setting("ui")
                .ok()
                .flatten()
                .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
                .and_then(|v| v.get("closeToTray").and_then(|b| b.as_bool()))
                .unwrap_or(false);
            let state = Arc::new(AppState::new(store));
            {
                // Pictures fetched through the VPN or a proxy are kept in the database too.
                let (get, put, prune) = (state.clone(), state.clone(), state.clone());
                mail::remote_images::keep_on_disk(mail::remote_images::Disk {
                    get: Box::new(move |url| get.store.picture(url).ok().flatten()),
                    put: Box::new(move |url, data| {
                        let _ = put.store.set_picture(url, data);
                    }),
                    prune: Box::new(move |max| {
                        let _ = prune.store.prune_pictures(max);
                    }),
                });
            }
            state.close_to_tray.store(background, Ordering::Relaxed);
            app.manage(state.clone());

            // The tray is a nicety. Some Linux desktops have none, and that must not stop the app.
            let has_tray = shell::setup_tray(app.handle()).unwrap_or(false);

            // Started with the computer: stay out of the way unless there is no tray to come back from.
            let quiet = std::env::args().any(|a| a == "--minimized") && background && has_tray;
            if !quiet {
                shell::show_main(app.handle());
            }

            for account in state.store.accounts().unwrap_or_default() {
                watch::start(app.handle(), &state, &account.id);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                let Some(state) = app.try_state::<Arc<AppState>>() else { return };
                if state.close_to_tray.load(Ordering::Relaxed) && !state.quitting.load(Ordering::Relaxed) && app.tray_by_id("main").is_some() {
                    api.prevent_close();
                    let _ = window.hide();
                } else {
                    // Closing the main window ends the app, pop-out windows included.
                    shell::quit(app);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::accounts_list,
            commands::account_test,
            commands::account_save,
            commands::account_delete,
            commands::folders,
            commands::folders_cached,
            commands::folder_create,
            commands::folder_rename,
            commands::folder_delete,
            commands::messages_cached,
            commands::sync_folder,
            commands::sync_background,
            commands::thread,
            commands::search_local,
            commands::search_server,
            commands::contacts,
            commands::message,
            commands::prefetch_bodies,
            commands::picture_bases,
            commands::message_opened,
            commands::message_headers,
            commands::message_save_eml,
            commands::attachment_save,
            commands::attachment_open,
            commands::attachment_data,
            commands::print_window,
            commands::set_flag,
            commands::mark_all_read,
            commands::move_messages,
            commands::undo_move,
            commands::copy_messages,
            commands::remove_label,
            commands::delete_messages,
            commands::empty_folder_step,
            commands::outbox_count,
            commands::outbox_flush,
            commands::send_message,
            commands::save_draft,
            commands::file_info,
            commands::invite_reply,
            commands::book_list,
            commands::book_save,
            commands::book_delete,
            commands::book_import,
            commands::book_export,
            commands::inspect_link,
            commands::resolve_link,
            commands::open_external,
            commands::unsubscribe_one_click,
            commands::unsubscribe_mailto,
            commands::privacy_stats,
            commands::proxy_test,
            commands::proxy_speed,
            commands::docker_status,
            commands::vpn_terminal,
            commands::vpn_status,
            commands::vpn_connect,
            commands::vpn_disconnect,
            commands::sender_icons,
            commands::site_icon,
            commands::sender_icons_clear,
            commands::send_later,
            commands::scheduled_list,
            commands::scheduled_cancel,
            commands::wake_snoozed,
            commands::auto_reply,
            commands::settings_get,
            commands::settings_set,
            commands::cache_stats,
            commands::cache_clear,
            commands::set_unread,
        ])
        .run(tauri::generate_context!())
        .expect("failed to start Relay Inbox");
}
