//! Windows fetches the setup file, and the setup replaces the program and opens it again.

use std::ffi::c_void;
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::os::windows::fs::OpenOptionsExt;

use windows::Win32::Networking::WinHttp::{
    INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen,
    WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts,
};
use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows::core::{HSTRING, PCWSTR, w};

use super::{Latest, unreachable};
use crate::{Error, Result, elevation, files, storage, t};

/// Whether this program was put here by its setup, which can then do it again.
pub fn can_install() -> bool {
    elevation::program().is_ok_and(|program| program.with_file_name("uninstall.exe").is_file())
}

/// Fetches the new version and starts its setup. This program should close right after.
pub fn install() -> Result<()> {
    const NAME: &str = "Everyswitch-setup.exe";
    const MOST: usize = 1 << 27;
    let latest = Latest::to_install()?;
    let setup = get(&latest.address_of(NAME), MOST)?.ok_or_else(unreachable)?;
    let path = storage::path_of(NAME);
    fs::write(&path, setup)?;
    // From here on nobody can put another file in its place until the setup is running.
    const OTHERS_MAY_READ: u32 = 1;
    let mut file = OpenOptions::new().read(true).share_mode(OTHERS_MAY_READ).open(&path)?;
    let mut setup = Vec::new();
    file.read_to_end(&mut setup)?;
    if !fingerprint(&setup)?.eq_ignore_ascii_case(&latest.fingerprint) {
        drop(file);
        let _ = fs::remove_file(&path);
        return Err(Error::new(t!("The download is damaged. Nothing was changed.")));
    }
    // It shows how far it is, asks nothing and opens the program with the user's own rights when it is done.
    files::execute(&path.to_string_lossy(), "/P /R /UPDATE", "")
}

/// The setup of the last update is not needed any more.
pub fn clean_up() {
    let _ = fs::remove_file(storage::path_of("Everyswitch-setup.exe"));
}

fn fingerprint(bytes: &[u8]) -> Result<String> {
    let mut hash = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut hash) }.ok()?;
    Ok(hash.iter().map(|byte| format!("{byte:02x}")).collect())
}

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Self> {
        if raw.is_null() { Err(Error::last()) } else { Ok(Self(raw)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// Fetches a file. `None` when there is none at this address.
pub fn get(address: &str, most: usize) -> Result<Option<Vec<u8>>> {
    const FOUND: u32 = 200;
    const NOT_FOUND: u32 = 404;
    match unsafe { fetch(address, most) } {
        Ok((FOUND, file)) => Ok(Some(file)),
        Ok((NOT_FOUND, _)) => Ok(None),
        _ => Err(unreachable()),
    }
}

/// The answer and its number. Windows follows it to another address, but never from a secret line to an open one.
unsafe fn fetch(address: &str, most: usize) -> Result<(u32, Vec<u8>)> {
    let (secret, rest) = match address.strip_prefix("https://") {
        Some(rest) => (true, rest),
        None if cfg!(debug_assertions) => (false, address.trim_start_matches("http://")),
        None => return Err(unreachable()),
    };
    let (place, path) = rest.split_once('/').ok_or_else(unreachable)?;
    let (host, port) = match place.split_once(':') {
        Some((host, port)) => (host, port.parse().map_err(|_| unreachable())?),
        None => (place, INTERNET_DEFAULT_HTTPS_PORT),
    };
    let agent = concat!("Everyswitch/", env!("CARGO_PKG_VERSION"));
    let session = Handle::new(WinHttpOpen(&HSTRING::from(agent), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None, None, 0))?;
    const LONGEST: i32 = 15_000;
    WinHttpSetTimeouts(session.0, LONGEST, LONGEST, LONGEST, LONGEST)?;
    let host = Handle::new(WinHttpConnect(session.0, &HSTRING::from(host), port, 0))?;
    let flags = if secret { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
    let path = HSTRING::from(format!("/{path}"));
    let request = WinHttpOpenRequest(host.0, w!("GET"), &path, PCWSTR::null(), None, std::ptr::null(), flags);
    let request = Handle::new(request)?;
    WinHttpSendRequest(request.0, None, None, 0, 0, 0)?;
    WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;
    let (mut status, mut size) = (0u32, size_of::<u32>() as u32);
    let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
    let target: *mut c_void = (&raw mut status).cast();
    WinHttpQueryHeaders(request.0, what, None, Some(target), &mut size, std::ptr::null_mut())?;
    let mut file = Vec::new();
    let mut part = [0u8; 1 << 14];
    loop {
        let mut length = 0u32;
        WinHttpReadData(request.0, part.as_mut_ptr().cast(), part.len() as u32, &mut length)?;
        if length == 0 {
            return Ok((status, file));
        }
        file.extend_from_slice(&part[..length as usize]);
        if file.len() > most {
            return Err(unreachable());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprints() {
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(fingerprint(b"abc").as_deref(), Ok(abc));
    }

    #[test]
    fn addresses_that_cannot_work() {
        for address in ["", "https://", "https://x", "ftp://x/y", "http://127.0.0.1:x/y"] {
            assert!(get(address, 10).is_err(), "{address}");
        }
    }
}
