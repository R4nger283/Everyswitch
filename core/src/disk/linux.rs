//! Drives are folders, and what may be cleaned lies in a few well-known places.

use std::collections::HashSet;
use std::fs::{self, Metadata};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use super::{Amount, BIN, CleanupKind, Drive, Twin, clean, walk};
use crate::linux::{self, output, quiet};
use crate::{Error, Result, installed, t};

/// A file system that is in use somewhere.
struct Mount {
    /// The part of the file system that is shown there: `/` or a subvolume.
    part: String,
    place: PathBuf,
    source: String,
}

/// The file systems that lie on a disk. The kernel shows dozens of others that aren't real.
fn mounts() -> Vec<Mount> {
    parse_mounts(&fs::read_to_string("/proc/self/mountinfo").unwrap_or_default())
}

fn parse_mounts(text: &str) -> Vec<Mount> {
    let mount = |line: &str| {
        // `36 35 8:1 / /home rw,noatime shared:1 - ext4 /dev/sda1 rw`
        let (place, kind) = line.split_once(" - ")?;
        let place: Vec<&str> = place.split(' ').collect();
        let mut kind = kind.split(' ');
        let (_, source) = (kind.next()?, kind.next()?);
        // Spaces are written as \040.
        let plain = |text: &str| text.replace(r"\040", " ").replace(r"\011", "\t").replace(r"\134", r"\");
        let is_disk = source.starts_with("/dev/") && !source.starts_with("/dev/loop");
        is_disk.then(|| Mount {
            part: plain(place.get(3).unwrap_or(&"/")),
            place: plain(place.get(4).unwrap_or(&"/")).into(),
            source: source.to_owned(),
        })
    };
    text.lines().filter_map(mount).collect()
}

/// Total and free bytes.
fn room(place: &Path) -> Option<(u64, u64)> {
    let place = std::ffi::CString::new(place.to_string_lossy().as_bytes()).ok()?;
    let mut data: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(place.as_ptr(), &mut data) } != 0 || data.f_blocks == 0 {
        return None;
    }
    let block = data.f_frsize as u64;
    Some((data.f_blocks as u64 * block, data.f_bavail as u64 * block))
}

pub fn drives() -> Vec<Drive> {
    let mut mounts = mounts();
    mounts.retain(|mount| {
        !["/boot", "/snap", "/usr", "/etc", "/var/snap", "/var/lib"].iter().any(|own| mount.place.starts_with(own))
    });
    // The same drive can be in several places; the topmost one is its own.
    mounts.sort_by_key(|mount| mount.place.components().count());
    let mut seen = HashSet::new();
    mounts.retain(|mount| seen.insert(mount.source.clone()));
    let label = |source: &str| {
        let device = Path::new(source).canonicalize().ok()?;
        let labels = fs::read_dir("/dev/disk/by-label").ok()?.flatten();
        let own = labels.into_iter().find(|label| label.path().canonicalize().is_ok_and(|path| path == device))?;
        Some(own.file_name().to_string_lossy().replace(r"\x20", " "))
    };
    let drive = |mount: Mount| {
        let (total, free) = room(&mount.place)?;
        let id = mount.place.to_string_lossy().into_owned();
        let name = match id.as_str() {
            "/" => t!("System"),
            "/home" => t!("Your files"),
            _ => label(&mount.source)
                .unwrap_or_else(|| if is_removable(&mount.source) { t!("Removable disk") } else { t!("Local disk") }),
        };
        Some(Drive { id, root: mount.place, name, total, free })
    };
    mounts.into_iter().filter_map(drive).collect()
}

/// Where the kernel describes the drive of a file system. Between the two there can be a partition, as in `/dev/sdb1`,
/// and an encryption.
fn drive_of(source: &str) -> Option<PathBuf> {
    let device = Path::new(source).canonicalize().ok()?;
    let mut place = Path::new("/sys/class/block").join(device.file_name()?).canonicalize().ok()?;
    while let Some(Ok(below)) = fs::read_dir(place.join("slaves")).ok().and_then(|mut all| all.next()) {
        place = below.path().canonicalize().ok()?;
    }
    if place.join("partition").exists() {
        place.pop();
    }
    Some(place)
}

