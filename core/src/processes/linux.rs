//! The kernel shows every process as a folder in `/proc`.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::{Priority, Process, file_id};
use crate::linux::{self, entries};
use crate::{Error, Result, error, files, t, time};

/// Ending one of these means a stopped computer or losing the session.
const UNTOUCHABLE: &[&str] = &[
    "systemd",
    "init",
    "runit",
    "elogind",
    "seatd",
    "systemd-logind",
    "systemd-journald",
    "systemd-udevd",
    "dbus-daemon",
    "dbus-broker",
    "dbus-broker-launch",
    "Xorg",
    "Xwayland",
    "gnome-shell",
    "gnome-session-binary",
    "gnome-session-ctl",
    "gnome-session-service",
    "kwin_wayland",
    "kwin_x11",
    "startplasma-wayland",
    "startplasma-x11",
    "ksmserver",
    "cinnamon",
    "cinnamon-session-binary",
    // The other desktops, and what manages the windows where there is no desktop.
    "awesome",
    "blackbox",
    "bspwm",
    "budgie-wm",
    "compiz",
    "cosmic-comp",
    "cosmic-session",
    "dwm",
    "enlightenment",
    "fluxbox",
    "gala",
    "herbstluftwm",
    "Hyprland",
    "i3",
    "icewm",
    "icewm-session",
    "jwm",
    "labwc",
    "lxqt-session",
    "lxsession",
    "marco",
    "mate-session",
    "metacity",
    "muffin",
    "mutter",
    "niri",
    "openbox",
    "qtile",
    "river",
    "spectrwm",
    "sway",
    "wayfire",
    "weston",
    "wmaker",
    "xfce4-session",
    "xfwm4",
    "xinit",
    "xmonad",
    "startx",
    // The programs one signs in with.
    "gdm3",
    "gdm-session-worker",
    "greetd",
    "lightdm",
    "lxdm",
    "ly",
    "sddm",
    "sddm-helper",
    "xdm",
    "polkitd",
    "NetworkManager",
];

type ProcessId = (u32, i64);

#[derive(Default)]
struct Sampler {
    /// Processor time and disk bytes of the last look.
    before: HashMap<ProcessId, (u64, u64)>,
    looked: Option<Instant>,
    paths: HashMap<ProcessId, Option<String>>,
}

static SAMPLER: LazyLock<Mutex<Sampler>> = LazyLock::new(Mutex::default);
static PROCESSORS: LazyLock<f64> = LazyLock::new(|| unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) }.max(1) as f64);
static TICKS: LazyLock<f64> = LazyLock::new(|| unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as f64);
/// When the kernel was started. Processes count from there.
static BOOT: LazyLock<i64> = LazyLock::new(|| {
    let uptime =
        linux::line("/proc/uptime").and_then(|text| text.split(' ').next()?.parse::<f64>().ok()).unwrap_or_default();
    time::now_ms() - (uptime * 1000.0) as i64
});

/// When the kernel was started, in milliseconds since 1970.
pub fn boot() -> i64 {
    *BOOT
}

fn folder(pid: u32) -> PathBuf {
    PathBuf::from(format!("/proc/{pid}"))
}

/// What `/proc/<pid>/stat` says.
struct Stat {
    name: String,
    state: char,
    parent: u32,
    session: u32,
    busy: u64,
    started: i64,
}

fn stat(pid: u32) -> Option<Stat> {
    let text = fs::read_to_string(folder(pid).join("stat")).ok()?;
    parse_stat(&text)
}

fn parse_stat(text: &str) -> Option<Stat> {
    // The name is in brackets and may contain spaces and brackets itself.
    let (start, end) = (text.find('(')?, text.rfind(')')?);
    let fields: Vec<&str> = text[end + 1..].split_whitespace().collect();
    let number = |i: usize| fields.get(i).and_then(|field| field.parse::<u64>().ok()).unwrap_or(0);
    Some(Stat {
        name: text[start + 1..end].to_owned(),
        state: fields.first()?.chars().next()?,
        parent: number(1) as u32,
        session: number(3) as u32,
        busy: number(11) + number(12),
        started: *BOOT + (number(19) as f64 / *TICKS * 1000.0) as i64,
    })
}

