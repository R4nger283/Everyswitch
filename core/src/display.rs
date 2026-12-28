//! Monitors, resolutions and the brightness of the monitor itself.

use std::collections::BTreeMap;
use std::sync::mpsc::{self, Sender};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, DISPLAYCONFIG_DEVICE_INFO_HEADER,
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME,
    DestroyPhysicalMonitors, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, GetMonitorBrightness, GetMonitorContrast,
    GetNumberOfPhysicalMonitorsFromHMONITOR, GetPhysicalMonitorsFromHMONITOR, PHYSICAL_MONITOR, QDC_ONLY_ACTIVE_PATHS,
    QueryDisplayConfig, SetMonitorBrightness, SetMonitorContrast,
};
use windows::Win32::Foundation::{HANDLE, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CDS_TEST, CDS_TYPE, CDS_UPDATEREGISTRY, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_BADMODE, DISP_CHANGE_RESTART,
    DISP_CHANGE_SUCCESSFUL, DISPLAY_DEVICE_ATTACHED_TO_DESKTOP, DISPLAY_DEVICE_PRIMARY_DEVICE, DISPLAY_DEVICEW,
    DM_DISPLAYFREQUENCY, DM_PELSHEIGHT, DM_PELSWIDTH, ENUM_CURRENT_SETTINGS, ENUM_DISPLAY_SETTINGS_MODE, ENUM_REGISTRY_SETTINGS,
    EnumDisplayDevicesW, EnumDisplayMonitors, EnumDisplaySettingsExW, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetShellWindow, SC_MONITORPOWER, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SYSCOMMAND,
};
use windows::core::{BOOL, HSTRING, PCWSTR};

use crate::{Error, Result, t, win};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub hz: u32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Monitor {
    /// The name Windows uses, like `\\.\DISPLAY1`.
    pub device: String,
    pub name: String,
    pub main: bool,
    pub current: Mode,
    /// Largest first.
    pub modes: Vec<Mode>,
}

pub fn monitors() -> Result<Vec<Monitor>> {
    let names = monitor_names();
    let mut monitors = Vec::new();
    for i in 0.. {
        let mut device = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), i, &mut device, 0) }.as_bool() {
            break;
        }
        if !device.StateFlags.contains(DISPLAY_DEVICE_ATTACHED_TO_DESKTOP) {
            continue;
        }
        let id = win::text(&device.DeviceName);
        let settings = (0..).map_while(|n| settings(&id, ENUM_DISPLAY_SETTINGS_MODE(n)));
        let mut modes: Vec<Mode> =
            settings.filter(|s| s.dmBitsPerPel == 32 && s.dmDisplayFrequency > 1).map(|s| mode_of(&s)).collect();
        modes.sort_by_key(|m| std::cmp::Reverse((u64::from(m.width) * u64::from(m.height), m.width, m.hz)));
        modes.dedup();
        let name = names.get(&id).filter(|name| !name.is_empty()).cloned();
        monitors.push(Monitor {
            name: name.unwrap_or_else(|| t!("Monitor {0}", monitors.len() + 1)),
            main: device.StateFlags.contains(DISPLAY_DEVICE_PRIMARY_DEVICE),
            current: current_mode(&id)?,
            device: id,
            modes,
        });
    }
    Ok(monitors)
}

fn settings(device: &str, which: ENUM_DISPLAY_SETTINGS_MODE) -> Option<DEVMODEW> {
    let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    let found = unsafe { EnumDisplaySettingsExW(&HSTRING::from(device), which, &mut mode, Default::default()) };
    found.as_bool().then_some(mode)
}

fn mode_of(settings: &DEVMODEW) -> Mode {
    Mode { width: settings.dmPelsWidth, height: settings.dmPelsHeight, hz: settings.dmDisplayFrequency }
}

fn current_settings(device: &str) -> Result<DEVMODEW> {
    settings(device, ENUM_CURRENT_SETTINGS).ok_or_else(|| Error::new(t!("This monitor is no longer connected")))
}

pub fn current_mode(device: &str) -> Result<Mode> {
    current_settings(device).map(|settings| mode_of(&settings))
}

/// The mode Windows comes back to. Differs from the current one while a mode is being tried out.
pub fn saved_mode(device: &str) -> Result<Mode> {
    settings(device, ENUM_REGISTRY_SETTINGS).map_or_else(|| current_mode(device), |settings| Ok(mode_of(&settings)))
}

