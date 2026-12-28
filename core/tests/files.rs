//! Cleanup and folder sizes, in folders made for it. The cleanup test points %TEMP% to its own folder, which counts
//! for the whole process, so these tests are a program of their own.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::fs::{self, File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime};

use everyswitch_core::disk::{self, Amount};
use everyswitch_core::win;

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

fn junction(link: &Path, target: &Path) {
    let made = win::hidden("cmd").args(["/c", "mklink", "/J"]).arg(link).arg(target).output().unwrap();
    assert!(made.status.success() && fs::symlink_metadata(link).unwrap().is_symlink());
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

#[test]
fn folder_sizes() {
    let root = common::own_data_folder().join("sizes");
    let sized = |path: &str, bytes: u64| {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        File::create(path).unwrap().set_len(bytes).unwrap();
    };
    sized(r"a\b\big.bin", 20 << 20);
    sized(r"a\medium.bin", 6 << 20);
    sized("small.bin", 1000);
    junction(&root.join(r"a\loop"), &root);

    let heard = Mutex::new(0);
    let mut tree = disk::analyze(&root, &AtomicBool::new(false), &|_, _| *heard.lock().unwrap() += 1).unwrap();
    let (top, items) = tree.list(&root).unwrap();
    assert_eq!((top.size, top.files), ((26 << 20) + 1000, 3));
    assert_eq!(items.len(), 1);
    assert_eq!((items[0].name.as_str(), items[0].size, items[0].folder), ("a", 26 << 20, true));
    let (_, inside) = tree.list(&root.join("a")).unwrap();
    assert_eq!(inside.iter().map(|i| (i.name.as_str(), i.folder)).collect::<Vec<_>>(), [("b", true), ("medium.bin", false)]);
    assert!(tree.list(&root.join("a").join("no such")).is_none());

    tree.remove(&root.join("a").join("b"));
    let (top, items) = tree.list(&root).unwrap();
    assert_eq!((top.size, top.files, items[0].size), ((6 << 20) + 1000, 2, 6 << 20));
    assert_eq!(tree.list(&root.join("a")).unwrap().1.len(), 1);
    assert_eq!(disk::analyze(&root, &AtomicBool::new(true), &|_, _| {}).err().map(|e| e.code), Some(1223));
}

/// Several names for one file: its space is taken once, and deleting one of the names makes no room.
#[test]
fn hard_links_count_once() {
    const MB: u64 = 1 << 20;
    let root = common::own_data_folder().join("links");
    for folder in ["a", "b", "c"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    File::create(root.join(r"a\one.bin")).unwrap().set_len(10 * MB).unwrap();
    File::create(root.join(r"a\own.bin")).unwrap().set_len(6 * MB).unwrap();
    fs::hard_link(root.join(r"a\one.bin"), root.join(r"b\two.bin")).unwrap();
    fs::hard_link(root.join(r"a\one.bin"), root.join(r"b\three.bin")).unwrap();
    File::create(root.join(r"c\other.bin")).unwrap().set_len(7 * MB).unwrap();

    let mut tree = disk::analyze(&root, &AtomicBool::new(false), &|_, _| {}).unwrap();
    let sizes = |tree: &disk::Tree| {
        let (top, items) = tree.list(&root).unwrap();
        let items: Vec<(String, u64, u64)> = items.into_iter().map(|i| (i.name, i.size / MB, i.shared / MB)).collect();
        ((top.size / MB, top.shared / MB, top.files), items)
    };
    let item = |name: &str, size, shared| (name.to_owned(), size, shared);
    assert_eq!(sizes(&tree), ((23, 0, 5), vec![item("a", 16, 10), item("b", 10, 10), item("c", 7, 0)]));
    // Without the folder that has two of the three names, the last one is an ordinary file.
    tree.remove(&root.join("b"));
    assert_eq!(sizes(&tree), ((23, 0, 3), vec![item("a", 16, 0), item("c", 7, 0)]));
    tree.remove(&root.join(r"a\one.bin"));
    assert_eq!(sizes(&tree), ((13, 0, 2), vec![item("c", 7, 0), item("a", 6, 0)]));
}

#[test]
fn protected_places() {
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

/// Uses the real Recycle Bin of the user for one tiny file.
#[test]
#[ignore = "puts a file into the Recycle Bin"]
fn recycle_a_file() {
    let file = common::own_data_folder().join("Everyswitch test file.txt");
    fs::write(&file, "test").unwrap();
    assert!(disk::recycle(&file).unwrap());
    assert!(!file.exists());
}
