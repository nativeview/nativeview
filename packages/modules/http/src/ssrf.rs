//! SSRF IP-address and scheme validation policies (`SsrfPolicy`, `SchemePolicy`).
//!
//! Designed to defend against SSRF, cloud-metadata access (`169.254.169.254`), CGNAT/LAN
//! probing, IPv4-mapped IPv6 bypasses (`::ffff:127.0.0.1`), NAT64 embedded-IPv4 bypasses
//! (`64:ff9b::127.0.0.1`), and mixed-record DNS rebinding (every resolved `SocketAddr` is
//! validated before connecting directly to the validated IP).

use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use crate::error::HttpError;
use crate::spec::HttpSchemePolicy;

/// Policy governing which resolved IP addresses outbound HTTP connections may dial.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SsrfPolicy {
    /// Strict default: permits only globally routable unicast IPv4/IPv6 addresses.
    ///
    /// Denies loopback, RFC 1918 private networks, RFC 6598 CGNAT (`100.64.0.0/10`),
    /// link-local / cloud metadata (`169.254.0.0/16`, `fe80::/10`), ULA (`fc00::/7`),
    /// unspecified (`0.0.0.0/8`, `::/96`), 6to4 (`2002::/16`), IETF protocol assignments
    /// (`2001::/23`: Teredo, benchmarking, ORCHID), documentation/benchmark ranges,
    /// multicast, broadcast, reserved blocks, SIIT IPv4-translated (`::ffff:0:0:0/96`),
    /// and IPv4-mapped (`::ffff:0:0/96`) / NAT64 (`64:ff9b::/96`) wrappers of any denied IPv4.
    #[default]
    BlockNonGlobal,
    /// Permits globally routable addresses plus explicit loopback (`127.0.0.0/8`, `::1`, and
    /// `::ffff:127.0.0.0/104`). Still denies RFC 1918 LAN, CGNAT, link-local/metadata, ULA,
    /// multicast, unspecified, and reserved addresses. Intended strictly for local tests and
    /// explicit local developer servers.
    AllowLoopback,
    /// Permits every resolved IP address (strictly opt-in for trusted local developer tooling).
    AllowAll,
}

/// Policy governing permitted URL schemes on initial requests and every redirect hop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SchemePolicy {
    /// Permits both `http://` and `https://` URLs.
    #[default]
    HttpAndHttps,
    /// Permits only `https://` URLs (rejects `http://` on initial request and redirect downgrade).
    HttpsOnly,
    /// Permits `https://` for any host and plaintext `http://` strictly for loopback hosts
    /// (`localhost`, `127.0.0.0/8`, `::1`, and `::ffff:127.0.0.0/104`).
    HttpsOrLoopbackHttp,
}

/// Returns `true` when `ip` falls in any non-global IPv4 CIDR block.
#[must_use]
#[inline]
pub const fn is_non_global_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    // 0.0.0.0/8 ("this network" / unspecified)
    if o[0] == 0 {
        return true;
    }
    // RFC 1918 private (10/8)
    if o[0] == 10 {
        return true;
    }
    // 100.64.0.0/10 (RFC 6598 shared / CGNAT)
    if o[0] == 100 && (o[1] & 0xC0) == 64 {
        return true;
    }
    // 127.0.0.0/8 (loopback)
    if o[0] == 127 {
        return true;
    }
    // 169.254.0.0/16 (link-local / cloud metadata 169.254.169.254)
    if o[0] == 169 && o[1] == 254 {
        return true;
    }
    // RFC 1918 private (172.16/12)
    if o[0] == 172 && (o[1] & 0xF0) == 16 {
        return true;
    }
    // 192.0.0.0/24 (IETF protocol assignments)
    if o[0] == 192 && o[1] == 0 && o[2] == 0 {
        return true;
    }
    // 192.0.2.0/24 (TEST-NET-1 documentation)
    if o[0] == 192 && o[1] == 0 && o[2] == 2 {
        return true;
    }
    // 192.88.99.0/24 (deprecated 6to4 relay anycast)
    if o[0] == 192 && o[1] == 88 && o[2] == 99 {
        return true;
    }
    // RFC 1918 private (192.168/16)
    if o[0] == 192 && o[1] == 168 {
        return true;
    }
    // 198.18.0.0/15 (RFC 2544 benchmarking)
    if o[0] == 198 && (o[1] & 0xFE) == 18 {
        return true;
    }
    // 198.51.100.0/24 (TEST-NET-2 documentation)
    if o[0] == 198 && o[1] == 51 && o[2] == 100 {
        return true;
    }
    // 203.0.113.0/24 (TEST-NET-3 documentation)
    if o[0] == 203 && o[1] == 0 && o[2] == 113 {
        return true;
    }
    // 224.0.0.0/4 (multicast) and 240.0.0.0/4 (reserved + 255.255.255.255 broadcast)
    if o[0] >= 224 {
        return true;
    }
    false
}

