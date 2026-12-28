//! The icon of a program or a start menu entry, as a picture the window can show.

#[cfg_attr(windows, path = "icons/windows.rs")]
#[cfg_attr(target_os = "linux", path = "icons/linux.rs")]
mod system;

pub use system::read;

/// A picture file and its media type.
#[derive(Clone)]
pub struct Picture {
    pub kind: &'static str,
    pub data: Vec<u8>,
}
