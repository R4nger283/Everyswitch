//! Looks whether there is a newer Everyswitch, and puts it in the place of this one.
//!
//! Every release brings a small file, `latest.json`, with its version and the fingerprints of its files. That is all
//! that is asked for, and nothing about this computer is told.

#[cfg_attr(windows, path = "updates/windows.rs")]
#[cfg_attr(target_os = "linux", path = "updates/linux.rs")]
mod system;

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::INVALID;
use crate::{Error, Result, settings, storage, t, time};

pub use system::*;

const FILE: &str = "update.json";
/// Milliseconds between two looks, unless the user wants to know right now.
const PAUSE: i64 = 20 * 60 * 60 * 1000;

/// Like 0.2.0. Nothing else can become part of an address or a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "String")]
struct Version([u32; 3]);

impl Version {
    fn of_this_program() -> Self {
        env!("CARGO_PKG_VERSION").parse().unwrap_or(Self([0; 3]))
    }
}

impl FromStr for Version {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let parts: Option<Vec<u32>> = text.split('.').map(|part| part.parse().ok()).collect();
        parts.and_then(|parts| parts.try_into().ok()).map(Self).ok_or_else(|| Error::system(INVALID))
    }
}

impl TryFrom<String> for Version {
    type Error = Error;

    fn try_from(text: String) -> Result<Self> {
        text.parse()
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [first, second, third] = self.0;
        write!(f, "{first}.{second}.{third}")
    }
}

/// What `latest.json` says. tools/latest.mjs writes it.
#[derive(Debug, Deserialize)]
struct Latest {
    version: Version,
    /// The SHA-256 of `Everyswitch-setup.exe` or of `Everyswitch-amd64.deb`.
    #[cfg_attr(windows, serde(rename = "windows"))]
    #[cfg_attr(target_os = "linux", serde(rename = "linux"))]
    fingerprint: String,
}

impl Latest {
    /// `None` when there is no such file: then no release is newer than this program.
    fn ask() -> Result<Option<Self>> {
        const MOST: usize = 1 << 16;
        let Some(file) = system::get(&format!("{}/latest/download/latest.json", releases()), MOST)? else {
            return Ok(None);
        };
        Ok(Some(serde_json::from_slice(&file)?))
    }

    /// The release to install, asked for again because the one we know may be old.
    fn to_install() -> Result<Self> {
        let newer = Self::ask()?.filter(|latest| latest.version > Version::of_this_program());
        newer.ok_or_else(|| Error::new(t!("This is the newest version")))
    }

    fn address_of(&self, file: &str) -> String {
        format!("{}/download/v{}/{file}", releases(), self.version)
    }
}

/// Where the releases are. The tests have some of their own.
fn releases() -> String {
    #[cfg(debug_assertions)]
    if let Ok(other) = std::env::var("EVERYSWITCH_RELEASES") {
        return other;
    }
    concat!(env!("CARGO_PKG_REPOSITORY"), "/releases").to_owned()
}

/// What we found out the last time.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Known {
    looked: i64,
    version: String,
}

/// The newer version, if there is one. Asks at most once a day unless it is `urgent`.
pub fn newer(urgent: bool) -> Result<Option<String>> {
    let mut known: Known = storage::read(FILE);
    let is_due = !(0..PAUSE).contains(&(time::now_ms() - known.looked));
    if urgent || (is_due && settings::current().look_for_updates) {
        let version = Latest::ask()?.map(|latest| latest.version.to_string());
        known = Known { looked: time::now_ms(), version: version.unwrap_or_default() };
        storage::write(FILE, &known)?;
    }
    let newer = known.version.parse::<Version>().is_ok_and(|version| version > Version::of_this_program());
    Ok(newer.then_some(known.version))
}

/// What to read about a version.
pub fn page_of(version: &str) -> Result<String> {
    let version: Version = version.parse()?;
    Ok(format!("{}/tag/v{version}", concat!(env!("CARGO_PKG_REPOSITORY"), "/releases")))
}

fn unreachable() -> Error {
    Error::new(t!("GitHub could not be reached"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        let version = |text: &str| text.parse::<Version>();
        let newer = |one, other| version(one).unwrap() > version(other).unwrap();
        assert!(newer("0.10.0", "0.9.12") && newer("1.0.0", "0.99.99") && !newer("0.2.0", "0.2.0"));
        assert_eq!(version("0.2.0").map(|version| version.to_string()), Ok("0.2.0".to_owned()));
        for wrong in ["", "1", "1.2", "1.2.3.4", "1.2.x", "v1.2.3", "1.2.3/../x", "1.2.3 ", "-1.2.3"] {
            assert!(version(wrong).is_err(), "{wrong}");
        }
        assert!(Version::of_this_program() > Version([0; 3]));
    }

    #[test]
    fn what_a_release_says() {
        let text = r#"{"version":"9.8.7","windows":"aa","linux":"aa","more":1}"#;
        let latest: Option<Latest> = serde_json::from_str(text).ok();
        let address = latest.as_ref().map(|latest| latest.address_of("x.exe"));
        assert_eq!(address.as_deref(), Some(concat!(env!("CARGO_PKG_REPOSITORY"), "/releases/download/v9.8.7/x.exe")));
        assert_eq!(latest.map(|latest| latest.fingerprint).as_deref(), Some("aa"));
        assert!(serde_json::from_str::<Latest>(r#"{"version":"../x","windows":"","linux":""}"#).is_err());
        assert!(page_of("9.8.7").is_ok_and(|page| page.ends_with("/releases/tag/v9.8.7")) && page_of("x").is_err());
    }
}
