//! systemd, over the message bus. It has the desktop ask for the password itself.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use zbus::blocking::Proxy;
use zbus::zvariant::OwnedObjectPath;

use super::{Service, StartType, State, Step};
use crate::linux::{self, entries};
use crate::{Error, Result, t, text};

const SYSTEMD: &str = "org.freedesktop.systemd1";

fn manager() -> Result<Proxy<'static>> {
    linux::object(linux::system_bus()?, SYSTEMD, "/org/freedesktop/systemd1", "org.freedesktop.systemd1.Manager")
}

/// What systemd tells about a unit: name, description, whether it was read, how it is, and more that isn't needed.
type Unit = (String, String, String, String, String, String, OwnedObjectPath, u32, String, OwnedObjectPath);

fn state_of(active: &str) -> State {
    match active {
        "active" | "reloading" | "refreshing" => State::Running,
        "activating" => State::Starting,
        "deactivating" => State::Stopping,
        _ => State::Stopped,
    }
}

fn start_type_of(file: &str) -> StartType {
    match file {
        "enabled" | "enabled-runtime" => StartType::Automatic,
        "masked" | "masked-runtime" => StartType::Disabled,
        _ => StartType::Manual,
    }
}

pub fn list() -> Result<Vec<Service>> {
    let manager = manager()?;
    let files: Vec<(String, String)> = manager.call("ListUnitFiles", &())?;
    let units: Vec<Unit> = manager.call("ListUnits", &())?;
    let mut services: HashMap<String, Service> = HashMap::new();
    for (path, kept) in files {
        let Some(id) = Path::new(&path).file_name().and_then(|name| name.to_str()).filter(|name| name.ends_with(".service"))
        else {
            continue;
        };
        // `getty@.service` is a pattern for others, and an alias is a second name of the same service.
        if id.ends_with("@.service") || kept == "alias" {
            continue;
        }
        let facts = facts(Path::new(&path));
        services.insert(
            id.to_owned(),
            Service {
                id: id.to_owned(),
                name: nice_name(id),
                description: facts.description,
                state: State::Stopped,
                pid: 0,
                start_type: start_type_of(&kept),
                program: facts.program,
                // Nobody can switch these on; others start them when they need them.
                system: matches!(kept.as_str(), "static" | "generated" | "indirect" | "transient")
                    || id.starts_with("systemd-"),
            },
        );
    }
    for (id, description, loaded, active, _, _, path, ..) in units {
        if !id.ends_with(".service") || loaded == "not-found" {
            continue;
        }
        let service = services.entry(id.clone()).or_insert_with(|| Service {
            name: nice_name(&id),
            id: id.clone(),
            description: String::new(),
            state: State::Stopped,
            pid: 0,
            start_type: StartType::Manual,
            program: None,
            system: true,
        });
        service.description = description;
        service.state = state_of(&active);
        if service.state == State::Running
            && let Ok(unit) = linux::object(linux::system_bus()?, SYSTEMD, path.as_str(), "org.freedesktop.systemd1.Service")
        {
            service.pid = unit.get_property("MainPID").unwrap_or(0);
        }
    }
    let mut services: Vec<Service> = services.into_values().collect();
    services.sort_by(|a, b| text::compare(&a.name, &b.name));
    Ok(services)
}

fn nice_name(id: &str) -> String {
    id.trim_end_matches(".service").to_owned()
}

#[derive(Default)]
struct Facts {
    description: String,
    program: Option<String>,
}

/// systemd only knows the units it has needed so far; the files tell about the others.
fn facts(path: &Path) -> Facts {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let find = |key: &str| text.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix('=')).map(str::trim);
    let command = find("ExecStart").unwrap_or_default().trim_start_matches(['-', '+', '!', '@', ':', '|']);
    Facts {
        description: find("Description").unwrap_or_default().to_owned(),
        program: entries::program_of(&entries::split_command(command)).map(|program| program.to_string_lossy().into_owned()),
    }
}

fn unit(id: &str) -> Result<Proxy<'static>> {
    let path: OwnedObjectPath = manager()?.call("LoadUnit", &(id,))?;
    let unit: Proxy = zbus::blocking::proxy::Builder::new(linux::system_bus()?)
        .destination(SYSTEMD)?
        .path(path)?
        .interface("org.freedesktop.systemd1.Unit")?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()?;
    let loaded: String = unit.get_property("LoadState")?;
    if loaded == "not-found" { Err(Error::new(t!("There is no such service"))) } else { Ok(unit) }
}