/// Extracts an embedded IPv4 address from an IPv4-mapped (`::ffff:0:0/96`) or NAT64
/// well-known (`64:ff9b::/96`) IPv6 address.
///
/// Deprecated IPv4-compatible (`::/96`) and SIIT IPv4-translated (`::ffff:0:0:0/96`) prefixes
/// are not unwrapped here and are unconditionally denied by [`is_non_global_ipv6`].
#[must_use]
#[inline]
pub const fn extract_embedded_ipv4(ip: Ipv6Addr) -> Option<Ipv4Addr> {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return Some(v4);
    }
    let s = ip.segments();
    // NAT64 well-known prefix (64:ff9b::/96, RFC 6052)
    if s[0] == 0x0064 && s[1] == 0xFF9B && s[2] == 0 && s[3] == 0 && s[4] == 0 && s[5] == 0 {
        return Some(Ipv4Addr::new(
            (s[6] >> 8) as u8,
            s[6] as u8,
            (s[7] >> 8) as u8,
            s[7] as u8,
        ));
    }
    None
}

/// Returns `true` when `ip` falls in any non-global IPv6 prefix or embeds a non-global IPv4.
#[must_use]
#[inline]
pub const fn is_non_global_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = extract_embedded_ipv4(ip) {
        return is_non_global_ipv4(v4);
    }
    let s = ip.segments();
    // ::/96 (unspecified ::, loopback ::1, and deprecated IPv4-compatible ::a.b.c.d)
    if s[0] == 0 && s[1] == 0 && s[2] == 0 && s[3] == 0 && s[4] == 0 && s[5] == 0 {
        return true;
    }
    // ::ffff:0:0:0/96 (SIIT IPv4-translated, RFC 2765) — unconditionally denied
    if s[0] == 0 && s[1] == 0 && s[2] == 0 && s[3] == 0 && s[4] == 0xFFFF && s[5] == 0 {
        return true;
    }
    // 100::/64 (RFC 6666 discard-only)
    if s[0] == 0x0100 && s[1] == 0 && s[2] == 0 && s[3] == 0 {
        return true;
    }
    // 64:ff9b:1::/48 (RFC 8215 local-use NAT64)
    if s[0] == 0x0064 && s[1] == 0xFF9B && s[2] == 1 {
        return true;
    }
    // 2001::/23 (IETF protocol assignments: Teredo 2001::/32, benchmarking 2001:2::/48, ORCHID 2001:10::/28)
    if s[0] == 0x2001 && (s[1] & 0xFE00) == 0 {
        return true;
    }
    // 2001:db8::/32 (documentation)
    if s[0] == 0x2001 && s[1] == 0x0DB8 {
        return true;
    }
    // 2002::/16 (6to4, RFC 3056)
    if s[0] == 0x2002 {
        return true;
    }
    // fc00::/7 (Unique Local Address / ULA)
    if (s[0] & 0xFE00) == 0xFC00 {
        return true;
    }
    // fe80::/10 (link-local) and fec0::/10 (deprecated site-local)
    if (s[0] & 0xFFC0) == 0xFE80 || (s[0] & 0xFFC0) == 0xFEC0 {
        return true;
    }
    // ff00::/8 (multicast)
    if (s[0] & 0xFF00) == 0xFF00 {
        return true;
    }
    false
}

