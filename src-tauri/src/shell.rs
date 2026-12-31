//! The parts of the app that live outside the window: tray icon, unread badge, running in the
//! background.

use crate::state::AppState;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};

const TRAY_ID: &str = "main";

pub fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

pub fn quit(app: &AppHandle) {
    if let Some(state) = app.try_state::<Arc<AppState>>() {
        state.quitting.store(true, Ordering::Relaxed);
    }
    app.exit(0);
}

/// On Linux the tray needs the appindicator library, and the tray code aborts the whole app
/// when it is not installed. Look for it first so a missing tray stays a missing tray.
#[cfg(target_os = "linux")]
fn tray_available() -> bool {
    ["libayatana-appindicator3.so.1", "libappindicator3.so.1", "libayatana-appindicator3.so", "libappindicator3.so"]
        .iter()
        // Safety: these are plain shared libraries with no start-up code we depend on.
        .any(|name| unsafe { libloading::Library::new(*name) }.is_ok())
}

#[cfg(not(target_os = "linux"))]
fn tray_available() -> bool {
    true
}

/// Returns false when this desktop has no tray to put an icon in.
pub fn setup_tray(app: &AppHandle) -> tauri::Result<bool> {
    if !tray_available() {
        return Ok(false);
    }
    let open = MenuItem::with_id(app, "open", "Open Relay Inbox", true, None::<&str>)?;
    let compose = MenuItem::with_id(app, "compose", "New message", true, None::<&str>)?;
    let sync = MenuItem::with_id(app, "sync", "Check for new mail", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit Relay Inbox", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &compose, &sync, &PredefinedMenuItem::separator(app)?, &quit_item])?;

    let mut tray = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("Relay Inbox")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_main(app),
            "compose" => {
                show_main(app);
                let _ = app.emit_to("main", "tray-compose", ());
            }
            "sync" => {
                let _ = app.emit_to("main", "tray-sync", ());
            }
            "quit" => quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(true)
}

/// A filled dot in the accent colour, drawn by hand so no image file has to ship for it.
#[cfg(windows)]
fn dot() -> tauri::image::Image<'static> {
    const SIZE: u32 = 32;
    let mut rgba = vec![0u8; (SIZE * SIZE * 4) as usize];
    let centre = (SIZE as f32 - 1.0) / 2.0;
    let radius = SIZE as f32 / 2.0 - 1.0;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let distance = ((x as f32 - centre).powi(2) + (y as f32 - centre).powi(2)).sqrt();
            // One pixel of soft edge so the circle is not jagged.
            let alpha = (radius - distance + 0.5).clamp(0.0, 1.0);
            let i = ((y * SIZE + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&[0xE8, 0x55, 0x2D, (alpha * 255.0) as u8]);
        }
    }
    tauri::image::Image::new_owned(rgba, SIZE, SIZE)
}

pub fn show_unread(app: &AppHandle, count: u32) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let text = match count {
            0 => "Relay Inbox".to_string(),
            1 => "Relay Inbox: 1 unread message".to_string(),
            n => format!("Relay Inbox: {n} unread messages"),
        };
        let _ = tray.set_tooltip(Some(text));
    }
    if let Some(window) = app.get_webview_window("main") {
        #[cfg(windows)]
        let _ = window.set_overlay_icon(if count > 0 { Some(dot()) } else { None });
        #[cfg(not(windows))]
        let _ = window.set_badge_count(if count > 0 { Some(count as i64) } else { None });
    }
}
