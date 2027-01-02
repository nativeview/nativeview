//! Canonical URI router tests for `nativeview-companion`.

use nativeview_companion::{
    classify_uri_scheme, format_open_deep_link, format_open_route_deep_link, percent_decode_utf8,
    CompanionUri, UriError, UriSchemeKind,
};

#[test]
fn parses_nv_home_variants() {
    assert_eq!(classify_uri_scheme("nv://home"), UriSchemeKind::NvHome);
    assert_eq!(classify_uri_scheme("NV://HOME/"), UriSchemeKind::NvHome);
    assert_eq!(CompanionUri::parse("nv://home", false), Ok(CompanionUri::Home));
    assert_eq!(CompanionUri::parse("  NV://HOME/?from=sheet ", false), Ok(CompanionUri::Home));
    assert_eq!(CompanionUri::Home.to_deep_link(), "nv://home");
}

#[test]
fn parses_nv_open_and_universal_links_identically() {
    let raw_https = "https://nativeview.org/docs/modules/camera?tab=api#preview";
    let deep = format_open_deep_link("https://nativeview.org/docs/modules/camera?tab=api");
    assert!(deep.starts_with("nv://open?url=https%3A%2F%2Fnativeview.org%2Fdocs%2Fmodules%2Fcamera"));

    let from_https = CompanionUri::parse(raw_https, false).expect("https universal link");
    let from_nv_open = CompanionUri::parse(&deep, false).expect("nv://open");
    assert_eq!(from_https, from_nv_open);

    let target = match from_nv_open {
        CompanionUri::OpenUrl { target } => Some(target),
        _ => None,
    }
    .expect("expected OpenUrl");
    assert_eq!(target.canonical_origin, "https://nativeview.org");
    assert_eq!(target.route_path, "/docs/modules/camera?tab=api");
    assert!(target.is_https);
}

#[test]
fn parses_nv_pair_uri_with_cert_hash_and_dimensions() {
    let cert_hex = "a".repeat(64);
    let uri = format!(
        "nv://pair?host=192.168.1.42&quic=8091&wss=8092&token=tok_abc123&w=390&h=844&cert_hash={cert_hex}"
    );
    assert_eq!(classify_uri_scheme(&uri), UriSchemeKind::NvPair);
    let parsed = CompanionUri::parse(&uri, false).expect("nv://pair");
    let (raw_uri, p) = match &parsed {
        CompanionUri::Pair { raw_uri, parsed: p } => Some((raw_uri, p)),
        _ => None,
    }
    .expect("expected Pair");
    assert_eq!(raw_uri, &uri);
    assert_eq!(p.host, "192.168.1.42");
    assert_eq!(p.quic_port, Some(8091));
    assert_eq!(p.wss_port, Some(8092));
    assert_eq!(p.token, "tok_abc123");
    assert_eq!(p.width, Some(390));
    assert_eq!(p.height, Some(844));
    assert_eq!(p.cert_sha256, Some([0xaa; 32]));
    assert_eq!(parsed.to_deep_link(), uri);
}

