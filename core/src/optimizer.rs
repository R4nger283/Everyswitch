//! Looks for what slows this computer down. Every line is about something that was measured here, and it also says
//! what is fine. What can be done about it is an ordinary change, or a look at another page.

#[cfg_attr(windows, path = "optimizer/windows.rs")]
#[cfg_attr(target_os = "linux", path = "optimizer/linux.rs")]
mod system;

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use serde::Serialize;

use crate::display::{self, Mode};
use crate::{disk, metrics, power, processes, startup, t, text, time, tweaks};

const GB: u64 = 1024 * 1024 * 1024;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub name: String,
    /// What was found.
    pub detail: String,
    pub good: bool,
    pub remedy: Option<Remedy>,
}

/// What helps.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Remedy {
    Tweak {
        id: &'static str,
        value: u32,
    },
    Plan {
        id: String,
        name: String,
    },
    /// The user has to say whether the picture is still there.
    Mode {
        device: String,
        mode: Mode,
        asks_itself: bool,
    },
    /// Where the user has to choose.
    Page {
        page: &'static str,
    },
}

fn finding(name: String, detail: String, good: bool, remedy: Remedy) -> Finding {
    Finding { name, detail, good, remedy: (!good).then_some(remedy) }
}

/// Takes a second or two: it counts files and watches the processor.
pub fn check() -> Vec<Finding> {
    let (mut found, files, now) = std::thread::scope(|scope| {
        let files = scope.spawn(temporary_files);
        let now = scope.spawn(right_now);
        let mut found = refresh_rates();
        found.extend(system::hardware());
        found.extend(system_drive());
        found.extend(power_plan());
        found.extend(settings());
        found.push(startup_programs());
        found.extend(system::bloat());
        (found, files.join().unwrap_or_default(), now.join().unwrap_or_default())
    });
    found.extend(files);
    found.extend(room());
    found.push(last_restart());
    found.extend(now);
    found
}

fn refresh_rates() -> Vec<Finding> {
    let monitors = display::monitors().unwrap_or_default();
    let check = |monitor: &display::Monitor| {
        let now = monitor.current;
        let same_size = monitor.modes.iter().filter(|mode| (mode.width, mode.height) == (now.width, now.height));
        let best = *same_size.max_by_key(|mode| mode.hz)?;
        // The picture of a virtual machine has no rate.
        if now.hz < 20 {
            return None;
        }
        // 59 and 60 are the same rate, once cut off and once rounded.
        let good = best.hz <= now.hz + 1;
        let detail = if good {
            t!("{0}: {1} Hz, the most it can do", monitor.name, now.hz)
        } else {
            t!("{0}: {1} Hz now, {2} Hz are possible", monitor.name, now.hz, best.hz)
        };
        let remedy = Remedy::Mode { device: monitor.device.clone(), mode: best, asks_itself: monitor.asks_itself };
        Some(finding(t!("Refresh rate"), detail, good, remedy))
    };
    monitors.iter().filter_map(check).collect()
}

fn system_drive() -> Option<Finding> {
    let is_slow = disk::is_hard_disk(&system::root())?;
    let detail = if is_slow { t!("A hard disk. An SSD instead would make the largest difference") } else { t!("An SSD") };
    Some(Finding { name: t!("System drive"), detail, good: !is_slow, remedy: None })
}

fn power_plan() -> Option<Finding> {
    let plans = power::plans().ok()?;
    let active = plans.iter().find(|plan| plan.active)?;
    let balanced = plans.iter().find(|plan| plan.id == power::BALANCED)?;
    let good = active.id != power::SAVER || !power::is_plugged_in();
    let detail = if good {
        active.name.clone()
    } else {
        t!("{0}. It slows the processor down, although the computer is plugged in", active.name)
    };
    let remedy = Remedy::Plan { id: balanced.id.clone(), name: balanced.name.clone() };
    Some(finding(t!("Power plan"), detail, good, remedy))
}

