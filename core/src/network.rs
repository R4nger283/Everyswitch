//! Network adapters, DNS, open connections and keeping a program off the internet.

use std::ffi::c_void;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use serde::Serialize;
use windows::Win32::Foundation::VARIANT_BOOL;
use windows::Win32::NetworkManagement::IpHelper::{
    DNS_INTERFACE_SETTINGS, DNS_INTERFACE_SETTINGS_VERSION1, DNS_SETTING_NAMESERVER, GAA_FLAG_INCLUDE_GATEWAYS,
    GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses, GetExtendedTcpTable, ICMP_ECHO_REPLY, IF_TYPE_IEEE80211,
    IP_ADAPTER_ADDRESSES_LH, IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho, MIB_TCP_STATE_LISTEN, MIB_TCP6ROW_OWNER_PID,
    MIB_TCPROW_OWNER_PID, SetInterfaceDnsSettings, TCP_TABLE_OWNER_PID_ALL,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::NetworkManagement::WindowsFirewall::{
    INetFwPolicy2, INetFwRule, INetFwRules, NET_FW_ACTION_BLOCK, NET_FW_PROFILE2_ALL, NET_FW_RULE_DIR_IN, NET_FW_RULE_DIR_OUT,
    NetFwPolicy2, NetFwRule,
};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, SOCKADDR_IN, SOCKET_ADDRESS};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{BOOL, BSTR, PWSTR};

use crate::registry::{Key, Root};
use crate::{Error, Result, devices, services, t, text, win};

windows_core::link!("dnsapi.dll" "system" fn DnsFlushResolverCache() -> BOOL);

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

const ADAPTERS: &str = r"SYSTEM\CurrentControlSet\Control\Network\{4D36E972-E325-11CE-BFC1-08002BE10318}";

/// The adapters with a plug or an antenna, and virtual ones (VPN) while they are connected.
pub fn adapters() -> Vec<Adapter> {
    let mut adapters: Vec<Adapter> = present().into_iter().filter(is_shown).collect();
    adapters.extend(turned_off(&adapters));
    let rank = |a: &Adapter| (a.gateway.is_none(), !a.connected, !a.enabled);
    adapters.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| text::compare(&a.name, &b.name)));
    adapters
}

fn is_shown(adapter: &Adapter) -> bool {
    // Without a device it is a filter that Windows lists as an adapter of its own.
    !adapter.device.is_empty() && (devices::is_hardware(&adapter.device) || (adapter.connected && adapter.ip.is_some()))
}

fn present() -> Vec<Adapter> {
    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST;
    let mut buffer = win::Buffer::new(32 * 1024);
    loop {
        let mut size = buffer.len();
        let first = buffer.ptr::<IP_ADAPTER_ADDRESSES_LH>();
        match unsafe { GetAdaptersAddresses(u32::from(AF_INET.0), flags, None, Some(first), &mut size) } {
            0 => {
                // The structures point to each other inside the buffer.
                let next = |adapter: &&IP_ADAPTER_ADDRESSES_LH| unsafe { adapter.Next.as_ref() };
                return std::iter::successors(unsafe { first.as_ref() }, next).map(|a| unsafe { read(a) }).collect();
            }
            111 => buffer = win::Buffer::new(size as usize + 4096),
            _ => return Vec::new(),
        }
    }
}

unsafe fn read(adapter: &IP_ADAPTER_ADDRESSES_LH) -> Adapter {
    let id = adapter.AdapterName.to_string().unwrap_or_default();
    let unicast = std::iter::successors(adapter.FirstUnicastAddress.as_ref(), |a| a.Next.as_ref());
    let gateways = std::iter::successors(adapter.FirstGatewayAddress.as_ref(), |a| a.Next.as_ref());
    let dns = std::iter::successors(adapter.FirstDnsServerAddress.as_ref(), |a| a.Next.as_ref());
    let connected = adapter.OperStatus == IfOperStatusUp;
    let mac = &adapter.PhysicalAddress[..(adapter.PhysicalAddressLength as usize).min(8)];
    let mac: Vec<String> = mac.iter().map(|byte| format!("{byte:02X}")).collect();
    Adapter {
        device: device_of(&id).unwrap_or_default(),
        name: win::copy(adapter.FriendlyName),
        model: win::copy(adapter.Description),
        enabled: true,
        connected,
        wireless: adapter.IfType == IF_TYPE_IEEE80211,
        ip: unicast.filter_map(|a| address(&a.Address)).next(),
        gateway: gateways.filter_map(|a| address(&a.Address)).find(|gateway| gateway != "0.0.0.0"),
        dns: dns.filter_map(|a| address(&a.Address)).collect(),
        manual_dns: !manual_dns(&id).is_empty(),
        mac: mac.join(":"),
        speed: if connected && adapter.TransmitLinkSpeed != u64::MAX { adapter.TransmitLinkSpeed } else { 0 },
        id,
    }
}