/// Without `keep` the mode is only tried out, and [`restore`] brings the saved one back.
pub fn set_mode(device: &str, mode: Mode, keep: bool) -> Result<()> {
    let mut settings = current_settings(device)?;
    (settings.dmPelsWidth, settings.dmPelsHeight, settings.dmDisplayFrequency) = (mode.width, mode.height, mode.hz);
    settings.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
    let device = HSTRING::from(device);
    let change = |flags| unsafe { ChangeDisplaySettingsExW(&device, Some(&settings), None, flags, None) };
    let mut result = change(CDS_TEST);
    if result == DISP_CHANGE_SUCCESSFUL {
        result = change(if keep { CDS_UPDATEREGISTRY } else { CDS_TYPE::default() });
    }
    match result {
        DISP_CHANGE_SUCCESSFUL => Ok(()),
        DISP_CHANGE_RESTART => Err(Error::new(t!("This change needs a restart"))),
        DISP_CHANGE_BADMODE => Err(Error::new(t!("The monitor does not support this mode"))),
        _ => Err(Error::new(t!("The graphics card did not accept this mode"))),
    }
}

/// Goes back to the mode that is saved in Windows.
pub fn restore(device: &str) {
    unsafe { ChangeDisplaySettingsExW(&HSTRING::from(device), None, None, CDS_TYPE::default(), None) };
}

/// Counts the trials, so that an old one doesn't end a new one.
static TRIAL: Mutex<u64> = Mutex::new(0);

/// Shows a mode for a moment. Without [`keep_trial`] the old one comes back by itself, because with a picture that
/// can't be seen nobody finds the button for it.
pub fn try_mode(device: &str, mode: Mode, time: Duration) -> Result<()> {
    set_mode(device, mode, false)?;
    let number = next_trial();
    let device = device.to_owned();
    std::thread::spawn(move || {
        std::thread::sleep(time);
        if *TRIAL.lock().unwrap_or_else(PoisonError::into_inner) == number {
            restore(&device);
        }
    });
    Ok(())
}

/// The mode that is being tried out stays until something else changes it.
pub fn keep_trial() {
    next_trial();
}

fn next_trial() -> u64 {
    let mut trial = TRIAL.lock().unwrap_or_else(PoisonError::into_inner);
    *trial += 1;
    *trial
}

/// Turns the screen off. Moving the mouse or pressing a key brings it back.
pub fn turn_off() {
    const OFF: isize = 2;
    std::thread::spawn(|| {
        // A short wait, so that the click itself doesn't wake the screen again.
        std::thread::sleep(Duration::from_millis(700));
        let command = WPARAM(SC_MONITORPOWER as usize);
        unsafe { SendMessageTimeoutW(GetShellWindow(), WM_SYSCOMMAND, command, LPARAM(OFF), SMTO_ABORTIFHUNG, 1000, None) };
    });
}

/// The names written on the monitors, by device.
fn monitor_names() -> BTreeMap<String, String> {
    let (mut path_count, mut mode_count) = (0u32, 0u32);
    let (mut paths, mut modes);
    unsafe {
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count).is_err() {
            return BTreeMap::new();
        }
        paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        let (paths, modes) = (paths.as_mut_ptr(), modes.as_mut_ptr());
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut path_count, paths, &mut mode_count, modes, None).is_err() {
            return BTreeMap::new();
        }
    }
    let name = |path: &DISPLAYCONFIG_PATH_INFO| {
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: path.sourceInfo.adapterId,
                id: path.sourceInfo.id,
            },
            ..Default::default()
        };
        let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                adapterId: path.targetInfo.adapterId,
                id: path.targetInfo.id,
            },
            ..Default::default()
        };
        let found = unsafe {
            DisplayConfigGetDeviceInfo((&raw mut source).cast()) == 0 && DisplayConfigGetDeviceInfo((&raw mut target).cast()) == 0
        };
        found.then(|| (win::text(&source.viewGdiDeviceName), win::text(&target.monitorFriendlyDeviceName)))
    };
    paths.iter().take(path_count as usize).filter_map(name).collect()
}

// ---- the monitor's own settings (DDC/CI) ---------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Control {
    Brightness,
    Contrast,
}

/// In percent. `None` where the monitor doesn't support it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Controls {
    pub device: String,
    pub brightness: Option<u32>,
    pub contrast: Option<u32>,
}

/// `None` as the device means all monitors.
type Setting = (Option<String>, Control);

enum Job {
    Read(Sender<Vec<Controls>>),
    /// Something waits in `PENDING`.
    Write,
}

static PENDING: Mutex<BTreeMap<Setting, u32>> = Mutex::new(BTreeMap::new());

