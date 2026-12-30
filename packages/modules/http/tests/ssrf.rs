//! Exhaustive SSRF CIDR, IPv4-mapped/NAT64 IPv6, mixed-DNS, URL, and header-injection tests.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use nativeview_http::policy::lists_header;
use nativeview_http::{
    HttpError, MAX_URL_BYTES, ORIGIN_BOUND_HEADERS, SchemePolicy, SsrfPolicy, is_ip_allowed,
    parse_url, resolve_redirect, validate_header_name, validate_header_value,
    validate_resolved_addrs, validate_scheme,
};

#[test]
fn ssrf_blocks_every_non_global_ipv4_cidr_and_allows_public_boundaries() {
    let blocked = [
        // 0.0.0.0/8
        Ipv4Addr::new(0, 0, 0, 0),
        Ipv4Addr::new(0, 255, 255, 255),
        // 10.0.0.0/8
        Ipv4Addr::new(10, 0, 0, 1),
        Ipv4Addr::new(10, 255, 255, 254),
        // 100.64.0.0/10 (CGNAT)
        Ipv4Addr::new(100, 64, 0, 0),
        Ipv4Addr::new(100, 100, 100, 200),
        Ipv4Addr::new(100, 127, 255, 255),
        // 127.0.0.0/8 (loopback)
        Ipv4Addr::new(127, 0, 0, 1),
        Ipv4Addr::new(127, 255, 255, 254),
        // 169.254.0.0/16 (link-local & cloud metadata)
        Ipv4Addr::new(169, 254, 0, 1),
        Ipv4Addr::new(169, 254, 169, 254),
        // 172.16.0.0/12
        Ipv4Addr::new(172, 16, 0, 1),
        Ipv4Addr::new(172, 31, 255, 254),
        // 192.0.0.0/24 & 192.0.2.0/24
        Ipv4Addr::new(192, 0, 0, 1),
        Ipv4Addr::new(192, 0, 2, 1),
        // 192.168.0.0/16
        Ipv4Addr::new(192, 168, 0, 1),
        Ipv4Addr::new(192, 168, 255, 254),
        // 198.18.0.0/15 (benchmarking)
        Ipv4Addr::new(198, 18, 0, 1),
        Ipv4Addr::new(198, 19, 255, 254),
        // Documentation ranges
        Ipv4Addr::new(198, 51, 100, 1),
        Ipv4Addr::new(203, 0, 113, 1),
        // 224.0.0.0/4 multicast & 240.0.0.0/4 reserved/broadcast
        Ipv4Addr::new(224, 0, 0, 1),
        Ipv4Addr::new(239, 255, 255, 250),
        Ipv4Addr::new(240, 0, 0, 1),
        Ipv4Addr::new(255, 255, 255, 255),
    ];
    for ip in blocked {
        assert!(
            !is_ip_allowed(IpAddr::V4(ip), SsrfPolicy::BlockNonGlobal),
            "expected IPv4 {ip} to be blocked under BlockNonGlobal"
        );
    }

    let allowed = [
        Ipv4Addr::new(1, 1, 1, 1),
        Ipv4Addr::new(8, 8, 8, 8),
        Ipv4Addr::new(93, 184, 216, 34),
        Ipv4Addr::new(100, 63, 255, 255),
        Ipv4Addr::new(100, 128, 0, 1),
        Ipv4Addr::new(172, 15, 255, 255),
        Ipv4Addr::new(172, 32, 0, 1),
        Ipv4Addr::new(198, 17, 255, 255),
        Ipv4Addr::new(198, 20, 0, 1),
    ];
    for ip in allowed {
        assert!(
            is_ip_allowed(IpAddr::V4(ip), SsrfPolicy::BlockNonGlobal),
            "expected public IPv4 {ip} to be allowed"
        );
    }
}

