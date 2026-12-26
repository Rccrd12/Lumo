// Where a caller is, and whether the address it used is this PC's.
//
// The server listens on every network the PC is on, so the check is here:
// only the home network and the user's tailnet are answered, anyone else is
// cut off without a word. `tailscale serve` calls from this PC itself and says
// who asked in X-Forwarded-For; a Tailscale Funnel or any other tunnel would
// bring callers from the internet the same way, and those are refused.

use std::net::IpAddr;

/// Where a caller is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// This PC.
    Here,
    /// The home network: the Wi-Fi's or the cable's private addresses.
    Home,
    /// One of the user's devices on Tailscale.
    Tailscale,
}

/// Tailscale's own addresses: 100.64.0.0/10 and fd7a:115c:a1e0::/48.
fn is_tailscale(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]),
        IpAddr::V6(ip) => ip.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

/// An address of a private network, or one a network without a router gives.
pub fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => (ip.segments()[0] & 0xffc0) == 0xfe80 || (ip.segments()[0] & 0xfe00) == 0xfc00,
    }
}

/// An IPv4 address written as IPv6 (::ffff:192.168.1.5) is that IPv4 address.
fn plain(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        v4 => v4,
    }
}

fn place_of(ip: IpAddr) -> Option<Place> {
    let ip = plain(ip);
    if ip.is_loopback() {
        Some(Place::Here)
    } else if is_tailscale(ip) {
        Some(Place::Tailscale)
    } else if is_private(ip) {
        Some(Place::Home)
    } else {
        None
    }
}

/// Where the caller at `peer` is; None for one that gets no answer.
/// `forwarded` is what a proxy on this PC says of who asked it
/// (X-Forwarded-For): believed only from this PC, and only when every address
/// in it is on the user's tailnet.
pub fn place(peer: IpAddr, forwarded: Option<&str>) -> Option<Place> {
    let at = place_of(peer)?;
    let (Place::Here, Some(forwarded)) = (at, forwarded) else { return Some(at) };
    let through = forwarded.split(',').all(|ip| ip.trim().parse::<IpAddr>().is_ok_and(|ip| is_tailscale(plain(ip))));
    through.then_some(Place::Tailscale)
}

/// A Host or an Origin without its port, in lowercase: "[::1]:4870" is "::1".
pub fn host_name(host: &str) -> String {
    let host = host.trim();
    let name = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or(""),
        None if host.matches(':').count() > 1 => host,
        None => host.split(':').next().unwrap_or(""),
    };
    name.trim_end_matches('.').to_ascii_lowercase()
}

/// Whether `host` (a Host header) is an address a PC at home has. A site on
/// the web that points its own name at this PC's address (DNS rebinding)
/// comes with that name, and is refused.
pub fn is_own_host(host: &str) -> bool {
    let name = host_name(host);
    if name.is_empty() {
        return false;
    }
    if let Ok(ip) = name.parse::<IpAddr>() {
        return place_of(ip).is_some();
    }
    let safe = name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'.' || c == b'_');
    // A name with no dot is one the home network gives; so are these endings.
    safe && (!name.contains('.') || [".local", ".lan", ".home", ".home.arpa", ".internal", ".fritz.box", ".ts.net"].iter().any(|end| name.ends_with(end)))
}

/// Whether a request that changes something comes from the page this server
/// gave (`origin`), not from another site open in the same browser.
pub fn is_own_origin(origin: Option<&str>, host: &str) -> bool {
    let Some(origin) = origin else { return false };
    let Some(from) = origin.strip_prefix("https://").or_else(|| origin.strip_prefix("http://")) else { return false };
    from.eq_ignore_ascii_case(host.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ip: &str, forwarded: Option<&str>) -> Option<Place> {
        place(ip.parse().unwrap(), forwarded)
    }

    #[test]
    fn only_home_and_the_tailnet_are_answered() {
        assert_eq!(at("127.0.0.1", None), Some(Place::Here));
        assert_eq!(at("192.168.1.44", None), Some(Place::Home));
        assert_eq!(at("10.0.0.7", None), Some(Place::Home));
        assert_eq!(at("172.20.10.2", None), Some(Place::Home));
        assert_eq!(at("::ffff:192.168.1.44", None), Some(Place::Home));
        assert_eq!(at("100.101.102.103", None), Some(Place::Tailscale));
        for outside in ["8.8.8.8", "172.32.0.1", "100.128.0.1", "100.63.0.1", "2001:4860:4860::8888", "0.0.0.0"] {
            assert_eq!(at(outside, None), None, "{outside}");
        }
    }

    #[test]
    fn a_proxy_here_brings_only_devices_of_the_tailnet() {
        assert_eq!(at("127.0.0.1", Some("100.101.102.103")), Some(Place::Tailscale));
        assert_eq!(at("127.0.0.1", Some("fd7a:115c:a1e0::1")), Some(Place::Tailscale));
        // A Funnel, or another tunnel: a caller from the internet.
        assert_eq!(at("127.0.0.1", Some("8.8.8.8")), None);
        assert_eq!(at("127.0.0.1", Some("100.101.102.103, 8.8.8.8")), None);
        assert_eq!(at("127.0.0.1", Some("")), None);
        // Anyone can write the header: it counts only from this PC.
        assert_eq!(at("192.168.1.44", Some("100.101.102.103")), Some(Place::Home));
        assert_eq!(at("8.8.8.8", Some("100.101.102.103")), None);
    }

    #[test]
    fn only_this_pcs_own_addresses_are_a_host() {
        for own in ["192.168.1.20:4870", "localhost:4870", "PC-CASA:4870", "pc-casa.local:4870", "pc.tail1234.ts.net", "[::1]:4870", "100.101.102.103:4870"] {
            assert!(is_own_host(own), "{own}");
        }
        for other in ["", "evil.com", "evil.com:4870", "192.168.1.20.evil.com", "8.8.8.8", "ts.net.evil.com", "a b.local", "pc.local/x"] {
            assert!(!is_own_host(other), "{other}");
        }
    }

    #[test]
    fn a_change_comes_from_the_servers_own_page() {
        assert!(is_own_origin(Some("http://192.168.1.20:4870"), "192.168.1.20:4870"));
        assert!(is_own_origin(Some("https://pc.tail1234.ts.net"), "pc.tail1234.ts.net"));
        assert!(!is_own_origin(Some("https://evil.com"), "192.168.1.20:4870"));
        assert!(!is_own_origin(Some("http://192.168.1.20:80"), "192.168.1.20:4870"));
        assert!(!is_own_origin(Some("null"), "192.168.1.20:4870"));
        assert!(!is_own_origin(None, "192.168.1.20:4870"));
    }
}
