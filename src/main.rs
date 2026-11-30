#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod logging;
mod model;
#[allow(unsafe_code)]
mod platform;
mod services;

use std::io::Write;
use std::process::ExitCode;

use platform::windows::console;

slint::include_modules!();

fn main() -> ExitCode {
    let options = match app::startup::Options::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            let _ = writeln!(console::stderr(), "{message}");
            return ExitCode::from(2);
        }
    };
    match app::startup::run(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "rustdock failed");
            let _ = writeln!(console::stderr(), "rustdock failed: {error}");
            ExitCode::FAILURE
        }
    }
}
