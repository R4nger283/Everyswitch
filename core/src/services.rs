//! Windows services.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_NOT_ACTIVE};
use windows::Win32::System::Services::{
    ChangeServiceConfig2W, ChangeServiceConfigW, ControlService, ENUM_SERVICE_STATUS_PROCESSW, ENUM_SERVICE_STATUSW,
    ENUM_SERVICE_TYPE, EnumDependentServicesW, EnumServicesStatusExW, OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW,
    QueryServiceConfig2W, QueryServiceConfigW, QueryServiceStatus, SC_ENUM_PROCESS_INFO, SC_HANDLE, SC_MANAGER_CONNECT,
    SC_MANAGER_ENUMERATE_SERVICE, SERVICE_ACTIVE, SERVICE_AUTO_START, SERVICE_CHANGE_CONFIG, SERVICE_CONFIG,
    SERVICE_CONFIG_DELAYED_AUTO_START_INFO, SERVICE_CONFIG_DESCRIPTION, SERVICE_CONTROL_STOP, SERVICE_DELAYED_AUTO_START_INFO,
    SERVICE_DEMAND_START, SERVICE_DESCRIPTIONW, SERVICE_DISABLED, SERVICE_ENUMERATE_DEPENDENTS, SERVICE_ERROR, SERVICE_NO_CHANGE,
    SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS, SERVICE_START, SERVICE_START_TYPE, SERVICE_STATE_ALL, SERVICE_STATUS,
    SERVICE_STATUS_CURRENT_STATE, SERVICE_STOP, SERVICE_WIN32, StartServiceW,
};
use windows::core::{HSTRING, Owned};

use crate::{Error, Result, files, t, text, win};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Stopped,
    Starting,
    Stopping,
    Running,
    Resuming,
    Pausing,
    Paused,
}

