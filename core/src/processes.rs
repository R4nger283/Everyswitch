//! Running programs.

#[cfg_attr(windows, path = "processes/windows.rs")]
#[cfg_attr(target_os = "linux", path = "processes/linux.rs")]
mod system;

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::{Result, files, open_windows, text};

pub use system::*;

/// One process at this moment.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Process {
    pub pid: u32,
    pub parent: u32,
    pub session: u32,
    pub name: String,
    pub path: Option<String>,
    /// Milliseconds since 1970. Together with the pid it names exactly one process.
    pub started: i64,
    pub memory: u64,
    /// Percent of the whole processor.
    pub cpu: f64,
    /// Bytes per second.
    pub disk: f64,
    pub suspended: bool,
    pub critical: bool,
}

// ---- programs ------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// Has a window on the taskbar.
    Window,
    Background,
    /// Part of the system.
    System,
}

/// All processes of one program.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Program {
    pub id: String,
    pub name: String,
    pub path: Option<String>,
    pub kind: Kind,
    pub memory: u64,
    pub cpu: f64,
    pub disk: f64,
    pub suspended: bool,
    pub critical: bool,
    pub processes: Vec<Process>,
}

/// The same program always gets the same id, whatever its pid.
pub fn program_id(path: Option<&str>, name: &str) -> String {
    let id = path.unwrap_or(name);
    if cfg!(windows) { id.to_lowercase() } else { id.to_owned() }
}

/// The same file always gets the same id, whatever the letters it was started with.
pub fn file_id(name: &str) -> String {
    if cfg!(windows) { name.to_lowercase() } else { name.to_owned() }
}

pub fn programs() -> Result<Vec<Program>> {
    let with_window: HashSet<u32> = open_windows::list().into_iter().map(|w| w.pid).collect();
    let mut programs: HashMap<String, Program> = HashMap::new();
    for process in list()? {
        let id = program_id(process.path.as_deref(), &process.name);
        let program = programs.entry(id.clone()).or_insert_with(|| Program {
            name: process.path.as_deref().map_or_else(|| process.name.clone(), files::friendly_name),
            path: process.path.clone(),
            kind: if belongs_to_the_system(&process) { Kind::System } else { Kind::Background },
            memory: 0,
            cpu: 0.0,
            disk: 0.0,
            suspended: true,
            critical: false,
            processes: Vec::new(),
            id,
        });
        if with_window.contains(&process.pid) {
            program.kind = Kind::Window;
        }
        program.memory += process.memory;
        program.cpu += process.cpu;
        program.disk += process.disk;
        program.suspended &= process.suspended;
        program.critical |= process.critical;
        program.processes.push(process);
    }
    let mut programs: Vec<Program> = programs.into_values().collect();
    for program in &mut programs {
        program.processes.sort_by_key(|p| std::cmp::Reverse(p.memory));
    }
    programs.sort_by(|a, b| text::compare(&a.name, &b.name).then_with(|| a.id.cmp(&b.id)));
    Ok(programs)
}

// ---- actions -------------------------------------------------------------------------------

/// Asks the windows of these processes to close, so the program can still offer to save.
/// `false` when there is no window to ask.
pub fn close_gently(pids: &[u32]) -> bool {
    let windows = open_windows::list().into_iter().filter(|w| pids.contains(&w.pid));
    windows.filter(|window| open_windows::close(window.handle).is_ok()).count() > 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Priority {
    Low,
    BelowNormal,
    Normal,
    AboveNormal,
    High,
}