/// Switches that cost something. Effects only matter where there is little to spare.
fn settings() -> Vec<Finding> {
    const SMALL: u64 = 8 * GB + GB / 2;
    let is_small = metrics::memory().1 < SMALL;
    let wanted = [("gameMode", 1, false), ("gameRecording", 0, false), ("transparency", 0, true), ("animations", 0, true)];
    let check = |(id, value, for_small): (&'static str, u32, bool)| {
        let tweak = tweaks::find(id).filter(|_| is_small || !for_small)?;
        let now = tweak.read()?;
        Some(finding(tweak.title(now), tweak.description, now == value, Remedy::Tweak { id, value }))
    };
    wanted.into_iter().filter_map(check).collect()
}

fn startup_programs() -> Finding {
    const MANY: usize = 8;
    let programs = startup::list();
    let on = programs.iter().filter(|program| program.enabled).count();
    let detail = t!("Start by themselves: {0} of {1}", on, programs.len());
    finding(t!("Startup"), detail, on <= MANY, Remedy::Page { page: "startup" })
}

fn temporary_files() -> Option<Finding> {
    let kinds = disk::kinds().into_iter().filter(|kind| kind.recommended);
    let sizes = kinds.filter_map(|kind| disk::measure(kind.id, &AtomicBool::new(false)).ok());
    let bytes = sizes.map(|amount| amount.bytes).sum();
    let detail = t!("{0} can be cleaned up", text::size(bytes));
    Some(finding(t!("Temporary files"), detail, bytes < GB, Remedy::Page { page: "disk" }))
}

/// The drive with the system on it. A full one with games on it slows nothing down.
fn room() -> Option<Finding> {
    let drives = disk::drives();
    let drive = drives.into_iter().find(|drive| drive.root == system::root())?;
    let good = drive.free > 15 * GB || drive.free > drive.total / 5;
    let detail = t!("{0} free of {1}", text::size(drive.free), text::size(drive.total));
    Some(finding(t!("Room on {0}", drive.id), detail, good, Remedy::Page { page: "disk" }))
}

fn last_restart() -> Finding {
    const WEEK: u64 = 7 * 24 * 3600;
    let seconds = (time::now_ms() - power::last_boot()).max(0) as u64 / 1000;
    let (good, ago) = (seconds < WEEK, text::duration(seconds));
    let detail =
        if good { t!("{0} ago", ago) } else { t!("{0} ago. Restarting frees what programs forgot to give back", ago) };
    finding(t!("Last restart"), detail, good, Remedy::Page { page: "power" })
}

/// What the memory and the processor are doing at this moment.
fn right_now() -> Vec<Finding> {
    const FULL: u64 = 85;
    const BUSY: f64 = 25.0;
    // The use of the processor is counted between two looks.
    let first = processes::programs();
    std::thread::sleep(Duration::from_secs(1));
    let Some(programs) = first.and_then(|_| processes::programs()).ok() else { return Vec::new() };
    let to_programs = || Remedy::Page { page: "programs" };
    let mut found = Vec::new();

    let (used, total) = metrics::memory();
    if let Some(share) = (used * 100).checked_div(total) {
        let good = share < FULL;
        let largest = programs.iter().max_by_key(|program| program.memory);
        let detail = match largest {
            Some(largest) if !good => {
                t!("{0} of {1} in use, the most by {2}", text::size(used), text::size(total), largest.name)
            }
            _ => t!("{0} of {1} in use", text::size(used), text::size(total)),
        };
        found.push(finding(t!("Memory"), detail, good, to_programs()));
    }
    // Everyswitch itself is busy with these questions.
    let own = std::env::current_exe().map(|path| path.to_string_lossy().into_owned()).unwrap_or_default();
    let others = programs.iter().filter(|program| program.path.as_deref() != Some(own.as_str()) && !program.critical);
    if let Some(busiest) = others.max_by(|a, b| a.cpu.total_cmp(&b.cpu)) {
        let share = busiest.cpu.round().clamp(0.0, 100.0) as u32;
        let detail = t!("Busiest right now: {0}, {1}%", busiest.name, share);
        found.push(finding(t!("Processor"), detail, busiest.cpu < BUSY, to_programs()));
    }
    found
}
