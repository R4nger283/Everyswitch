//! Files and programs on disk: their names, opening them, showing them in the file manager.

#[cfg_attr(windows, path = "files/windows.rs")]
#[cfg_attr(target_os = "linux", path = "files/linux.rs")]
mod system;

use std::path::Path;

pub use system::*;

/// The file name without the folder and the extension.
pub fn stem(path: &str) -> String {
    Path::new(path).file_stem().map_or_else(|| path.to_owned(), |name| name.to_string_lossy().into_owned())
}
