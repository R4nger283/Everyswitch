//! logind shuts down and sleeps, the desktop signs out and turns the screen off.

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Mutex, PoisonError};

use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedValue, Value};

use super::{Plan, PowerAction};
use crate::linux::desktop::{Change, plasma, setting};
use crate::linux::{self, Desktop, ask, desktop, object, session_bus, system_bus};
use crate::{Error, Result, processes, t, time};

fn logind() -> Result<Proxy<'static>> {
    object(system_bus()?, "org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager")
}

/// Does it right now.
pub fn run(action: PowerAction) -> Result<()> {
    let ask = |method: &str| ask::<_, ()>(&logind()?, method, &(true,));
    match action {
        PowerAction::ShutDown => ask("PowerOff"),
        PowerAction::Restart => ask("Reboot"),
        PowerAction::Sleep => ask("Suspend"),
        PowerAction::Hibernate => ask("Hibernate"),
        PowerAction::Lock => lock(),
        PowerAction::SignOut => sign_out(),
    }
}

/// The session of the user, also when it is asked by a program that has outlived its window.
fn session() -> Result<Proxy<'static>> {
    object(system_bus()?, "org.freedesktop.login1", "/org/freedesktop/login1/session/auto", "org.freedesktop.login1.Session")
}

fn lock() -> Result<()> {
    if desktop() == Desktop::Cinnamon {
        object(session_bus()?, "org.cinnamon.ScreenSaver", "/org/cinnamon/ScreenSaver", "org.cinnamon.ScreenSaver")?
            .call_method("Lock", &("",))?;
        return Ok(());
    }
    session()?.call_method("Lock", &())?;
    Ok(())
}

fn sign_out() -> Result<()> {
    let bus = session_bus()?;
    let done = match desktop() {
        Desktop::Plasma => object(bus, "org.kde.Shutdown", "/Shutdown", "org.kde.Shutdown")
            .and_then(|shutdown| Ok(shutdown.call_method("logout", &())?)),
        // 1 is without the window that asks once more.
        _ => object(bus, "org.gnome.SessionManager", "/org/gnome/SessionManager", "org.gnome.SessionManager")
            .and_then(|manager| Ok(manager.call_method("Logout", &(1u32,))?)),
    };
    if done.is_err() {
        session()?.call_method("Terminate", &())?;
    }
    Ok(())
}

pub fn can_hibernate() -> bool {
    let answer = logind().and_then(|logind| Ok(logind.call::<_, _, String>("CanHibernate", &())?));
    answer.is_ok_and(|answer| matches!(answer.as_str(), "yes" | "challenge"))
}

/// Restarts into the BIOS/UEFI screen.
pub fn restart_to_firmware() -> Result<()> {
    let logind = logind()?;
    if logind.call::<_, _, String>("CanRebootToFirmwareSetup", &())? == "na" {
        return Err(Error::new(t!("This computer can't go to its BIOS by itself; press its key while it starts")));
    }
    ask::<_, ()>(&logind, "SetRebootToFirmwareSetup", &(true,))?;
    run(PowerAction::Restart)
}

/// When the computer was started, in milliseconds since 1970.
pub fn last_boot() -> i64 {
    processes::boot()
}

/// logind counts down to a shutdown, with or without Everyswitch. `false` if it can't for this action.
pub fn count_down(action: PowerAction, seconds: u64) -> Result<bool> {
    let kind = match action {
        PowerAction::ShutDown => "poweroff",
        PowerAction::Restart => "reboot",
        _ => return Ok(false),
    };
    let microseconds = (time::now_ms() as u64 + seconds * 1000) * 1000;
    ask::<_, ()>(&logind()?, "ScheduleShutdown", &(kind, microseconds))?;
    Ok(true)
}

pub fn stop_countdown() -> Result<()> {
    ask::<_, bool>(&logind()?, "CancelScheduledShutdown", &()).map(drop)
}

/// Starts a program that lives on after this one, and gives back its pid.
pub fn start_alone(program: &Path, arguments: &[&str]) -> Result<u32> {
    let mut command = linux::quiet("env");
    command.env_remove("LC_ALL").arg(program).args(arguments).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
    let mut child = command.spawn()?;
    let pid = child.id();
    std::thread::spawn(move || drop(child.wait()));
    Ok(pid)
}

