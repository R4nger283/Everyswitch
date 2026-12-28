//! Turning a program off changes the "StartupApproved" mark that Task Manager uses.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use windows::Win32::UI::Shell::{FOLDERID_CommonStartup, FOLDERID_Startup};

use super::{Item, TRAY_FLAG};
use crate::operation::{Action, Own, RegistryChange};
use crate::registry::{Key, Root, Value};
use crate::{Error, Result, elevation, files, installed, t, tasks, text, time, win};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    UserRegistry,
    MachineRegistry,
    MachineRegistry32,
    UserFolder,
    CommonFolder,
    Store,
    ScheduledTask,
}

impl Source {
    pub fn needs_admin(self) -> bool {
        matches!(self, Self::MachineRegistry | Self::MachineRegistry32 | Self::CommonFolder)
    }

    /// Some tasks belong to the computer and some to the user; only trying tells.
    pub fn may_need_admin(self) -> bool {
        self == Self::ScheduledTask
    }
}

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

const RUN_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";

const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

const STORE: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";

pub fn list() -> Vec<Item> {
    let mut items = from_registry(Source::UserRegistry, Root::User, RUN);
    items.extend(from_registry(Source::MachineRegistry, Root::Machine, RUN));
    items.extend(from_registry(Source::MachineRegistry32, Root::Machine, RUN_32));
    items.extend(win::on_shell_thread(|| {
        let mut found = from_folder(Source::UserFolder, &win::folder(&FOLDERID_Startup));
        found.extend(from_folder(Source::CommonFolder, &win::folder(&FOLDERID_CommonStartup)));
        found
    }));
    items.extend(from_store());
    items.extend(tasks::at_logon().unwrap_or_default().into_iter().map(|task| {
        let program = files::executable_of(&task.command);
        let name = nice_name(&task.name, program.as_deref());
        Item {
            source: Source::ScheduledTask,
            id: task.path,
            name,
            command: task.command,
            program,
            enabled: task.enabled,
            needs_admin: false,
        }
    }));
    items.sort_by(|a, b| b.enabled.cmp(&a.enabled).then_with(|| text::compare(&a.name, &b.name)));
    items
}

fn from_registry(source: Source, root: Root, path: &str) -> Vec<Item> {
    let Some(key) = Key::open(root, path) else { return Vec::new() };
    let read = |id: String| {
        let command = key.text(&id).filter(|command| !command.is_empty())?;
        let program = files::executable_of(&command);
        let enabled = is_approved(source, &id);
        Some(Item {
            source,
            name: nice_name(&id, program.as_deref()),
            id,
            command,
            program,
            enabled,
            needs_admin: source.needs_admin(),
        })
    };
    key.value_names().into_iter().filter(|name| !name.is_empty()).filter_map(read).collect()
}

fn from_folder(source: Source, folder: &Path) -> Vec<Item> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let read = |entry: fs::DirEntry| {
        let id = entry.file_name().to_string_lossy().into_owned();
        if id.eq_ignore_ascii_case("desktop.ini") || !entry.file_type().ok()?.is_file() {
            return None;
        }
        let path = entry.path();
        let target = if id.to_lowercase().ends_with(".lnk") { files::target_of_shortcut(&path) } else { None };
        let command = target.unwrap_or_else(|| path.to_string_lossy().into_owned());
        let program = Some(command.clone()).filter(|c| Path::new(c).exists());
        let enabled = is_approved(source, &id);
        Some(Item { source, name: files::stem(&id), id, command, program, enabled, needs_admin: source.needs_admin() })
    };
    entries.flatten().filter_map(read).collect()
}

fn from_store() -> Vec<Item> {
    let mut items = Vec::new();
    let Some(root) = Key::open(Root::User, STORE) else { return items };
    for package in root.child_names() {
        let Some(key) = root.child(&package) else { continue };
        for task in key.child_names() {
            let Some(entry) = key.child(&task) else { continue };
            let Some(state) = entry.dword("State").filter(|state| *state <= 4) else { continue };
            if entry.get("UserEnabledStartupOnce").is_none() && entry.get("LastDisabledTime").is_none() {
                continue;
            }
            // Without a name the package is gone and only its record stayed.
            let Some(name) = installed::store_app_name(&package) else { continue };
            items.push(Item {
                source: Source::Store,
                id: format!("{package}|{task}"),
                name,
                command: t!("Microsoft Store app"),
                program: None,
                enabled: matches!(state, 2 | 4),
                needs_admin: false,
            });
        }
    }
    items
}

