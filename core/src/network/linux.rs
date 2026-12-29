//! NetworkManager looks after the adapters. Its own program answers all questions about them at once.

use std::collections::HashMap;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::time::{Duration, Instant};

use super::{Adapter, Connection};
use crate::linux::{self, output, quiet};
use crate::{Error, Result, error, text};

/// The answers of `nmcli`, one map for each adapter.
fn ask() -> Vec<HashMap<String, String>> {
    let fields = "GENERAL.DEVICE,GENERAL.TYPE,GENERAL.VENDOR,GENERAL.PRODUCT,GENERAL.HWADDR,GENERAL.STATE,GENERAL.REASON,GENERAL.CONNECTION,GENERAL.CON-UUID,GENERAL.IP-IFACE,CAPABILITIES.SPEED,IP4";
    parse(&output(quiet("nmcli").args(["-t", "-f", fields, "device", "show"])).unwrap_or_default())
}

fn parse(text: &str) -> Vec<HashMap<String, String>> {
    let line = |line: &str| line.split_once(':').map(|(key, value)| (key.to_owned(), value.replace(r"\:", ":")));
    let blocks = text.split("\n\n").map(|block| block.lines().filter_map(line).collect::<HashMap<_, _>>());
    blocks.filter(|facts| facts.contains_key("GENERAL.DEVICE")).collect()
}

/// The adapters with a plug or an antenna, and virtual ones (VPN) while they are connected.
pub fn adapters() -> Vec<Adapter> {
    let mut adapters: Vec<Adapter> = ask().iter().filter_map(read).collect();
    for adapter in adapters.iter_mut().filter(|adapter| !adapter.id.is_empty()) {
        adapter.manual_dns = !manual_dns(&adapter.id).is_empty();
    }
    let rank = |a: &Adapter| (a.gateway.is_none(), !a.connected, !a.enabled);
    adapters.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| text::compare(&a.name, &b.name)));
    adapters
}

fn read(facts: &HashMap<String, String>) -> Option<Adapter> {
    let fact = |key: &str| facts.get(key).filter(|value| !value.is_empty() && *value != "--").cloned();
    let number = |key: &str| fact(key).and_then(|value| value.split(' ').next()?.parse::<u32>().ok()).unwrap_or(0);
    let (device, kind) = (fact("GENERAL.DEVICE")?, fact("GENERAL.TYPE")?);
    const CONNECTED: u32 = 100;
    const UNAVAILABLE: u32 = 20;
    const BY_SOMEBODY: u32 = 39;
    let connected = number("GENERAL.STATE") == CONNECTED;
    let wireless = kind == "wifi";
    let is_hardware = matches!(kind.as_str(), "ethernet" | "wifi" | "gsm" | "bt")
        && Path::new("/sys/class/net").join(&device).join("device").exists();
    let is_virtual = matches!(kind.as_str(), "tun" | "wireguard" | "vpn") && connected;
    if !is_hardware && !is_virtual {
        return None;
    }
    let all = |start: &str| {
        let mut found: Vec<_> = facts.iter().filter(|(key, _)| key.starts_with(start)).collect();
        found.sort();
        found.into_iter().map(|(_, value)| value.clone()).filter(|value| !value.is_empty()).collect::<Vec<_>>()
    };
    let model = [fact("GENERAL.VENDOR"), fact("GENERAL.PRODUCT")].into_iter().flatten().collect::<Vec<_>>().join(" ");
    let speed = fact("CAPABILITIES.SPEED").and_then(|speed| speed.split(' ').next()?.parse::<u64>().ok()).unwrap_or(0);
    Some(Adapter {
        // The settings belong to the connection, and only one that is in use can be changed.
        id: fact("GENERAL.CON-UUID").unwrap_or_default(),
        name: fact("GENERAL.CONNECTION").unwrap_or_else(|| device.clone()),
        model: if model.is_empty() { device.clone() } else { model },
        enabled: !(number("GENERAL.REASON") == BY_SOMEBODY || (wireless && number("GENERAL.STATE") == UNAVAILABLE)),
        connected,
        wireless,
        ip: all("IP4.ADDRESS").first().and_then(|address| address.split('/').next()).map(str::to_owned),
        gateway: fact("IP4.GATEWAY"),
        dns: all("IP4.DNS"),
        manual_dns: false,
        mac: fact("GENERAL.HWADDR").unwrap_or_default(),
        speed: if connected { speed * 1_000_000 } else { 0 },
        device: if is_hardware { format!("net:{device}") } else { String::new() },
    })
}

