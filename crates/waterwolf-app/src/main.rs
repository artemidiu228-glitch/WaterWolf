//! Waterwolf — personal, Firefox-like browser on top of WebView2 (Chromium).

// Release builds are GUI-subsystem apps: no console window flashes on launch.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod adblock;
mod app;
mod assets;
mod compat;
mod controls;
mod download;
mod engine;
mod favicons;
#[cfg(windows)]
mod firefox_import;
mod net;
mod passwords;
mod permissions;
mod profiles;
mod filedialog;
mod settings;
mod store;
mod theme;
mod timeutil;
mod transfer;
mod ui;
mod updater;
mod userscripts;
#[cfg(target_os = "windows")]
mod webview;
#[cfg(target_os = "macos")]
#[path = "webview_macos.rs"]
mod webview;

use std::process::ExitCode;

/// User-visible Waterwolf version.
pub const VERSION: &str = "0.8.0";

fn main() -> ExitCode {
    match app::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("waterwolf: fatal error: {error}");
            ExitCode::FAILURE
        }
    }
}