#[test]
fn ssrf_blocks_non_global_ipv6_and_unwraps_ipv4_mapped_and_nat64() {
    let blocked = [
        // :: and ::1
        Ipv6Addr::UNSPECIFIED,
        Ipv6Addr::LOCALHOST,
        // fc00::/7 (ULA)
        Ipv6Addr::new(0xFC00, 0, 0, 0, 0, 0, 0, 1),
        Ipv6Addr::new(0xFDFF, 0xFFFF, 0, 0, 0, 0, 0, 1),
        // fe80::/10 (link-local)
        Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, 1),
        Ipv6Addr::new(0xFEBF, 0, 0, 0, 0, 0, 0, 1),
        // ff00::/8 (multicast)
        Ipv6Addr::new(0xFF02, 0, 0, 0, 0, 0, 0, 1),
        // Documentation & discard
        Ipv6Addr::new(0x2001, 0x0DB8, 0, 0, 0, 0, 0, 1),
        Ipv6Addr::new(0x0100, 0, 0, 0, 0, 0, 0, 1),
        // 2002::/16 (6to4, RFC 3056) — even when embedding a public IPv4
        Ipv6Addr::new(0x2002, 0x5DB8, 0xD822, 0, 0, 0, 0, 1),
        Ipv6Addr::new(0x2002, 0x7F00, 0x0001, 0, 0, 0, 0, 1),
        // 2001::/23 (Teredo 2001::/32, benchmarking 2001:2::/48, ORCHID 2001:10::/28, upper edge 2001:1ff::)
        Ipv6Addr::new(
            0x2001, 0x0000, 0x4136, 0xE378, 0x8000, 0x63BF, 0x3FFF, 0xFDD2,
        ),
        Ipv6Addr::new(0x2001, 0x0002, 0, 0, 0, 0, 0, 1),
        Ipv6Addr::new(0x2001, 0x0010, 0, 0, 0, 0, 0, 1),
        Ipv6Addr::new(0x2001, 0x01FF, 0xFFFF, 0, 0, 0, 0, 1),
        // Deprecated IPv4-compatible (::/96) — unconditionally denied even for public IPv4
        Ipv6Addr::new(0, 0, 0, 0, 0, 0, 0x5DB8, 0xD822),
        Ipv6Addr::new(0, 0, 0, 0, 0, 0, 0x7F00, 0x0001),
        // IPv4-mapped IPv6 (::ffff:0:0/96) wrapping denied IPv4s
        Ipv4Addr::new(127, 0, 0, 1).to_ipv6_mapped(),
        Ipv4Addr::new(169, 254, 169, 254).to_ipv6_mapped(),
        Ipv4Addr::new(10, 0, 0, 1).to_ipv6_mapped(),
        Ipv4Addr::new(100, 64, 0, 1).to_ipv6_mapped(),
        Ipv4Addr::new(172, 16, 0, 1).to_ipv6_mapped(),
        Ipv4Addr::new(192, 168, 1, 1).to_ipv6_mapped(),
        Ipv4Addr::new(0, 0, 0, 0).to_ipv6_mapped(),
        // SIIT IPv4-translated (::ffff:0:0:0/96) — unconditionally denied even for public IPv4
        Ipv6Addr::new(0, 0, 0, 0, 0xFFFF, 0, 0x7F00, 0x0001),
        Ipv6Addr::new(0, 0, 0, 0, 0xFFFF, 0, 0x5DB8, 0xD822),
        // NAT64 well-known (64:ff9b::169.254.169.254 and 64:ff9b::127.0.0.1) & local-use (64:ff9b:1::/48)
        Ipv6Addr::new(0x0064, 0xFF9B, 0, 0, 0, 0, 0xA9FE, 0xA9FE),
        Ipv6Addr::new(0x0064, 0xFF9B, 0, 0, 0, 0, 0x7F00, 0x0001),
        Ipv6Addr::new(0x0064, 0xFF9B, 1, 0, 0, 0, 0x5DB8, 0xD822),
    ];
    for ip in blocked {
        assert!(
            !is_ip_allowed(IpAddr::V6(ip), SsrfPolicy::BlockNonGlobal),
            "expected IPv6 {ip} to be blocked under BlockNonGlobal"
        );
    }

    // Public IPv6 (including right above 2001::/23), IPv4-mapped public IPv4, and NAT64 public IPv4 are allowed.
    let public_v6 = Ipv6Addr::new(
        0x2606, 0x2800, 0x0220, 0x0001, 0x0248, 0x1893, 0x25C8, 0x1946,
    );
    assert!(is_ip_allowed(
        IpAddr::V6(public_v6),
        SsrfPolicy::BlockNonGlobal
    ));
    assert!(is_ip_allowed(
        IpAddr::V6(Ipv6Addr::new(0x2001, 0x0200, 0, 0, 0, 0, 0, 1)),
        SsrfPolicy::BlockNonGlobal
    ));
    assert!(is_ip_allowed(
        IpAddr::V6(Ipv4Addr::new(93, 184, 216, 34).to_ipv6_mapped()),
        SsrfPolicy::BlockNonGlobal
    ));
    assert!(is_ip_allowed(
        IpAddr::V6(Ipv6Addr::new(0x0064, 0xFF9B, 0, 0, 0, 0, 0x5DB8, 0xD822)),
        SsrfPolicy::BlockNonGlobal
    ));
    // Deprecated IPv4-compatible and SIIT IPv4-translated are NOT unwrapped by extract_embedded_ipv4.
    assert!(
        nativeview_http::extract_embedded_ipv4(Ipv6Addr::new(0, 0, 0, 0, 0, 0, 0x5DB8, 0xD822))
            .is_none()
    );
    assert!(
        nativeview_http::extract_embedded_ipv4(Ipv6Addr::new(
            0, 0, 0, 0, 0xFFFF, 0, 0x5DB8, 0xD822
        ))
        .is_none()
    );
}

