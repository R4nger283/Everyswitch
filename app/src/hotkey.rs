//! Ctrl + Alt + K opens the window from anywhere, if the user wants it.

#[cfg_attr(windows, path = "hotkey/windows.rs")]
#[cfg_attr(target_os = "linux", path = "hotkey/linux.rs")]
mod system;

pub use system::*;
