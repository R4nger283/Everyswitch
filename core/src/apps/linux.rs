//! The programs of the start menu are `.desktop` files.

use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

use super::App;
use crate::linux::entries::Entry;
use crate::linux::{self, entries};
use crate::{Error, Result, error, text};

pub fn list() -> Result<Vec<App>> {
    let app = |entry: &Entry| App {
        id: entry.id.clone(),
        name: entry.name.clone(),
        icon: entry.id.clone(),
        keywords: entry.keywords.clone(),
    };
    let mut apps: Vec<App> = entries::all().iter().filter(|entry| entry.listed).map(app).collect();
    apps.sort_by(|a, b| text::compare(&a.name, &b.name));
    Ok(apps)
}

pub fn open(id: &str) -> Result<()> {
    let entry = entries::find(id).ok_or_else(|| Error::system(error::NOT_FOUND))?;
    let mut parts = entry.command.clone();
    if entry.terminal {
        // Every desktop has a terminal of its own, and Debian's name for whichever it is.
        let terminal = ["x-terminal-emulator", "gnome-terminal", "konsole", "xfce4-terminal", "xterm"]
            .into_iter()
            .find(|name| linux::find_program(name).is_some());
        let terminal = terminal.ok_or_else(|| Error::system(error::NOT_FOUND))?;
        let flag = if terminal == "gnome-terminal" { "--" } else { "-e" };
        parts.splice(0..0, [terminal.to_owned(), flag.to_owned()]);
    }
    start(&parts)
}

/// Starts a program that lives on after Everyswitch.
pub fn start(parts: &[String]) -> Result<()> {
    let (program, arguments) = parts.split_first().ok_or_else(|| Error::system(error::NOT_FOUND))?;
    let mut command = Command::new(program);
    command.args(arguments).current_dir(linux::home()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = command.process_group(0).spawn()?;
    // Somebody has to notice when it ends.
    std::thread::spawn(move || drop(child.wait()));
    Ok(())
}
