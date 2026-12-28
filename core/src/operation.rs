//! Every change on the computer goes through here.
//!
//! Before an [`Action`] is applied, [`Action::inverse`] reads the current state. "Undo" in the history
//! applies that inverse. Actions that need an administrator travel to the elevated helper as JSON.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::history::{self, Entry};
use crate::input::{Number, Switch};
use crate::registry::{Key, Root, Value};
use crate::services::{StartType, Step};
use crate::startup::Source;
use crate::tweaks::Announcement;
use crate::{Error, Result, audio, devices, disk, display, elevation, input, network, power, processes, services, startup, t, tweaks, win};

/// One value to write. Without a value it gets deleted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RegistryChange {
    pub root: Root,
    pub path: String,
    pub name: String,
    pub value: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Action {
    Registry { values: Vec<RegistryChange>, announce: Announcement },
    Startup { source: Source, id: String, enabled: bool, admin: bool },
    Service { service: String, step: Step },
    ServiceStartType { service: String, start_type: StartType },
    PowerPlan { plan: String },
    PowerTimeout { display: bool, minutes: u32 },
    RestartToFirmware,
    Dns { adapter: String, servers: Vec<String> },
    InternetBlock { program: String, blocked: bool },
    Device { device: String, enabled: bool },
    Terminate { pid: u32, started: i64 },
    SystemCleanup { kind: String },
    Number { name: Number, value: u32 },
    Switch { name: Switch, enabled: bool },
    DisplayMode { device: String, mode: display::Mode },
    /// `calls` is the device for calls, if they have one of their own.
    AudioDevice { device: String, calls: Option<String> },
}

impl Action {
    pub fn needs_admin(&self) -> bool {
        match self {
            Self::Registry { values, .. } => values.iter().any(|v| v.root == Root::Machine),
            Self::Startup { source, admin, .. } => *admin || source.needs_admin(),
            Self::Service { .. }
            | Self::ServiceStartType { .. }
            | Self::RestartToFirmware
            | Self::Dns { .. }
            | Self::InternetBlock { .. }
            | Self::Device { .. }
            | Self::Terminate { .. }
            | Self::SystemCleanup { .. } => true,
            Self::PowerPlan { .. }
            | Self::PowerTimeout { .. }
            | Self::Number { .. }
            | Self::Switch { .. }
            | Self::DisplayMode { .. }
            | Self::AudioDevice { .. } => false,
        }
    }

    /// The elevated helper only runs what passes this, whoever may have started it.
    pub fn is_allowed(&self) -> bool {
        match self {
            Self::Registry { values, .. } => values.iter().all(tweaks::is_allowed_machine_value),
            Self::Startup { source, id, .. } => *source != Source::ScheduledTask || !startup::is_windows_task(id),
            Self::Dns { adapter, servers } => {
                win::guid(adapter).is_some() && servers.iter().all(|s| s.parse::<std::net::IpAddr>().is_ok())
            }
            Self::InternetBlock { program, .. } => {
                Path::new(program).is_absolute() && program.to_lowercase().ends_with(".exe") && !program.contains('"')
            }
            Self::Device { device, enabled } => *enabled || devices::may_disable(device),
            Self::SystemCleanup { kind } => disk::kinds().iter().any(|k| k.id == kind && k.needs_admin),
            _ => self.needs_admin(),
        }
    }

    pub fn apply(&self) -> Result<()> {
        match self {
            Self::Registry { values, announce } => {
                for value in values {
                    write(value)?;
                }
                tweaks::announce(*announce);
                Ok(())
            }
            Self::Startup { source, id, enabled, .. } => startup::set(*source, id, *enabled),
            Self::Service { service, step } => services::run(service, *step),
            Self::ServiceStartType { service, start_type } => services::set_start_type(service, *start_type),
            Self::PowerPlan { plan } => power::select_plan(plan),
            Self::PowerTimeout { display, minutes } => power::set_timeout(*display, *minutes),
            Self::RestartToFirmware => power::restart_to_firmware(),
            Self::Dns { adapter, servers } => network::set_dns(adapter, servers),
            Self::InternetBlock { program, blocked } => network::set_blocked(program, *blocked),
            Self::Device { device, enabled } => devices::set(device, *enabled),
            Self::Terminate { pid, started } => processes::terminate(*pid, *started),
            Self::SystemCleanup { kind } => disk::clean_for_the_system(kind),
            Self::Number { name, value } => input::set_number(*name, *value),
            Self::Switch { name, enabled } => input::set_switch(*name, *enabled),
            Self::DisplayMode { device, mode } => display::set_mode(device, *mode, true),
            Self::AudioDevice { device, calls } => audio::make_default(device, calls.as_deref()),
        }
    }