#[test]
fn allow_loopback_policy_permits_loopback_but_still_blocks_private_and_metadata() {
    assert!(is_ip_allowed(
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        SsrfPolicy::AllowLoopback
    ));
    assert!(is_ip_allowed(
        IpAddr::V6(Ipv6Addr::LOCALHOST),
        SsrfPolicy::AllowLoopback
    ));
    assert!(is_ip_allowed(
        IpAddr::V6(Ipv4Addr::LOCALHOST.to_ipv6_mapped()),
        SsrfPolicy::AllowLoopback
    ));

    // Still blocks cloud metadata, RFC 1918, CGNAT, link-local, ULA.
    assert!(!is_ip_allowed(
        IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)),
        SsrfPolicy::AllowLoopback
    ));
    assert!(!is_ip_allowed(
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)),
        SsrfPolicy::AllowLoopback
    ));
    assert!(!is_ip_allowed(
        IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1)),
        SsrfPolicy::AllowLoopback
    ));
    assert!(!is_ip_allowed(
        IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1)),
        SsrfPolicy::AllowLoopback
    ));
    assert!(!is_ip_allowed(
        IpAddr::V6(Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, 1)),
        SsrfPolicy::AllowLoopback
    ));
}

#[test]
fn validate_resolved_addrs_rejects_mixed_public_and_private_dns_records() {
    let mixed = [
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)), 443),
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)), 443),
    ];
    let err = validate_resolved_addrs("rebind.example", &mixed, SsrfPolicy::BlockNonGlobal)
        .expect_err("mixed public+metadata DNS answer must be rejected");
    assert!(matches!(err, HttpError::SsrfBlocked { .. }));
}

