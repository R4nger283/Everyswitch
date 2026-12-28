//! Every change that was made, one line of JSON each.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

use crate::operation::Action;
use crate::{storage, time};

const FILE: &str = "history.jsonl";
const MOST_ENTRIES: usize = 1000;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    /// Milliseconds since 1970.
    pub time: i64,
    pub title: String,
    /// What brings the old state back. Empty when nothing can.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub undo: Vec<Action>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo_of: Option<String>,
}

static ENTRIES: LazyLock<Mutex<Vec<Entry>>> = LazyLock::new(|| Mutex::new(load()));

fn lock() -> MutexGuard<'static, Vec<Entry>> {
    ENTRIES.lock().unwrap_or_else(PoisonError::into_inner)
}

fn load() -> Vec<Entry> {
    let path = storage::path_of(FILE);
    let text = fs::read_to_string(&path).unwrap_or_default();
    // A line that was cut off or comes from a newer version is skipped.
    let mut entries: Vec<Entry> = text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
    if entries.len() > MOST_ENTRIES {
        entries.drain(..entries.len() - MOST_ENTRIES);
        let lines: Vec<String> = entries.iter().filter_map(|e| serde_json::to_string(e).ok()).collect();
        let _ = fs::write(&path, lines.join("\n") + "\n");
    }
    entries
}

/// Remembers a change. The change itself is already made, so a full disk is no reason to fail here.
pub fn add(title: String, undo: Vec<Action>, undo_of: Option<String>) -> Entry {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let time = time::now_ms();
    let id = format!("{time:x}{:03x}", COUNT.fetch_add(1, Ordering::Relaxed) & 0xFFF);
    let entry = Entry { id, time, title, undo, undo_of };
    let mut entries = lock();
    if let Ok(line) = serde_json::to_string(&entry) {
        let file = OpenOptions::new().create(true).append(true).open(storage::path_of(FILE));
        let _ = file.and_then(|mut file| file.write_all((line + "\n").as_bytes()));
    }
    entries.push(entry.clone());
    entry
}

pub fn find(id: &str) -> Option<Entry> {
    lock().iter().find(|e| e.id == id).cloned()
}

pub fn is_undone(id: &str) -> bool {
    lock().iter().any(|e| e.undo_of.as_deref() == Some(id))
}

/// What the window shows of an entry.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub id: String,
    pub time: i64,
    pub title: String,
    pub can_undo: bool,
    pub undone: bool,
}

impl From<&Entry> for Line {
    fn from(entry: &Entry) -> Self {
        Self {
            id: entry.id.clone(),
            time: entry.time,
            title: entry.title.clone(),
            can_undo: !entry.undo.is_empty(),
            undone: false,
        }
    }
}

/// Newest first.
pub fn lines() -> Vec<Line> {
    let entries = lock();
    let undone: Vec<&str> = entries.iter().filter_map(|e| e.undo_of.as_deref()).collect();
    let line = |entry: &Entry| {
        let undone = undone.contains(&entry.id.as_str());
        Line { can_undo: !entry.undo.is_empty() && !undone, undone, ..Line::from(entry) }
    };
    entries.iter().rev().map(line).collect()
}
