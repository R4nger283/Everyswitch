//! Every change on the computer goes through here.
//!
//! Before an [`Action`] is applied, [`Action::inverse`] reads the current state. "Undo" in the history
//! applies that inverse. Actions that need an administrator travel to the elevated helper as JSON.

#[cfg_attr(windows, path = "operation/windows.rs")]
#[cfg_attr(target_os = "linux", path = "operation/linux.rs")]
mod system;

use serde::{Deserialize, Serialize};

use crate::error::INVALID;
use crate::history::{self, Entry};
use crate::input::Number;
use crate::services::{StartType, Step};
use crate::startup::Source;
use crate::{
    Error, Result, audio, devices, disk, display, elevation, input, network, power, processes, services, startup, t,
};

pub use system::*;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Action {
    Startup {
        source: Source,
        id: String,
        enabled: bool,
        admin: bool,
    },
    Service {
        service: String,
        step: Step,
    },
    ServiceStartType {
        service: String,
        start_type: StartType,
    },
    PowerPlan {
        plan: String,
    },
    PowerTimeout {
        display: bool,
        minutes: u32,
    },
    RestartToFirmware,
    Dns {
        adapter: String,
        servers: Vec<String>,
    },
    Device {
        device: String,
        enabled: bool,
    },
    Terminate {
        pid: u32,
        started: i64,
    },
    SystemCleanup {
        kind: String,
    },
    Number {
        name: Number,
        value: u32,
    },
    DisplayMode {
        device: String,
        mode: display::Mode,
    },
    /// `calls` is the device for calls, if they have one of their own.
    AudioDevice {
        device: String,
        calls: Option<String>,
    },
    /// What only this system has.
    #[serde(untagged)]
    Own(Own),
}

impl Action {
    pub fn needs_admin(&self) -> bool {
        match self {
            Self::Startup { source, admin, .. } => *admin || source.needs_admin(),
            Self::Service { .. } | Self::ServiceStartType { .. } | Self::RestartToFirmware | Self::Dns { .. } => {
                !SERVICES_ASK
            }
            Self::Device { device, .. } => devices::needs_admin(device),
            Self::Terminate { .. } | Self::SystemCleanup { .. } => true,
            Self::PowerPlan { .. }
            | Self::PowerTimeout { .. }
            | Self::Number { .. }
            | Self::DisplayMode { .. }
            | Self::AudioDevice { .. } => false,
            Self::Own(own) => own.needs_admin(),
        }
    }

    /// The elevated helper only runs what passes this, whoever may have started it.
    pub fn is_allowed(&self) -> bool {
        match self {
            Self::Startup { source, id, .. } => startup::may_change_for_all(*source, id),
            Self::Dns { adapter, servers } => {
                network::is_adapter(adapter) && servers.iter().all(|s| s.parse::<std::net::IpAddr>().is_ok())
            }
            Self::Device { device, enabled } => *enabled || devices::may_disable(device),
            Self::SystemCleanup { kind } => disk::kinds().iter().any(|k| k.id == kind && k.needs_admin),
            Self::Own(own) => own.is_allowed(),
            _ => self.needs_admin(),
        }
    }

    pub fn apply(&self) -> Result<()> {
        match self {
            Self::Startup { source, id, enabled, .. } => startup::set(*source, id, *enabled),
            Self::Service { service, step } => services::run(service, *step),
            Self::ServiceStartType { service, start_type } => services::set_start_type(service, *start_type),
            Self::PowerPlan { plan } => power::select_plan(plan),
            Self::PowerTimeout { display, minutes } => power::set_timeout(*display, *minutes),
            Self::RestartToFirmware => power::restart_to_firmware(),
            Self::Dns { adapter, servers } => network::set_dns(adapter, servers),
            Self::Device { device, enabled } => devices::set(device, *enabled),
            Self::Terminate { pid, started } => processes::terminate(*pid, *started),
            Self::SystemCleanup { kind } => disk::clean_for_the_system(kind),
            Self::Number { name, value } => input::set_number(*name, *value),
            Self::DisplayMode { device, mode } => display::set_mode(device, *mode, true),
            Self::AudioDevice { device, calls } => audio::make_default(device, calls.as_deref()),
            Self::Own(own) => own.apply(),
        }
    }

    /// What would bring the current state back, or `None` when nothing can.
    pub fn inverse(&self) -> Result<Option<Self>> {
        let mut before = self.clone();
        match &mut before {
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
            Self::Device { device, enabled } => match devices::is_enabled(device) {
                Some(now) => *enabled = now,
                None => return Ok(None),
            },
            Self::Number { name, value } => *value = input::number(*name)?,
            Self::DisplayMode { device, mode } => *mode = display::saved_mode(device)?,
            Self::AudioDevice { device, calls } => match audio::defaults_like(device)? {
                Some(now) => (*device, *calls) = now,
                None => return Ok(None),
            },
            Self::Own(own) => return Ok(own.inverse()?.map(Self::Own)),
            Self::RestartToFirmware | Self::Terminate { .. } | Self::SystemCleanup { .. } => return Ok(None),
        }
        Ok(Some(before))
    }
}

/// Applies the actions, asks for admin rights if needed and writes the history.
pub fn run(title: impl Into<String>, actions: Vec<Action>) -> Result<Entry> {
    run_as(title.into(), Vec::new(), actions, None)
}

/// The same, but `first` comes before the others. It changes nothing that has to be undone.
pub fn run_after(first: Vec<Action>, title: impl Into<String>, actions: Vec<Action>) -> Result<Entry> {
    run_as(title.into(), first, actions, None)
}

fn run_as(title: String, first: Vec<Action>, actions: Vec<Action>, undo_of: Option<String>) -> Result<Entry> {
    // The helper checks this too. Here it counts when Everyswitch itself is an administrator, because the history is a
    // file that every program of the user can write to.
    if actions.iter().any(|action| action.needs_admin() && !action.is_allowed()) {
        return Err(Error::system(INVALID));
    }
    let before = actions.iter().map(Action::inverse).collect::<Result<Vec<_>>>()?;
    let (elevated, normal): (Vec<_>, Vec<_>) =
        first.into_iter().chain(actions).partition(|a| a.needs_admin() && !elevation::is_elevated());
    let helped = if elevated.is_empty() { Ok(()) } else { elevation::run(&elevated) };
    if let Err(error) = helped.and_then(|()| normal.iter().try_for_each(Action::apply)) {
        // Some of it may have been done before that, and it has to stay possible to take it back.
        let has_changed = |before: &Action| before.inverse().ok().flatten().is_some_and(|now| now != *before);
        let done: Vec<Action> = before.into_iter().flatten().filter(has_changed).rev().collect();
        if !done.is_empty() {
            history::add(title, done, None);
        }
        return Err(error);
    }
    let undo: Option<Vec<Action>> = before.into_iter().rev().collect();
    Ok(history::add(title, undo.unwrap_or_default(), undo_of))
}

pub fn undo(id: &str) -> Result<Entry> {
    let entry = history::find(id).filter(|e| !e.undo.is_empty() && !history::is_undone(id));
    let entry = entry.ok_or_else(|| Error::new(t!("This cannot be undone")))?;
    run_as(t!("Undone: {0}", entry.title), Vec::new(), entry.undo, Some(entry.id))
}
