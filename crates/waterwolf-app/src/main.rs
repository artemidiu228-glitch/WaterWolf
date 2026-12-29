//! Waterwolf — personal, Firefox-like browser on top of the Servo engine.

// Release builds are GUI-subsystem apps: no console window flashes on launch.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod assets;
mod compat;
mod controls;
mod download;
mod engine;
mod favicons;
mod filedialog;
mod input;
mod keyutils;
mod settings;
mod store;
mod theme;
mod timeutil;
mod ui;

use std::process::ExitCode;

fn main() -> ExitCode {
    // Servo requires a rustls crypto provider to be installed before it starts.
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .expect("failed to install rustls crypto provider");

    match app::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("waterwolf: fatal error: {error}");
            ExitCode::FAILURE
        }
    }
}
