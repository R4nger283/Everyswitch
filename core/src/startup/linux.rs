//! `.desktop` files in `/etc/xdg/autostart` for everybody and in `~/.config/autostart` for one user. A file of the
//! user replaces one of the same name, so nothing here needs an administrator.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{Item, TRAY_FLAG};
use crate::linux::{self, entries};
use crate::operation::{Action, Own};
use crate::{Error, Result, elevation, error, text};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    UserFolder,
    CommonFolder,
}

impl Source {
    /// What the system starts is switched off by a file of the user.
    pub fn may_need_admin(self) -> bool {
        false
    }

    pub fn needs_admin(self) -> bool {
        false
    }
}

const COMMON: &str = "/etc/xdg/autostart";

fn own_folder() -> PathBuf {
    linux::config_home().join("autostart")
}

fn names(folder: &Path) -> BTreeSet<String> {
    let files =
        fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned());
    files.filter(|name| name.ends_with(".desktop")).collect()
}

pub fn list() -> Vec<Item> {
    list_in(&own_folder(), Path::new(COMMON))
}

fn list_in(own: &Path, common: &Path) -> Vec<Item> {
    let (mine, everybodys) = (names(own), names(common));
    let mut items: Vec<Item> = mine
        .union(&everybodys)
        .filter_map(|name| {
            let source = if everybodys.contains(name) { Source::CommonFolder } else { Source::UserFolder };
            let file = if mine.contains(name) { own.join(name) } else { common.join(name) };
            let text = fs::read_to_string(&file).ok()?;
            let keys = entries::keys(&text);
            // Parts of the desktop itself say that they don't want to be seen.
            if keys.get("NoDisplay").is_some_and(|value| value == "true") {
                return None;
            }
            let entry = entries::read(&file)?;
            if !entry.for_us {
                return None;
            }
            Some(Item {
                source,
                id: name.clone(),
                name: entry.name,
                command: keys.get("Exec").cloned().unwrap_or_default(),
                program: entry.program.map(|program| program.to_string_lossy().into_owned()),
                enabled: is_on(&text),
                needs_admin: false,
            })
        })
        .collect();
    items.sort_by(|a, b| b.enabled.cmp(&a.enabled).then_with(|| text::compare(&a.name, &b.name)));
    items
}

fn is_on(text: &str) -> bool {
    let keys = entries::keys(text);
    let is = |key: &str, wanted: &str| keys.get(key).is_some_and(|value| value == wanted);
    !is("Hidden", "true") && !is("X-GNOME-Autostart-enabled", "false")
}

pub fn is_enabled(_: Source, id: &str) -> Result<bool> {
    let text = fs::read_to_string(own_folder().join(id)).or_else(|_| fs::read_to_string(Path::new(COMMON).join(id)))?;
    Ok(is_on(&text))
}

pub fn set(_: Source, id: &str, enabled: bool) -> Result<()> {
    set_in(&own_folder(), Path::new(COMMON), id, enabled)
}

fn set_in(own: &Path, common: &Path, id: &str, enabled: bool) -> Result<()> {
    if id.contains('/') || !id.ends_with(".desktop") {
        return Err(Error::system(error::INVALID));
    }
    let (mine, original) = (own.join(id), fs::read_to_string(common.join(id)).ok());
    let text = match fs::read_to_string(&mine) {
        Ok(text) => text,
        Err(error) => original.clone().ok_or(error)?,
    };
    let text = without(&without(&text, "Hidden"), "X-GNOME-Autostart-enabled");
    let text = if enabled { text } else { with_line(&text, "Hidden=true") };
    // Back to how it came: then the copy has done its work.
    if enabled && original.is_some_and(|original| original.trim() == text.trim()) {
        return match fs::remove_file(&mine) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        };
    }
    fs::create_dir_all(own)?;
    Ok(fs::write(&mine, text)?)
}

