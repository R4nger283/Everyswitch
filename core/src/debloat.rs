//! The apps that come with Windows and that nobody asked for. The switches for ads and tracking are in `tweaks`.

use serde::Serialize;

use crate::error::INVALID;
use crate::installed::{self, StoreApp};
use crate::{Error, Result, t};

/// One of them on this computer.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct App {
    /// Its package family, which stays the same in every version.
    pub id: String,
    pub name: String,
    pub description: String,
    pub icon: Option<String>,
    /// Hardly anybody misses it.
    pub recommended: bool,
    /// It is a classic program with an uninstaller of its own, which has this id among the installed programs.
    pub uninstaller: Option<String>,
}

struct Known {
    family: &'static str,
    /// Its number in the Microsoft Store, from where it can come back.
    product: &'static str,
    recommended: bool,
    description: String,
}

/// What may be removed here. Not in this list is what other parts of Windows need: the Store, the Game Bar, which games
/// ask for, or Dev Home, which became a part of the settings.
fn known() -> Vec<Known> {
    let app = |family, product, recommended, description| Known { family, product, recommended, description };
    let news = || t!("News from Microsoft, with ads");
    let retired = || t!("Microsoft no longer develops it");
    let bundled = || t!("Comes with many new computers");
    vec![
        app("Microsoft.BingNews_8wekyb3d8bbwe", "9WZDNCRFHVFW", true, news()),
        app("Microsoft.BingFinance_8wekyb3d8bbwe", "9WZDNCRFHV4V", true, news()),
        app("Microsoft.BingSports_8wekyb3d8bbwe", "9WZDNCRFHVH4", true, news()),
        app("Microsoft.MicrosoftOfficeHub_8wekyb3d8bbwe", "9WZDNCRD29V9", true, t!("Word and Excel work without it")),
        app("Microsoft.Copilot_8wekyb3d8bbwe", "9NHT9RB2F4HD", true, t!("Microsoft's chat assistant")),
        app("Microsoft.Getstarted_8wekyb3d8bbwe", "9WZDNCRDTBJJ", true, t!("Explains Windows")),
        app(
            "Microsoft.WindowsFeedbackHub_8wekyb3d8bbwe",
            "9NBLGGH4R32N",
            true,
            t!("Sends your opinion about Windows to Microsoft"),
        ),
        app("Clipchamp.Clipchamp_yxz26nhyzhsrt", "9P1J8S7CCWWT", true, t!("Video editor")),
        app("Microsoft.PowerAutomateDesktop_8wekyb3d8bbwe", "9NFTCH6J7FHV", true, t!("Repeats clicks and typing for you")),
        app("7EE7776C.LinkedInforWindows_w1wdnht996qgy", "9WZDNCRFJ4Q7", true, bundled()),
        app("king.com.CandyCrushSaga_kgqvnymyfvs32", "9NBLGGH18846", true, bundled()),
        app("king.com.CandyCrushSodaSaga_kgqvnymyfvs32", "9NBLGGH1ZRPV", true, bundled()),
        app("king.com.CandyCrushFriends_kgqvnymyfvs32", "9PL3B0VQLQQ8", true, bundled()),
        app("king.com.BubbleWitch3Saga_kgqvnymyfvs32", "9PHNB71MKR4J", true, bundled()),
        app("Microsoft.549981C3F5F10_8wekyb3d8bbwe", "9NFFX4SZZ23L", true, retired()),
        app("Microsoft.People_8wekyb3d8bbwe", "9NBLGGH10PG8", true, retired()),
        app("Microsoft.WindowsMaps_8wekyb3d8bbwe", "9WZDNCRDTBVB", true, retired()),
        app("Microsoft.ZuneVideo_8wekyb3d8bbwe", "9WZDNCRFJ3P2", true, retired()),
        app("Microsoft.MixedReality.Portal_8wekyb3d8bbwe", "9NG1H8B3ZC7M", true, retired()),
        app("Microsoft.Microsoft3DViewer_8wekyb3d8bbwe", "9NBLGGH42THS", true, retired()),
        app("Microsoft.Print3D_8wekyb3d8bbwe", "9PBPCH085S3S", true, retired()),
        app("Microsoft.MSPaint_8wekyb3d8bbwe", "9NBLGGH5FV99", true, retired()),
        app("Microsoft.SkypeApp_kzf8qxf38zg5c", "9WZDNCRFJ364", true, retired()),
        app("Microsoft.OneConnect_8wekyb3d8bbwe", "9NBLGGH5PNB1", true, retired()),
        app("Microsoft.Wallet_8wekyb3d8bbwe", "9NBLGGH52CKV", true, retired()),
        app("Microsoft.Messaging_8wekyb3d8bbwe", "9WZDNCRFJBQ6", true, retired()),
        app("Microsoft.NetworkSpeedTest_8wekyb3d8bbwe", "9WZDNCRFHX52", true, retired()),
        app("microsoft.windowscommunicationsapps_8wekyb3d8bbwe", "9WZDNCRFHVQM", false, retired()),
        app("Microsoft.Office.OneNote_8wekyb3d8bbwe", "9WZDNCRFHVJL", false, retired()),
        app("Microsoft.BingWeather_8wekyb3d8bbwe", "9WZDNCRFJ3Q2", false, t!("The weather, with ads")),
        app("Microsoft.BingSearch_8wekyb3d8bbwe", "9NZBF4GT040C", false, t!("Web results in the search")),
        app("Microsoft.MicrosoftSolitaireCollection_8wekyb3d8bbwe", "9WZDNCRFHWD2", false, t!("Card games, with ads")),
        app("Microsoft.OutlookForWindows_8wekyb3d8bbwe", "9NRX63209R7B", false, t!("Mail and calendar, with ads")),
        app("Microsoft.Todos_8wekyb3d8bbwe", "9NBLGGH5R558", false, t!("Lists of things to do")),
        app("MSTeams_8wekyb3d8bbwe", "XP8BT8DW290MPQ", false, t!("Calls and meetings")),
        app("Microsoft.YourPhone_8wekyb3d8bbwe", "9NMPJ99VJBWV", false, t!("Shows the messages and pictures of your phone")),
        app(
            "MicrosoftWindows.CrossDevice_cw5n1h2txyewy",
            "9NTXGKQ8P7N0",
            false,
            t!("Connects Windows with your phone; Phone Link needs it"),
        ),
        app("Microsoft.GamingApp_8wekyb3d8bbwe", "9MV0B5HZVK9Z", false, t!("Games of the Store and Game Pass need it")),
        app("MicrosoftCorporationII.MicrosoftFamily_8wekyb3d8bbwe", "9PDJDJS743XF", false, t!("Parental controls")),
        app(
            "MicrosoftCorporationII.QuickAssist_8wekyb3d8bbwe",
            "9P7BP5VNWKX5",
            false,
            t!("Lets somebody else control this computer; scammers use it too"),
        ),
        app(
            "Microsoft.GetHelp_8wekyb3d8bbwe",
            "9PKDZBMV1H3T",
            false,
            t!("Microsoft support; the troubleshooters of Windows need it"),
        ),
        app("SpotifyAB.SpotifyMusic_zpdnekdrzrea0", "9NCBCSZSJRSB", false, bundled()),
        app("BytedancePte.Ltd.TikTok_6yccndn6064se", "9NH2GPH4JZS4", false, bundled()),
        app("Facebook.Facebook_8xx8rvfyw5nnt", "9WZDNCRFJ2WL", false, bundled()),
        app("Facebook.InstagramBeta_8xx8rvfyw5nnt", "9NBLGGH5L9XT", false, bundled()),
        app("4DF9E0F8.Netflix_mcm4njqhnhss8", "9WZDNCRFJ3TJ", false, bundled()),
        app("AmazonVideo.PrimeVideo_pwbj9vvecjh7j", "9P6RC76MSMMJ", false, bundled()),
        app("Disney.37853FC22B2CE_6rarf9sa4v8jt", "9NXQXXLFST89", false, bundled()),
    ]
}