// ---- keep awake ----------------------------------------------------------------------------

/// The desktop forgets our wish when the connection it came from is closed.
static AWAKE: Mutex<Option<Connection>> = Mutex::new(None);

pub fn is_kept_awake() -> bool {
    AWAKE.lock().unwrap_or_else(PoisonError::into_inner).is_some()
}

/// Neither the screen nor the computer goes to sleep while the app is open.
pub fn keep_awake(on: bool) -> Result<()> {
    let mut awake = AWAKE.lock().unwrap_or_else(PoisonError::into_inner);
    if on == awake.is_some() {
        return Ok(());
    }
    if let Some(connection) = awake.take() {
        connection.close()?;
        return Ok(());
    }
    let connection = Connection::session()?;
    let reason = t!("Kept awake");
    let by_gnome = || -> Result<()> {
        const SLEEP_AND_SCREEN: u32 = 4 | 8;
        let manager =
            object(&connection, "org.gnome.SessionManager", "/org/gnome/SessionManager", "org.gnome.SessionManager")?;
        manager.call_method("Inhibit", &("Everyswitch", 0u32, &reason, SLEEP_AND_SCREEN))?;
        Ok(())
    };
    let by_others = || -> Result<()> {
        let _ = object(
            &connection,
            "org.freedesktop.PowerManagement",
            "/org/freedesktop/PowerManagement/Inhibit",
            "org.freedesktop.PowerManagement.Inhibit",
        )
        .and_then(|power| Ok(power.call_method("Inhibit", &("Everyswitch", &reason))?));
        let screen = object(
            &connection,
            "org.freedesktop.ScreenSaver",
            "/org/freedesktop/ScreenSaver",
            "org.freedesktop.ScreenSaver",
        )?;
        screen.call_method("Inhibit", &("Everyswitch", &reason))?;
        Ok(())
    };
    if by_gnome().is_err() {
        by_others()?;
    }
    *awake = Some(connection);
    Ok(())
}

/// A computer without a battery is always plugged in.
pub fn is_plugged_in() -> bool {
    let supplies = std::fs::read_dir("/sys/class/power_supply").into_iter().flatten().flatten();
    let mains: Vec<String> =
        supplies.filter_map(|supply| std::fs::read_to_string(supply.path().join("online")).ok()).collect();
    mains.is_empty() || mains.iter().any(|online| online.trim() != "0")
}

// ---- power plans ---------------------------------------------------------------------------

pub const SAVER: &str = "power-saver";
pub const BALANCED: &str = "balanced";

/// power-profiles-daemon has changed its name once.
fn profiles() -> Result<Proxy<'static>> {
    let bus = system_bus()?;
    let new = object(
        bus,
        "org.freedesktop.UPower.PowerProfiles",
        "/org/freedesktop/UPower/PowerProfiles",
        "org.freedesktop.UPower.PowerProfiles",
    )?;
    if new.get_property::<String>("ActiveProfile").is_ok() {
        return Ok(new);
    }
    object(bus, "net.hadess.PowerProfiles", "/net/hadess/PowerProfiles", "net.hadess.PowerProfiles")
}

/// The plans of this computer. Not every computer has some.
pub fn plans() -> Result<Vec<Plan>> {
    let Ok(profiles) = profiles() else { return Ok(Vec::new()) };
    let Ok(active) = profiles.get_property::<String>("ActiveProfile") else { return Ok(Vec::new()) };
    let list: Vec<std::collections::HashMap<String, OwnedValue>> = profiles.get_property("Profiles")?;
    let ids = list.iter().filter_map(|profile| <&str>::try_from(profile.get("Profile")?).ok());
    Ok(ids.map(|id| Plan { id: id.to_owned(), name: plan_name(id), active: id == active }).collect())
}

pub fn plan_name(id: &str) -> String {
    match id {
        SAVER => t!("Power saver"),
        BALANCED => t!("Balanced"),
        "performance" => t!("High performance"),
        _ => t!("Unnamed plan"),
    }
}

pub fn active_plan() -> Result<String> {
    Ok(profiles()?.get_property("ActiveProfile")?)
}