/// All processes. Processor and disk use are measured since the last call.
pub fn list() -> Result<Vec<Process>> {
    let mut sampler = SAMPLER.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Instant::now();
    let seconds = sampler.looked.map_or(0.0, |before| (now - before).as_secs_f64());
    let (mut processes, mut fresh) = (Vec::with_capacity(320), HashMap::with_capacity(320));
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(1) as u64;
    for entry in fs::read_dir("/proc")?.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok()) else { continue };
        // It may have ended since the folder was listed.
        let Some(stat) = stat(pid) else { continue };
        let id = (pid, stat.started);
        let pages = fs::read_to_string(entry.path().join("statm")).unwrap_or_default();
        let pages: Vec<u64> = pages.split(' ').filter_map(|n| n.trim().parse().ok()).collect();
        let bytes = disk_bytes(pid);
        let (cpu, disk) = match sampler.before.get(&id) {
            Some(before) if seconds > 0.05 => (
                (stat.busy.saturating_sub(before.0) as f64 / *TICKS / seconds / *PROCESSORS * 100.0).clamp(0.0, 100.0),
                bytes.saturating_sub(before.1) as f64 / seconds,
            ),
            _ => (0.0, 0.0),
        };
        fresh.insert(id, (stat.busy, bytes));
        let path = sampler.paths.entry(id).or_insert_with(|| path_of(pid)).clone();
        let kernel = pid == 2 || stat.parent == 2;
        let name = name_of(path.as_deref(), stat.name);
        processes.push(Process {
            pid,
            parent: stat.parent,
            session: stat.session,
            critical: kernel || is_untouchable(&name),
            // All threads of the kernel are one program.
            name: if kernel { "Linux".to_owned() } else { name },
            path,
            started: stat.started,
            // Without what it shares with others.
            memory: pages.get(1).unwrap_or(&0).saturating_sub(*pages.get(2).unwrap_or(&0)) * page,
            cpu,
            disk,
            suspended: matches!(stat.state, 'T' | 't'),
        });
    }
    sampler.paths.retain(|id, _| fresh.contains_key(id));
    sampler.before = fresh;
    sampler.looked = Some(now);
    Ok(processes)
}

/// The kernel cuts names off after 15 letters, so the name of the file is the better one.
fn name_of(path: Option<&str>, short: String) -> String {
    path.map_or(short, |path| {
        Path::new(path).file_name().map_or_else(|| path.to_owned(), |name| name.to_string_lossy().into_owned())
    })
}

/// The files of everything that runs, by their ids.
pub fn names() -> HashSet<String> {
    let pids = fs::read_dir("/proc").into_iter().flatten().flatten();
    pids.filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
        .filter_map(|pid| Some(file_id(&name_of(path_of(pid).as_deref(), linux::line(folder(pid).join("comm"))?))))
        .collect()
}

/// Bytes read from and written to disks. Of other users' processes this is secret.
fn disk_bytes(pid: u32) -> u64 {
    let text = fs::read_to_string(folder(pid).join("io")).unwrap_or_default();
    text.lines()
        .filter_map(|line| line.strip_prefix("read_bytes: ").or_else(|| line.strip_prefix("write_bytes: ")))
        .filter_map(|n| n.parse::<u64>().ok())
        .sum()
}

fn is_untouchable(name: &str) -> bool {
    UNTOUCHABLE.contains(&name)
}

/// The program file. For a script that is the script, not Python.
pub fn path_of(pid: u32) -> Option<String> {
    let arguments = fs::read(folder(pid).join("cmdline")).unwrap_or_default();
    let arguments: Vec<String> = arguments
        .split(|&byte| byte == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8_lossy(part).into_owned())
        .collect();
    let link = fs::read_link(folder(pid).join("exe")).ok().map(|path| path.to_string_lossy().into_owned());
    // Of other users' processes the link is secret, but the command line isn't.
    let path = link.or_else(|| arguments.first().filter(|first| first.starts_with('/')).cloned())?;
    // An update has replaced the file since.
    let path = path.strip_suffix(" (deleted)").unwrap_or(&path).to_owned();
    if is_interpreter(&path) {
        let script = arguments
            .iter()
            .skip(1)
            .find(|part| !part.starts_with('-'))
            .filter(|script| script.starts_with('/') && Path::new(script).is_file());
        return Some(script.cloned().unwrap_or(path));
    }
    if !Path::new(&path).exists()
        && let Some(id) = flatpak(pid)
    {
        entries::remember(&path, id);
    }
    Some(path)
}

fn is_interpreter(path: &str) -> bool {
    let name = files::stem(path);
    ["python", "perl", "ruby", "node", "gjs", "bash", "dash", "sh"].iter().any(|kind| {
        name == *kind
            || name.strip_prefix(kind).is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit() || c == '-'))
    })
}

/// `…/app-flatpak-org.mozilla.firefox-2937.scope` is Firefox.
fn flatpak(pid: u32) -> Option<String> {
    let group = fs::read_to_string(folder(pid).join("cgroup")).ok()?;
    let scope = group.trim().rsplit('/').next()?.strip_suffix(".scope")?;
    Some(scope.strip_prefix("app-flatpak-")?.rsplit_once('-')?.0.replace(r"\x2d", "-"))
}

/// When the process was started, in milliseconds since 1970. `None` if there is no such process.
pub fn started(pid: u32) -> Option<i64> {
    // One that has ended stays in the list until its parent has noticed.
    stat(pid).filter(|stat| !matches!(stat.state, 'Z' | 'X')).map(|stat| stat.started)
}

