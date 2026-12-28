//! What only a window of Linux has.

use std::path::Path;

use everyswitch_core::linux;
use tauri::{Url, WebviewWindow};

use super::Builder;

/// Before anything else, while there is only one thread.
pub fn prepare() {
    // With NVIDIA's own driver the fastest way of WebKitGTK to show its pages can leave the window empty.
    const SLOWER: &str = "WEBKIT_DISABLE_DMABUF_RENDERER";
    if Path::new("/proc/driver/nvidia").exists() && std::env::var_os(SLOWER).is_none() {
        unsafe { std::env::set_var(SLOWER, "1") };
    }
    // The desktop finds the name and the icon of a window by this. The file for the start menu has the same name.
    gtk::glib::set_prgname(Some("io.github.r4nger283.everyswitch"));
}

pub fn is_our_page(url: &Url) -> bool {
    url.scheme() == "tauri"
}

pub fn tune(window: Builder<'_>) -> Builder<'_> {
    window
}

/// The tests bring a display of their own.
#[cfg(debug_assertions)]
pub fn prepare_for_tests(window: Builder<'_>) -> Builder<'_> {
    window
}

pub fn is_built(_: &WebviewWindow) {}

pub fn is_gone() {}

/// Wayland leaves a window that wants to the front where it is, but one that has just appeared is always there.
pub fn before_it_comes_to_the_front(window: &WebviewWindow) {
    if linux::is_wayland() && window.is_visible().unwrap_or(false) && !window.is_focused().unwrap_or(true) {
        let _ = window.hide();
    }
}

/// The desktop paints its frames itself.
pub fn paint_frame(_: &WebviewWindow, _: [u8; 3]) {}

/// When there is no window that could tell it.
pub fn complain(text: &str) {
    eprintln!("{text}");
}