fn is_removable(source: &str) -> bool {
    drive_of(source).and_then(|drive| linux::number(drive.join("removable"))) == Some(1)
}

/// Whether a head has to travel to the data. Virtual machines say so of every drive, so they are not asked.
pub fn is_hard_disk(root: &Path) -> Option<bool> {
    let drive = drive_of(&mounts().into_iter().rfind(|mount| mount.place == root)?.source)?;
    let model = fs::read_to_string(drive.join("device/model")).ok()?;
    let is_virtual = ["HARDDISK", "Virtual"].iter().any(|word| model.contains(word));
    if is_virtual { None } else { Some(linux::number(drive.join("queue/rotational"))? == 1) }
}

pub fn kinds() -> Vec<CleanupKind> {
    let kind =
        |id, name, description, needs_admin, recommended| CleanupKind { id, name, description, needs_admin, recommended };
    let mut kinds = vec![
        kind(
            "temp",
            t!("Temporary files"),
            t!("Left behind by programs, older than 3 days and the last start"),
            false,
            true,
        ),
        kind(
            "thumbnails",
            t!("Small previews of pictures"),
            t!("The file manager makes them again when it needs them"),
            false,
            true,
        ),
        kind("crashDumps", t!("Crash dumps"), t!("Files left by programs that crashed"), false, true),
        kind("journal", t!("Old system logs"), t!("What the system wrote down more than two weeks ago"), true, true),
        kind(BIN, t!("Trash"), t!("Once emptied, its contents are gone for good"), false, false),
        kind(
            "shaderCache",
            t!("Game shader cache"),
            t!("Games stutter a little on the next start, then it's rebuilt"),
            false,
            false,
        ),
        kind(
            "packageCaches",
            t!("Developer caches"),
            t!("Downloads of npm, pip and Cargo; fetched again when needed"),
            false,
            false,
        ),
    ];
    if installed::has_apt() {
        kinds.insert(
            3,
            kind(
                "packages",
                t!("Downloaded packages"),
                t!("Kept after they were installed; nobody needs them any more"),
                true,
                true,
            ),
        );
        kinds.push(kind(
            "unusedPackages",
            t!("Packages nobody uses"),
            t!("Old kernels and what removed programs left behind"),
            true,
            false,
        ));
    }
    kinds
}

pub fn folders_of(kind: &str) -> Vec<PathBuf> {
    let (home, cache) = (linux::home(), linux::cache_home());
    match kind {
        "temp" => vec![PathBuf::from("/tmp"), PathBuf::from("/var/tmp")],
        "thumbnails" => vec![cache.join("thumbnails")],
        "crashDumps" => vec![PathBuf::from("/var/crash")],
        "shaderCache" => vec![
            cache.join("mesa_shader_cache"),
            cache.join("mesa_shader_cache_db"),
            cache.join("nvidia/GLCache"),
            home.join(".nv/GLCache"),
        ],
        "packageCaches" => vec![
            home.join(".npm/_cacache"),
            cache.join("pip"),
            cache.join("yarn"),
            home.join(".cargo/registry/cache"),
            cache.join("go-build"),
        ],
        _ => Vec::new(),
    }
}

/// How much there is of the kinds that aren't folders.
pub fn measure_other(kind: &str) -> Option<Amount> {
    match kind {
        BIN => Some(bin_contents()),
        "packages" => Some(downloaded_packages()),
        "journal" => Some(old_journals()),
        "unusedPackages" => Some(installed::unused_packages()),
        _ => None,
    }
}

/// `apt-get clean` leaves everything else where it is.
fn downloaded_packages() -> Amount {
    let mut amount = Amount::default();
    for file in walk(Path::new("/var/cache/apt/archives"), &AtomicBool::new(false)) {
        if file.path.extension().is_some_and(|kind| kind == "deb") {
            amount.bytes += file.size;
            amount.files += 1;
        }
    }
    amount
}

