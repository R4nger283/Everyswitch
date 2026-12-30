//! What only Linux has: the settings of the desktops, packages, and the file that starts Everyswitch.

use serde::{Deserialize, Serialize};

use crate::linux::desktop::Change;
use crate::{Error, Result, installed, startup, t, updates};

/// systemd, logind and NetworkManager have the desktop ask for the password themselves.
pub const SERVICES_ASK: bool = true;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Own {
    Desktop {
        changes: Vec<Change>,
    },
    Autostart {
        enabled: bool,
    },
    RemovePackage {
        package: String,
    },
    /// Without a name: everything there is a new version of.
    UpdatePackage {
        package: Option<String>,
    },
    UpdateEveryswitch,
}

impl Own {
    pub fn needs_admin(&self) -> bool {
        matches!(self, Self::RemovePackage { .. } | Self::UpdatePackage { .. } | Self::UpdateEveryswitch)
    }

    pub fn is_allowed(&self) -> bool {
        match self {
            Self::RemovePackage { package } | Self::UpdatePackage { package: Some(package) } => {
                installed::is_package_name(package)
            }
            Self::UpdatePackage { package: None } | Self::UpdateEveryswitch => true,
            Self::Desktop { .. } | Self::Autostart { .. } => false,
        }
    }

    pub fn apply(&self) -> Result<()> {
        match self {
            Self::Desktop { changes } if changes.is_empty() => Err(Error::new(t!("Your system doesn't offer this"))),
            Self::Desktop { changes } => changes.iter().try_for_each(Change::apply),
            Self::Autostart { enabled } => startup::set_own(*enabled),
            Self::RemovePackage { package } => installed::remove_package(package),
            Self::UpdatePackage { package } => installed::update_package(package.as_deref()),
            Self::UpdateEveryswitch => updates::install_package(),
        }
    }

    pub fn inverse(&self) -> Result<Option<Self>> {
        Ok(match self {
            Self::Desktop { changes } => {
                changes.iter().map(Change::now).collect::<Option<Vec<_>>>().map(|changes| Self::Desktop { changes })
            }
            Self::Autostart { .. } => Some(Self::Autostart { enabled: startup::starts_by_itself() }),
            Self::RemovePackage { .. } | Self::UpdatePackage { .. } | Self::UpdateEveryswitch => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::operation::Action;
    use crate::services::{StartType, Step};
    use crate::startup::Source;
    use crate::{base64, display, elevation, input::Number};

    fn send(actions: &[Action]) -> i32 {
        elevation::run_helper(&base64::encode(
            format!(r#"{{"language":"en","actions":{}}}"#, serde_json::to_string(actions).unwrap_or_default()).as_bytes(),
        ))
    }

    fn setting() -> Action {
        let change = Change::Setting {
            schema: "org.gnome.desktop.interface".into(),
            key: "enable-animations".into(),
            value: "false".into(),
        };
        Action::Own(Own::Desktop { changes: vec![change] })
    }

    #[test]
    fn actions_survive_the_trip_as_json() {
        let all = vec![
            setting(),
            Action::Own(Own::Autostart { enabled: true }),
            Action::Own(Own::RemovePackage { package: "vlc".into() }),
            Action::Own(Own::UpdatePackage { package: None }),
            Action::Own(Own::UpdateEveryswitch),
            Action::Startup { source: Source::CommonFolder, id: "x.desktop".into(), enabled: false, admin: false },
            Action::Service { service: "cups.service".into(), step: Step::Stop },
            Action::ServiceStartType { service: "cups.service".into(), start_type: StartType::Manual },
            Action::PowerPlan { plan: "balanced".into() },
            Action::PowerTimeout { display: true, minutes: 10 },
            Action::RestartToFirmware,
            Action::Dns { adapter: "x".into(), servers: vec!["1.1.1.1".into()] },
            Action::Device { device: "usb:1-4".into(), enabled: true },
            Action::Terminate { pid: 5, started: 1_767_000_000_123 },
            Action::SystemCleanup { kind: "packages".into() },
            Action::Number { name: Number::MouseSpeed, value: 10 },
            Action::DisplayMode { device: "HDMI-1".into(), mode: display::Mode { width: 1920, height: 1080, hz: 240 } },
            Action::AudioDevice { device: "alsa_output.x".into(), calls: None },
        ];
        let json = serde_json::to_string(&all).unwrap_or_default();
        assert_eq!(serde_json::from_str::<Vec<Action>>(&json).ok(), Some(all));
    }

    #[test]
    fn the_helper_refuses_what_it_should_not_do() {
        assert_eq!(send(&[setting()]), 1, "needs no administrator");
        assert_eq!(send(&[Action::Own(Own::Autostart { enabled: true })]), 1);
        assert_eq!(
            send(&[Action::Service { service: "cups.service".into(), step: Step::Stop }]),
            1,
            "systemd asks for itself"
        );
        assert_eq!(send(&[Action::SystemCleanup { kind: "/etc".into() }]), 1);
        assert_eq!(send(&[Action::SystemCleanup { kind: "thumbnails".into() }]), 1, "belongs to the user");
        for name in ["", "-o=x", "a b", "vlc;id", "../x", "VLC"] {
            assert_eq!(send(&[Action::Own(Own::RemovePackage { package: name.into() })]), 1, "{name}");
        }
        assert_eq!(send(&[]), 1);
        assert_eq!(elevation::run_helper("broken!!"), 1);
    }
}
