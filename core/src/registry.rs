//! A thin layer over the registry.

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS,
    REG_VALUE_TYPE, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW,
    RegQueryValueExW, RegSetValueExW,
};
use windows::core::{HSTRING, Owned, PWSTR};

use crate::{Error, Result, win};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Root {
    #[serde(rename = "HKCU")]
    User,
    #[serde(rename = "HKLM")]
    Machine,
}

impl Root {
    fn handle(self) -> HKEY {
        match self {
            Self::User => HKEY_CURRENT_USER,
            Self::Machine => HKEY_LOCAL_MACHINE,
        }
    }
}

const TEXT: u32 = 1;
const EXPANDABLE_TEXT: u32 = 2;
const BINARY: u32 = 3;
const DWORD: u32 = 4;

/// A value exactly as the registry holds it, so that writing it back changes nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Value {
    pub kind: u32,
    #[serde(with = "crate::base64::bytes")]
    pub data: Vec<u8>,
}

impl Value {
    pub fn dword(value: u32) -> Self {
        Self { kind: DWORD, data: value.to_le_bytes().to_vec() }
    }

    pub fn binary(data: &[u8]) -> Self {
        Self { kind: BINARY, data: data.to_vec() }
    }

    pub fn text(text: &str) -> Self {
        Self { kind: TEXT, data: text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect() }
    }

    pub fn as_dword(&self) -> Option<u32> {
        match (self.kind, self.data.first_chunk::<4>()) {
            (DWORD, Some(bytes)) => Some(u32::from_le_bytes(*bytes)),
            _ => None,
        }
    }

    pub fn as_text(&self) -> Option<String> {
        if self.kind != TEXT && self.kind != EXPANDABLE_TEXT {
            return None;
        }
        let units: Vec<u16> = self.data.as_chunks().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
        Some(win::text(&units))
    }

    pub fn as_binary(&self) -> Option<&[u8]> {
        (self.kind == BINARY).then_some(self.data.as_slice())
    }
}

pub struct Key(Owned<HKEY>);

impl Key {
    /// Opens a key for reading. `None` when it doesn't exist or isn't ours to read.
    pub fn open(root: Root, path: &str) -> Option<Self> {
        Self::open_with(root.handle(), path, KEY_READ).ok()
    }

    /// Opens a key for writing, only if it already exists.
    pub fn open_for_writing(root: Root, path: &str) -> Result<Option<Self>> {
        match Self::open_with(root.handle(), path, KEY_READ | KEY_WRITE) {
            Ok(key) => Ok(Some(key)),
            Err(error) if error.code == ERROR_FILE_NOT_FOUND.0 as i32 || error.code == ERROR_PATH_NOT_FOUND.0 as i32 => {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    /// Opens a key for writing and creates it if needed.
    pub fn create(root: Root, path: &str) -> Result<Self> {
        let mut key = HKEY::default();
        win::check(unsafe {
            RegCreateKeyExW(
                root.handle(),
                &HSTRING::from(path),
                None,
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_READ | KEY_WRITE,
                None,
                &mut key,
                None,
            )
        })?;
        Ok(Self(unsafe { Owned::new(key) }))
    }

    fn open_with(parent: HKEY, path: &str, access: REG_SAM_FLAGS) -> Result<Self> {
        let mut key = HKEY::default();
        win::check(unsafe { RegOpenKeyExW(parent, &HSTRING::from(path), None, access, &mut key) })?;
        Ok(Self(unsafe { Owned::new(key) }))
    }

    /// Opens a key below this one for reading.
    pub fn child(&self, path: &str) -> Option<Self> {
        Self::open_with(*self.0, path, KEY_READ).ok()
    }

    pub fn get(&self, name: &str) -> Option<Value> {
        let name = HSTRING::from(name);
        let mut size = 256u32;
        loop {
            let mut data = vec![0u8; size as usize];
            let mut kind = REG_VALUE_TYPE::default();
            let status =
                unsafe { RegQueryValueExW(*self.0, &name, None, Some(&mut kind), Some(data.as_mut_ptr()), Some(&mut size)) };
            match status {
                ERROR_SUCCESS => {
                    data.truncate(size as usize);
                    return Some(Value { kind: kind.0, data });
                }
                ERROR_MORE_DATA => size = size.max(data.len() as u32) + 64,
                _ => return None,
            }
        }
    }

    pub fn dword(&self, name: &str) -> Option<u32> {
        self.get(name)?.as_dword()
    }

    pub fn text(&self, name: &str) -> Option<String> {
        self.get(name)?.as_text()
    }

    pub fn set(&self, name: &str, value: &Value) -> Result<()> {
        win::check(unsafe {
            RegSetValueExW(*self.0, &HSTRING::from(name), None, REG_VALUE_TYPE(value.kind), Some(&value.data))
        })
    }

    /// Deletes a value. It is fine if there was none.
    pub fn remove(&self, name: &str) -> Result<()> {
        match unsafe { RegDeleteValueW(*self.0, &HSTRING::from(name)) } {
            ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
            error => Err(Error::system(error.0 as i32)),
        }
    }

    pub fn value_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        let mut buffer = vec![0u16; 16_384];
        loop {
            let mut length = buffer.len() as u32;
            let name = Some(PWSTR(buffer.as_mut_ptr()));
            let status = unsafe { RegEnumValueW(*self.0, names.len() as u32, name, &mut length, None, None, None, None) };
            if status != ERROR_SUCCESS {
                return names;
            }
            names.push(String::from_utf16_lossy(&buffer[..length as usize]));
        }
    }

    pub fn child_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        let mut buffer = [0u16; 256];
        loop {
            let mut length = buffer.len() as u32;
            let name = Some(PWSTR(buffer.as_mut_ptr()));
            let status = unsafe { RegEnumKeyExW(*self.0, names.len() as u32, name, &mut length, None, None, None, None) };
            if status != ERROR_SUCCESS {
                return names;
            }
            names.push(String::from_utf16_lossy(&buffer[..length as usize]));
        }
    }
}

/// Deletes a key of the user with everything below it.
pub fn delete_user_tree(path: &str) -> Result<()> {
    match unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(path)) } {
        ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
        error => Err(Error::system(error.0 as i32)),
    }
}
