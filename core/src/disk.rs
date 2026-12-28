//! Drives, cleanup and what takes up space.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, Metadata, OpenOptions};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_READ_ATTRIBUTES, GetDiskFreeSpaceExW, GetDriveTypeW, GetFileInformationByHandle, GetLogicalDrives,
    GetVolumeInformationW,
};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
use windows::Win32::UI::Shell::{
    FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_WANTNUKEWARNING, FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_LocalAppData,
    FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Profile, FOLDERID_ProgramData, FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86,
    FOLDERID_RoamingAppData, FOLDERID_Videos, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW,
    SHFILEOPSTRUCTW, SHFileOperationW, SHQUERYRBINFO, SHQueryRecycleBinW,
};
use windows::core::{HSTRING, PCWSTR};

use crate::{Error, Result, power, services, t, win};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    pub letter: char,
    pub name: String,
    pub total: u64,
    pub free: u64,
}

pub fn drives() -> Vec<Drive> {
    const REMOVABLE: u32 = 2;
    const FIXED: u32 = 3;
    let present = unsafe { GetLogicalDrives() };
    let read = |letter: char| {
        let root = HSTRING::from(format!("{letter}:\\"));
        let (mut label, mut total, mut free) = ([0u16; 64], 0u64, 0u64);
        unsafe {
            let kind = GetDriveTypeW(&root);
            if kind != REMOVABLE && kind != FIXED {
                return None;
            }
            // An empty card reader fails here.
            GetDiskFreeSpaceExW(&root, Some(&mut free), Some(&mut total), None).ok()?;
            let _ = GetVolumeInformationW(&root, Some(&mut label), None, None, None, None);
            let name = match win::text(&label) {
                label if !label.is_empty() => label,
                _ if kind == REMOVABLE => t!("Removable disk"),
                _ => t!("Local disk"),
            };
            Some(Drive { letter, name, total, free })
        }
    };
    ('A'..='Z').enumerate().filter(|(i, _)| present >> i & 1 == 1).filter_map(|(_, letter)| read(letter)).collect()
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

pub fn kinds() -> [CleanupKind; 7] {
    let kind = |id, name, description, needs_admin, recommended| CleanupKind { id, name, description, needs_admin, recommended };
    [
        kind(
            "temp",
            t!("Temporary files"),
            t!("Left behind by programs, older than 3 days and the last start"),
            false,
            true,
        ),
        kind("crashDumps", t!("Crash dumps"), t!("Files left by programs that crashed"), false, true),
        kind("windowsTemp", t!("Windows temporary files"), t!("Older than 3 days in C:\\Windows\\Temp"), true, true),
        kind("recycleBin", t!("Recycle Bin"), t!("Once emptied, its contents are gone for good"), false, false),
        kind("shaderCache", t!("Game shader cache"), t!("Games stutter a little on the next start, then it's rebuilt"), false, false),
        kind("packageCaches", t!("Developer caches"), t!("Downloads of npm, pip and NuGet; fetched again when needed"), false, false),
        kind("updateDownloads", t!("Downloaded Windows updates"), t!("Pending updates will be downloaded again"), true, false),
    ]
}

fn folders_of(kind: &str) -> Vec<PathBuf> {
    let local = |names: &[&str]| {
        let base = win::folder(&FOLDERID_LocalAppData);
        // Without a base the names alone would mean the current folder.
        if base.as_os_str().is_empty() { Vec::new() } else { names.iter().map(|name| base.join(name)).collect() }
    };
    match kind {
        "temp" => vec![std::env::temp_dir()],
        "crashDumps" => local(&["CrashDumps", r"Microsoft\Windows\WER\ReportArchive", r"Microsoft\Windows\WER\ReportQueue"]),
        "windowsTemp" => vec![win::windows_folder().join("Temp")],
        "shaderCache" => local(&[r"NVIDIA\DXCache", r"NVIDIA\GLCache", "D3DSCache", r"AMD\DxCache"]),
        "packageCaches" => local(&[r"npm-cache\_cacache", r"pip\cache", r"NuGet\v3-cache"]),
        "updateDownloads" => vec![win::windows_folder().join(r"SoftwareDistribution\Download")],
        _ => Vec::new(),
    }
}

/// Only files older than this are touched, in ticks. A temporary file newer than the last start of Windows
/// may still be in use by a running program.
fn cutoff(kind: &str) -> u64 {
    const THREE_DAYS: i64 = 3 * 24 * 3600 * 1000;
    const MARGIN: i64 = 5 * 60 * 1000;
    match kind {
        "temp" | "windowsTemp" => win::ticks_from_unix_ms((win::now_ms() - THREE_DAYS).min(power::last_boot() - MARGIN)),
        _ => u64::MAX,
    }
}

struct Found {
    path: PathBuf,
    folder: bool,
    size: u64,
    time: u64,
}

/// Everything in one folder. Junctions and symbolic links are neither listed nor followed.
fn entries(folder: &Path) -> Vec<Found> {
    const REPARSE_POINT: u32 = 0x400;
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let read = |entry: fs::DirEntry| {
        let data = entry.metadata().ok()?;
        if data.file_attributes() & REPARSE_POINT != 0 {
            return None;
        }
        let folder = data.is_dir();
        // A freshly extracted file can carry an old modified date, so the newer of the two dates counts.
        let time = if folder { data.creation_time() } else { data.creation_time().max(data.last_write_time()) };
        Some(Found { path: entry.path(), folder, size: if folder { 0 } else { data.file_size() }, time })
    };
    entries.flatten().filter_map(read).collect()
}

fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|data: Metadata| data.is_symlink())
}

