// Keeps a console window from popping up next to the app on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    relayinbox_lib::run()
}