// ---- DNS -----------------------------------------------------------------------------------

/// Whether this can be the id of a connection: a UUID.
pub fn is_adapter(id: &str) -> bool {
    id.len() == 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

/// The servers that were typed in for this connection. Empty when the router decides.
pub fn manual_dns(id: &str) -> Vec<String> {
    let text = if is_adapter(id) {
        output(quiet("nmcli").args(["-g", "ipv4.dns", "connection", "show", id])).unwrap_or_default()
    } else {
        String::new()
    };
    text.trim().split([',', ' ', '|']).filter(|server| !server.is_empty()).map(str::to_owned).collect()
}

pub fn set_dns(id: &str, servers: &[String]) -> Result<()> {
    if !is_adapter(id) {
        return Err(Error::system(error::INVALID));
    }
    let only_these = if servers.is_empty() { "no" } else { "yes" };
    // Without the second one the router would still be asked over IPv6.
    output(quiet("nmcli").args([
        "connection",
        "modify",
        id,
        "ipv4.dns",
        &servers.join(" "),
        "ipv4.ignore-auto-dns",
        only_these,
        "ipv6.ignore-auto-dns",
        only_these,
    ]))?;
    // This way the connection isn't interrupted. Where it can't be done, it starts again.
    let device = output(quiet("nmcli").args(["-g", "GENERAL.DEVICES", "connection", "show", id]))?;
    if output(quiet("nmcli").args(["device", "reapply", device.trim()])).is_err() {
        output(quiet("nmcli").args(["connection", "up", id]))?;
    }
    let _ = flush_dns();
    Ok(())
}

/// Forgets the addresses that were looked up so far.
pub fn flush_dns() -> Result<()> {
    linux::object(
        linux::system_bus()?,
        "org.freedesktop.resolve1",
        "/org/freedesktop/resolve1",
        "org.freedesktop.resolve1.Manager",
    )?
    .call_method("FlushCaches", &())?;
    Ok(())
}

/// Nothing we know of gets in the way here.
pub fn dns_is_redirected() -> bool {
    false
}

/// Milliseconds until the address answers. `None` when it doesn't.
pub fn ping(address: Ipv4Addr) -> Option<u32> {
    static LONGEST: libc::timeval = libc::timeval { tv_sec: 1, tv_usec: 500_000 };
    unsafe {
        let socket = libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, libc::IPPROTO_ICMP);
        if socket < 0 {
            return ping_of_the_system(address);
        }
        let mut target: libc::sockaddr_in = std::mem::zeroed();
        target.sin_family = libc::AF_INET as u16;
        target.sin_addr.s_addr = u32::from_ne_bytes(address.octets());
        libc::setsockopt(
            socket,
            libc::SOL_SOCKET,
            libc::SO_RCVTIMEO,
            (&raw const LONGEST).cast(),
            size_of::<libc::timeval>() as u32,
        );
        // Kind 8 asks, 0 answers. The kernel fills in the rest.
        let mut question = [0u8; 40];
        question[0] = 8;
        question[7] = 1;
        let start = Instant::now();
        let sent = libc::sendto(
            socket,
            question.as_ptr().cast(),
            question.len(),
            0,
            (&raw const target).cast(),
            size_of::<libc::sockaddr_in>() as u32,
        );
        let mut answer = [0u8; 128];
        let heard = if sent > 0 { libc::recv(socket, answer.as_mut_ptr().cast(), answer.len(), 0) } else { -1 };
        libc::close(socket);
        (heard >= 8 && answer[0] == 0).then(|| start.elapsed().max(Duration::from_millis(1)).as_millis() as u32)
    }
}

/// Some systems, like Ubuntu, only let their own program do it.
fn ping_of_the_system(address: Ipv4Addr) -> Option<u32> {
    // `64 bytes from 1.1.1.1: icmp_seq=1 ttl=57 time=40.1 ms`
    let answer = output(quiet("ping").args(["-n", "-c", "1", "-W", "2", &address.to_string()])).ok()?;
    let time: f64 = answer.split_once("time=")?.1.split_whitespace().next()?.parse().ok()?;
    Some(time.round().max(1.0) as u32)
}

// ---- which program is connected where ------------------------------------------------------

/// All TCP connections. Whose they are is only told for the programs of the user; the others have pid 0.
pub fn connections() -> Vec<Connection> {
    let owners = sockets();
    let read = |file: &str| fs::read_to_string(file).unwrap_or_default();
    let mut all = Vec::new();
    for file in ["/proc/net/tcp", "/proc/net/tcp6"] {
        all.extend(read(file).lines().skip(1).filter_map(parse_connection));
    }
    all.into_iter()
        .map(|(inode, connection)| Connection { pid: owners.get(&inode).copied().unwrap_or(0), ..connection })
        .collect()
}

