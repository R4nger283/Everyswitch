// Without this a release would open a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod hotkey;
mod icons;
mod jobs;
mod tray;
mod window;

use std::time::Duration;

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = everyswitch_core::run_command_line(&arguments) {
        std::process::exit(code);
    }
    let value_of = |flag: &str| arguments.iter().skip_while(|a| *a != flag).nth(1).cloned();
    if let Some(pid) = value_of("--takeover").and_then(|pid| pid.parse().ok()) {
        // This one was started as administrator to replace the other.
        everyswitch_core::processes::wait_for_end(pid, Duration::from_secs(10));
    }
    let hidden = arguments.iter().any(|a| a == everyswitch_core::startup::TRAY_FLAG);
    let to_command_box = arguments.iter().any(|a| a == window::BOX_FLAG);
    window::run(value_of("--page"), hidden, to_command_box);
}