/// Waits until a process has ended, but not longer than this.
pub fn wait_for_end(pid: u32, longest: Duration) {
    let (start, before) = (Instant::now(), started(pid));
    while before.is_some() && started(pid) == before && start.elapsed() < longest {
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn owner(pid: u32) -> Option<u32> {
    use std::os::unix::fs::MetadataExt;
    folder(pid).metadata().ok().map(|data| data.uid())
}

/// Runs for the computer or for the desktop itself, not because somebody has started it.
pub fn belongs_to_the_system(process: &Process) -> bool {
    let path = process.path.as_deref().unwrap_or_default();
    let helper = || {
        ["/usr/lib/systemd/", "/usr/libexec/"].iter().any(|folder| path.starts_with(folder))
            && !entries::of_program(path).is_some_and(|entry| entry.listed)
    };
    process.critical || path.is_empty() || owner(process.pid).is_none_or(|uid| uid != unsafe { libc::getuid() }) || helper()
}

fn signal(pid: u32, signal: i32) -> Result<()> {
    if unsafe { libc::kill(pid as i32, signal) } == 0 { Ok(()) } else { Err(std::io::Error::last_os_error().into()) }
}

fn is_critical(pid: u32) -> bool {
    pid <= 2
        || stat(pid).is_some_and(|stat| stat.parent == 2)
        || path_of(pid)
            .map(|path| files::stem(&path))
            .or_else(|| stat(pid).map(|stat| stat.name))
            .is_some_and(|name| is_untouchable(&name))
}

/// Ends a process. Fine if it is gone already.
pub fn terminate(pid: u32, started_at: i64) -> Result<()> {
    if is_critical(pid) {
        return Err(Error::new(t!("Your system needs this; ending it would crash the computer or sign you out")));
    }
    // The pid may belong to another program by now.
    let is_it = || started(pid).is_some_and(|now| (now - started_at).abs() <= 2000);
    if !is_it() {
        return Ok(());
    }
    // First the way that lets it tidy up, then the hard one.
    signal(pid, libc::SIGTERM)?;
    // A frozen process only hears it when it goes on.
    let _ = signal(pid, libc::SIGCONT);
    wait_for_end(pid, Duration::from_secs(3));
    if is_it() {
        signal(pid, libc::SIGKILL)?;
        wait_for_end(pid, Duration::from_secs(2));
    }
    Ok(())
}

/// A frozen program stays in memory but uses no processor time.
pub fn set_suspended(pid: u32, suspend: bool) -> Result<()> {
    if pid == std::process::id() {
        return Err(Error::new(t!("Everyswitch cannot freeze itself")));
    }
    if suspend && is_critical(pid) {
        return Err(Error::new(t!("Your system needs this and it cannot be frozen")));
    }
    signal(pid, if suspend { libc::SIGSTOP } else { libc::SIGCONT })
}

impl Priority {
    /// How nice a process is to the others. Only an administrator may go below zero.
    const ALL: [(Self, i32); 5] =
        [(Self::Low, 19), (Self::BelowNormal, 10), (Self::Normal, 0), (Self::AboveNormal, -5), (Self::High, -10)];
}

pub fn priority(pid: u32) -> Option<Priority> {
    started(pid)?;
    let nice = unsafe { libc::getpriority(libc::PRIO_PROCESS, pid) };
    Priority::ALL.iter().min_by_key(|(_, value)| (value - nice).abs()).map(|(priority, _)| *priority)
}

pub fn set_priority(pid: u32, priority: Priority) -> Result<()> {
    let nice = Priority::ALL.iter().find(|(p, _)| *p == priority).map_or(0, |(_, nice)| *nice);
    // Every thread has a value of its own.
    let threads = fs::read_dir(folder(pid).join("task")).map_err(|_| Error::system(error::NOT_FOUND))?;
    for thread in threads.flatten().filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok()) {
        if unsafe { libc::setpriority(libc::PRIO_PROCESS, thread, nice) } != 0 {
            return Err(Error::new(t!("Linux only lets an administrator raise the priority again")));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_with_brackets() {
        let stat = parse_stat("4242 (a (b) c) T 1 4242 4241 0 -1 4194304 1 0 0 0 150 50 0 0 20 0 1 0 1000 1 2 3").unwrap();
        assert_eq!((stat.name.as_str(), stat.state, stat.parent, stat.session, stat.busy), ("a (b) c", 'T', 1, 4241, 200));
        assert_eq!(stat.started, *BOOT + (1000.0 / *TICKS * 1000.0) as i64);
    }

    #[test]
    fn interpreters() {
        assert!(
            is_interpreter("/usr/bin/python3.12") && is_interpreter("/usr/bin/gjs-console") && is_interpreter("/bin/sh")
        );
        assert!(!is_interpreter("/usr/bin/shotwell") && !is_interpreter("/usr/bin/nodeeditor"));
    }
}
