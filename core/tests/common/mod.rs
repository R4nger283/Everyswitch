//! Shared by the test programs.

#![allow(dead_code)]

use std::path::PathBuf;
use std::process::Command;
use std::sync::Once;

/// Keeps the files of the app away from those of the user, in a fresh folder for each test program.
pub fn own_data_folder() -> PathBuf {
    static ONCE: Once = Once::new();
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(env!("CARGO_CRATE_NAME"));
    ONCE.call_once(|| {
        let _ = std::fs::remove_dir_all(&folder);
        everyswitch_core::storage::use_folder(&folder);
    });
    assert_eq!(everyswitch_core::storage::folder(), folder);
    folder
}

/// Without these the computer stops.
#[cfg(windows)]
pub const VITAL: [&str; 4] = ["csrss.exe", "lsass.exe", "System", "wininit.exe"];
#[cfg(not(windows))]
pub const VITAL: [&str; 1] = ["systemd"];

/// As many as the system's own tool finds.
pub fn count_processes() -> usize {
    // tasklist also counts the idle process and itself.
    let mut tool = if cfg!(windows) { Command::new("tasklist") } else { Command::new("ps") };
    let output =
        tool.args(if cfg!(windows) { ["/fo", "csv", "/nh"].as_slice() } else { &["-e", "--no-headers"] }).output().unwrap();
    String::from_utf8_lossy(&output.stdout).lines().count()
}

/// A program that does nothing for a minute.
pub fn harmless() -> Command {
    let mut command = if cfg!(windows) { Command::new("ping") } else { Command::new("sleep") };
    command
        .args(if cfg!(windows) { ["-n", "60", "127.0.0.1"].as_slice() } else { &["60"] })
        .stdout(std::process::Stdio::null());
    command
}
