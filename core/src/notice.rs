//! A few words on the screen for somebody who pressed keys and doesn't see our window.

#[cfg_attr(windows, path = "notice/windows.rs")]
#[cfg_attr(target_os = "linux", path = "notice/linux.rs")]
mod system;

/// Shows the text for a moment. A newer one takes the place of the one before.
pub fn show(text: &str, bad: bool) {
    if !text.is_empty() {
        system::show(text, bad);
    }
}
