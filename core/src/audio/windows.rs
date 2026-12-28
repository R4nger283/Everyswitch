//! Core Audio. Every program has a session for each device it plays on.

use std::collections::BTreeMap;

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::S_OK;
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::{
    AudioSessionStateExpired, DEVICE_STATE_ACTIVE, EDataFlow, ERole, IAudioSessionControl, IAudioSessionControl2,
    IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eCapture,
    eCommunications, eConsole, eMultimedia, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, STGM_READ};
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, Interface, PCWSTR};

use super::{Device, Fader, MASTER, MICROPHONE, State, missing};
use crate::{Result, files, processes, t, text, win};

const WINDOWS_SOUNDS: &str = "windows";

/// The interface behind the "set as default" button of Windows. It has no documentation, but it has stayed the
/// same since Windows 7 and every program of this kind uses it.
#[windows::core::interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn unused_1(&self) -> HRESULT;
    fn unused_2(&self) -> HRESULT;
    fn unused_3(&self) -> HRESULT;
    fn unused_4(&self) -> HRESULT;
    fn unused_5(&self) -> HRESULT;
    fn unused_6(&self) -> HRESULT;
    fn unused_7(&self) -> HRESULT;
    fn unused_8(&self) -> HRESULT;
    fn unused_9(&self) -> HRESULT;
    fn unused_10(&self) -> HRESULT;
    fn set_default_endpoint(&self, device: PCWSTR, role: ERole) -> HRESULT;
}

const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

enum Control {
    Endpoint(IAudioEndpointVolume),
    Session(ISimpleAudioVolume),
}

struct Channel {
    id: String,
    name: String,
    path: Option<String>,
    /// A program can have several sessions, like Chrome and Discord do.
    controls: Vec<Control>,
    meters: Vec<IAudioMeterInformation>,
}

pub struct Desk {
    enumerator: Option<IMMDeviceEnumerator>,
    channels: Vec<Channel>,
    outputs: Vec<Device>,
    inputs: Vec<Device>,
}

impl Desk {
    pub fn new() -> Self {
        win::init_com();
        Self { enumerator: None, channels: Vec::new(), outputs: Vec::new(), inputs: Vec::new() }
    }

    pub fn state(&self) -> State {
        State {
            faders: self.channels.iter().map(Channel::fader).collect(),
            outputs: self.outputs.clone(),
            inputs: self.inputs.clone(),
        }
    }

    pub fn peaks(&self) -> Vec<f32> {
        self.channels.iter().map(Channel::peak).collect()
    }

    /// The faders read their values themselves, so nothing gets old between two scans.
    pub fn has_news(&self) -> bool {
        false
    }

    /// Meters cost nothing while nobody asks them.
    pub fn rest(&self) {}

    pub fn set_level(&self, id: &str, level: f32) -> Result<()> {
        self.change(id, |control| match control {
            Control::Endpoint(volume) => unsafe { volume.SetMasterVolumeLevelScalar(level, &GUID::zeroed()) },
            Control::Session(volume) => unsafe { volume.SetMasterVolume(level, &GUID::zeroed()) },
        })
    }

    pub fn set_muted(&self, id: &str, muted: bool) -> Result<()> {
        self.change(id, |control| match control {
            Control::Endpoint(volume) => unsafe { volume.SetMute(muted, &GUID::zeroed()) },
            Control::Session(volume) => unsafe { volume.SetMute(muted, &GUID::zeroed()) },
        })
    }

    fn change(&self, id: &str, work: impl Fn(&Control) -> windows::core::Result<()>) -> Result<()> {
        let channel = self.channels.iter().find(|channel| channel.id == id).ok_or_else(|| missing(id))?;
        Ok(channel.controls.iter().try_for_each(work)?)
    }

    pub fn defaults_like(&mut self, device: &str) -> Result<Option<(String, Option<String>)>> {
        // Core Audio ids begin with the direction.
        let flow = if device.starts_with("{0.0.1.") { eCapture } else { eRender };
        let enumerator = self.enumerator()?;
        let device = default_device(&enumerator, flow, eMultimedia);
        let calls = default_device(&enumerator, flow, eCommunications).filter(|calls| device.as_ref() != Some(calls));
        Ok(device.map(|device| (device, calls)))
    }

    pub fn make_default(&self, device: &str, calls: Option<&str>) -> Result<()> {
        let choices = [(eConsole, device), (eMultimedia, device), (eCommunications, calls.unwrap_or(device))];
        unsafe {
            let policy: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL)?;
            for (role, id) in choices {
                policy.set_default_endpoint(PCWSTR(HSTRING::from(id).as_ptr()), role).ok()?;
            }
        }
        Ok(())
    }

    fn enumerator(&mut self) -> Result<IMMDeviceEnumerator> {
        let enumerator = match &self.enumerator {
            Some(enumerator) => enumerator.clone(),
            None => unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? },
        };
        self.enumerator = Some(enumerator.clone());
        Ok(enumerator)
    }

    pub fn scan(&mut self) -> Result<()> {
        let enumerator = self.enumerator()?;
        let outputs = devices(&enumerator, eRender)?;
        self.inputs = devices(&enumerator, eCapture)?.into_iter().map(|(_, device)| device).collect();
        self.channels.clear();
        self.channels.extend(endpoint(&enumerator, eRender, MASTER, t!("Master volume")));
        self.channels.extend(endpoint(&enumerator, eCapture, MICROPHONE, t!("Microphone")));
        let mut programs = BTreeMap::new();
        for (device, _) in &outputs {
            let _ = unsafe { add_programs(device, &mut programs) };
        }
        let mut programs: Vec<Channel> = programs.into_values().collect();
        programs
            .sort_by(|a, b| (a.id == WINDOWS_SOUNDS).cmp(&(b.id == WINDOWS_SOUNDS)).then(text::compare(&a.name, &b.name)));
        self.channels.extend(programs);
        self.outputs = outputs.into_iter().map(|(_, device)| device).collect();
        Ok(())
    }
}

