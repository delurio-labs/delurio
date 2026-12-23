//! The addresses a replay may reach on this machine (D:tunnel-only-allowed-addresses): the bindings' apps and each
//! `--allow`, `host:port` each. Every connection the tunnel asks for is held to the list, and what a name resolves to is
//! held to `forbidden` once more: a link-local or cloud metadata address is refused even when it is listed.

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use url::{Host, Url};

/// the most addresses one replay may name (D:ReplayTunnel.allow)
pub const MAX_ALLOWED: usize = 20;

/// Why an address is not taken onto the list.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum AllowError {
    /// not `host:port`
    #[error("{0} is not an address: write host:port, such as localhost:5173")]
    NotAnAddress(String),
    /// an address no replay may reach
    #[error("{0} is a link-local or cloud metadata address, which no replay reaches")]
    Forbidden(String),
    /// more than MAX_ALLOWED
    #[error("{0} addresses: a replay takes at most {MAX_ALLOWED}")]
    TooMany(usize),
    /// none at all
    #[error("the bindings name no app to reach, and no --allow does")]
    Empty,
}

/// One address, its host lowercase and an IPv6 one in its brackets, as a browser's CONNECT writes it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Address {
    /// a name, or an IP address (IPv6 with no brackets)
    pub host: String,
    /// its port
    pub port: u16,
}

impl std::fmt::Display for Address {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.host.contains(':') {
            write!(f, "[{}]:{}", self.host, self.port)
        } else {
            write!(f, "{}:{}", self.host, self.port)
        }
    }
}

impl Address {
    /// `host:port`, or None when it is anything else: no scheme, path, user or missing port.
    pub fn parse(text: &str) -> Option<Self> {
        let (host, port) = text.rsplit_once(':')?;
        if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let port: u16 = port.parse().ok().filter(|p| *p != 0)?;
        // the URL standard's own reading of a host, so 127.1 and 0x7f.1 are the address a browser makes of them
        let host = match Host::parse(host).ok()? {
            Host::Domain(d) => d.trim_end_matches('.').to_ascii_lowercase(),
            Host::Ipv4(ip) => ip.to_string(),
            Host::Ipv6(ip) => ip.to_string(),
        };
        (!host.is_empty()).then_some(Self { host, port })
    }

    /// The address an app's URL is at, its scheme's port where it names none; None unless http or https.
    pub fn of_url(url: &str) -> Option<Self> {
        let url = Url::parse(url).ok().filter(|u| matches!(u.scheme(), "http" | "https"))?;
        Self::parse(&format!("{}:{}", url.host_str()?, url.port_or_known_default()?))
    }
}

fn forbidden_v4(ip: Ipv4Addr) -> bool {
    // 169.254.0.0/16 holds AWS's, GCP's and Azure's metadata; 100.100.100.200 is Alibaba's, 192.0.0.192 Oracle's
    ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip == Ipv4Addr::new(100, 100, 100, 200)
        || ip == Ipv4Addr::new(192, 0, 0, 192)
}

/// Whether no replay may reach `ip`, listed or not: link-local, cloud metadata, or no address of a host at all.
pub fn forbidden(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => forbidden_v4(v4),
        IpAddr::V6(v6) => {
            // an IPv4 address written in IPv6 (mapped, compatible, NAT64) is the IPv4 one
            let s = v6.segments();
            let last = Ipv4Addr::from((u32::from(s[6]) << 16) | u32::from(s[7]));
            let carries_v4 = v6.to_ipv4_mapped().is_some()
                || (s[..6] == [0; 6] && !v6.is_loopback())
                || s[..6] == [0x64, 0xff9b, 0, 0, 0, 0];
            v6.is_unspecified()
                || v6.is_multicast()
                || (s[0] & 0xffc0) == 0xfe80
                || v6 == Ipv6Addr::new(0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254)
                || (carries_v4 && forbidden_v4(last))
        }
    }
}

/// The list of one replay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allowed(BTreeSet<Address>);

impl Allowed {
    /// The list of these addresses, each once.
    ///
    /// # Errors
    /// When it is empty or too long, or holds an address no replay may reach.
    pub fn new(addresses: impl IntoIterator<Item = Address>) -> Result<Self, AllowError> {
        let list: BTreeSet<Address> = addresses.into_iter().collect();
        if let Some(a) = list.iter().find(|a| a.host.parse::<IpAddr>().is_ok_and(forbidden)) {
            return Err(AllowError::Forbidden(a.to_string()));
        }
        match list.len() {
            0 => Err(AllowError::Empty),
            n if n > MAX_ALLOWED => Err(AllowError::TooMany(n)),
            _ => Ok(Self(list)),
        }
    }

    /// The address a CONNECT names, when it is on the list.
    pub fn find(&self, authority: &str) -> Option<&Address> {
        self.0.get(&Address::parse(authority)?)
    }

    /// Each address, as `host:port`, in order.
    pub fn list(&self) -> Vec<String> {
        self.0.iter().map(ToString::to_string).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed(list: &[&str]) -> Result<Allowed, AllowError> {
        Allowed::new(list.iter().map(|a| Address::parse(a).expect("an address")))
    }

    #[test]
    fn only_listed_addresses_are_found() {
        let a = allowed(&["localhost:5173", "[::1]:80"]).unwrap();
        assert!(a.find("localhost:5173").is_some());
        assert!(a.find("LOCALHOST:5173").is_some());
        assert!(a.find("[::1]:80").is_some());
        for other in
            ["localhost:5174", "127.0.0.1:5173", "127.0.0.1:22", "localhost", "", "localhost:0", "a@localhost:5173"]
        {
            assert!(a.find(other).is_none(), "{other}");
        }
    }

    #[test]
    fn an_address_is_read_as_a_browser_reads_it() {
        assert_eq!(Address::parse("127.1:80").unwrap().to_string(), "127.0.0.1:80");
        assert_eq!(Address::of_url("https://Shop.test/a?b").unwrap().to_string(), "shop.test:443");
        assert_eq!(Address::of_url("http://localhost:5173/x").unwrap().to_string(), "localhost:5173");
        assert_eq!(Address::of_url("file:///etc/passwd"), None);
    }

    #[test]
    fn metadata_addresses_are_refused_even_when_listed() {
        for a in
            ["169.254.169.254:80", "[fe80::1]:80", "[::ffff:169.254.169.254]:80", "0xa9fea9fe:80", "[fd00:ec2::254]:80"]
        {
            assert!(matches!(allowed(&[a]), Err(AllowError::Forbidden(_))), "{a}");
        }
        for ip in ["64:ff9b::a9fe:a9fe", "0.0.0.0", "::", "::169.254.169.254", "febf::1"] {
            assert!(forbidden(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["127.0.0.1", "::1", "10.0.0.4", "192.168.1.2", "172.17.0.1", "fd12::1"] {
            assert!(!forbidden(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn the_list_has_one_address_at_least_and_twenty_at_most() {
        assert_eq!(allowed(&[]), Err(AllowError::Empty));
        let many: Vec<Address> = (1..=21).map(|port| Address { host: "a.test".into(), port }).collect();
        assert_eq!(Allowed::new(many.clone()), Err(AllowError::TooMany(21)));
        assert!(Allowed::new(many.into_iter().take(20)).is_ok());
    }
}
