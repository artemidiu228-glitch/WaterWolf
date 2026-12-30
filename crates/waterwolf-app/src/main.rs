//! Waterwolf — personal, Firefox-like browser on top of WebView2 (Chromium).

// Release builds are GUI-subsystem apps: no console window flashes on launch.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod adblock;
mod app;
mod assets;
mod compat;
mod controls;
mod dictionary;
mod download;
mod engine;
mod extensions;
mod favicons;
#[cfg(windows)]
mod firefox_import;
mod net;
mod passkeys;
mod passwords;
mod permissions;
mod pwa;
mod profiles;
mod filedialog;
mod safebrowsing;
mod settings;
mod shortcuts;
mod store;
mod theme;
mod timeutil;
mod transfer;
mod translate;
mod ui;
mod updater;
mod userscripts;
mod windows;
#[cfg(target_os = "windows")]
mod webview;
#[cfg(target_os = "macos")]
#[path = "webview_macos.rs"]
mod webview;

use std::process::ExitCode;

/// User-visible Waterwolf version.
pub const VERSION: &str = "0.10.0";

fn main() -> ExitCode {
    match app::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("waterwolf: fatal error: {error}");
            ExitCode::FAILURE
        }
    }
}
