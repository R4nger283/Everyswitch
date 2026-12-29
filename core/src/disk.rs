//! Drives, cleanup and what takes up space.

#[cfg_attr(windows, path = "disk/windows.rs")]
#[cfg_attr(target_os = "linux", path = "disk/linux.rs")]
mod system;

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, Metadata};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde::Serialize;

use crate::{Error, Result, power, t, time};
use system::{bin_contents, empty_bin, folders_of, is_elsewhere, is_ours, on_disk, twin_of, work_quietly};

pub use system::{clean_for_the_system, drives, is_hard_disk, kinds, recycle, why_protected};

/// The kind that isn't a folder like the others.
const BIN: &str = "recycleBin";

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    /// What people call it, like `C:` or `/home`.
    pub id: String,
    /// Its topmost folder.
    pub root: PathBuf,
    pub name: String,
    pub total: u64,
    pub free: u64,
}

// ---- cleanup -------------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupKind {
    pub id: &'static str,
    pub name: String,
    pub description: String,
    pub needs_admin: bool,
    pub recommended: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Amount {
    pub bytes: u64,
    pub files: u64,
}

/// Only files older than this are touched, in milliseconds since 1970. A temporary file newer than the last start of
/// the computer may still be in use by a running program.
fn cutoff(kind: &str) -> i64 {
    const THREE_DAYS: i64 = 3 * 24 * 3600 * 1000;
    const MARGIN: i64 = 5 * 60 * 1000;
    match kind {
        "temp" | "windowsTemp" => (time::now_ms() - THREE_DAYS).min(power::last_boot() - MARGIN),
        _ => i64::MAX,
    }
}

struct Found {
    path: PathBuf,
    folder: bool,
    size: u64,
    /// Milliseconds since 1970.
    time: i64,
    /// Belongs to this user.
    ours: bool,
}

/// Everything in one folder. Links are neither listed nor followed. A folder can be so full that canceling has to work
/// in the middle of it.
fn entries(folder: &Path, cancel: &AtomicBool) -> Vec<Found> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let read = |entry: fs::DirEntry| {
        let data = entry.metadata().ok()?;
        if is_elsewhere(&data) {
            return None;
        }
        let ms = |time: std::io::Result<std::time::SystemTime>| {
            time.ok()?.duration_since(UNIX_EPOCH).ok().map(|time| time.as_millis() as i64)
        };
        let (folder, created, modified) = (data.is_dir(), ms(data.created()), ms(data.modified()));
        // A freshly extracted file can carry an old modified date, so the newer of the two dates counts.
        let time = if folder { created.or(modified) } else { created.max(modified) };
        Some(Found {
            path: entry.path(),
            folder,
            size: if folder { 0 } else { on_disk(&data) },
            time: time.unwrap_or(i64::MAX),
            ours: is_ours(&data),
        })
    };
    entries.flatten().take_while(|_| !cancel.load(Ordering::Relaxed)).filter_map(read).collect()
}

fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|data: Metadata| data.is_symlink())
}

/// Everything below a folder, the folders before their contents.
fn walk(root: &Path, cancel: &AtomicBool) -> Vec<Found> {
    let mut all = if is_link(root) { Vec::new() } else { entries(root, cancel) };
    let mut next = 0;
    while next < all.len() && !cancel.load(Ordering::Relaxed) {
        if all[next].folder {
            let below = entries(&all[next].path, cancel);
            all.extend(below);
        }
        next += 1;
    }
    all
}

fn stopped<T>(cancel: &AtomicBool, value: T) -> Result<T> {
    if cancel.load(Ordering::Relaxed) { Err(Error::cancelled(t!("Canceled"))) } else { Ok(value) }
}

/// Whether something is old enough, and nobody else's unless the kind is for the whole computer.
fn counts(kind: &str) -> impl Fn(&Found) -> bool + Sync {
    let for_everybody = kinds().iter().any(|known| known.id == kind && known.needs_admin);
    let cutoff = cutoff(kind);
    move |found| found.time < cutoff && (found.ours || for_everybody)
}

