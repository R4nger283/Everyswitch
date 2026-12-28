//! The parts of the computer that Device Manager shows.

use serde::Serialize;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_DEVNODE_STATUS_FLAGS, CM_Disable_DevNode, CM_Enable_DevNode, CM_Get_DevNode_Status, CM_LOCATE_DEVNODE_NORMAL,
    CM_Locate_DevNodeW, CM_MapCrToWin32Err, CM_PROB, CONFIGRET, CR_SUCCESS, DIGCF_ALLCLASSES, DIGCF_PRESENT, HDEVINFO,
    SETUP_DI_REGISTRY_PROPERTY, SP_DEVINFO_DATA, SPDRP_CLASS, SPDRP_DEVICEDESC, SPDRP_FRIENDLYNAME, SetupDiDestroyDeviceInfoList,
    SetupDiEnumDeviceInfo, SetupDiGetClassDevsW, SetupDiGetDeviceInstanceIdW, SetupDiGetDeviceRegistryPropertyW,
};
use windows::core::{HSTRING, PCWSTR};

use crate::{Error, Result, t, text, win};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    pub group: String,
    pub enabled: bool,
    pub problem: Option<String>,
    /// Parts without which the computer can't be used have no switch.
    pub can_disable: bool,
}

/// The heading a device appears under and whether it may be turned off. `None`: not shown at all.
fn group_of(class: &str) -> Option<(String, bool)> {
    Some(match class.to_lowercase().as_str() {
        "camera" | "image" => (t!("Camera"), true),
        "audioendpoint" => (t!("Speakers and microphone"), true),
        "media" => (t!("Sound card"), true),
        "bluetooth" => (t!("Bluetooth"), true),
        "net" => (t!("Network"), true),
        "printer" => (t!("Printer"), true),
        "biometric" => (t!("Fingerprint and face"), true),
        "wpd" => (t!("Phone and portable"), true),
        "xboxcomposite" | "xnacomposite" => (t!("Game controller"), true),
        "monitor" => (t!("Monitor"), false),
        "display" => (t!("Graphics card"), false),
        "keyboard" => (t!("Keyboard"), false),
        "mouse" => (t!("Mouse"), false),
        "diskdrive" => (t!("Disk"), false),
        _ => return None,
    })
}

/// Has a plug, unlike the adapters that VPNs and Windows itself invent.
pub fn is_hardware(id: &str) -> bool {
    let id = id.to_uppercase();
    id.starts_with(r"PCI\") || id.starts_with(r"USB\")
}

pub fn list() -> Result<Vec<Device>> {
    let mut devices = Vec::new();
    unsafe {
        let set = SetupDiGetClassDevsW(None, PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_ALLCLASSES)?;
        for i in 0.. {
            let mut data = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
            if SetupDiEnumDeviceInfo(set, i, &mut data).is_err() {
                break;
            }
            devices.extend(read(set, &data));
        }
        SetupDiDestroyDeviceInfoList(set)?;
    }
    devices.sort_by(|a, b| {
        let by_group = b.can_disable.cmp(&a.can_disable).then_with(|| text::compare(&a.group, &b.group));
        by_group.then_with(|| text::compare(&a.name, &b.name))
    });
    Ok(devices)
}

unsafe fn read(set: HDEVINFO, data: &SP_DEVINFO_DATA) -> Option<Device> {
    let class = property(set, data, SPDRP_CLASS)?;
    let (group, can_disable) = group_of(&class)?;
    let mut id = [0u16; 512];
    SetupDiGetDeviceInstanceIdW(set, data, Some(&mut id), None).ok()?;
    let id = win::text(&id);
    // Virtual adapters like "WAN Miniport" and the inner parts of Bluetooth mean nothing to anybody.
    if class.eq_ignore_ascii_case("Net") && !is_hardware(&id) || class.eq_ignore_ascii_case("Bluetooth") && id.starts_with(r"BTH\") {
        return None;
    }
    let name = property(set, data, SPDRP_FRIENDLYNAME).or_else(|| property(set, data, SPDRP_DEVICEDESC));
    let problem = problem_of(data.DevInst).unwrap_or_default();
    Some(Device {
        id,
        name: name.unwrap_or_else(|| t!("Unnamed device")),
        group,
        enabled: !is_off(problem),
        problem: (problem != 0 && !is_off(problem)).then(|| t!("Windows reports a problem (code {0})", problem)),
        can_disable,
    })
}

unsafe fn property(set: HDEVINFO, data: &SP_DEVINFO_DATA, which: SETUP_DI_REGISTRY_PROPERTY) -> Option<String> {
    let mut buffer = win::Buffer::new(1024);
    SetupDiGetDeviceRegistryPropertyW(set, data, which, None, Some(buffer.bytes()), None).ok()?;
    let units = std::slice::from_raw_parts(buffer.ptr::<u16>(), 512);
    Some(win::text(units)).filter(|text| !text.is_empty())
}

/// 22: turned off by somebody, 29: turned off in the BIOS.
fn is_off(problem: u32) -> bool {
    matches!(problem, 22 | 29)
}

/// The number Device Manager shows as "Code 22", or 0. `None` when the device isn't there.
fn problem_of(node: u32) -> Option<u32> {
    const HAS_PROBLEM: u32 = 0x400;
    let (mut status, mut problem) = (CM_DEVNODE_STATUS_FLAGS::default(), CM_PROB::default());
    let result = unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, node, 0) };
    (result == CR_SUCCESS).then_some(if status.0 & HAS_PROBLEM != 0 { problem.0 } else { 0 })
}

fn locate(id: &str) -> std::result::Result<u32, u32> {
    let mut node = 0u32;
    match unsafe { CM_Locate_DevNodeW(&mut node, &HSTRING::from(id), CM_LOCATE_DEVNODE_NORMAL) } {
        CR_SUCCESS => Ok(node),
        error => Err(error.0),
    }
}

/// `None` when the device isn't plugged in.
pub fn is_enabled(id: &str) -> Option<bool> {
    locate(id).ok().and_then(problem_of).map(|problem| !is_off(problem))
}

pub fn name_of(id: &str) -> Option<String> {
    list().ok()?.into_iter().find(|device| device.id.eq_ignore_ascii_case(id)).map(|device| device.name)
}

pub fn may_disable(id: &str) -> bool {
    list().is_ok_and(|devices| devices.iter().any(|d| d.can_disable && d.id.eq_ignore_ascii_case(id)))
}

pub fn set(id: &str, enabled: bool) -> Result<()> {
    const DONT_ASK: u32 = 0x4;
    const STAY_OFF_AFTER_RESTART: u32 = 0x8;
    const NOT_FOUND: u32 = 0x0D;
    const REFUSED: u32 = 0x17;
    const ACCESS_DENIED: u32 = 0x33;
    let result = locate(id).and_then(|node| {
        let result = unsafe {
            if enabled { CM_Enable_DevNode(node, 0) } else { CM_Disable_DevNode(node, DONT_ASK | STAY_OFF_AFTER_RESTART) }
        };
        if result == CR_SUCCESS { Ok(()) } else { Err(result.0) }
    });
    result.map_err(|error| match error {
        REFUSED => Error::with_code(170, t!("The device is in use and could not be turned off")),
        NOT_FOUND => Error::with_code(1167, t!("The device is not plugged in")),
        ACCESS_DENIED => Error::win32(5),
        error => Error::win32(unsafe { CM_MapCrToWin32Err(CONFIGRET(error), 31) } as i32),
    })
}