/// Returns `true` when `ip` is a loopback address (including IPv4-mapped `::ffff:127.0.0.0/104`).
#[must_use]
#[inline]
pub const fn is_loopback_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.octets()[0] == 127,
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                v4.octets()[0] == 127
            } else {
                v6.is_loopback()
            }
        }
    }
}

/// Returns `true` when `ip` is permitted under `policy`.
#[must_use]
#[inline]
pub const fn is_ip_allowed(ip: IpAddr, policy: SsrfPolicy) -> bool {
    match policy {
        SsrfPolicy::AllowAll => true,
        SsrfPolicy::AllowLoopback => {
            if is_loopback_ip(ip) {
                true
            } else {
                match ip {
                    IpAddr::V4(v4) => !is_non_global_ipv4(v4),
                    IpAddr::V6(v6) => !is_non_global_ipv6(v6),
                }
            }
        }
        SsrfPolicy::BlockNonGlobal => match ip {
            IpAddr::V4(v4) => !is_non_global_ipv4(v4),
            IpAddr::V6(v6) => !is_non_global_ipv6(v6),
        },
    }
}

/// Validates a single resolved `ip` for `host` against `policy`.
pub fn validate_ip(host: &str, ip: IpAddr, policy: SsrfPolicy) -> Result<(), HttpError> {
    if is_ip_allowed(ip, policy) {
        Ok(())
    } else {
        Err(HttpError::SsrfBlocked {
            host: host.to_owned(),
            addr: ip.to_string(),
        })
    }
}

/// Validates every resolved socket address for `host` against `policy`.
///
/// Rejects the entire resolution if *any* address violates `policy` so mixed public+private DNS
/// responses cannot bypass SSRF protection.
pub fn validate_resolved_addrs(
    host: &str,
    addrs: &[SocketAddr],
    policy: SsrfPolicy,
) -> Result<(), HttpError> {
    if addrs.is_empty() {
        return Err(HttpError::Io(format!(
            "DNS resolution returned no addresses for '{host}'"
        )));
    }
    for addr in addrs {
        validate_ip(host, addr.ip(), policy)?;
    }
    Ok(())
}

/// Returns `true` when `host` is an explicit loopback hostname (`localhost`) or loopback IP
/// literal (`127.0.0.0/8`, `::1`, or `::ffff:127.0.0.0/104`).
#[must_use]
#[inline]
pub fn is_loopback_host(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.parse::<IpAddr>().is_ok_and(is_loopback_ip)
}

/// Validates that `is_https` is allowed under `policy`.
pub fn validate_scheme(is_https: bool, policy: SchemePolicy) -> Result<(), HttpError> {
    if !is_https && policy == SchemePolicy::HttpsOnly {
        return Err(HttpError::SchemeBlocked(
            "plaintext http:// is disallowed by SchemePolicy::HttpsOnly".into(),
        ));
    }
    Ok(())
}

impl From<HttpSchemePolicy> for SchemePolicy {
    fn from(policy: HttpSchemePolicy) -> Self {
        match policy {
            HttpSchemePolicy::HttpsOnly => Self::HttpsOnly,
            HttpSchemePolicy::HttpAndHttps => Self::HttpAndHttps,
            HttpSchemePolicy::HttpsOrLoopbackHttp => Self::HttpsOrLoopbackHttp,
        }
    }
}

/// Validates that `is_https` for `host` is allowed under `policy`.
pub fn validate_scheme_for_host(
    is_https: bool,
    host: &str,
    policy: SchemePolicy,
) -> Result<(), HttpError> {
    if is_https {
        return Ok(());
    }
    match policy {
        SchemePolicy::HttpAndHttps => Ok(()),
        SchemePolicy::HttpsOnly => Err(HttpError::SchemeBlocked(
            "plaintext http:// is disallowed by SchemePolicy::HttpsOnly".into(),
        )),
        SchemePolicy::HttpsOrLoopbackHttp => {
            if is_loopback_host(host) {
                Ok(())
            } else {
                Err(HttpError::SchemeBlocked(format!(
                    "plaintext http:// is only allowed for loopback hosts (got '{host}')"
                )))
            }
        }
    }
}
