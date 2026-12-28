//! Cleanup and folder sizes, in folders made for it. The cleanup test of Windows points %TEMP% to its own folder, which
//! counts for the whole process, so these tests are a program of their own.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use everyswitch_core::disk;

/// A folder that leads to another one.
#[cfg(target_os = "linux")]
fn junction(link: &Path, target: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}

#[cfg(windows)]
fn junction(link: &Path, target: &Path) {
    // mklink takes a / for an option.
    let [link, target] = [link, target].map(|path| path.components().collect::<std::path::PathBuf>());
    let made = everyswitch_core::win::hidden("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(target).output().unwrap();
    assert!(made.status.success() && fs::symlink_metadata(link).unwrap().is_symlink());
}

#[cfg(windows)]
mod cleanup {
    use std::fs::{self, OpenOptions};
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::Path;
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, SystemTime};

    use everyswitch_core::disk::{self, Amount};

    use crate::{common, junction};

    fn write(path: &Path, size: usize, old: bool) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![0u8; size]).unwrap();
        if old {
            make_old(path, true);
        }
    }

    fn make_old(path: &Path, created_too: bool) {
        const FOLDERS_TOO: u32 = 0x0200_0000;
        let old = SystemTime::now() - Duration::from_secs(60 * 24 * 3600);
        let file = OpenOptions::new().access_mode(0x100).custom_flags(FOLDERS_TOO).open(path).unwrap();
        let mut times = fs::FileTimes::new().set_modified(old);
        if created_too {
            times = std::os::windows::fs::FileTimesExt::set_created(times, old);
        }
        file.set_times(times).unwrap();
    }

    #[test]
    fn cleanup_takes_only_old_files() {
        let folder = common::own_data_folder().join("cleanup");
        let (temp, outside) = (folder.join("temp"), folder.join("outside"));
        write(&temp.join(r"old\a.tmp"), 1000, true);
        write(&temp.join(r"old\inside\readonly.tmp"), 500, true);
        let mut readonly = fs::metadata(temp.join(r"old\inside\readonly.tmp")).unwrap().permissions();
        readonly.set_readonly(true);
        fs::set_permissions(temp.join(r"old\inside\readonly.tmp"), readonly).unwrap();
        write(&temp.join(r"mixed\new.tmp"), 10, false);
        write(&temp.join(r"mixed\old.tmp"), 20, true);
        // Unpacked a moment ago, but with its original date.
        write(&temp.join("unpacked.tmp"), 40, false);
        make_old(&temp.join("unpacked.tmp"), false);
        write(&outside.join("important.txt"), 77, true);
        junction(&temp.join(r"old\link"), &outside);
        write(&temp.join(r"old\in-use.tmp"), 30, true);
        for old in [r"old\inside", "old", "mixed"] {
            make_old(&temp.join(old), true);
        }
        const SHARE_READ: u32 = 1;
        let in_use = OpenOptions::new().read(true).share_mode(SHARE_READ).open(temp.join(r"old\in-use.tmp")).unwrap();

        // Nothing else runs in this program at the same time that cares about %TEMP%.
        unsafe {
            std::env::set_var("TMP", &temp);
            std::env::set_var("TEMP", &temp);
        }
        assert_eq!(std::env::temp_dir().canonicalize().unwrap(), temp.canonicalize().unwrap());
        let go_on = AtomicBool::new(false);
        assert_eq!(disk::measure("temp", &AtomicBool::new(true)).unwrap_err().code, everyswitch_core::error::CANCELLED);
        assert_eq!(disk::measure("temp", &go_on).unwrap(), Amount { bytes: 1550, files: 4 });
        assert_eq!(disk::clean("temp", &go_on).unwrap(), Amount { bytes: 1520, files: 3 });
        drop(in_use);

        assert!(temp.join(r"mixed\new.tmp").exists() && !temp.join(r"mixed\old.tmp").exists());
        assert!(temp.join("unpacked.tmp").exists());
        assert!(temp.join(r"old\in-use.tmp").exists());
        assert!(!temp.join(r"old\inside").exists(), "the empty folder stayed");
        assert!(outside.join("important.txt").exists(), "went through the junction");
        assert_eq!(disk::measure("temp", &go_on).unwrap(), Amount { bytes: 30, files: 1 });
    }
}

/// A file with something in it: without that it would take up no room on Linux.
fn fill(path: &Path, bytes: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![1; bytes]).unwrap();
}

#[test]
fn folder_sizes() {
    let root = common::own_data_folder().join("sizes");
    fill(&root.join("a/b/big.bin"), 20 << 20);
    fill(&root.join("a/medium.bin"), 6 << 20);
    // One block on every disk we know.
    fill(&root.join("small.bin"), 4096);
    junction(&root.join("a/loop"), &root);

    let heard = Mutex::new(0);
    let mut tree = disk::analyze(&root, &AtomicBool::new(false), &|_, _| *heard.lock().unwrap() += 1).unwrap();
    let (top, items) = tree.list(&root).unwrap();
    assert_eq!((top.size, top.files), ((26 << 20) + 4096, 3));
    assert_eq!(items.len(), 1);
    assert_eq!((items[0].name.as_str(), items[0].size, items[0].folder), ("a", 26 << 20, true));
    let (_, inside) = tree.list(&root.join("a")).unwrap();
    assert_eq!(inside.iter().map(|i| (i.name.as_str(), i.folder)).collect::<Vec<_>>(), [("b", true), ("medium.bin", false)]);
    assert!(tree.list(&root.join("a").join("no such")).is_none());

    tree.remove(&root.join("a").join("b"));
    let (top, items) = tree.list(&root).unwrap();
    assert_eq!((top.size, top.files, items[0].size), ((6 << 20) + 4096, 2, 6 << 20));
    assert_eq!(tree.list(&root.join("a")).unwrap().1.len(), 1);
    assert_eq!(
        disk::analyze(&root, &AtomicBool::new(true), &|_, _| {}).err().map(|e| e.code),
        Some(everyswitch_core::error::CANCELLED)
    );
}