    /// What would bring the current state back, or `None` when nothing can.
    pub fn inverse(&self) -> Result<Option<Self>> {
        let mut before = self.clone();
        match &mut before {
            Self::Registry { values, .. } => {
                for change in values {
                    change.value = Key::open(change.root, &change.path).and_then(|key| key.get(&change.name));
                }
            }
            Self::Startup { source, id, enabled, .. } => *enabled = startup::is_enabled(*source, id)?,
            Self::Service { service, step } => {
                use services::State;
                *step = match (*step, services::state(service)?) {
                    (Step::Start, State::Stopped) => Step::Stop,
                    (Step::Stop, State::Running) => Step::Start,
                    _ => return Ok(None),
                }
            }
            Self::ServiceStartType { service, start_type } => *start_type = services::start_type(service)?,
            Self::PowerPlan { plan } => *plan = power::active_plan()?,
            Self::PowerTimeout { display, minutes } => *minutes = power::timeout(*display)?,
            Self::Dns { adapter, servers } => *servers = network::manual_dns(adapter),
            Self::InternetBlock { program, blocked } => *blocked = network::is_blocked(program),
            Self::Device { device, enabled } => match devices::is_enabled(device) {
                Some(now) => *enabled = now,
                None => return Ok(None),
            },
            Self::Number { name, value } => *value = input::number(*name)?,
            Self::Switch { name, enabled } => *enabled = input::switch(*name)?,
            Self::DisplayMode { device, mode } => *mode = display::saved_mode(device)?,
            Self::AudioDevice { device, calls } => match audio::defaults_like(device)? {
                Some(now) => (*device, *calls) = now,
                None => return Ok(None),
            },
            Self::RestartToFirmware | Self::Terminate { .. } | Self::SystemCleanup { .. } => return Ok(None),
        }
        Ok(Some(before))
    }
}

fn write(change: &RegistryChange) -> Result<()> {
    match &change.value {
        Some(value) => Key::create(change.root, &change.path)?.set(&change.name, value),
        None => match Key::open_for_writing(change.root, &change.path)? {
            Some(key) => key.remove(&change.name),
            None => Ok(()),
        },
    }
}

/// Applies the actions, asks for admin rights if needed and writes the history.
pub fn run(title: impl Into<String>, actions: Vec<Action>) -> Result<Entry> {
    run_as(title.into(), actions, None)
}

fn run_as(title: String, actions: Vec<Action>, undo_of: Option<String>) -> Result<Entry> {
    // The helper checks this too. Here it counts when Everyswitch itself is an administrator, because the history is a
    // file that every program of the user can write to.
    if actions.iter().any(|action| action.needs_admin() && !action.is_allowed()) {
        return Err(Error::win32(87));
    }
    let undo = actions.iter().map(Action::inverse).collect::<Result<Vec<_>>>()?;
    let undo: Option<Vec<Action>> = undo.into_iter().rev().collect();
    let (elevated, normal): (Vec<_>, Vec<_>) = actions.into_iter().partition(|a| a.needs_admin() && !elevation::is_elevated());
    if !elevated.is_empty() {
        elevation::run(&elevated)?;
    }
    for action in &normal {
        action.apply()?;
    }
    Ok(history::add(title, undo.unwrap_or_default(), undo_of))
}

