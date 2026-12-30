//! What only Windows has: values in the registry, a few switches behind Windows calls, and its firewall.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::input::{self, Switch};
use crate::registry::{Key, Root, Value};
use crate::tweaks::{self, Announcement};
use crate::{Result, debloat, network, restore_point};

/// Changes to services and the network go through the elevated helper.
pub const SERVICES_ASK: bool = false;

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
pub enum Own {
    Registry {
        values: Vec<RegistryChange>,
        announce: Announcement,
    },
    Switch {
        name: Switch,
        enabled: bool,
    },
    InternetBlock {
        program: String,
        blocked: bool,
    },
    /// One of the apps that come with Windows, by its package family.
    StoreApp {
        family: String,
        installed: bool,
    },
    /// Changes nothing, but Windows can go back to it.
    RestorePoint,
}

impl Own {
    pub fn needs_admin(&self) -> bool {
        match self {
            Self::Registry { values, .. } => values.iter().any(|v| v.root == Root::Machine),
            Self::Switch { .. } | Self::StoreApp { .. } => false,
            Self::InternetBlock { .. } | Self::RestorePoint => true,
        }
    }

    pub fn is_allowed(&self) -> bool {
        match self {
            Self::Registry { values, .. } => values.iter().all(tweaks::is_allowed_machine_value),
            Self::Switch { .. } | Self::StoreApp { .. } => false,
            Self::InternetBlock { program, .. } => {
                Path::new(program).is_absolute() && program.to_lowercase().ends_with(".exe") && !program.contains('"')
            }
            Self::RestorePoint => true,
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
            Self::Switch { name, enabled } => input::set_switch(*name, *enabled),
            Self::InternetBlock { program, blocked } => network::set_blocked(program, *blocked),
            Self::StoreApp { family, installed } => debloat::set_installed(family, *installed),
            Self::RestorePoint => restore_point::make(),
        }
    }

    pub fn inverse(&self) -> Result<Option<Self>> {
        let mut before = self.clone();
        match &mut before {
            Self::Registry { values, .. } => {
                for change in values {
                    change.value = Key::open(change.root, &change.path).and_then(|key| key.get(&change.name));
                }
            }
            Self::Switch { name, enabled } => *enabled = input::switch(*name)?,
            Self::InternetBlock { program, blocked } => *blocked = network::is_blocked(program),
            Self::StoreApp { family, installed } => *installed = debloat::is_installed(family)?,
            Self::RestorePoint => return Ok(None),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::operation::Action;
    use crate::services::{StartType, Step};
    use crate::startup::Source;
    use crate::{base64, display, elevation, input::Number};

    const ADAPTER: &str = "{12345678-1234-1234-1234-123456789abc}";

    fn machine_value(path: &str, name: &str, value: Value) -> Action {
        let change = RegistryChange { root: Root::Machine, path: path.into(), name: name.into(), value: Some(value) };
        Action::Own(Own::Registry { values: vec![change], announce: Announcement::Theme })
    }

    fn graphics() -> Action {
        machine_value(r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers", "HwSchMode", Value::dword(2))
    }

    fn send(actions: &[Action]) -> i32 {
        elevation::run_helper(&base64::encode(
            format!(r#"{{"language":"en","actions":{}}}"#, serde_json::to_string(actions).unwrap_or_default()).as_bytes(),
        ))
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
            Action::Own(Own::InternetBlock { program: r"C:\a b\ğ.exe".into(), blocked: true }),
            Action::Own(Own::StoreApp { family: "Microsoft.BingNews_8wekyb3d8bbwe".into(), installed: false }),
            Action::Own(Own::RestorePoint),
            Action::Device { device: r"USB\X".into(), enabled: true },
            Action::Terminate { pid: 5, started: 1_767_000_000_123 },
            Action::SystemCleanup { kind: "windowsTemp".into() },
            Action::Number { name: Number::MouseSpeed, value: 10 },
            Action::Own(Own::Switch { name: Switch::Animations, enabled: true }),
            Action::DisplayMode {
                device: r"\\.\DISPLAY1".into(),
                mode: display::Mode { width: 1920, height: 1080, hz: 240 },
            },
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
        assert_eq!(send(&[Action::Own(Own::InternetBlock { program: "x.exe".into(), blocked: true })]), REFUSED);
        let news = "Microsoft.BingNews_8wekyb3d8bbwe".to_owned();
        assert_eq!(send(&[Action::Own(Own::StoreApp { family: news, installed: false })]), REFUSED, "belongs to the user");
        let task = r"\Microsoft\Windows\Defrag\ScheduledDefrag".to_owned();
        assert_eq!(
            send(&[Action::Startup { source: Source::ScheduledTask, id: task, enabled: false, admin: true }]),
            REFUSED
        );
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
        assert!(!Own::Registry { values: vec![user], announce: Announcement::Nobody }.needs_admin());
    }
}
