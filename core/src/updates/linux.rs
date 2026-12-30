//! The program that fetches packages for apt fetches these files too, and apt installs the new package.

use std::fs;
use std::path::{Path, PathBuf};

use super::{Latest, unreachable};
use crate::operation::{Action, Own};
use crate::{Error, Result, elevation, installed, linux, storage, t};

const FETCHER: &str = "/usr/lib/apt/apt-helper";
/// Where our package puts the program.
const PLACE: &str = "/usr/bin/everyswitch";

/// Whether this program came as our package, which a newer one can replace.
pub fn can_install() -> bool {
    Path::new(FETCHER).is_file() && elevation::program().is_ok_and(|program| program == Path::new(PLACE))
}

/// Has the helper install the new version, and starts it. This program should close right after.
pub fn install() -> Result<()> {
    elevation::run(&[Action::Own(Own::UpdateEveryswitch)])?;
    let arguments = ["--takeover".to_owned(), std::process::id().to_string()];
    std::process::Command::new(PLACE).args(arguments).spawn()?;
    Ok(())
}

/// For the elevated helper. It finds out itself what to install, whoever may have started it.
pub fn install_package() -> Result<()> {
    const NAME: &str = "Everyswitch-amd64.deb";
    let latest = Latest::to_install()?;
    // Only an administrator can write here, so nobody can exchange the package.
    let folder = PathBuf::from(format!("/run/everyswitch-{}", std::process::id()));
    fs::create_dir(&folder)?;
    let package = folder.join(NAME);
    let result = fetch(&latest.address_of(NAME), &package, Some(&latest.fingerprint))
        .map_err(|_| Error::new(t!("The download is damaged. Nothing was changed.")))
        .and_then(|()| installed::install_file(&package));
    let _ = fs::remove_dir_all(&folder);
    result
}

/// apt has nothing to clean up.
pub fn clean_up() {}

fn fetch(address: &str, target: &Path, fingerprint: Option<&str>) -> Result<()> {
    let mut command = linux::quiet(FETCHER);
    command.args(["-o", "Acquire::Retries=1", "-o", "Acquire::https::Timeout=15", "download-file", address]);
    command.arg(target).args(fingerprint.map(|fingerprint| format!("SHA256:{fingerprint}")));
    linux::output(&mut command).map(drop)
}

/// Fetches a file. `None` when there is none at this address.
pub fn get(address: &str, most: usize) -> Result<Option<Vec<u8>>> {
    // The helper is another user, and must not leave files in the folder of this one.
    let folder = if elevation::is_elevated() { PathBuf::from("/run") } else { storage::folder().to_owned() };
    let target = folder.join(format!("everyswitch-{}.json", std::process::id()));
    let result = fetch(address, &target, None);
    let file = fs::read(&target);
    let _ = fs::remove_file(&target);
    match result {
        Ok(()) => Ok(Some(file?).filter(|file| file.len() <= most)),
        Err(error) if error.message.contains("404") => Ok(None),
        Err(_) => Err(unreachable()),
    }
}