const TWO_WEEKS: &str = "14d";

/// The files of the journal that are closed and old enough. Those that are still written to have no `@`.
fn old_journals() -> Amount {
    let oldest = crate::time::now_ms() / 1000 - 14 * 24 * 3600;
    let mut amount = Amount::default();
    for file in walk(Path::new("/var/log/journal"), &AtomicBool::new(false)).into_iter().filter(|file| !file.folder) {
        let is_closed = file.path.file_name().is_some_and(|name| name.to_string_lossy().contains('@'));
        if is_closed && file.path.metadata().is_ok_and(|data| data.mtime() < oldest) {
            amount.bytes += file.size;
            amount.files += 1;
        }
    }
    amount
}

/// For the elevated helper.
pub fn clean_for_the_system(kind: &str) -> Result<()> {
    match kind {
        "packages" => output(quiet("apt-get").arg("clean")).map(drop),
        "journal" => output(quiet("journalctl").arg(format!("--vacuum-time={TWO_WEEKS}"))).map(drop),
        "unusedPackages" => installed::remove_unused(),
        _ => clean(kind, &AtomicBool::new(false)).map(drop),
    }
}

pub fn is_elsewhere(data: &Metadata) -> bool {
    data.is_symlink()
}

fn me() -> u32 {
    unsafe { libc::getuid() }
}

/// `/tmp` is shared by everybody.
pub fn is_ours(data: &Metadata) -> bool {
    data.uid() == me()
}

/// Files with holes in them take up less than they say.
pub fn on_disk(data: &Metadata) -> u64 {
    data.blocks() * 512
}

/// Where other drives begin below a folder. A part of the same drive, like `/home` on btrfs, belongs to it.
pub fn other_drives_below(root: &Path) -> Vec<PathBuf> {
    let text = fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    let all = text.lines().filter_map(|line| line.split(' ').nth(4)).map(|place| PathBuf::from(place.replace(r"\040", " ")));
    let mounts = mounts();
    let own =
        mounts.iter().filter(|mount| root.starts_with(&mount.place)).max_by_key(|mount| mount.place.components().count());
    let same = |place: &Path| {
        own.is_some_and(|own| {
            mounts.iter().any(|mount| {
                mount.place == place && mount.source == own.source && mount.part != own.part && mount.part.starts_with("/@")
            })
        })
    };
    all.filter(|place| place.starts_with(root) && place != root && !same(place)).collect()
}

/// Lets everything else on the computer go first.
pub fn work_quietly() {
    // For Linux every thread is a process of its own here.
    unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 10) };
}

pub fn twin_of(_: &Path, data: &Metadata) -> Option<Twin> {
    (data.nlink() > 1).then_some(Twin { file: data.ino(), names: data.nlink() as u32 })
}

// ---- trash ---------------------------------------------------------------------------------

/// Every drive has a trash of its own, next to the one in the home folder.
fn trashes() -> Vec<PathBuf> {
    let mut folders = vec![linux::data_home().join("Trash")];
    folders.extend(drives().into_iter().map(|drive| drive.root.join(format!(".Trash-{}", me()))));
    folders
}

pub fn bin_contents() -> Amount {
    let nobody_cancels = AtomicBool::new(false);
    let mut amount = Amount::default();
    for folder in trashes().into_iter().map(|trash| trash.join("files")) {
        // Somebody who looks into the trash counts what they have thrown away, not the files inside of it.
        amount.files += fs::read_dir(&folder).map_or(0, |list| list.count() as u64);
        amount.bytes += walk(&folder, &nobody_cancels).iter().map(|file| file.size).sum::<u64>();
    }
    amount
}

pub fn empty_bin() -> Result<()> {
    output(quiet("gio").args(["trash", "--empty"])).map(drop)
}

