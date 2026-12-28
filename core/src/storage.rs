//! The app's own files in the folder `io.github.r4nger283.everyswitch`: below `%LOCALAPPDATA%` on Windows, where the
//! uninstaller knows it too, and below `~/.local/share` on Linux.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::Result;

static FOLDER: OnceLock<PathBuf> = OnceLock::new();

#[cfg(windows)]
fn base() -> PathBuf {
    crate::win::folder(&windows::Win32::UI::Shell::FOLDERID_LocalAppData)
}

#[cfg(target_os = "linux")]
fn base() -> PathBuf {
    crate::linux::data_home()
}

pub fn folder() -> &'static Path {
    FOLDER.get_or_init(|| {
        let path = match std::env::var_os("EVERYSWITCH_DATA") {
            Some(custom) if !custom.is_empty() => PathBuf::from(custom),
            _ => base().join("io.github.r4nger283.everyswitch"),
        };
        let _ = fs::create_dir_all(&path);
        path
    })
}

/// The tests keep their files somewhere else. Has to come before the first use.
pub fn use_folder(path: &Path) {
    let _ = fs::create_dir_all(path);
    let _ = FOLDER.set(path.to_owned());
}

pub fn path_of(file: &str) -> PathBuf {
    folder().join(file)
}

/// The stored value, or the default when there is none yet.
pub fn read<T: DeserializeOwned + Default>(file: &str) -> T {
    let path = path_of(file);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return T::default(),
        Err(_) => String::new(),
    };
    serde_json::from_str(&text).unwrap_or_else(|_| {
        // A damaged file must not keep the app from starting; it is put aside so nothing is lost.
        let _ = fs::copy(&path, path.with_extension("broken"));
        T::default()
    })
}

pub fn write<T: Serialize>(file: &str, value: &T) -> Result<()> {
    let path = path_of(file);
    let fresh = path.with_extension("new");
    fs::write(&fresh, serde_json::to_string_pretty(value)?)?;
    fs::rename(&fresh, &path)?;
    Ok(())
}
