//! Settings that live behind a Windows call instead of the registry: mouse, keyboard, animations, the taskbar.

use std::ffi::c_void;

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::LPARAM;
use windows::Win32::UI::Accessibility::{SKF_HOTKEYACTIVE, STICKYKEYS};
use windows::Win32::UI::Shell::{ABM_GETSTATE, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SPI_GETKEYBOARDDELAY, SPI_GETKEYBOARDSPEED, SPI_GETMOUSE, SPI_GETMOUSESPEED, SPI_GETSTICKYKEYS,
    SPI_GETWHEELSCROLLLINES, SPI_SETCLIENTAREAANIMATION, SPI_SETKEYBOARDDELAY, SPI_SETKEYBOARDSPEED, SPI_SETMOUSE,
    SPI_SETMOUSESPEED, SPI_SETSTICKYKEYS, SPI_SETWHEELSCROLLLINES, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE,
    SYSTEM_PARAMETERS_INFO_ACTION, SystemParametersInfoW,
};

use crate::Result;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Number {
    MouseSpeed,
    WheelLines,
    KeyRepeat,
    KeyDelay,
}

impl Number {
    pub const ALL: [Self; 4] = [Self::MouseSpeed, Self::WheelLines, Self::KeyRepeat, Self::KeyDelay];

    pub fn range(self) -> (u32, u32) {
        match self {
            Self::MouseSpeed => (1, 20),
            Self::WheelLines => (1, 50),
            Self::KeyRepeat => (0, 31),
            Self::KeyDelay => (0, 3),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Switch {
    Animations,
    MouseAcceleration,
    StickyKeys,
    TaskbarAutoHide,
}

fn read<T>(action: SYSTEM_PARAMETERS_INFO_ACTION, size: u32, value: &mut T) -> Result<()> {
    let target: *mut T = value;
    Ok(unsafe { SystemParametersInfoW(action, size, Some(target.cast()), Default::default()) }?)
}

/// Saves the value for the user and tells every program about it.
fn write(action: SYSTEM_PARAMETERS_INFO_ACTION, number: u32, value: Option<*mut c_void>) -> Result<()> {
    Ok(unsafe { SystemParametersInfoW(action, number, value, SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) }?)
}

pub fn number(name: Number) -> Result<u32> {
    let mut value = 0u32;
    let action = match name {
        Number::MouseSpeed => SPI_GETMOUSESPEED,
        Number::WheelLines => SPI_GETWHEELSCROLLLINES,
        Number::KeyRepeat => SPI_GETKEYBOARDSPEED,
        Number::KeyDelay => SPI_GETKEYBOARDDELAY,
    };
    read(action, 0, &mut value)?;
    Ok(value)
}

pub fn set_number(name: Number, value: u32) -> Result<()> {
    let (lowest, highest) = name.range();
    let value = value.clamp(lowest, highest);
    match name {
        // This one wants the number in place of the pointer.
        Number::MouseSpeed => write(SPI_SETMOUSESPEED, 0, Some(value as usize as *mut c_void)),
        Number::WheelLines => write(SPI_SETWHEELSCROLLLINES, value, None),
        Number::KeyRepeat => write(SPI_SETKEYBOARDSPEED, value, None),
        Number::KeyDelay => write(SPI_SETKEYBOARDDELAY, value, None),
    }
}

fn sticky_keys() -> Result<STICKYKEYS> {
    let mut keys = STICKYKEYS { cbSize: size_of::<STICKYKEYS>() as u32, ..Default::default() };
    read(SPI_GETSTICKYKEYS, keys.cbSize, &mut keys)?;
    Ok(keys)
}

fn taskbar() -> (APPBARDATA, usize) {
    let mut data = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, ..Default::default() };
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) };
    (data, state)
}

pub fn switch(name: Switch) -> Result<bool> {
    match name {
        Switch::Animations => {
            let mut on = 0i32;
            read(SPI_GETCLIENTAREAANIMATION, 0, &mut on)?;
            Ok(on != 0)
        }
        Switch::MouseAcceleration => {
            let mut mouse = [0i32; 3];
            read(SPI_GETMOUSE, 0, &mut mouse)?;
            Ok(mouse[2] != 0)
        }
        Switch::StickyKeys => Ok(sticky_keys()?.dwFlags.0 & SKF_HOTKEYACTIVE.0 != 0),
        Switch::TaskbarAutoHide => Ok(taskbar().1 & ABS_AUTOHIDE as usize != 0),
    }
}

pub fn set_switch(name: Switch, on: bool) -> Result<()> {
    match name {
        Switch::Animations => write(SPI_SETCLIENTAREAANIMATION, 0, Some(usize::from(on) as *mut c_void)),
        Switch::MouseAcceleration => {
            let mut mouse = if on { [6i32, 10, 1] } else { [0, 0, 0] };
            write(SPI_SETMOUSE, 0, Some(mouse.as_mut_ptr().cast()))
        }
        Switch::StickyKeys => {
            let mut keys = sticky_keys()?;
            keys.dwFlags.0 = if on { keys.dwFlags.0 | SKF_HOTKEYACTIVE.0 } else { keys.dwFlags.0 & !SKF_HOTKEYACTIVE.0 };
            write(SPI_SETSTICKYKEYS, keys.cbSize, Some((&raw mut keys).cast()))
        }
        Switch::TaskbarAutoHide => {
            let (mut data, state) = taskbar();
            let hide = ABS_AUTOHIDE as usize;
            data.lParam = LPARAM(if on { state | hide } else { state & !hide } as isize);
            unsafe { SHAppBarMessage(ABM_SETSTATE, &mut data) };
            Ok(())
        }
    }
}