pub fn select_plan(id: &str) -> Result<()> {
    let profiles = profiles()?;
    if !plans()?.iter().any(|plan| plan.id == id) {
        return Err(Error::new(t!("Your system doesn't offer this")));
    }
    let properties =
        object(system_bus()?, profiles.destination().as_str(), profiles.path().as_str(), "org.freedesktop.DBus.Properties")?;
    ask::<_, ()>(&properties, "Set", &(profiles.interface().as_str(), "ActiveProfile", Value::from(id)))
}

// ---- screen off and sleep by themselves ----------------------------------------------------

/// The place of a time in GSettings.
fn place(display: bool) -> (&'static str, &'static str) {
    match (desktop(), display) {
        (Desktop::Cinnamon, true) => ("org.cinnamon.settings-daemon.plugins.power", "sleep-display-ac"),
        (Desktop::Cinnamon, false) => ("org.cinnamon.settings-daemon.plugins.power", "sleep-inactive-ac-timeout"),
        (_, true) => ("org.gnome.desktop.session", "idle-delay"),
        (_, false) => ("org.gnome.settings-daemon.plugins.power", "sleep-inactive-ac-timeout"),
    }
}

const SLEEP_KIND: (&str, &str) = ("org.gnome.settings-daemon.plugins.power", "sleep-inactive-ac-type");
const PLASMA: &str = "powerdevilrc";

/// Minutes until the display turns off or the computer sleeps, on mains power. 0 = never.
pub fn timeout(display: bool) -> Result<u32> {
    let missing = || Error::new(t!("Your system doesn't offer this"));
    if desktop() == Desktop::Plasma {
        let number = |group: &str, key: &str| plasma(PLASMA, group, key).and_then(|text| text.parse::<u32>().ok());
        // The answers of a fresh Plasma, for what isn't in the file.
        return Ok(if display {
            let is_on = plasma(PLASMA, "AC/Display", "TurnOffDisplayWhenIdle").as_deref() != Some("false");
            if is_on { number("AC/Display", "TurnOffDisplayIdleTimeoutSec").unwrap_or(600) / 60 } else { 0 }
        } else {
            let is_on = number("AC/SuspendAndShutdown", "AutoSuspendAction") != Some(0);
            if is_on { number("AC/SuspendAndShutdown", "AutoSuspendIdleTimeoutSec").unwrap_or(900) / 60 } else { 0 }
        });
    }
    let (schema, key) = place(display);
    let seconds: u32 = setting(schema, key).and_then(|text| text.parse().ok()).ok_or_else(missing)?;
    let never =
        !display && desktop() != Desktop::Cinnamon && setting(SLEEP_KIND.0, SLEEP_KIND.1).as_deref() == Some("'nothing'");
    Ok(if never { 0 } else { seconds.div_ceil(60) })
}

pub fn set_timeout(display: bool, minutes: u32) -> Result<()> {
    if desktop() == Desktop::Plasma {
        let write = |group: &str, key: &str, value: String| {
            Change::Plasma { file: PLASMA.into(), group: group.into(), key: key.into(), value: Some(value) }.apply()
        };
        if display {
            write("AC/Display", "TurnOffDisplayWhenIdle", (minutes > 0).to_string())?;
            if minutes > 0 {
                write("AC/Display", "TurnOffDisplayIdleTimeoutSec", (minutes * 60).to_string())?;
            }
        } else {
            write("AC/SuspendAndShutdown", "AutoSuspendAction", u32::from(minutes > 0).to_string())?;
            if minutes > 0 {
                write("AC/SuspendAndShutdown", "AutoSuspendIdleTimeoutSec", (minutes * 60).to_string())?;
            }
        }
        let power = object(
            session_bus()?,
            "org.kde.Solid.PowerManagement",
            "/org/kde/Solid/PowerManagement",
            "org.kde.Solid.PowerManagement",
        )?;
        power.call_method("reparseConfiguration", &())?;
        power.call_method("refreshStatus", &())?;
        return Ok(());
    }
    let write = |(schema, key): (&str, &str), value: String| {
        Change::Setting { schema: schema.into(), key: key.into(), value }.apply()
    };
    if !display && desktop() != Desktop::Cinnamon {
        write(SLEEP_KIND, if minutes > 0 { "'suspend'" } else { "'nothing'" }.to_owned())?;
        if minutes == 0 {
            return Ok(());
        }
    }
    write(place(display), (minutes * 60).to_string())
}