pub fn measure(kind: &str, cancel: &AtomicBool) -> Result<Amount> {
    if let Some(amount) = system::measure_other(kind) {
        return Ok(amount);
    }
    let counts = counts(kind);
    let (bytes, files) = (AtomicU64::new(0), AtomicU64::new(0));
    let count = |found: &[Found]| {
        let old = found.iter().filter(|f| !f.folder && counts(f));
        let (size, number) = old.fold((0, 0), |(size, number), f| (size + f.size, number + 1));
        bytes.fetch_add(size, Ordering::Relaxed);
        files.fetch_add(number, Ordering::Relaxed);
    };
    for root in folders_of(kind).iter().filter(|root| !is_link(root)) {
        let top = entries(root, cancel);
        count(&top);
        let folders = Mutex::new(top.into_iter().filter(|f| f.folder));
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    loop {
                        let next = folders.lock().unwrap_or_else(PoisonError::into_inner).next();
                        let Some(folder) = next.filter(|_| !cancel.load(Ordering::Relaxed)) else { break };
                        count(&walk(&folder.path, cancel));
                    }
                });
            }
        });
    }
    stopped(cancel, Amount { bytes: bytes.into_inner(), files: files.into_inner() })
}

/// Deletes what [`measure`] counted. Files in use stay.
pub fn clean(kind: &str, cancel: &AtomicBool) -> Result<Amount> {
    if kind == BIN {
        let before = bin_contents();
        if before.files > 0 {
            empty_bin()?;
        }
        return Ok(before);
    }
    let counts = counts(kind);
    let mut done = Amount::default();
    for root in folders_of(kind) {
        // The full list first: deleting changes the dates of the folders.
        let old: Vec<Found> = walk(&root, cancel).into_iter().filter(|f| counts(f)).collect();
        for file in old.iter().filter(|f| !f.folder) {
            stopped(cancel, ())?;
            if fs::remove_file(&file.path).is_ok() {
                done.bytes += file.size;
                done.files += 1;
            }
        }
        // Innermost first. A folder that isn't empty refuses to go, which is what we want.
        for folder in old.iter().rev().filter(|f| f.folder) {
            let _ = fs::remove_dir(&folder.path);
        }
    }
    Ok(done)
}

// ---- what takes up space -------------------------------------------------------------------

/// Smaller things are only counted, not listed.
const SMALLEST_LISTED: u64 = 5 << 20;

#[derive(Default)]
struct Node {
    name: String,
    parent: u32,
    folder: bool,
    /// The file itself, or the small files that lie directly in the folder.
    own: Sum,
    /// With everything below.
    all: Sum,
    /// How much of `all` has another name outside of this folder.
    shared: u64,
    /// The number of the file on its drive, if it has more than one name.
    twin: Option<Twin>,
}

#[derive(Clone, Copy, Default)]
struct Sum {
    bytes: u64,
    files: u64,
}

/// A file with several names (hard links) takes up its space only once.
#[derive(Clone, Copy)]
struct Twin {
    file: u64,
    names: u32,
}

/// The sizes of everything below a folder.
pub struct Tree {
    root: PathBuf,
    /// Parents come before their children; the first one is the root.
    nodes: Vec<Node>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub name: String,
    pub path: String,
    pub folder: bool,
    pub size: u64,
    pub files: u64,
    /// The part that is also somewhere else, so deleting it here would not make room.
    pub shared: u64,
    /// Why this can't be deleted, if it can't.
    pub protected: Option<String>,
}

struct Scan {
    /// Folders where another drive begins.
    others: Vec<PathBuf>,
    nodes: Vec<Node>,
    waiting: Vec<(u32, PathBuf)>,
    busy: usize,
    files: u64,
    reported: Instant,
}

