//! What only a window of Windows has.

use everyswitch_core::win;
use tauri::{Url, WebviewWindow};
use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DwmSetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};
use windows::core::{HSTRING, w};

use super::Builder;

/// Before anything else, while there is only one thread.
pub fn prepare() {
    // These would let somebody else decide which browser engine runs here, maybe with the rights of an administrator.
    for name in
        ["BROWSER_EXECUTABLE_FOLDER", "USER_DATA_FOLDER", "ADDITIONAL_BROWSER_ARGUMENTS", "RELEASE_CHANNEL_PREFERENCE"]
    {
        unsafe { std::env::remove_var(format!("WEBVIEW2_{name}")) };
    }
    win::init_com();
}

pub fn is_our_page(url: &Url) -> bool {
    url.host_str() == Some("tauri.localhost")
}

pub fn tune(window: Builder<'_>) -> Builder<'_> {
    window.browser_accelerator_keys(false)
}

/// Without ever taking the focus: somebody may be working or playing meanwhile.
#[cfg(debug_assertions)]
pub fn prepare_for_tests(window: Builder<'_>) -> Builder<'_> {
    let port = std::env::var("EVERYSWITCH_TEST_PORT").unwrap_or_default();
    let window = window.additional_browser_args(&format!("--remote-debugging-port={port}"));
    window.visible(false).skip_taskbar(true).focusable(false).focused(false)
}

/// Beside the screen. While a window is being made, such a place is ignored.
#[cfg(debug_assertions)]
fn show_for_tests(window: &WebviewWindow) -> tauri::Result<()> {
    window.set_position(tauri::PhysicalPosition::new(-4000, 0))?;
    window.show()
}

/// The questions of Windows appear above the window that caused them.
pub fn is_built(window: &WebviewWindow) {
    if let Ok(handle) = window.hwnd() {
        win::set_main_window(handle.0 as isize);
    }
    #[cfg(debug_assertions)]
    if std::env::var_os("EVERYSWITCH_TEST_PORT").is_some() {
        let _ = show_for_tests(window);
    }
}

pub fn is_gone() {
    win::set_main_window(0);
}

pub fn before_it_comes_to_the_front(_: &WebviewWindow) {}

/// Windows 10 doesn't know how, and that is fine.
pub fn paint_frame(window: &WebviewWindow, [red, green, blue]: [u8; 3]) {
    let color = u32::from_le_bytes([red, green, blue, 0]);
    if let Ok(handle) = window.hwnd() {
        for part in [DWMWA_CAPTION_COLOR, DWMWA_BORDER_COLOR] {
            let _ = unsafe { DwmSetWindowAttribute(handle, part, (&raw const color).cast(), size_of::<u32>() as u32) };
        }
    }
}

/// When there is no window that could tell it.
pub fn complain(text: &str) {
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Everyswitch"), MB_ICONERROR) };
}