impl Channel {
    fn level_and_mute(&self) -> (f32, bool) {
        let read = |control: &Control| unsafe {
            match control {
                Control::Endpoint(volume) => (volume.GetMasterVolumeLevelScalar(), volume.GetMute()),
                Control::Session(volume) => (volume.GetMasterVolume(), volume.GetMute()),
            }
        };
        // The loudest session is shown; muted means all of them are.
        self.controls.iter().map(read).fold((0.0, true), |(level, muted), (own_level, own_mute)| {
            (level.max(own_level.unwrap_or_default()), muted && own_mute.is_ok_and(|m| m.as_bool()))
        })
    }

    fn fader(&self) -> Fader {
        let (level, muted) = self.level_and_mute();
        Fader { id: self.id.clone(), name: self.name.clone(), path: self.path.clone(), level, muted }
    }

    fn peak(&self) -> f32 {
        let peak = self.meters.iter().map(|meter| unsafe { meter.GetPeakValue() }.unwrap_or_default()).fold(0.0, f32::max);
        // The meter of a program measures before its own fader.
        if matches!(self.controls.first(), Some(Control::Session(_))) { peak * self.level_and_mute().0 } else { peak }
    }
}

fn id_of(device: &IMMDevice) -> windows::core::Result<String> {
    unsafe { device.GetId().map(|id| win::take(id)) }
}

fn default_device(enumerator: &IMMDeviceEnumerator, flow: EDataFlow, role: ERole) -> Option<String> {
    unsafe { enumerator.GetDefaultAudioEndpoint(flow, role) }.and_then(|device| id_of(&device)).ok()
}

fn devices(enumerator: &IMMDeviceEnumerator, flow: EDataFlow) -> Result<Vec<(IMMDevice, Device)>> {
    unsafe {
        let default = default_device(enumerator, flow, eMultimedia);
        let all = enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
        let read = |i| {
            let device = all.Item(i).ok()?;
            let id = id_of(&device).ok()?;
            let name = device.OpenPropertyStore(STGM_READ).and_then(|store| store.GetValue(&PKEY_Device_FriendlyName));
            let name = name.map(|name| name.to_string()).ok().filter(|name| !name.is_empty());
            let is_default = default.as_ref() == Some(&id);
            Some((device, Device { id, name: name.unwrap_or_else(|| t!("Audio device")), is_default }))
        };
        Ok((0..all.GetCount()?).filter_map(read).collect())
    }
}

fn endpoint(enumerator: &IMMDeviceEnumerator, flow: EDataFlow, id: &str, name: String) -> Option<Channel> {
    unsafe {
        let device = enumerator.GetDefaultAudioEndpoint(flow, eMultimedia).ok()?;
        let controls = vec![Control::Endpoint(device.Activate(CLSCTX_ALL, None).ok()?)];
        let meters = device.Activate(CLSCTX_ALL, None).into_iter().collect();
        Some(Channel { id: id.to_owned(), name, path: None, controls, meters })
    }
}

unsafe fn add_programs(device: &IMMDevice, programs: &mut BTreeMap<String, Channel>) -> windows::core::Result<()> {
    let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
    let sessions = manager.GetSessionEnumerator()?;
    for i in 0..sessions.GetCount()? {
        if let Ok(session) = sessions.GetSession(i) {
            let _ = add_program(&session, programs);
        }
    }
    Ok(())
}

unsafe fn add_program(
    session: &IAudioSessionControl,
    programs: &mut BTreeMap<String, Channel>,
) -> windows::core::Result<()> {
    if session.GetState()? == AudioSessionStateExpired {
        return Ok(());
    }
    let details: IAudioSessionControl2 = session.cast()?;
    let (id, name, path) = if details.IsSystemSoundsSession() == S_OK {
        (WINDOWS_SOUNDS.to_owned(), t!("Windows sounds"), None)
    } else {
        // Without a path the program has ended, or it belongs to somebody else.
        let Some(path) = processes::path_of(details.GetProcessId()?) else { return Ok(()) };
        (processes::program_id(Some(&path), ""), files::friendly_name(&path), Some(path))
    };
    let empty = || Channel { id: id.clone(), name, path, controls: Vec::new(), meters: Vec::new() };
    let channel = programs.entry(id.clone()).or_insert_with(empty);
    channel.controls.push(Control::Session(session.cast()?));
    channel.meters.extend(session.cast::<IAudioMeterInformation>());
    Ok(())
}