/// Several names for one file: its space is taken once, and deleting one of the names makes no room.
#[test]
fn hard_links_count_once() {
    const MB: usize = 1 << 20;
    let root = common::own_data_folder().join("links");
    fill(&root.join("a/one.bin"), 10 * MB);
    fill(&root.join("a/own.bin"), 6 * MB);
    fill(&root.join("c/other.bin"), 7 * MB);
    fs::create_dir_all(root.join("b")).unwrap();
    fs::hard_link(root.join("a/one.bin"), root.join("b/two.bin")).unwrap();
    fs::hard_link(root.join("a/one.bin"), root.join("b/three.bin")).unwrap();

    let mut tree = disk::analyze(&root, &AtomicBool::new(false), &|_, _| {}).unwrap();
    let sizes = |tree: &disk::Tree| {
        let (top, items) = tree.list(&root).unwrap();
        let mb = |bytes: u64| bytes / MB as u64;
        let items: Vec<(String, u64, u64)> = items.into_iter().map(|i| (i.name, mb(i.size), mb(i.shared))).collect();
        ((mb(top.size), mb(top.shared), top.files), items)
    };
    let item = |name: &str, size, shared| (name.to_owned(), size, shared);
    assert_eq!(sizes(&tree), ((23, 0, 5), vec![item("a", 16, 10), item("b", 10, 10), item("c", 7, 0)]));
    // Without the folder that has two of the three names, the last one is an ordinary file.
    tree.remove(&root.join("b"));
    assert_eq!(sizes(&tree), ((23, 0, 3), vec![item("a", 16, 0), item("c", 7, 0)]));
    tree.remove(&root.join("a/one.bin"));
    assert_eq!(sizes(&tree), ((13, 0, 2), vec![item("c", 7, 0), item("a", 6, 0)]));
}

#[cfg(windows)]
#[test]
fn protected_places() {
    use everyswitch_core::win;
    let home = win::folder(&windows::Win32::UI::Shell::FOLDERID_Profile);
    let home = home.to_string_lossy();
    let under_home = |path: &str| format!("{home}{path}");
    let protected = [
        r"C:\".to_owned(),
        r"C:\Windows".to_owned(),
        r"C:\Windows\Temp\x".to_owned(),
        r"c:\windows\system32".to_owned(),
        r"C:\Windows\..\Windows\System32".to_owned(),
        r"C:\Program Files\Git".to_owned(),
        r"C:\Program Files (x86)".to_owned(),
        r"C:\ProgramData\x".to_owned(),
        r"C:\pagefile.sys".to_owned(),
        r"C:\$Recycle.Bin\S-1".to_owned(),
        r"C:\Users".to_owned(),
        under_home(""),
        under_home(r"\AppData"),
        under_home(r"\AppData\Local"),
        under_home(r"\NTUSER.DAT"),
        win::folder(&windows::Win32::UI::Shell::FOLDERID_Desktop).to_string_lossy().into_owned(),
        win::folder(&windows::Win32::UI::Shell::FOLDERID_Documents).to_string_lossy().into_owned(),
    ];
    for path in &protected {
        assert!(disk::why_protected(Path::new(path)).is_some(), "{path} may be deleted");
    }
    let free = [
        under_home(r"\Downloads\a.zip"),
        under_home(r"\AppData\Local\npm-cache"),
        under_home(r"\My project"),
        r"D:\Games".to_owned(),
        r"C:\WindowsOld".to_owned(),
        r"C:\Program Files Other".to_owned(),
    ];
    for path in &free {
        assert_eq!(disk::why_protected(Path::new(path)), None, "{path}");
    }
    assert!(disk::recycle(Path::new(r"C:\Windows")).is_err());
}

#[cfg(target_os = "linux")]
#[test]
fn protected_places() {
    let home = std::env::home_dir().unwrap();
    let home = home.to_str().unwrap();
    let under_home = |path: &str| format!("{home}{path}");
    let protected = [
        "/".to_owned(),
        "/usr/bin/true".to_owned(),
        "/etc/../usr/lib".to_owned(),
        "/var/lib/dpkg".to_owned(),
        "/boot/x".to_owned(),
        "/home".to_owned(),
        under_home(""),
        under_home("/.config"),
        under_home("/.local/share"),
    ];
    for path in &protected {
        assert!(disk::why_protected(Path::new(path)).is_some(), "{path} may be deleted");
    }
    let free =
        [under_home("/Downloads/a.zip"), under_home("/.cache/npm"), under_home("/My project"), "/mnt/games/old".to_owned()];
    for path in &free {
        assert_eq!(disk::why_protected(Path::new(path)), None, "{path}");
    }
    assert!(disk::recycle(Path::new("/usr")).is_err());
}

/// Uses the real trash of the user for one tiny file.
#[test]
#[ignore = "puts a file into the trash"]
fn recycle_a_file() {
    let file = common::own_data_folder().join("Everyswitch test file.txt");
    fs::write(&file, "test").unwrap();
    assert!(disk::recycle(&file).unwrap());
    assert!(!file.exists());
}