impl From<SERVICE_STATUS_CURRENT_STATE> for State {
    fn from(state: SERVICE_STATUS_CURRENT_STATE) -> Self {
        match state.0 {
            2 => Self::Starting,
            3 => Self::Stopping,
            4 => Self::Running,
            5 => Self::Resuming,
            6 => Self::Pausing,
            7 => Self::Paused,
            _ => Self::Stopped,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StartType {
    AutomaticDelayed,
    Automatic,
    Manual,
    Disabled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    Start,
    Stop,
    Restart,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Service {
    pub id: String,
    pub name: String,
    pub description: String,
    pub state: State,
    pub pid: u32,
    pub start_type: StartType,
    pub program: Option<String>,
    /// Part of Windows rather than of a program that was installed later.
    pub windows: bool,
}

struct Details {
    start_type: StartType,
    command: String,
    description: String,
}

pub fn list() -> Result<Vec<Service>> {
    let manager = manager(SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE)?;
    let list = |buffer: Option<&mut [u8]>, needed: &mut u32, count: &mut u32| {
        let mut resume = 0u32;
        let (level, kinds, states) = (SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_STATE_ALL);
        unsafe { EnumServicesStatusExW(*manager, level, kinds, states, buffer, needed, count, Some(&mut resume), None) }
    };
    let (mut needed, mut count) = (0u32, 0u32);
    let _ = list(None, &mut needed, &mut count);
    // Some room to spare: a service may appear between the two calls.
    let mut buffer = win::Buffer::new(needed as usize + 65_536);
    list(Some(buffer.bytes()), &mut needed, &mut count)?;
    let entries = unsafe { std::slice::from_raw_parts(buffer.ptr::<ENUM_SERVICE_STATUS_PROCESSW>(), count as usize) };
    let mut services: Vec<Service> = entries
        .iter()
        .filter_map(|entry| {
            let (id, name) = unsafe { (win::copy(entry.lpServiceName), win::copy(entry.lpDisplayName)) };
            let details = details(*manager, &id)?;
            let status = &entry.ServiceStatusProcess;
            Some(Service {
                state: status.dwCurrentState.into(),
                pid: status.dwProcessId,
                start_type: details.start_type,
                program: files::executable_of(&details.command),
                windows: belongs_to_windows(&details.command),
                description: details.description,
                id,
                name,
            })
        })
        .collect();
    services.sort_by(|a, b| text::compare(&a.name, &b.name));
    Ok(services)
}

fn belongs_to_windows(command: &str) -> bool {
    static KNOWN: LazyLock<Mutex<HashMap<String, bool>>> = LazyLock::new(Mutex::default);
    let Some(program) = files::executable_of(command) else {
        let command = command.to_lowercase();
        return command.contains("svchost") || command.contains(r"\system32\");
    };
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    *known.entry(program.to_lowercase()).or_insert_with_key(|path| {
        if [r"\program files\windows ", r"\edgeupdate\", r"\microsoft\edge"].iter().any(|part| path.contains(part)) {
            return true;
        }
        let windows = win::windows_folder().to_string_lossy().to_lowercase() + "\\";
        // Driver services, like the one of the graphics card, also live in System32 but don't belong to Windows.
        if !path.starts_with(&windows) || path.contains(r"\driverstore\") {
            return false;
        }
        files::version_text(&program, "CompanyName").is_none_or(|company| company.to_lowercase().contains("microsoft"))
    })
}

fn manager(access: u32) -> Result<Owned<SC_HANDLE>> {
    Ok(unsafe { Owned::new(OpenSCManagerW(None, None, access)?) })
}

fn open(id: &str, access: u32) -> Result<Owned<SC_HANDLE>> {
    let manager = manager(SC_MANAGER_CONNECT)?;
    Ok(unsafe { Owned::new(OpenServiceW(*manager, &HSTRING::from(id), access)?) })
}

fn details(manager: SC_HANDLE, id: &str) -> Option<Details> {
    unsafe {
        let service = Owned::new(OpenServiceW(manager, &HSTRING::from(id), SERVICE_QUERY_CONFIG).ok()?);
        let mut needed = 0u32;
        let _ = QueryServiceConfigW(*service, None, 0, &mut needed);
        let mut buffer = win::Buffer::new(needed as usize);
        let config = buffer.ptr::<QUERY_SERVICE_CONFIGW>();
        QueryServiceConfigW(*service, Some(config), buffer.len(), &mut needed).ok()?;
        let command = win::copy((*config).lpBinaryPathName);
        let start_type = match (*config).dwStartType {
            SERVICE_DEMAND_START => StartType::Manual,
            SERVICE_DISABLED => StartType::Disabled,
            _ => {
                let delayed = extra(*service, SERVICE_CONFIG_DELAYED_AUTO_START_INFO)
                    .is_some_and(|mut b| (*b.ptr::<SERVICE_DELAYED_AUTO_START_INFO>()).fDelayedAutostart.as_bool());
                if delayed { StartType::AutomaticDelayed } else { StartType::Automatic }
            }
        };
        let description = extra(*service, SERVICE_CONFIG_DESCRIPTION)
            .map(|mut b| win::copy((*b.ptr::<SERVICE_DESCRIPTIONW>()).lpDescription))
            .unwrap_or_default();
        Some(Details { start_type, command, description })
    }
}

fn extra(service: SC_HANDLE, level: SERVICE_CONFIG) -> Option<win::Buffer> {
    let mut needed = 0u32;
    let _ = unsafe { QueryServiceConfig2W(service, level, None, &mut needed) };
    let mut buffer = win::Buffer::new(needed as usize);
    if buffer.is_empty() {
        return None;
    }
    unsafe { QueryServiceConfig2W(service, level, Some(buffer.bytes()), &mut needed) }.ok()?;
    Some(buffer)
}

fn status(service: SC_HANDLE) -> Result<State> {
    let mut status = SERVICE_STATUS::default();
    unsafe { QueryServiceStatus(service, &mut status)? };
    Ok(status.dwCurrentState.into())
}

pub fn state(id: &str) -> Result<State> {
    status(*open(id, SERVICE_QUERY_STATUS)?)
}

pub fn start_type(id: &str) -> Result<StartType> {
    let manager = manager(SC_MANAGER_CONNECT)?;
    details(*manager, id).map(|d| d.start_type).ok_or_else(|| Error::win32(1060))
}

pub fn run(id: &str, step: Step) -> Result<()> {
    match step {
        Step::Start => start(id),
        Step::Stop => stop(id).map(drop),
        Step::Restart => {
            let dependents = stop(id)?;
            start(id)?;
            dependents.iter().rev().try_for_each(|dependent| start(dependent))
        }
    }
}

fn wait_for(service: SC_HANDLE, target: State) -> Result<()> {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        let now = status(service)?;
        if now == target {
            return Ok(());
        }
        if target == State::Running && now == State::Stopped {
            return Err(Error::with_code(1053, t!("The service started but stopped right away")));
        }
        if Instant::now() > end {
            return Err(Error::win32(1053));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn start(id: &str) -> Result<()> {
    let service = open(id, SERVICE_START | SERVICE_QUERY_STATUS)?;
    if status(*service)? == State::Running {
        return Ok(());
    }
    match unsafe { StartServiceW(*service, None) } {
        Err(e) if e.code() != ERROR_SERVICE_ALREADY_RUNNING.to_hresult() => Err(e.into()),
        _ => wait_for(*service, State::Running),
    }
}

/// Stops the running services that depend on it first and returns them.
fn stop(id: &str) -> Result<Vec<String>> {
    let dependents = running_dependents(id)?;
    for dependent in &dependents {
        stop_one(dependent)?;
    }
    stop_one(id)?;
    Ok(dependents)
}

fn running_dependents(id: &str) -> Result<Vec<String>> {
    let service = open(id, SERVICE_ENUMERATE_DEPENDENTS)?;
    let (mut needed, mut count) = (0u32, 0u32);
    let _ = unsafe { EnumDependentServicesW(*service, SERVICE_ACTIVE, None, 0, &mut needed, &mut count) };
    if needed == 0 {
        return Ok(Vec::new());
    }
    let mut buffer = win::Buffer::new(needed as usize);
    let first = buffer.ptr::<ENUM_SERVICE_STATUSW>();
    unsafe {
        EnumDependentServicesW(*service, SERVICE_ACTIVE, Some(first), buffer.len(), &mut needed, &mut count)?;
        Ok(std::slice::from_raw_parts(first, count as usize).iter().map(|s| win::copy(s.lpServiceName)).collect())
    }
}

fn stop_one(id: &str) -> Result<()> {
    let service = open(id, SERVICE_STOP | SERVICE_QUERY_STATUS)?;
    if status(*service)? == State::Stopped {
        return Ok(());
    }
    match unsafe { ControlService(*service, SERVICE_CONTROL_STOP, &mut SERVICE_STATUS::default()) } {
        Err(e) if e.code() != ERROR_SERVICE_NOT_ACTIVE.to_hresult() => Err(e.into()),
        _ => wait_for(*service, State::Stopped),
    }
}

pub fn set_start_type(id: &str, start_type: StartType) -> Result<()> {
    let service = open(id, SERVICE_CHANGE_CONFIG)?;
    let value = match start_type {
        StartType::Automatic | StartType::AutomaticDelayed => SERVICE_AUTO_START,
        StartType::Manual => SERVICE_DEMAND_START,
        StartType::Disabled => SERVICE_DISABLED,
    };
    change_start_type(*service, value)?;
    if value == SERVICE_AUTO_START {
        let info = SERVICE_DELAYED_AUTO_START_INFO { fDelayedAutostart: (start_type == StartType::AutomaticDelayed).into() };
        let info: *const SERVICE_DELAYED_AUTO_START_INFO = &info;
        unsafe { ChangeServiceConfig2W(*service, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, Some(info.cast()))? };
    }
    Ok(())
}

fn change_start_type(service: SC_HANDLE, start_type: SERVICE_START_TYPE) -> Result<()> {
    let (same_type, same_error) = (ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE), SERVICE_ERROR(SERVICE_NO_CHANGE));
    unsafe { ChangeServiceConfigW(service, same_type, start_type, same_error, None, None, None, None, None, None, None)? };
    Ok(())
}
