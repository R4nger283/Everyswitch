//! The restore points of Windows: a copy of its settings and system files, to go back to when something went wrong.

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoSetProxyBlanket, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
    RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::Wmi::{IWbemLocator, WBEM_FLAG_RETURN_WBEM_COMPLETE, WbemLocator};
use windows::core::{BSTR, w};

use crate::error::INVALID;
use crate::registry::{Key, Root};
use crate::{Error, Result, t, win};

/// Whether Windows makes restore points on this computer. Many come with this turned off.
pub fn are_on() -> bool {
    let number = |path: &str, name: &str| Key::open(Root::Machine, path).and_then(|key| key.dword(name));
    let is_forbidden = number(r"SOFTWARE\Policies\Microsoft\Windows NT\SystemRestore", "DisableSR") == Some(1);
    let how_often = number(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore", "RPSessionInterval");
    !is_forbidden && how_often.is_some_and(|days| days != 0)
}

/// For the elevated helper. Windows makes at most one a day this way; when there is one already it leaves it at that.
pub fn make() -> Result<()> {
    const SETTINGS_WERE_CHANGED: i32 = 12;
    const BEFORE_IT: i32 = 100;
    const TURNED_OFF: i32 = 1058;
    win::init_com();
    let answer = unsafe {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
        let nobody = BSTR::new();
        let place = BSTR::from(r"ROOT\DEFAULT");
        let windows = locator.ConnectServer(&place, &nobody, &nobody, &nobody, 0, &nobody, None)?;
        // Windows does it in our name.
        const RPC_C_AUTHN_WINNT: u32 = 10;
        const RPC_C_AUTHZ_NONE: u32 = 0;
        CoSetProxyBlanket(
            &windows,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )?;
        let (class, method) = (BSTR::from("SystemRestore"), BSTR::from("CreateRestorePoint"));
        let (mut restore, mut takes, mut gives) = (None, None, None);
        windows.GetObject(&class, WBEM_FLAG_RETURN_WBEM_COMPLETE, None, Some(&mut restore), None)?;
        let restore = restore.ok_or_else(Error::unknown)?;
        restore.GetMethod(&method, 0, &mut takes, std::ptr::null_mut())?;
        let values = takes.ok_or_else(Error::unknown)?.SpawnInstance(0)?;
        values.Put(w!("Description"), 0, &VARIANT::from("Everyswitch"), 0)?;
        values.Put(w!("RestorePointType"), 0, &VARIANT::from(SETTINGS_WERE_CHANGED), 0)?;
        values.Put(w!("EventType"), 0, &VARIANT::from(BEFORE_IT), 0)?;
        windows.ExecMethod(&class, &method, Default::default(), None, &values, Some(&mut gives), None)?;
        let mut answer = VARIANT::default();
        gives.ok_or_else(Error::unknown)?.Get(w!("ReturnValue"), 0, &mut answer, None, None)?;
        i32::try_from(&answer).unwrap_or(INVALID)
    };
    match answer {
        0 => Ok(()),
        TURNED_OFF => Err(Error::with_code(TURNED_OFF, t!("System protection is turned off in Windows"))),
        code => Err(Error::system(code)),
    }
}