pub fn state(id: &str) -> Result<State> {
    Ok(state_of(&unit(id)?.get_property::<String>("ActiveState")?))
}

pub fn start_type(id: &str) -> Result<StartType> {
    let kept: String = manager()?.call("GetUnitFileState", &(id,))?;
    Ok(start_type_of(&kept))
}

pub fn run(id: &str, step: Step) -> Result<()> {
    let unit = unit(id)?;
    // A socket that is still open would start the service again at the next chance.
    let triggers: Vec<String> = unit.get_property("TriggeredBy").unwrap_or_default();
    let ask = |method: &str, id: &str| linux::ask::<_, OwnedObjectPath>(&manager()?, method, &(id, "replace")).map(drop);
    match step {
        Step::Start => ask("StartUnit", id)?,
        Step::Stop => {
            for trigger in triggers.iter().filter(|trigger| state(trigger).is_ok_and(|state| state == State::Running)) {
                ask("StopUnit", trigger)?;
            }
            ask("StopUnit", id)?;
        }
        Step::Restart => ask("RestartUnit", id)?,
    }
    wait_for(&unit, if step == Step::Stop { State::Stopped } else { State::Running })?;
    if step == Step::Start {
        for trigger in triggers.iter().filter(|trigger| start_type(trigger).is_ok_and(|kind| kind == StartType::Automatic)) {
            ask("StartUnit", trigger)?;
        }
    }
    Ok(())
}

fn wait_for(unit: &Proxy<'_>, target: State) -> Result<()> {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        // The order may still be waiting for others.
        let (job, _): (u32, OwnedObjectPath) = unit.get_property("Job")?;
        let active: String = unit.get_property("ActiveState")?;
        let now = state_of(&active);
        if job == 0 && !matches!(now, State::Starting | State::Stopping) {
            // Some do their work, end, and that was it.
            let done = target == State::Running && active == "inactive";
            return if now == target || done {
                Ok(())
            } else {
                Err(Error::new(t!("The service started but stopped right away")))
            };
        }
        if Instant::now() > end {
            return Err(Error::system(libc::ETIMEDOUT));
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

pub fn set_start_type(id: &str, start_type: StartType) -> Result<()> {
    let manager = manager()?;
    let ids = [id];
    let was_off = self::start_type(id)? == StartType::Disabled;
    type Changes = Vec<(String, String, String)>;
    if was_off && start_type != StartType::Disabled {
        linux::ask::<_, Changes>(&manager, "UnmaskUnitFiles", &(ids, false))?;
    }
    match start_type {
        StartType::Automatic | StartType::AutomaticDelayed => {
            let (can_start_itself, _): (bool, Changes) = linux::ask(&manager, "EnableUnitFiles", &(ids, false, false))?;
            if !can_start_itself {
                return Err(Error::new(t!("This service can't start by itself; others start it when they need it")));
            }
        }
        StartType::Manual => drop(linux::ask::<_, Changes>(&manager, "DisableUnitFiles", &(ids, false))?),
        StartType::Disabled => drop(linux::ask::<_, Changes>(&manager, "MaskUnitFiles", &(ids, false, false))?),
    }
    // Only this makes systemd forget that a service was switched off, or notice that it is now.
    if was_off || start_type == StartType::Disabled {
        linux::ask::<_, ()>(&manager, "Reload", &())
            .or_else(|error| if error.message.is_empty() { Err(error) } else { Ok(()) })?;
    }
    Ok(())
}

/// Where the units of the system are.
#[cfg(test)]
fn unit_folder() -> &'static Path {
    ["/usr/lib/systemd/system", "/lib/systemd/system"]
        .map(Path::new)
        .into_iter()
        .find(|folder| folder.is_dir())
        .unwrap_or(Path::new("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_files_tell_about_themselves() {
        let facts = facts(&unit_folder().join("systemd-journald.service"));
        assert_eq!(facts.description, "Journal Service");
        assert!(facts.program.is_some_and(|program| program.ends_with("/systemd-journald")));
    }

    #[test]
    fn words_of_systemd() {
        assert_eq!(
            ["active", "activating", "failed", "inactive"].map(state_of),
            [State::Running, State::Starting, State::Stopped, State::Stopped]
        );
        assert_eq!(
            ["enabled", "static", "disabled", "masked"].map(start_type_of),
            [StartType::Automatic, StartType::Manual, StartType::Manual, StartType::Disabled]
        );
    }
}
