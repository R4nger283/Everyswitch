//! Shutdown, sleep, the timer and the power plans.

#[cfg_attr(windows, path = "power/windows.rs")]
#[cfg_attr(target_os = "linux", path = "power/linux.rs")]
mod system;

use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::INVALID;
use crate::{Error, Result, elevation, processes, storage, t, time};

pub use system::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PowerAction {
    ShutDown,
    Restart,
    Sleep,
    Hibernate,
    Lock,
    SignOut,
}

impl PowerAction {
    const ALL: [(Self, &'static str); 6] = [
        (Self::ShutDown, "shut-down"),
        (Self::Restart, "restart"),
        (Self::Sleep, "sleep"),
        (Self::Hibernate, "hibernate"),
        (Self::Lock, "lock"),
        (Self::SignOut, "sign-out"),
    ];
}

#[derive(Clone, Debug, Serialize)]
pub struct Plan {
    pub id: String,
    pub name: String,
    pub active: bool,
}

// ---- timer ---------------------------------------------------------------------------------

pub const WAIT_FLAG: &str = "--wait";

const FILE: &str = "schedule.json";

const WEEK: u64 = 7 * 24 * 3600;

/// A scheduled action. It goes on even when the app is closed.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Schedule {
    pub action: Option<PowerAction>,
    /// Milliseconds since 1970.
    pub time: i64,
    booted: i64,
    waiter: u32,
    waiter_started: i64,
}

/// The scheduled action, if it is still going to happen.
pub fn scheduled() -> Option<Schedule> {
    let schedule: Schedule = storage::read(FILE);
    let restarted = (schedule.booted - last_boot()).abs() > 120_000;
    let waiting = schedule.waiter == 0 || processes::started(schedule.waiter) == Some(schedule.waiter_started);
    (schedule.action.is_some() && schedule.time > time::now_ms() && !restarted && waiting).then_some(schedule)
}

pub fn schedule(action: PowerAction, seconds: u64) -> Result<Schedule> {
    let seconds = seconds.max(10);
    if seconds > WEEK {
        return Err(Error::new(t!("At most 7 days ahead")));
    }
    cancel()?;
    let mut schedule = Schedule {
        action: Some(action),
        time: time::now_ms() + seconds as i64 * 1000,
        booted: last_boot(),
        ..Default::default()
    };
    // For the actions that the system has no countdown for, a small Everyswitch process waits for the time.
    if !count_down(action, seconds)? {
        schedule.waiter = start_waiter(&elevation::program()?, action, schedule.time)?;
        schedule.waiter_started = processes::started(schedule.waiter).unwrap_or_default();
    }
    storage::write(FILE, &schedule)?;
    Ok(schedule)
}

fn start_waiter(program: &Path, action: PowerAction, time: i64) -> Result<u32> {
    let name = PowerAction::ALL.iter().find(|(a, _)| *a == action).map_or("", |(_, name)| name);
    start_alone(program, &[WAIT_FLAG, name, &time.to_string()])
}

/// Says whether there was anything to cancel.
pub fn cancel() -> Result<bool> {
    let Some(schedule) = scheduled() else { return Ok(false) };
    if schedule.waiter == 0 {
        stop_countdown()?;
    } else {
        processes::terminate(schedule.waiter, schedule.waiter_started)?;
    }
    storage::write(FILE, &Schedule::default())?;
    Ok(true)
}

/// `--wait sleep 1767000000000`: does that one thing when the time comes. Returns the exit code.
pub fn wait_and_run(action: &str, time: &str) -> i32 {
    let action = PowerAction::ALL.iter().find(|(_, name)| *name == action);
    let (Some((action, _)), Ok(time)) = (action, time.parse::<i64>()) else { return INVALID };
    loop {
        let left = time - time::now_ms();
        if left <= 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(left.min(20_000) as u64));
    }
    // If the computer slept through the moment and woke up much later, don't put it to sleep again.
    if time::now_ms() - time > 120_000 {
        return 0;
    }
    run(*action).map_or_else(|error| error.code, |()| 0)
}
