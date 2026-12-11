//! Which IP addresses outbound requests may reach.
//!
//! Everything that is not globally routable is blocked by default: loopback,
//! RFC 1918, link-local (including cloud metadata at 169.254.169.254), CGNAT,
//! multicast, documentation and benchmarking ranges, and IPv6 equivalents.
//! IPv6 forms that embed an IPv4 address (mapped, compatible, NAT64, 6to4)
//! are judged by the embedded address.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::LazyLock;

use ipnet::{IpNet, Ipv4Net, Ipv6Net};

fn v4(s: &str) -> Ipv4Net {
    s.parse().expect("static network literal")
}
fn v6(s: &str) -> Ipv6Net {
    s.parse().expect("static network literal")
}

static BLOCKED_V4: LazyLock<Vec<Ipv4Net>> = LazyLock::new(|| {
    [
        "0.0.0.0/8",
        "10.0.0.0/8",
        "100.64.0.0/10",
        "127.0.0.0/8",
        "169.254.0.0/16",
        "172.16.0.0/12",
        "192.0.0.0/24",
        "192.0.2.0/24",
        "192.88.99.0/24",
        "192.168.0.0/16",
        "198.18.0.0/15",
        "198.51.100.0/24",
        "203.0.113.0/24",
        "224.0.0.0/4",
        "240.0.0.0/4",
    ]
    .iter()
    .map(|s| v4(s))
    .collect()
});

static BLOCKED_V6: LazyLock<Vec<Ipv6Net>> = LazyLock::new(|| {
    [
        "::/128",
        "::1/128",
        "100::/64",
        "2001::/32",
        "2001:db8::/32",
        "2001:10::/28",
        "2001:20::/28",
        "fc00::/7",
        "fe80::/10",
        "fec0::/10",
        "ff00::/8",
    ]
    .iter()
    .map(|s| v6(s))
    .collect()
});

/// The IPv4 address embedded in an IPv6 address, for the forms that route to
/// IPv4: mapped (::ffff:a.b.c.d), compatible (::a.b.c.d), NAT64
/// (64:ff9b::a.b.c.d) and 6to4 (2002:aabb:ccdd::).
fn embedded_v4(ip: &Ipv6Addr) -> Option<Ipv4Addr> {
    let s = ip.segments();
    let tail = Ipv4Addr::new((s[6] >> 8) as u8, s[6] as u8, (s[7] >> 8) as u8, s[7] as u8);
    if s[0..5] == [0, 0, 0, 0, 0] && (s[5] == 0xffff || s[5] == 0) {
        // ::/128 and ::1 are handled by the v6 list.
        if s[5] == 0 && s[6] == 0 {
            return None;
        }
        return Some(tail);
    }
    if s[0] == 0x64 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0] {
        return Some(tail);
    }
    if s[0] == 0x2002 {
        return Some(Ipv4Addr::new(
            (s[1] >> 8) as u8,
            s[1] as u8,
            (s[2] >> 8) as u8,
            s[2] as u8,
        ));
    }
    None
}

/// True when the address is globally routable and safe to contact.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => !BLOCKED_V4.iter().any(|n| n.contains(&a)),
        IpAddr::V6(a) => {
            if let Some(inner) = embedded_v4(&a) {
                return is_public(IpAddr::V4(inner));
            }
            !BLOCKED_V6.iter().any(|n| n.contains(&a))
        }
    }
}

/// Address policy: public addresses, plus explicit operator exceptions.
#[derive(Clone, Debug, Default)]
pub struct IpPolicy {
    /// Networks allowed even though they are not public, for example an
    /// intranet site the operator deliberately monitors. Empty by default.
    pub allowed_private: Vec<IpNet>,
}

impl IpPolicy {
    pub fn allows(&self, ip: IpAddr) -> bool {
        is_public(ip) || self.allowed_private.iter().any(|n| n.contains(&ip))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> bool {
        is_public(s.parse().expect("test literal"))
    }

    #[test]
    fn blocks_non_public_v4() {
        for a in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "255.255.255.255",
            "198.18.0.1",
            "192.0.2.10",
        ] {
            assert!(!p(a), "{a} should be blocked");
        }
        for a in ["8.8.8.8", "1.1.1.1", "172.32.0.1", "93.184.216.34"] {
            assert!(p(a), "{a} should be allowed");
        }
    }

    #[test]
    fn blocks_non_public_v6_and_embedded_v4() {
        for a in [
            "::1",
            "::",
            "fe80::1",
            "fd00::1",
            "ff02::1",
            "2001:db8::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "::ffff:169.254.169.254",
            "64:ff9b::a9fe:a9fe",
            "2002:7f00:1::",
            "::127.0.0.1",
        ] {
            assert!(!p(a), "{a} should be blocked");
        }
        for a in ["2606:4700:4700::1111", "::ffff:8.8.8.8", "2002:808:808::"] {
            assert!(p(a), "{a} should be allowed");
        }
    }

    #[test]
    fn exceptions_are_explicit() {
        let policy = IpPolicy {
            allowed_private: vec!["127.0.0.0/8".parse().expect("net")],
        };
        assert!(policy.allows("127.0.0.1".parse().expect("ip")));
        assert!(!policy.allows("10.0.0.1".parse().expect("ip")));
        assert!(!IpPolicy::default().allows("127.0.0.1".parse().expect("ip")));
    }
}