/// The text without a key of the main group.
fn without(text: &str, key: &str) -> String {
    let mut inside = false;
    let keep = |line: &&str| {
        if line.trim_start().starts_with('[') {
            inside = line.trim() == "[Desktop Entry]";
        }
        !(inside && line.split_once('=').is_some_and(|(name, _)| name.trim() == key))
    };
    let mut kept = text.lines().filter(keep).collect::<Vec<_>>().join("\n");
    kept.push('\n');
    kept
}

/// The text with one more line at the start of the main group.
fn with_line(text: &str, line: &str) -> String {
    text.replacen("[Desktop Entry]\n", &format!("[Desktop Entry]\n{line}\n"), 1)
}

/// Nothing here goes through the elevated helper.
pub fn may_change_for_all(_: Source, _: &str) -> bool {
    false
}

// ---- Everyswitch itself ------------------------------------------------------------------------

const OWN_FILE: &str = "io.github.r4nger283.everyswitch.desktop";

pub fn starts_by_itself() -> bool {
    is_enabled(Source::UserFolder, OWN_FILE).unwrap_or(false)
}

pub fn start_by_itself(enabled: bool) -> Result<Vec<Action>> {
    Ok(vec![Action::Own(Own::Autostart { enabled })])
}

/// Writes or removes the file that starts Everyswitch.
pub fn set_own(enabled: bool) -> Result<()> {
    let file = own_folder().join(OWN_FILE);
    if !enabled {
        return match fs::remove_file(file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        };
    }
    let program = elevation::program()?.to_string_lossy().replace('\\', r"\\");
    let quoted = program.replace('"', r#"\""#).replace('%', "%%");
    fs::create_dir_all(own_folder())?;
    // Without the program the desktop ignores the file.
    let text = format!(
        "[Desktop Entry]\nType=Application\nName=Everyswitch\nIcon=io.github.r4nger283.everyswitch\nExec=\"{quoted}\" {TRAY_FLAG}\nTryExec={program}\n"
    );
    Ok(fs::write(file, text)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_and_on_again() {
        let folder = std::env::temp_dir().join(format!("everyswitch-autostart-{}", std::process::id()));
        let (own, common) = (folder.join("own"), folder.join("common"));
        fs::create_dir_all(&own).unwrap();
        fs::create_dir_all(&common).unwrap();
        let text =
            "[Desktop Entry]\nType=Application\nName=Reminder\nExec=/bin/sh -c true\n\n[Desktop Action x]\nHidden=true\n";
        fs::write(common.join("a.desktop"), text).unwrap();
        fs::write(own.join("b.desktop"), "[Desktop Entry]\nName=Mine\nExec=sh\nX-GNOME-Autostart-enabled=false\n").unwrap();
        fs::write(common.join("part.desktop"), "[Desktop Entry]\nName=Part\nExec=sh\nNoDisplay=true\n").unwrap();
        let state = || list_in(&own, &common).into_iter().map(|item| (item.id, item.enabled)).collect::<Vec<_>>();
        assert_eq!(state(), [("a.desktop".to_owned(), true), ("b.desktop".to_owned(), false)]);

        set_in(&own, &common, "a.desktop", false).unwrap();
        assert!(own.join("a.desktop").exists());
        assert_eq!(state(), [("b.desktop".to_owned(), false), ("a.desktop".to_owned(), false)]);
        set_in(&own, &common, "a.desktop", true).unwrap();
        assert!(!own.join("a.desktop").exists(), "the copy is not needed any more");

        set_in(&own, &common, "b.desktop", true).unwrap();
        assert_eq!(fs::read_to_string(own.join("b.desktop")).unwrap(), "[Desktop Entry]\nName=Mine\nExec=sh\n");
        set_in(&own, &common, "b.desktop", false).unwrap();
        assert_eq!(fs::read_to_string(own.join("b.desktop")).unwrap(), "[Desktop Entry]\nHidden=true\nName=Mine\nExec=sh\n");
        assert!(set_in(&own, &common, "../x.desktop", false).is_err());
        assert!(set_in(&own, &common, "missing.desktop", false).is_err());
        fs::remove_dir_all(&folder).unwrap();
    }
}