#[test]
fn url_parser_redirect_resolver_and_header_validators_reject_hostile_inputs() {
    assert!(matches!(
        parse_url("file:///etc/passwd", MAX_URL_BYTES as usize),
        Err(HttpError::SchemeBlocked(_))
    ));
    assert!(matches!(
        parse_url("https://user:pass@example.com/", MAX_URL_BYTES as usize),
        Err(HttpError::InvalidUrl(_))
    ));
    assert!(matches!(
        parse_url(
            "https://example.com/\r\nInjected: 1",
            MAX_URL_BYTES as usize
        ),
        Err(HttpError::InvalidUrl(_))
    ));
    // Non-IPv6 hosts inside `[...]` and stray brackets must be rejected.
    assert!(matches!(
        parse_url("https://[example.com]/path", MAX_URL_BYTES as usize),
        Err(HttpError::InvalidUrl(_))
    ));
    assert!(matches!(
        parse_url("https://[127.0.0.1]/path", MAX_URL_BYTES as usize),
        Err(HttpError::InvalidUrl(_))
    ));
    assert!(matches!(
        parse_url("https://[]/path", MAX_URL_BYTES as usize),
        Err(HttpError::InvalidUrl(_))
    ));
    assert!(matches!(
        parse_url("https://ex]ample.com/path", MAX_URL_BYTES as usize),
        Err(HttpError::InvalidUrl(_))
    ));
    assert!(parse_url("https://[::1]:8443/ok", MAX_URL_BYTES as usize).is_ok());
    assert!(matches!(
        validate_scheme(false, SchemePolicy::HttpsOnly),
        Err(HttpError::SchemeBlocked(_))
    ));

    let base = parse_url("https://example.com/a/b?x=1", MAX_URL_BYTES as usize).expect("base");
    let rel = resolve_redirect(&base, "c.png", MAX_URL_BYTES as usize).expect("rel");
    assert_eq!(rel.to_url_string(), "https://example.com/a/c.png");
    assert!(base.same_origin(&rel));

    // Fragment-only Location preserves base.path_and_query.
    let frag = resolve_redirect(&base, "#section-2", MAX_URL_BYTES as usize).expect("frag");
    assert_eq!(frag.to_url_string(), "https://example.com/a/b?x=1");
    assert_eq!(frag.path_and_query, "/a/b?x=1");

    let other = resolve_redirect(&base, "https://cdn.other.org/c.png", MAX_URL_BYTES as usize)
        .expect("other");
    assert!(!base.same_origin(&other));

    assert!(matches!(
        resolve_redirect(&base, "file:///etc/shadow", MAX_URL_BYTES as usize),
        Err(HttpError::SchemeBlocked(_))
    ));
    assert!(matches!(
        resolve_redirect(&base, "nv://pair?host=127.0.0.1", MAX_URL_BYTES as usize),
        Err(HttpError::SchemeBlocked(_))
    ));

    assert!(validate_header_name("X-Custom-Header").is_ok());
    assert!(validate_header_name("Bad Header").is_err());
    assert!(validate_header_name("X-A\r\nB").is_err());
    assert!(validate_header_value("ok value").is_ok());
    assert!(validate_header_value("bad\r\nEvil: 1").is_err());
    for name in ["Authorization", "cookie", "If-Match", "IF-NONE-MATCH"] {
        assert!(lists_header(&ORIGIN_BOUND_HEADERS, name));
    }
    assert!(!lists_header(&ORIGIN_BOUND_HEADERS, "X-Trace-Id"));
}

#[test]
fn parse_url_classifies_relative_paths_with_colons_as_invalid_url_not_scheme_blocked() {
    for rel in ["/foo:bar", "?a:b", "#a:b", "a/b:c", "//a.test:443/x"] {
        assert!(
            matches!(
                parse_url(rel, MAX_URL_BYTES as usize),
                Err(HttpError::InvalidUrl(_))
            ),
            "expected InvalidUrl for relative input '{rel}', got {:?}",
            parse_url(rel, MAX_URL_BYTES as usize),
        );
    }
    for blocked in ["file:///etc/passwd", "javascript:void(0)", "data:,a", "ftp://a.test/"] {
        assert!(
            matches!(
                parse_url(blocked, MAX_URL_BYTES as usize),
                Err(HttpError::SchemeBlocked(_))
            ),
            "expected SchemeBlocked for '{blocked}'",
        );
    }
}