unsafe fn address(address: &SOCKET_ADDRESS) -> Option<String> {
    let v4 = address.lpSockaddr.cast::<SOCKADDR_IN>().as_ref().filter(|a| a.sin_family == AF_INET)?;
    Some(Ipv4Addr::from(v4.sin_addr.S_un.S_addr.to_ne_bytes()).to_string())
}

/// Windows forgets an adapter that is turned off, but it has to be shown so that it can be turned on again.
fn turned_off(known: &[Adapter]) -> Vec<Adapter> {
    let Some(root) = Key::open(Root::Machine, ADAPTERS) else { return Vec::new() };
    let read = |id: String| {
        let device = device_of(&id).filter(|device| devices::is_hardware(device))?;
        if known.iter().any(|a| a.id.eq_ignore_ascii_case(&id)) || devices::is_enabled(&device) != Some(false) {
            return None;
        }
        let connection = root.child(&format!(r"{id}\Connection"))?;
        Some(Adapter {
            name: connection.text("Name").unwrap_or_else(|| t!("Unnamed device")),
            model: devices::name_of(&device).unwrap_or_default(),
            enabled: false,
            connected: false,
            wireless: false,
            ip: None,
            gateway: None,
            dns: Vec::new(),
            manual_dns: false,
            mac: String::new(),
            speed: 0,
            device,
            id,
        })
    };
    root.child_names().into_iter().filter_map(read).collect()
}

fn device_of(adapter: &str) -> Option<String> {
    Key::open(Root::Machine, &format!(r"{ADAPTERS}\{adapter}\Connection"))?.text("PnPInstanceId")
}

// ---- DNS -----------------------------------------------------------------------------------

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