#[test]
fn rejects_userinfo_and_non_https_and_malformed_uris() {
    // Rejects userinfo@ on direct HTTPS and encoded inside nv://open.
    assert!(matches!(
        CompanionUri::parse("https://alice:secret@nativeview.org/docs", false),
        Err(UriError::InvalidTargetUrl(_))
    ));
    assert!(matches!(
        CompanionUri::parse("nv://open?url=https%3A%2F%2Falice%40nativeview.org%2Fdocs", false),
        Err(UriError::InvalidTargetUrl(_))
    ));

    // Rejects plain http:// outside local dev mode.
    assert!(matches!(
        CompanionUri::parse("http://127.0.0.1:8080/docs", false),
        Err(UriError::InvalidTargetUrl(_))
    ));
    // Rejects non-loopback plain http:// even in local dev mode.
    assert!(matches!(
        CompanionUri::parse("http://example.com/docs", true),
        Err(UriError::InvalidTargetUrl(_))
    ));
    // Accepts loopback plain http:// in local dev mode.
    let local = CompanionUri::parse("http://127.0.0.1:8080/docs", true).expect("local dev http");
    assert!(matches!(local, CompanionUri::OpenUrl { target } if !target.is_https));

    // Rejects unsupported schemes, missing url param, and bad percent-encoding.
    assert!(matches!(
        CompanionUri::parse("file:///etc/passwd", true),
        Err(UriError::UnsupportedScheme(_))
    ));
    assert!(matches!(
        CompanionUri::parse("nv://unknown?x=1", true),
        Err(UriError::UnsupportedScheme(_))
    ));
    assert!(matches!(
        CompanionUri::parse("nv://open", false),
        Err(UriError::MissingUrlParam)
    ));
    assert!(matches!(
        CompanionUri::parse("nv://open?url=https%3A%2", false),
        Err(UriError::InvalidPercentEncoding(_))
    ));
    assert_eq!(
        percent_decode_utf8("%FF%FE"),
        Err(UriError::InvalidPercentEncoding(
            "decoded bytes are not valid UTF-8".to_owned()
        ))
    );
    assert_eq!(percent_decode_utf8("plain+text").as_deref(), Ok("plain+text"));
    assert_eq!(percent_decode_utf8("caf%C3%A9%20100%25").as_deref(), Ok("caf\u{e9} 100%"));
    assert_eq!(percent_decode_utf8("a%00b").as_deref(), Ok("a\0b"));
    for (bad, expected) in [
        ("%", "truncated `%` escape sequence"),
        ("x%2", "truncated `%` escape sequence"),
        ("%G0", "non-hex high nibble in `%XX`"),
        ("%0G", "non-hex low nibble in `%XX`"),
    ] {
        assert_eq!(
            percent_decode_utf8(bad),
            Err(UriError::InvalidPercentEncoding(expected.to_owned())),
            "expected exact InvalidPercentEncoding message for {bad:?}"
        );
    }

    // Rejects nv://pair missing ports or containing userinfo.
    assert!(matches!(
        CompanionUri::parse("nv://pair?host=127.0.0.1", false),
        Err(UriError::InvalidPairUri(_))
    ));
    assert!(matches!(
        CompanionUri::parse("nv://pair?host=user@127.0.0.1&quic=8091", false),
        Err(UriError::InvalidPairUri(_))
    ));
}

#[test]
fn multibyte_utf8_inputs_never_panic_on_prefix_classification() {
    for sample in [
        "日本語",
        "aaaaé",
        "🎉🎉",
        "🎉🎉🎉🎉",
        "aaaaé://nativeview.org",
        "htté://example.com",
        "nv:/日本語",
    ] {
        assert_eq!(classify_uri_scheme(sample), UriSchemeKind::Unknown);
        assert!(matches!(
            CompanionUri::parse(sample, true),
            Err(UriError::UnsupportedScheme(_))
        ));
    }
    assert_eq!(classify_uri_scheme("https://日本語"), UriSchemeKind::Https);
    assert_eq!(classify_uri_scheme("NV://HOME"), UriSchemeKind::NvHome);
}

#[test]
fn rejects_control_chars_question_and_backslash_in_nv_pair() {
    for bad in [
        "nv://pair?host=127.0.0.1\r\n&quic=8091&token=abc",
        "nv://pair?host=127.0.0.1\0&quic=8091&token=abc",
        "nv://pair?host=127.0.0.1\t&quic=8091&token=abc",
        "nv://pair?host=127.0.0.1?evil&quic=8091&token=abc",
        "nv://pair?host=127.0.0.1\\evil&quic=8091&token=abc",
        "nv://pair?host=127.0.0.1&quic=8091&token=abc\ndef",
    ] {
        assert!(
            matches!(CompanionUri::parse(bad, true), Err(UriError::InvalidPairUri(_))),
            "expected InvalidPairUri for {bad:?}"
        );
    }
}

#[test]
fn parses_nv_open_route_deep_links_and_rejects_traversal() {
    let deep = format_open_route_deep_link("/docs/modules/camera#install");
    assert_eq!(deep, "nv://open?route=%2Fdocs%2Fmodules%2Fcamera%23install");
    let parsed = CompanionUri::parse(&deep, false).expect("nv://open?route=");
    assert_eq!(
        parsed,
        CompanionUri::OpenRoute {
            route: "/docs/modules/camera#install".to_owned(),
        }
    );
    assert_eq!(parsed.to_deep_link(), deep);

    let unprefixed = CompanionUri::parse("nv://open?route=workbench/button", false)
        .expect("leading slash normalized");
    assert_eq!(
        unprefixed,
        CompanionUri::OpenRoute {
            route: "/workbench/button".to_owned(),
        }
    );

    for bad in [
        "nv://open?route=",
        "nv://open?route=%2F%2Fevil.example%2Fpwn",
        "nv://open?route=https%3A%2F%2Fevil.example%2F",
        "nv://open?route=%2Fdocs%2F..%2Fsecret",
        "nv://open?route=%2Fdocs%5Csecret",
    ] {
        assert!(
            matches!(CompanionUri::parse(bad, true), Err(UriError::InvalidRouteParam(_))),
            "expected InvalidRouteParam for {bad:?}"
        );
    }
}
