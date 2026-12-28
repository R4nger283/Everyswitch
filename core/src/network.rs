//! Network adapters, DNS and open connections.

#[cfg_attr(windows, path = "network/windows.rs")]
#[cfg_attr(target_os = "linux", path = "network/linux.rs")]
mod system;

use serde::Serialize;

use crate::t;

pub use system::*;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Adapter {
    pub id: String,
    /// What [`devices`] calls it; turning it off goes through there.
    pub device: String,
    pub name: String,
    pub model: String,
    pub enabled: bool,
    pub connected: bool,
    pub wireless: bool,
    pub ip: Option<String>,
    pub gateway: Option<String>,
    pub dns: Vec<String>,
    /// The DNS servers were typed in instead of coming from the router.
    pub manual_dns: bool,
    pub mac: String,
    /// Bits per second.
    pub speed: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    pub pid: u32,
    pub remote: String,
    pub remote_port: u16,
    pub local_port: u16,
    /// Waits for others to connect.
    pub listening: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct DnsOption {
    pub id: &'static str,
    pub name: String,
    pub description: String,
    pub servers: &'static [&'static str],
}

pub fn dns_options() -> [DnsOption; 5] {
    let option = |id, name, description, servers| DnsOption { id, name, description, servers };
    [
        option("automatic", t!("Automatic"), t!("From your router"), &[]),
        option("cloudflare", "Cloudflare".to_owned(), "1.1.1.1".to_owned(), &["1.1.1.1", "1.0.0.1"]),
        option("google", "Google".to_owned(), "8.8.8.8".to_owned(), &["8.8.8.8", "8.8.4.4"]),
        option("quad9", "Quad9".to_owned(), t!("9.9.9.9, blocks malicious sites"), &["9.9.9.9", "149.112.112.112"]),
        option("adguard", "AdGuard".to_owned(), t!("94.140.14.14, blocks ads"), &["94.140.14.14", "94.140.15.15"]),
    ]
}