/// Talking to a monitor takes about 50 ms each time, so it all happens on one thread.
static MONITORS: LazyLock<Sender<Job>> = LazyLock::new(|| {
    let (sender, jobs) = mpsc::channel();
    let _ = std::thread::Builder::new().name("monitors".to_owned()).spawn(move || {
        let mut last = Vec::new();
        for job in jobs {
            match job {
                Job::Read(answer) => {
                    last = read_patiently(&last);
                    let _ = answer.send(last.clone());
                }
                Job::Write => write_pending(),
            }
        }
    });
    sender
});

pub fn controls() -> Vec<Controls> {
    let (answer, result) = mpsc::channel();
    let _ = MONITORS.send(Job::Read(answer));
    result.recv().unwrap_or_default()
}

/// Returns at once. While a slider is being dragged only the latest value reaches the monitor.
pub fn set_control(device: Option<&str>, control: Control, percent: u32) {
    let mut pending = PENDING.lock().unwrap_or_else(PoisonError::into_inner);
    pending.insert((device.map(str::to_owned), control), percent.min(100));
    let _ = MONITORS.send(Job::Write);
}

/// A monitor that has answered before is only busy: with a new resolution it takes a few seconds to listen again.
fn read_patiently(last: &[Controls]) -> Vec<Controls> {
    let went_silent = |now: &Controls| {
        let before = last.iter().find(|before| before.device == now.device);
        let lost = |before: Option<u32>, now: Option<u32>| before.is_some() && now.is_none();
        before.is_some_and(|before| lost(before.brightness, now.brightness) || lost(before.contrast, now.contrast))
    };
    let mut now = read_controls();
    for _ in 0..10 {
        if !now.iter().any(went_silent) {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
        now = read_controls();
    }
    now
}

fn read_controls() -> Vec<Controls> {
    let mut all = Vec::new();
    for_each_monitor(|device, monitor| {
        all.push(Controls {
            device: device.to_owned(),
            brightness: range(monitor, Control::Brightness).map(Range::percent),
            contrast: range(monitor, Control::Contrast).map(Range::percent),
        });
    });
    all
}

fn write_pending() {
    let pending = std::mem::take(&mut *PENDING.lock().unwrap_or_else(PoisonError::into_inner));
    if pending.is_empty() {
        return;
    }
    for_each_monitor(|name, monitor| {
        for ((device, control), percent) in &pending {
            if device.as_ref().is_some_and(|device| device != name) {
                continue;
            }
            let Some(range) = range(monitor, *control) else { continue };
            let value = range.lowest + (f64::from(range.highest - range.lowest) * f64::from(*percent) / 100.0).round() as u32;
            unsafe {
                match control {
                    Control::Brightness => SetMonitorBrightness(monitor, value),
                    Control::Contrast => SetMonitorContrast(monitor, value),
                };
            }
        }
    });
}

struct Range {
    lowest: u32,
    now: u32,
    highest: u32,
}

impl Range {
    fn percent(self) -> u32 {
        let part = f64::from(self.now.saturating_sub(self.lowest)) / f64::from(self.highest - self.lowest);
        (part * 100.0).round() as u32
    }
}

fn range(monitor: HANDLE, control: Control) -> Option<Range> {
    let (mut lowest, mut now, mut highest) = (0, 0, 0);
    let answered = unsafe {
        match control {
            Control::Brightness => GetMonitorBrightness(monitor, &mut lowest, &mut now, &mut highest),
            Control::Contrast => GetMonitorContrast(monitor, &mut lowest, &mut now, &mut highest),
        }
    };
    (answered != 0 && highest > lowest).then_some(Range { lowest, now, highest })
}

fn for_each_monitor(mut work: impl FnMut(&str, HANDLE)) {
    unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        (*(list.0 as *mut Vec<HMONITOR>)).push(monitor);
        true.into()
    }
    let mut monitors: Vec<HMONITOR> = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(collect), LPARAM(&raw mut monitors as isize)) };
    for monitor in monitors {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let mut count = 0u32;
        unsafe {
            if !GetMonitorInfoW(monitor, (&raw mut info).cast()).as_bool()
                || GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &mut count).is_err()
            {
                continue;
            }
            let mut physical = vec![PHYSICAL_MONITOR::default(); count as usize];
            if GetPhysicalMonitorsFromHMONITOR(monitor, &mut physical).is_err() {
                continue;
            }
            for one in &physical {
                // The structure is packed, so the handle has to be copied out.
                let handle = one.hPhysicalMonitor;
                work(&win::text(&info.szDevice), handle);
            }
            let _ = DestroyPhysicalMonitors(&physical);
        }
    }
}