/// The servers that were typed in for this adapter. Empty when the router decides.
pub fn manual_dns(adapter: &str) -> Vec<String> {
    let path = format!(r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\{adapter}");
    let servers = Key::open(Root::Machine, &path).and_then(|key| key.text("NameServer")).unwrap_or_default();
    servers.split([',', ' ']).filter(|server| !server.is_empty()).map(str::to_owned).collect()
}

pub fn set_dns(adapter: &str, servers: &[String]) -> Result<()> {
    let adapter = win::guid(adapter).ok_or_else(|| Error::win32(87))?;
    let mut list: Vec<u16> = servers.join(",").encode_utf16().chain([0]).collect();
    let settings = DNS_INTERFACE_SETTINGS {
        Version: DNS_INTERFACE_SETTINGS_VERSION1,
        Flags: u64::from(DNS_SETTING_NAMESERVER),
        NameServer: PWSTR(list.as_mut_ptr()),
        ..Default::default()
    };
    win::check(unsafe { SetInterfaceDnsSettings(adapter, &settings) })?;
    flush_dns()
}

/// Forgets the addresses that were looked up so far.
pub fn flush_dns() -> Result<()> {
    if unsafe { DnsFlushResolverCache() }.as_bool() { Ok(()) } else { Err(Error::last()) }
}

/// GoodbyeDPI can answer DNS questions by itself; what is chosen here then makes no difference.
pub fn dns_is_redirected() -> bool {
    services::state("GoodbyeDPI").is_ok_and(|state| state == services::State::Running)
}

/// Milliseconds until the address answers. `None` when it doesn't.
pub fn ping(address: Ipv4Addr) -> Option<u32> {
    let data = [0u8; 32];
    let mut reply = win::Buffer::new(size_of::<ICMP_ECHO_REPLY>() + data.len() + 64);
    unsafe {
        let handle = IcmpCreateFile().ok()?;
        let destination = u32::from_ne_bytes(address.octets());
        let (request, target, size) = (data.as_ptr().cast::<c_void>(), reply.ptr::<c_void>(), reply.len());
        let answers = IcmpSendEcho(handle, destination, request, data.len() as u16, None, target, size, 1500);
        let _ = IcmpCloseHandle(handle);
        let first = &*reply.ptr::<ICMP_ECHO_REPLY>();
        (answers > 0 && first.Status == 0).then_some(first.RoundTripTime)
    }
}

// ---- which program is connected where ------------------------------------------------------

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

pub fn connections() -> Vec<Connection> {
    // Only the lower half of the number counts, and its bytes are swapped.
    let port = |value: u32| (value as u16).swap_bytes();
    let is_listening = |state: u32| state == MIB_TCP_STATE_LISTEN.0 as u32;
    let v4 = tcp_table(u32::from(AF_INET.0), |row: &MIB_TCPROW_OWNER_PID| Connection {
        pid: row.dwOwningPid,
        remote: IpAddr::from(row.dwRemoteAddr.to_ne_bytes()).to_string(),
        remote_port: port(row.dwRemotePort),
        local_port: port(row.dwLocalPort),
        listening: is_listening(row.dwState),
    });
    let v6 = tcp_table(u32::from(AF_INET6.0), |row: &MIB_TCP6ROW_OWNER_PID| Connection {
        pid: row.dwOwningPid,
        remote: Ipv6Addr::from(row.ucRemoteAddr).to_canonical().to_string(),
        remote_port: port(row.dwRemotePort),
        local_port: port(row.dwLocalPort),
        listening: is_listening(row.dwState),
    });
    v4.into_iter().chain(v6).collect()
}

/// `Row` has to be the structure Windows uses for this address family.
fn tcp_table<Row>(family: u32, read: impl Fn(&Row) -> Connection) -> Vec<Connection> {
    let mut buffer = win::Buffer::new(32 * 1024);
    loop {
        let mut size = buffer.len();
        let table = buffer.ptr::<c_void>();
        match unsafe { GetExtendedTcpTable(Some(table), &mut size, false, family, TCP_TABLE_OWNER_PID_ALL, 0) } {
            0 => unsafe {
                // The number of rows, then the rows.
                let count = *table.cast::<u32>() as usize;
                let rows = table.byte_add(4).cast::<Row>();
                return std::slice::from_raw_parts(rows, count).iter().map(read).collect();
            },
            122 => buffer = win::Buffer::new(size as usize + 4096),
            _ => return Vec::new(),
        }
    }
}

// ---- keeping a program off the internet ----------------------------------------------------

const GROUP: &str = "Everyswitch";

fn rule_name(program: &str, outbound: bool) -> BSTR {
    let direction = if outbound { "outbound" } else { "inbound" };
    BSTR::from(format!("Everyswitch block ({direction}): {program}"))
}

fn firewall_rules() -> Result<INetFwRules> {
    win::init_com();
    unsafe {
        let policy: INetFwPolicy2 = CoCreateInstance(&NetFwPolicy2, None, CLSCTX_INPROC_SERVER)?;
        Ok(policy.Rules()?)
    }
}

pub fn is_blocked(program: &str) -> bool {
    let rule = firewall_rules().and_then(|rules| Ok(unsafe { rules.Item(&rule_name(program, true))?.Enabled()? }));
    rule.is_ok_and(|enabled| enabled.as_bool())
}

/// Adds or removes two firewall rules that carry Everyswitch's name.
pub fn set_blocked(program: &str, blocked: bool) -> Result<()> {
    let rules = firewall_rules()?;
    for outbound in [true, false] {
        let name = rule_name(program, outbound);
        unsafe {
            while rules.Item(&name).is_ok() {
                rules.Remove(&name)?;
            }
            if !blocked {
                continue;
            }
            let rule: INetFwRule = CoCreateInstance(&NetFwRule, None, CLSCTX_INPROC_SERVER)?;
            rule.SetName(&name)?;
            rule.SetDescription(&BSTR::from(t!("Added by Everyswitch; can be removed there or here.")))?;
            rule.SetApplicationName(&BSTR::from(program))?;
            rule.SetAction(NET_FW_ACTION_BLOCK)?;
            rule.SetDirection(if outbound { NET_FW_RULE_DIR_OUT } else { NET_FW_RULE_DIR_IN })?;
            rule.SetEnabled(VARIANT_BOOL::from(true))?;
            rule.SetGrouping(&BSTR::from(GROUP))?;
            rule.SetProfiles(NET_FW_PROFILE2_ALL.0)?;
            rules.Add(&rule)?;
        }
    }
    Ok(())
}