/// Everything below a folder, the folders before their contents.
fn walk(root: &Path, cancel: &AtomicBool) -> Vec<Found> {
    let mut all = if is_link(root) { Vec::new() } else { entries(root) };
    let mut next = 0;
    while next < all.len() && !cancel.load(Ordering::Relaxed) {
        if all[next].folder {
            let below = entries(&all[next].path);
            all.extend(below);
        }
        next += 1;
    }
    all
}

fn stopped<T>(cancel: &AtomicBool, value: T) -> Result<T> {
    if cancel.load(Ordering::Relaxed) { Err(Error::cancelled(t!("Canceled"))) } else { Ok(value) }
}

pub fn measure(kind: &str, cancel: &AtomicBool) -> Result<Amount> {
    if kind == "recycleBin" {
        return Ok(recycle_bin());
    }
    let cutoff = cutoff(kind);
    let (bytes, files) = (AtomicU64::new(0), AtomicU64::new(0));
    let count = |found: &[Found]| {
        let old = found.iter().filter(|f| !f.folder && f.time < cutoff);
        let (size, number) = old.fold((0, 0), |(size, number), f| (size + f.size, number + 1));
        bytes.fetch_add(size, Ordering::Relaxed);
        files.fetch_add(number, Ordering::Relaxed);
    };
    for root in folders_of(kind).iter().filter(|root| !is_link(root)) {
        let top = entries(root);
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

fn recycle_bin() -> Amount {
    let mut info = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    let _ = unsafe { SHQueryRecycleBinW(None, &mut info) };
    Amount { bytes: info.i64Size.max(0) as u64, files: info.i64NumItems.max(0) as u64 }
}

/// Deletes what [`measure`] counted. Files in use stay.
pub fn clean(kind: &str, cancel: &AtomicBool) -> Result<Amount> {
    if kind == "recycleBin" {
        let before = recycle_bin();
        if before.files > 0 {
            unsafe { SHEmptyRecycleBinW(None, None, SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND)? };
        }
        return Ok(before);
    }
    let cutoff = cutoff(kind);
    let mut done = Amount::default();
    for root in folders_of(kind) {
        // The full list first: deleting changes the dates of the folders.
        let old: Vec<Found> = walk(&root, cancel).into_iter().filter(|f| f.time < cutoff).collect();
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

/// For the elevated helper.
pub fn clean_for_the_system(kind: &str) -> Result<()> {
    const WINDOWS_UPDATE: &str = "wuauserv";
    let cancel = AtomicBool::new(false);
    // The service is stopped for a moment so that the folder isn't cleaned while Windows Update uses it.
    let pause = kind == "updateDownloads" && services::state(WINDOWS_UPDATE)? == services::State::Running;
    if pause {
        services::run(WINDOWS_UPDATE, services::Step::Stop)?;
    }
    let result = clean(kind, &cancel);
    if pause {
        services::run(WINDOWS_UPDATE, services::Step::Start)?;
    }
    result.map(drop)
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
    nodes: Vec<Node>,
    waiting: Vec<(u32, PathBuf)>,
    busy: usize,
    files: u64,
    reported: Instant,
}

/// Adds up a folder. Uses 4 low-priority threads so that a running game doesn't notice.
/// `progress` hears a few times a second how many files were counted and where.
pub fn analyze(root: &Path, cancel: &AtomicBool, progress: &(dyn Fn(u64, &Path) + Sync)) -> Result<Tree> {
    let top = Node { folder: true, ..Default::default() };
    let start = Scan { nodes: vec![top], waiting: vec![(0, root.to_owned())], busy: 0, files: 0, reported: Instant::now() };
    let (scan, changed) = (Mutex::new(start), Condvar::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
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
                state.waiting.push(place);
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
    // Files that are only in the cloud (OneDrive) take no space here.
    const NOT_ON_DISK: u32 = 0x0044_1000;
    let (mut small, mut children) = (Sum::default(), Vec::new());
    let Ok(entries) = fs::read_dir(path) else { return (small, children) };
    for entry in entries.flatten() {
        let Ok(data) = entry.metadata() else { continue };
        if data.is_symlink() {
            continue;
        }
        let here = if data.is_dir() || data.file_attributes() & NOT_ON_DISK != 0 { 0 } else { data.file_size() };
        if data.is_dir() || here >= SMALLEST_LISTED {
            let name = entry.file_name().to_string_lossy().into_owned();
            let own = Sum { bytes: here, files: u64::from(!data.is_dir()) };
            let twin = if data.is_dir() { None } else { twin_of(&entry.path()) };
            children.push(Node { name, parent: id, folder: data.is_dir(), own, twin, ..Default::default() });
        } else {
            small.bytes += here;
            small.files += 1;
        }
    }
    (small, children)
}

/// Opening a file takes much longer than listing it, so this is only asked for the large ones.
fn twin_of(path: &Path) -> Option<Twin> {
    let file = OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES.0).open(path).ok()?;
    let mut facts = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut facts) }.ok()?;
    let file = u64::from(facts.nFileIndexHigh) << 32 | u64::from(facts.nFileIndexLow);
    (facts.nNumberOfLinks > 1).then_some(Twin { file, names: facts.nNumberOfLinks })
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

/// Why deleting this would break Windows or an installed program. `None`: it may be deleted.
pub fn why_protected(path: &Path) -> Option<String> {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let folded = |path: &Path| path.to_string_lossy().trim_end_matches('\\').to_lowercase();
    let own = folded(&path);
    // Is `child` the folder `parent` itself or inside it?
    let under = |child: &str, parent: &str| {
        !parent.is_empty() && child.strip_prefix(parent).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
    };
    if own.len() <= 2 {
        return Some(t!("This is the drive itself"));
    }
    let known = |id| folded(&win::folder(id));
    let drive = &own[..2];
    let (parent, name) = own.rsplit_once('\\').unwrap_or((drive, ""));
    let at_the_top = |names: &[&str]| names.iter().any(|name| under(&own, &format!("{drive}\\{name}")));
    if under(&own, &folded(&win::windows_folder())) {
        return Some(t!("Files of Windows itself"));
    }
    if [&FOLDERID_ProgramFiles, &FOLDERID_ProgramFilesX86].into_iter().any(|id| under(&own, &known(id))) {
        return Some(t!("An installed program; remove it on the Installed programs page"));
    }
    if under(&own, &known(&FOLDERID_ProgramData)) {
        return Some(t!("Shared data of programs"));
    }
    if at_the_top(&["system volume information", "$recycle.bin", "recovery", "boot", "efi", "$winreagent", "bootmgr"]) {
        return Some(t!("Files of Windows itself"));
    }
    if parent == drive && name.ends_with(".sys") {
        return Some(t!("The memory file of Windows"));
    }
    let profile = known(&FOLDERID_Profile);
    if under(&profile, &own) {
        return Some(t!("Your user folder is inside this"));
    }
    let main = [
        &FOLDERID_LocalAppData,
        &FOLDERID_RoamingAppData,
        &FOLDERID_Desktop,
        &FOLDERID_Documents,
        &FOLDERID_Pictures,
        &FOLDERID_Videos,
        &FOLDERID_Music,
    ];
    if main.into_iter().any(|id| under(&known(id), &own)) {
        return Some(t!("One of the main folders Windows uses"));
    }
    (parent == profile && name.starts_with("ntuser")).then(|| t!("Files of Windows itself"))
}

/// Moves something to the Recycle Bin. `false` when the user stopped it.
/// If it doesn't fit, Windows itself asks before deleting for good.
pub fn recycle(path: &Path) -> Result<bool> {
    if let Some(reason) = why_protected(path) {
        return Err(Error::new(reason));
    }
    let mut list: Vec<u16> = path.to_string_lossy().encode_utf16().collect();
    list.extend([0, 0]);
    let (status, aborted) = win::on_shell_thread(|| {
        let mut operation = SHFILEOPSTRUCTW {
            hwnd: win::main_window(),
            wFunc: FO_DELETE,
            pFrom: PCWSTR(list.as_ptr()),
            fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING).0 as u16,
            ..Default::default()
        };
        let status = unsafe { SHFileOperationW(&mut operation) };
        (status, operation.fAnyOperationsAborted.as_bool())
    });
    if status != 0 && !aborted {
        return Err(Error::with_code(status, t!("Could not be moved to the Recycle Bin; it may be in use")));
    }
    Ok(!aborted)
}