pub fn undo(id: &str) -> Result<Entry> {
    let entry = history::find(id).filter(|e| !e.undo.is_empty() && !history::is_undone(id));
    let entry = entry.ok_or_else(|| Error::new(t!("This cannot be undone")))?;
    run_as(t!("Undone: {0}", entry.title), entry.undo, Some(entry.id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base64;

    const ADAPTER: &str = "{12345678-1234-1234-1234-123456789abc}";

    fn machine_value(path: &str, name: &str, value: Value) -> Action {
        let change = RegistryChange { root: Root::Machine, path: path.into(), name: name.into(), value: Some(value) };
        Action::Registry { values: vec![change], announce: Announcement::Theme }
    }

    fn graphics() -> Action {
        machine_value(r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers", "HwSchMode", Value::dword(2))
    }

    fn send(actions: &[Action]) -> i32 {
        elevation::run_helper(&base64::encode(&serde_json::to_vec(actions).unwrap_or_default()))
    }

    #[test]
    fn actions_survive_the_trip_as_json() {
        let all = vec![
            graphics(),
            Action::Startup { source: Source::MachineRegistry, id: "X".into(), enabled: false, admin: true },
            Action::Service { service: "Spooler".into(), step: Step::Stop },
            Action::ServiceStartType { service: "Spooler".into(), start_type: StartType::Manual },
            Action::PowerPlan { plan: ADAPTER.into() },
            Action::PowerTimeout { display: true, minutes: 10 },
            Action::RestartToFirmware,
            Action::Dns { adapter: ADAPTER.into(), servers: vec!["1.1.1.1".into()] },
            Action::InternetBlock { program: r"C:\a b\ğ.exe".into(), blocked: true },
            Action::Device { device: r"USB\X".into(), enabled: true },
            Action::Terminate { pid: 5, started: 1_767_000_000_123 },
            Action::SystemCleanup { kind: "windowsTemp".into() },
            Action::Number { name: Number::MouseSpeed, value: 10 },
            Action::Switch { name: Switch::Animations, enabled: true },
            Action::DisplayMode { device: r"\\.\DISPLAY1".into(), mode: display::Mode { width: 1920, height: 1080, hz: 240 } },
            Action::AudioDevice { device: "{0.0.0.x}".into(), calls: Some("{0.0.0.y}".into()) },
        ];
        let json = serde_json::to_string(&all).unwrap_or_default();
        assert_eq!(serde_json::from_str::<Vec<Action>>(&json).ok(), Some(all));
    }

    #[test]
    fn the_helper_refuses_what_it_should_not_do() {
        const REFUSED: i32 = 87;
        let run = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
        assert_eq!(send(&[machine_value(run, "x", Value::text("bad.exe"))]), REFUSED);
        assert_eq!(send(&[Action::PowerTimeout { display: true, minutes: 10 }]), REFUSED, "needs no administrator");
        assert_eq!(send(&[Action::Dns { adapter: ADAPTER.into(), servers: vec!["a & calc".into()] }]), REFUSED);
        assert_eq!(send(&[Action::Dns { adapter: r"..\x".into(), servers: vec![] }]), REFUSED);
        assert_eq!(send(&[Action::SystemCleanup { kind: r"C:\Windows".into() }]), REFUSED);
        assert_eq!(send(&[Action::SystemCleanup { kind: "temp".into() }]), REFUSED, "belongs to the user");
        assert_eq!(send(&[Action::InternetBlock { program: "x.exe".into(), blocked: true }]), REFUSED);
        let task = r"\Microsoft\Windows\Defrag\ScheduledDefrag".to_owned();
        assert_eq!(send(&[Action::Startup { source: Source::ScheduledTask, id: task, enabled: false, admin: true }]), REFUSED);
        assert_eq!(send(&[]), REFUSED);
        assert_eq!(elevation::run_helper("broken!!"), REFUSED);
    }

    #[test]
    fn without_rights_the_helper_reports_it() {
        const ACCESS_DENIED: i32 = 5;
        if elevation::is_elevated() {
            return;
        }
        assert_eq!(send(&[Action::Service { service: "Spooler".into(), step: Step::Stop }]), ACCESS_DENIED);
        assert_eq!(send(&[graphics()]), ACCESS_DENIED);
        assert_eq!(send(&[Action::Service { service: "NoSuchService".into(), step: Step::Start }]), 1060);
    }

    #[test]
    fn administrator_only_where_needed() {
        let startup = |source, admin| Action::Startup { source, id: "x".into(), enabled: true, admin };
        assert!(startup(Source::MachineRegistry, false).needs_admin() && startup(Source::ScheduledTask, true).needs_admin());
        assert!(!startup(Source::UserRegistry, false).needs_admin() && !startup(Source::ScheduledTask, false).needs_admin());
        let user = RegistryChange { root: Root::User, path: "x".into(), name: "y".into(), value: None };
        assert!(!Action::Registry { values: vec![user], announce: Announcement::Nobody }.needs_admin());
    }
}
