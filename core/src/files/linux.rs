//! Names of programs, and what the file manager does with files.

use std::path::Path;
use std::process::Command;

use crate::linux::{self, entries};
use crate::{Error, Result, apps, t};

/// `/usr/bin/nautilus` becomes "Files".
pub fn friendly_name(path: &str) -> String {
    // Only a known ending is one: `org.gnome.Characters.BackgroundService` is a whole name.
    const ENDINGS: [&str; 7] = [".py", ".sh", ".pl", ".bin", ".exe", ".x86_64", ".AppImage"];
    let name = || {
        path.rsplit('/')
            .next()
            .map_or(path, |name| ENDINGS.iter().find_map(|ending| name.strip_suffix(ending)).unwrap_or(name))
            .to_owned()
    };
    entries::of_program(path).map_or_else(name, |entry| entry.name)
}

/// Opens a file, a folder or an address with the program that belongs to it.
pub fn open(target: &str) -> Result<()> {
    apps::start(&["xdg-open".to_owned(), target.to_owned()])
}

pub fn show_in_folder(path: &str) -> Result<()> {
    if !Path::new(path).exists() {
        return Err(Error::new(t!("The file is no longer there")));
    }
    // All file managers know this one, and it selects the file. Without it the folder has to do.
    let shown = linux::object(
        linux::session_bus()?,
        "org.freedesktop.FileManager1",
        "/org/freedesktop/FileManager1",
        "org.freedesktop.FileManager1",
    )
    .and_then(|manager| Ok(manager.call_method("ShowItems", &(vec![address(path)], ""))?));
    if shown.is_ok() {
        return Ok(());
    }
    open(&Path::new(path).parent().unwrap_or(Path::new("/")).to_string_lossy())
}

/// `/home/a b` becomes `file:///home/a%20b`.
pub fn address(path: &str) -> String {
    let mut address = String::from("file://");
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~".contains(&byte) {
            address.push(byte.into());
        } else {
            address.push_str(&format!("%{byte:02X}"));
        }
    }
    address
}

/// The first line of what a program says about its version.
pub fn version_of(program: &str) -> Option<String> {
    linux::output(Command::new(program).arg("--version")).ok()?.lines().next().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(address("/home/a b/ğ.txt"), "file:///home/a%20b/%C4%9F.txt");
        assert_eq!(friendly_name("/no/such/program.sh"), "program");
    }
}