/// Adds up a folder. Uses 4 low-priority threads so that a running game doesn't notice.
/// `progress` hears a few times a second how many files were counted and where.
pub fn analyze(root: &Path, cancel: &AtomicBool, progress: &(dyn Fn(u64, &Path) + Sync)) -> Result<Tree> {
    let top = Node { name: name_of(root), folder: true, ..Default::default() };
    let others = system::other_drives_below(root);
    let start =
        Scan { others, nodes: vec![top], waiting: vec![(0, root.to_owned())], busy: 0, files: 0, reported: Instant::now() };
    let (scan, changed) = (Mutex::new(start), Condvar::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                work_quietly();
                scan_folders(&scan, &changed, cancel, progress);
            });
        }
    });
    let nodes = stopped(cancel, scan.into_inner().unwrap_or_else(PoisonError::into_inner))?.nodes;
    let mut tree = Tree { root: root.to_owned(), nodes };
    tree.add_up();
    tree.nodes = keep_large(tree.nodes);
    tree.add_up();
    Ok(tree)
}

fn scan_folders(scan: &Mutex<Scan>, changed: &Condvar, cancel: &AtomicBool, progress: &(dyn Fn(u64, &Path) + Sync)) {
    let mut state = scan.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        if cancel.load(Ordering::Relaxed) || (state.waiting.is_empty() && state.busy == 0) {
            changed.notify_all();
            return;
        }
        let Some((id, path)) = state.waiting.pop() else {
            state = changed.wait(state).unwrap_or_else(PoisonError::into_inner);
            continue;
        };
        state.busy += 1;
        drop(state);
        let (small, children) = scan_folder(id, &path);
        state = scan.lock().unwrap_or_else(PoisonError::into_inner);
        state.busy -= 1;
        state.files += small.files;
        state.nodes[id as usize].own = small;
        for child in children {
            if child.folder {
                let place = (state.nodes.len() as u32, path.join(&child.name));
                if !state.others.contains(&place.1) {
                    state.waiting.push(place);
                }
            }
            state.nodes.push(child);
        }
        changed.notify_all();
        if state.reported.elapsed() > Duration::from_millis(200) {
            state.reported = Instant::now();
            progress(state.files, &path);
        }
    }
}

/// The small files of a folder, and a node for everything else in it.
fn scan_folder(id: u32, path: &Path) -> (Sum, Vec<Node>) {
    let (mut small, mut children) = (Sum::default(), Vec::new());
    let Ok(entries) = fs::read_dir(path) else { return (small, children) };
    for entry in entries.flatten() {
        let Ok(data) = entry.metadata() else { continue };
        if data.is_symlink() {
            continue;
        }
        let here = if data.is_dir() { 0 } else { on_disk(&data) };
        if data.is_dir() || here >= SMALLEST_LISTED {
            let name = entry.file_name().to_string_lossy().into_owned();
            let own = Sum { bytes: here, files: u64::from(!data.is_dir()) };
            let twin = if data.is_dir() { None } else { twin_of(&entry.path(), &data) };
            children.push(Node { name, parent: id, folder: data.is_dir(), own, twin, ..Default::default() });
        } else {
            small.bytes += here;
            small.files += 1;
        }
    }
    (small, children)
}

/// Drops the small nodes. A parent is never smaller than its child, so no node loses its parent.
fn keep_large(mut nodes: Vec<Node>) -> Vec<Node> {
    // What is dropped counts as small files of the folder above. Children first, so that it gets all the way up.
    for i in (1..nodes.len()).rev().filter(|i| nodes[*i].all.bytes < SMALLEST_LISTED).collect::<Vec<_>>() {
        let (own, parent) = (nodes[i].own, nodes[i].parent as usize);
        nodes[parent].own.bytes += own.bytes;
        nodes[parent].own.files += own.files;
    }
    let mut places = vec![0u32; nodes.len()];
    let mut kept: Vec<Node> = Vec::new();
    for (i, mut node) in nodes.into_iter().enumerate() {
        if i == 0 || node.all.bytes >= SMALLEST_LISTED {
            places[i] = kept.len() as u32;
            node.parent = places[node.parent as usize];
            kept.push(node);
        }
    }
    kept
}