/// Those that are installed, first what hardly anybody misses.
pub fn apps() -> Vec<App> {
    let read = |known: Known| {
        let app = installed::store_app(known.family).ok().flatten()?;
        // A classic program whose uninstaller nobody finds can't be removed from here.
        let can_be_removed = app.uninstaller.as_ref().is_none_or(|id| !id.is_empty());
        can_be_removed.then(|| App {
            id: known.family.to_owned(),
            name: app.name,
            description: known.description,
            icon: app.icon,
            recommended: known.recommended,
            uninstaller: app.uninstaller,
        })
    };
    known().into_iter().filter_map(read).collect()
}

pub fn is_installed(family: &str) -> Result<bool> {
    Ok(installed::store_app(family)?.is_some())
}

/// Removes one of the known apps for this user, or brings it back.
pub fn set_installed(family: &str, wanted: bool) -> Result<()> {
    let app = known().into_iter().find(|app| app.family == family).ok_or_else(|| Error::system(INVALID))?;
    match installed::store_app(family)? {
        Some(StoreApp { uninstaller: Some(_), .. }) if !wanted => Err(Error::system(INVALID)),
        Some(package) if !wanted => installed::remove_package(&package.full_name),
        None if wanted => installed::bring_back(family, app.product),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_app_is_known_once() {
        let known = known();
        for (i, app) in known.iter().enumerate() {
            assert!(known[..i].iter().all(|other| other.family != app.family && other.product != app.product));
            let is_number = |c: char| c.is_ascii_digit() || c.is_ascii_uppercase();
            assert!((12..=14).contains(&app.product.len()) && app.product.chars().all(is_number), "{}", app.product);
            let (name, publisher) = app.family.split_once('_').unwrap_or_default();
            assert!(!name.is_empty() && publisher.len() == 13, "{}", app.family);
        }
    }

    #[test]
    fn nothing_else_can_be_removed() {
        for family in ["Microsoft.WindowsStore_8wekyb3d8bbwe", "Microsoft.XboxGamingOverlay_8wekyb3d8bbwe", "", "x"] {
            assert_eq!(set_installed(family, false).map_err(|error| error.code), Err(INVALID));
            assert_eq!(set_installed(family, true).map_err(|error| error.code), Err(INVALID));
        }
    }
}