/// `0: 0100007F:1F90 0200A8C0:01BB 01 … 1000 0 12345 …` with addresses in the byte order of the processor.
fn parse_connection(line: &str) -> Option<(u64, Connection)> {
    const ESTABLISHED: &str = "01";
    const LISTENING: &str = "0A";
    let fields: Vec<&str> = line.split_whitespace().collect();
    let end = |text: &str| -> Option<(IpAddr, u16)> {
        let (address, port) = text.split_once(':')?;
        let words: Vec<u32> =
            (0..address.len() / 8).filter_map(|i| u32::from_str_radix(&address[i * 8..][..8], 16).ok()).collect();
        let address = match words.as_slice() {
            [one] => IpAddr::from(Ipv4Addr::from(one.to_ne_bytes())),
            [a, b, c, d] => {
                let mut bytes = [0u8; 16];
                for (i, word) in [a, b, c, d].into_iter().enumerate() {
                    bytes[i * 4..][..4].copy_from_slice(&word.to_ne_bytes());
                }
                Ipv6Addr::from(bytes).to_canonical()
            }
            _ => return None,
        };
        Some((address, u16::from_str_radix(port, 16).ok()?))
    };
    let state = *fields.get(3)?;
    if state != ESTABLISHED && state != LISTENING {
        return None;
    }
    let ((_, local_port), (remote, remote_port)) = (end(fields.get(1)?)?, end(fields.get(2)?)?);
    let connection =
        Connection { pid: 0, remote: remote.to_string(), remote_port, local_port, listening: state == LISTENING };
    Some((fields.get(9)?.parse().ok()?, connection))
}

/// Which process has which socket open.
fn sockets() -> HashMap<u64, u32> {
    let mut owners = HashMap::new();
    for entry in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok()) else { continue };
        for file in fs::read_dir(entry.path().join("fd")).into_iter().flatten().flatten() {
            let Ok(target) = fs::read_link(file.path()) else { continue };
            // `socket:[12345]`
            let inode = target.to_str().and_then(|target| target.strip_prefix("socket:[")?.strip_suffix(']')?.parse().ok());
            owners.extend(inode.map(|inode| (inode, pid)));
        }
    }
    owners
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_of_nmcli() {
        let text = "GENERAL.DEVICE:enp3s0\nGENERAL.TYPE:ethernet\nGENERAL.HWADDR:AA\\:BB\\:CC\\:DD\\:EE\\:FF\nGENERAL.STATE:100 (connected)\nIP4.ADDRESS[1]:192.168.1.20/24\nIP4.DNS[1]:1.1.1.1\n\n\
                    GENERAL.DEVICE:lo\nGENERAL.TYPE:loopback\n";
        let found = parse(text);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0]["GENERAL.HWADDR"], "AA:BB:CC:DD:EE:FF");
        assert_eq!(found[0]["IP4.ADDRESS[1]"], "192.168.1.20/24");
        assert!(read(&found[1]).is_none());
    }

    #[test]
    fn lines_of_the_kernel() {
        let line = "   1: 1400A8C0:C350 22D8B85D:01BB 01 00000000:00000000 02:00000000 00000000  1000        0 54321 2 0000 20 4 30 10 -1";
        let (inode, connection) = parse_connection(line).unwrap();
        assert_eq!(
            (inode, connection.remote.as_str(), connection.remote_port, connection.local_port),
            (54321, "93.184.216.34", 443, 50000)
        );
        let waiting = "   0: 00000000000000000000000000000000:0016 00000000000000000000000000000000:0000 0A 0 0 0 0 0 777 1";
        assert!(
            parse_connection(waiting).is_some_and(|(_, connection)| connection.listening && connection.local_port == 22)
        );
        let closing = "   0: 0100007F:0016 0100007F:0001 06 0 0 0 0 0 0 1";
        assert!(parse_connection(closing).is_none());
    }

    #[test]
    fn this_computer_answers() {
        // Some systems don't let everybody ask.
        if let Some(time) = ping(Ipv4Addr::LOCALHOST) {
            assert!(time < 100);
        }
        assert!(is_adapter("5c2b6bd8-5d3c-4b0e-9a51-0a4d9e3c7f11") && !is_adapter("eth0; reboot"));
    }
}