/// What a folder is called; a drive has the name people know, like `C:`.
pub fn name_of(path: &Path) -> String {
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned());
    name.unwrap_or_else(|| path.to_string_lossy().trim_end_matches('\\').to_owned())
}

impl Tree {
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn add_up(&mut self) {
        let nodes = &mut self.nodes;
        for node in nodes.iter_mut() {
            (node.all, node.shared) = (node.own, 0);
        }
        for i in (1..nodes.len()).rev() {
            let (all, parent) = (nodes[i].all, nodes[i].parent as usize);
            nodes[parent].all.bytes += all.bytes;
            nodes[parent].all.files += all.files;
        }
        let mut twins: HashMap<u64, Vec<usize>> = HashMap::new();
        for (i, node) in nodes.iter().enumerate() {
            if let Some(twin) = node.twin {
                twins.entry(twin.file).or_default().push(i);
            }
        }
        for places in twins.into_values() {
            let (bytes, names) = (nodes[places[0]].own.bytes, nodes[places[0]].twin.map_or(1, |twin| twin.names));
            // How many of the names are in each folder.
            let mut inside: BTreeMap<usize, u32> = BTreeMap::new();
            for mut at in places {
                *inside.entry(at).or_default() += 1;
                while at > 0 {
                    at = nodes[at].parent as usize;
                    *inside.entry(at).or_default() += 1;
                }
            }
            for (at, count) in inside {
                nodes[at].all.bytes -= u64::from(count - 1) * bytes;
                if count < names {
                    nodes[at].shared += bytes;
                }
            }
        }
    }

    fn find(&self, path: &Path) -> Option<usize> {
        let mut at = 0;
        for part in path.strip_prefix(&self.root).ok()?.components() {
            let Component::Normal(name) = part else { continue };
            at = self.children(at).find(|(_, node)| node.name.as_str() == name)?.0;
        }
        Some(at)
    }

    fn children(&self, of: usize) -> impl Iterator<Item = (usize, &Node)> {
        self.nodes.iter().enumerate().skip(of + 1).filter(move |(_, node)| node.parent as usize == of)
    }

    /// The folder itself, then what is in it, largest first.
    pub fn list(&self, path: &Path) -> Option<(Item, Vec<Item>)> {
        let at = self.find(path)?;
        let item = |node: &Node, path: &Path| Item {
            name: node.name.clone(),
            path: path.to_string_lossy().into_owned(),
            folder: node.folder,
            size: node.all.bytes,
            files: node.all.files,
            shared: node.shared,
            protected: why_protected(path),
        };
        let mut items: Vec<Item> = self.children(at).map(|(_, node)| item(node, &path.join(&node.name))).collect();
        items.sort_by_key(|item| std::cmp::Reverse(item.size));
        Some((item(&self.nodes[at], path), items))
    }

    /// Forgets something that was deleted, so that the sums are right again.
    pub fn remove(&mut self, path: &Path) {
        let Some(at) = self.find(path).filter(|at| *at > 0) else { return };
        let mut gone = vec![false; self.nodes.len()];
        gone[at] = true;
        let mut names_gone: HashMap<u64, u32> = HashMap::new();
        for i in at..self.nodes.len() {
            gone[i] |= gone[self.nodes[i].parent as usize];
            if gone[i] {
                self.nodes[i].own = Sum::default();
                if let Some(twin) = self.nodes[i].twin.take() {
                    *names_gone.entry(twin.file).or_default() += 1;
                }
            }
        }
        for twin in self.nodes.iter_mut().filter_map(|node| node.twin.as_mut()) {
            twin.names = twin.names.saturating_sub(names_gone.get(&twin.file).copied().unwrap_or(0));
        }
        // Being its own parent, it is no longer found below any folder.
        self.nodes[at].parent = at as u32;
        self.add_up();
    }
}
