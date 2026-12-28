//! The windows that are open, as on the taskbar.

#[cfg_attr(windows, path = "open_windows/windows.rs")]
#[cfg_attr(target_os = "linux", path = "open_windows/linux.rs")]
mod system;

use serde::Serialize;

pub use system::{are_visible, bring_to_front, close, list, minimize, set_topmost};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub handle: isize,
    pub pid: u32,
    pub title: String,
    pub path: Option<String>,
    pub minimized: bool,
    pub topmost: bool,
}