/// Names like "GoogleChromeAutoLaunch_136F85..." say nothing; the program's own name does.
fn nice_name(name: &str, program: Option<&str>) -> String {
    let ugly = name.len() > 28 || name.contains(['_', '{']);
    match program.filter(|p| ugly && Path::new(p).is_file()) {
        Some(program) => files::friendly_name(program),
        None => name.to_owned(),
    }
}

/// Where Task Manager keeps its mark for a source.
fn approved_key(source: Source) -> Option<(Root, String)> {
    let (root, name) = match source {
        Source::UserRegistry => (Root::User, "Run"),
        Source::MachineRegistry => (Root::Machine, "Run"),
        Source::MachineRegistry32 => (Root::Machine, "Run32"),
        Source::UserFolder => (Root::User, "StartupFolder"),
        Source::CommonFolder => (Root::Machine, "StartupFolder"),
        Source::Store | Source::ScheduledTask => return None,
    };
    Some((root, format!(r"{APPROVED}\{name}")))
}

/// Without a mark a program counts as on.
fn is_approved(source: Source, id: &str) -> bool {
    let mark = approved_key(source).and_then(|(root, path)| Key::open(root, &path)?.get(id));
    mark.and_then(|value| value.as_binary()?.first().copied()).is_none_or(|first| first & 1 == 0)
}

fn store_key(id: &str) -> String {
    format!(r"{STORE}\{}", id.replacen('|', "\\", 1))
}

pub fn is_enabled(source: Source, id: &str) -> Result<bool> {
    match source {
        Source::Store => {
            let state = Key::open(Root::User, &store_key(id)).and_then(|key| key.dword("State"));
            Ok(matches!(state, Some(2 | 4)))
        }
        Source::ScheduledTask => tasks::is_enabled(id),
        _ => Ok(is_approved(source, id)),
    }
}

pub fn set(source: Source, id: &str, enabled: bool) -> Result<()> {
    if source == Source::ScheduledTask {
        return tasks::set_enabled(id, enabled);
    }
    let Some((root, path)) = approved_key(source) else { return set_store(id, enabled) };
    let key = Key::create(root, &path)?;
    let mut mark = [2u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    if let Some(old) = key.get(id).and_then(|value| <[u8; 12]>::try_from(value.as_binary()?).ok()) {
        mark = old;
    }
    mark[0] = if enabled { mark[0].max(2) & !1 } else { mark[0].max(2) | 1 };
    let since = if enabled { 0 } else { win::ticks_from_unix_ms(time::now_ms()) };
    mark[4..].copy_from_slice(&since.to_le_bytes());
    key.set(id, &Value::binary(&mark))
}

fn set_store(id: &str, enabled: bool) -> Result<()> {
    let key = Key::open_for_writing(Root::User, &store_key(id))?;
    let key = key.ok_or_else(|| Error::new(t!("The app is no longer installed")))?;
    if matches!(key.dword("State"), Some(3 | 4)) {
        return Err(Error::new(t!("This is managed by an organization policy")));
    }
    key.set("State", &Value::dword(if enabled { 2 } else { 1 }))?;
    if enabled { key.set("UserEnabledStartupOnce", &Value::dword(1)) } else { Ok(()) }
}

/// The elevated helper keeps its hands off the tasks of Windows itself.
pub fn may_change_for_all(source: Source, id: &str) -> bool {
    source != Source::ScheduledTask || !tasks::is_windows_own(id)
}

// ---- Everyswitch itself ------------------------------------------------------------------------

const OWN_NAME: &str = "Everyswitch";

pub fn starts_by_itself() -> bool {
    let entry = Key::open(Root::User, RUN).and_then(|key| key.text(OWN_NAME));
    entry.is_some() && is_approved(Source::UserRegistry, OWN_NAME)
}

pub fn start_by_itself(enabled: bool) -> Result<Vec<Action>> {
    let program = elevation::program()?;
    let command = enabled.then(|| Value::text(&format!("\"{}\" {TRAY_FLAG}", program.display())));
    let change = |path: String, value| RegistryChange { root: Root::User, path, name: OWN_NAME.to_owned(), value };
    // The mark goes too: it may still say "off" from Task Manager.
    let values = vec![change(RUN.to_owned(), command), change(format!(r"{APPROVED}\Run"), None)];
    Ok(vec![Action::Own(Own::Registry { values, announce: Default::default() })])
}