/// Moves something to the trash.
pub fn recycle(path: &Path) -> Result<bool> {
    if let Some(reason) = why_protected(path) {
        return Err(Error::new(reason));
    }
    output(quiet("gio").arg("trash").arg("--").arg(path))
        .map_err(|_| Error::new(t!("Could not be moved to the trash; it may be in use or on a drive without one")))?;
    Ok(true)
}

/// The place itself, without `..` and without folders that lead somewhere else.
fn real(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    match (path.parent().and_then(|parent| parent.canonicalize().ok()), path.file_name()) {
        (Some(parent), Some(name)) => parent.join(name),
        _ => path.canonicalize().unwrap_or(path),
    }
}

/// Why deleting this would break the system or an installed program. `None`: it may be deleted.
pub fn why_protected(path: &Path) -> Option<String> {
    let (path, home) = (real(path), linux::home());
    let home = home.canonicalize().unwrap_or(home);
    if path == Path::new("/") || mounts().iter().any(|mount| mount.place == path) {
        return Some(t!("This is the drive itself"));
    }
    if home.starts_with(&path) {
        return Some(t!("Your user folder is inside this"));
    }
    if ["/usr", "/opt", "/snap", "/var/lib/flatpak", "/var/lib/snapd"].iter().any(|folder| path.starts_with(folder)) {
        return Some(t!("An installed program; remove it on the Installed programs page"));
    }
    // Everything that comes with a drive that was plugged in is the user's, the rest outside of the home folder isn't.
    let plugged_in = ["/media", "/mnt", "/run/media"].iter().any(|folder| path.starts_with(folder));
    if !path.starts_with(&home) && !plugged_in {
        let owner = path.symlink_metadata().map(|data| data.uid());
        return Some(if path.starts_with("/home") && owner.is_ok_and(|owner| owner != me()) {
            t!("This belongs to somebody else")
        } else {
            t!("Files of the system itself")
        });
    }
    main_folders(&home).contains(&path).then(|| t!("One of the main folders programs use"))
}

fn main_folders(home: &Path) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = [
        ".config",
        ".local",
        ".local/share",
        ".local/state",
        ".local/bin",
        ".cache",
        ".ssh",
        ".gnupg",
        ".var",
        ".var/app",
        "snap",
        ".mozilla",
        ".bashrc",
        ".profile",
    ]
    .iter()
    .map(|name| home.join(name))
    .collect();
    // `XDG_DOCUMENTS_DIR="$HOME/Belgeler"`
    let names = fs::read_to_string(linux::config_home().join("user-dirs.dirs")).unwrap_or_default();
    folders.extend(
        names.lines().filter_map(|line| line.split_once("=\"$HOME/")).map(|(_, name)| home.join(name.trim_end_matches('"'))),
    );
    folders
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_drives_count() {
        let text = "24 1 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw\n\
                    25 24 0:22 / /proc rw - proc proc rw\n\
                    90 24 7:1 / /snap/core/1 ro - squashfs /dev/loop1 ro\n\
                    91 24 8:17 / /media/me/My\\040stick rw - vfat /dev/sdb1 rw\n\
                    92 24 0:40 /@home /home rw - btrfs /dev/sda3 rw\n";
        let mounts = parse_mounts(text);
        let places: Vec<&str> = mounts.iter().filter_map(|mount| mount.place.to_str()).collect();
        assert_eq!(places, ["/", "/media/me/My stick", "/home"]);
        assert_eq!(mounts[2].part, "/@home");
    }

    #[test]
    fn the_system_is_protected() {
        for path in ["/", "/usr/bin/env", "/etc/passwd", "/var/log", "/home", "/tmp/x"] {
            assert!(why_protected(Path::new(path)).is_some(), "{path}");
        }
        let home = linux::home();
        assert!(why_protected(&home).is_some() && why_protected(&home.join(".config")).is_some());
        assert!(why_protected(&home.join("../../usr/bin/env")).is_some() && why_protected(&home.join("..")).is_some());
        assert_eq!(why_protected(&home.join("Downloads/old.iso")), None);
        assert_eq!(why_protected(&home.join(".config/some-program")), None);
    }
}
