//! Comprehensive unit & adversarial tests for MDN `Sec-CH-*` Client Hints parsing
//! (`nativeview_tables::client_hints` and `nativeview_tables::media` re-exports).

use nativeview_tables::client_hints::{
    ClientHintsSnapshot, DeviceTier, EffectiveConnectionType, SSR_ACCEPT_CH_HEADER,
    SSR_CRITICAL_CH_HEADER, SSR_VARY_HEADER,
};
use nativeview_tables::media::{
    ClientHintsSnapshot as MediaClientHintsSnapshot, MediaEnv,
    SSR_ACCEPT_CH_HEADER as MEDIA_ACCEPT_CH, SSR_CRITICAL_CH_HEADER as MEDIA_CRITICAL_CH,
    SSR_VARY_HEADER as MEDIA_VARY,
};

#[test]
fn header_constants_match_mdn_spec_and_reexport_from_media() {
    assert_eq!(SSR_ACCEPT_CH_HEADER, MEDIA_ACCEPT_CH);
    assert_eq!(SSR_CRITICAL_CH_HEADER, MEDIA_CRITICAL_CH);
    assert_eq!(SSR_VARY_HEADER, MEDIA_VARY);

    for token in [
        "Sec-CH-Prefers-Color-Scheme",
        "Sec-CH-Prefers-Reduced-Motion",
        "Sec-CH-Prefers-Reduced-Transparency",
        "Sec-CH-Viewport-Width",
        "Sec-CH-Viewport-Height",
        "Sec-CH-DPR",
        "Sec-CH-UA-Mobile",
        "Sec-CH-UA-Platform",
        "Save-Data",
        "ECT",
        "Device-Memory",
    ] {
        assert!(
            SSR_ACCEPT_CH_HEADER.contains(token),
            "Accept-CH missing {token}"
        );
    }
    assert!(!SSR_VARY_HEADER.contains("Downlink"));
    assert!(!SSR_VARY_HEADER.contains("RTT"));
    assert_eq!(
        SSR_CRITICAL_CH_HEADER,
        "Sec-CH-Prefers-Color-Scheme, Sec-CH-Viewport-Width"
    );
    assert_eq!(
        SSR_VARY_HEADER,
        "Sec-CH-Prefers-Color-Scheme, Sec-CH-Prefers-Reduced-Motion, Sec-CH-Viewport-Width, Sec-CH-UA-Mobile"
    );
}

#[test]
fn parses_full_desktop_rfc8941_headers_case_insensitively() {
    let headers = [
        ("Sec-CH-Prefers-Color-Scheme", "\"dark\""),
        ("sec-ch-prefers-reduced-motion", "\"reduce\""),
        ("SEC-CH-PREFERS-REDUCED-TRANSPARENCY", "\"reduce\""),
        ("Sec-CH-Viewport-Width", "1440"),
        ("Sec-CH-Viewport-Height", "900"),
        ("Sec-CH-DPR", "2"),
        ("Sec-CH-UA-Mobile", "?0"),
        ("Sec-CH-UA-Platform", "\"macOS\""),
        ("Save-Data", "on"),
    ];

    let snap = ClientHintsSnapshot::from_headers(headers);
    let media_reexport = MediaClientHintsSnapshot::from_headers(headers);
    assert_eq!(snap, media_reexport);

    assert_eq!(snap.media.width_pt, 1440.0);
    assert_eq!(snap.media.height_pt, 900.0);
    assert!(snap.media.dark_mode);
    assert!(snap.media.reduced_motion);
    assert!(!snap.media.coarse_pointer);
    assert_eq!(snap.dpr, Some(2.0));
    assert_eq!(snap.reduced_transparency, Some(true));
    assert_eq!(snap.mobile, Some(false));
    assert_eq!(snap.platform.as_deref(), Some("macOS"));
    assert!(snap.save_data);

    let media_env = MediaEnv::from_client_hints(headers);
    assert_eq!(media_env, snap.media);
}

#[test]
fn mobile_hint_falls_back_to_390x844_and_coarse_pointer_when_viewport_absent() {
    let headers = [
        ("Sec-CH-UA-Mobile", "?1"),
        ("Sec-CH-UA-Platform", "\"iOS\""),
        ("Sec-CH-Prefers-Color-Scheme", "\"light\""),
        ("Sec-CH-Prefers-Reduced-Motion", "\"no-preference\""),
        ("Sec-CH-Prefers-Reduced-Transparency", "\"no-preference\""),
    ];

    let snap = ClientHintsSnapshot::from_headers(headers);
    assert_eq!(snap.mobile, Some(true));
    assert!(snap.media.coarse_pointer);
    assert_eq!(snap.media.width_pt, 390.0);
    assert_eq!(snap.media.height_pt, 844.0);
    assert!(!snap.media.dark_mode);
    assert!(!snap.media.reduced_motion);
    assert_eq!(snap.reduced_transparency, Some(false));
    assert_eq!(snap.platform.as_deref(), Some("iOS"));
    assert!(!snap.save_data);
}

#[test]
fn mobile_hint_respects_explicit_viewport_dimensions_when_present() {
    let snap = ClientHintsSnapshot::from_headers([
        ("Sec-CH-UA-Mobile", "?1"),
        ("Sec-CH-Viewport-Width", "412"),
        ("Sec-CH-Viewport-Height", "915"),
        ("Sec-CH-DPR", "2.625"),
        ("Sec-CH-UA-Platform", "\"Android\""),
    ]);

    assert_eq!(snap.mobile, Some(true));
    assert!(snap.media.coarse_pointer);
    assert_eq!(snap.media.width_pt, 412.0);
    assert_eq!(snap.media.height_pt, 915.0);
    assert_eq!(snap.dpr, Some(2.625));
    assert_eq!(snap.platform.as_deref(), Some("Android"));
}

#[test]
fn mobile_hint_keeps_explicit_height_when_only_width_missing() {
    let snap = ClientHintsSnapshot::from_headers([
        ("Sec-CH-UA-Mobile", "?1"),
        ("Sec-CH-Viewport-Height", "740"),
    ]);

    assert_eq!(snap.media.width_pt, 390.0);
    assert_eq!(snap.media.height_pt, 740.0);
    assert!(snap.media.coarse_pointer);
}

#[test]
fn accepts_unquoted_tokens_and_rfc8941_escapes() {
    let snap = ClientHintsSnapshot::from_headers([
        ("Sec-CH-Prefers-Color-Scheme", "dark"),
        ("Sec-CH-Prefers-Reduced-Motion", "reduce"),
        ("Sec-CH-UA-Platform", "\"Windows \\\"11\\\"\""),
        ("Sec-CH-Viewport-Width", "\"1024.5\""),
    ]);

    assert!(snap.media.dark_mode);
    assert!(snap.media.reduced_motion);
    assert_eq!(snap.platform.as_deref(), Some("Windows \"11\""));
    assert_eq!(snap.media.width_pt, 1024.5);
}

#[test]
fn malformed_and_hostile_headers_never_panic_and_preserve_safe_defaults() {
    let huge = "x".repeat(10_000);
    let headers: [(&str, &str); 18] = [
        ("Sec-CH-Prefers-Color-Scheme", "\""),
        ("Sec-CH-Prefers-Color-Scheme", "\"dark"),
        ("Sec-CH-Prefers-Color-Scheme", "\"\\x\""),
        ("Sec-CH-Prefers-Color-Scheme", "rainbow"),
        ("Sec-CH-Prefers-Reduced-Motion", "fast"),
        ("Sec-CH-Prefers-Reduced-Transparency", ""),
        ("Sec-CH-Viewport-Width", "0"),
        ("Sec-CH-Viewport-Width", "-390"),
        ("Sec-CH-Viewport-Width", "NaN"),
        ("Sec-CH-Viewport-Width", "Infinity"),
        ("Sec-CH-Viewport-Width", "99999999"),
        ("Sec-CH-Viewport-Height", "not-a-number"),
        ("Sec-CH-DPR", "-2.0"),
        ("Sec-CH-DPR", "1000"),
        ("Sec-CH-UA-Mobile", "true"),
        ("Sec-CH-UA-Platform", &huge),
        ("Sec-CH-UA-Platform", "\"bad\x00ctl\""),
        ("Save-Data", "maybe"),
    ];

    let snap = ClientHintsSnapshot::from_headers(headers);
    assert_eq!(snap, ClientHintsSnapshot::default());
    assert_eq!(snap.device_tier(), DeviceTier::Standard);
}

#[test]
fn parses_network_and_device_memory_hints_and_classifies_device_tier() {
    assert_eq!(DeviceTier::default(), DeviceTier::Standard);
    for (tier, s) in [
        (DeviceTier::Constrained, "constrained"),
        (DeviceTier::Standard, "standard"),
        (DeviceTier::High, "high"),
    ] {
        assert_eq!(tier.as_str(), s);
        assert_eq!(DeviceTier::parse(s), Some(tier));
        assert_eq!(DeviceTier::parse(&s.to_ascii_uppercase()), Some(tier));
    }
    assert_eq!(DeviceTier::parse("ultra"), None);

    // High tier via ECT=4g + low RTT + >=4 GiB memory.
    let high = ClientHintsSnapshot::from_headers([
        ("ECT", "4g"),
        ("Downlink", "10"),
        ("RTT", "50"),
        ("Device-Memory", "8"),
    ]);
    assert_eq!(high.ect, Some(EffectiveConnectionType::FourG));
    assert_eq!(high.downlink_mbps, Some(10.0));
    assert_eq!(high.rtt_ms, Some(50));
    assert_eq!(high.device_memory_gb, Some(8.0));
    assert_eq!(high.device_tier(), DeviceTier::High);

    // High tier via Sec-CH-* prefixed variants without RTT (RTT None counts as <100).
    let high_prefixed = ClientHintsSnapshot::from_headers([
        ("Sec-CH-Downlink", "\"5.5\""),
        ("Sec-CH-Device-Memory", "4"),
    ]);
    assert_eq!(high_prefixed.downlink_mbps, Some(5.5));
    assert_eq!(high_prefixed.device_memory_gb, Some(4.0));
    assert_eq!(high_prefixed.device_tier(), DeviceTier::High);

    // Standard when RTT is 100..=250 (too high for High, not >250 for Constrained).
    let mid_rtt = ClientHintsSnapshot::from_headers([
        ("Sec-CH-ECT", "\"4g\""),
        ("Sec-CH-RTT", "150"),
        ("Sec-CH-Device-Memory", "8"),
    ]);
    assert_eq!(mid_rtt.device_tier(), DeviceTier::Standard);

    // Standard when memory is missing even on 4g.
    let no_mem = ClientHintsSnapshot::from_headers([("ECT", "4g"), ("RTT", "50")]);
    assert_eq!(no_mem.device_tier(), DeviceTier::Standard);

    // Constrained triggers: Save-Data, slow-2g/2g/3g, downlink < 2, rtt > 250, memory <= 2.
    for (label, headers) in [
        ("save-data overrides high", vec![("Save-Data", "on"), ("ECT", "4g"), ("Device-Memory", "8")]),
        ("slow-2g", vec![("ECT", "slow-2g")]),
        ("2g", vec![("Sec-CH-ECT", "\"2g\"")]),
        ("3g", vec![("ECT", "3g"), ("Device-Memory", "8")]),
        ("low downlink", vec![("Downlink", "1.5")]),
        ("zero downlink", vec![("Downlink", "0")]),
        ("high rtt", vec![("RTT", "251"), ("ECT", "4g"), ("Device-Memory", "8")]),
        ("low memory 2gb", vec![("Device-Memory", "2"), ("ECT", "4g")]),
        ("low memory 0.5gb", vec![("Sec-CH-Device-Memory", "0.5")]),
    ] {
        let snap = ClientHintsSnapshot::from_headers(headers);
        assert_eq!(
            snap.device_tier(),
            DeviceTier::Constrained,
            "expected Constrained for {label}"
        );
    }

    // Malformed network/memory hints are ignored safely.
    let bad = ClientHintsSnapshot::from_headers([
        ("ECT", "5g"),
        ("Sec-CH-ECT", "\"\""),
        ("Downlink", "-1.0"),
        ("Sec-CH-Downlink", "NaN"),
        ("Downlink", "999999"),
        ("RTT", "-50"),
        ("Sec-CH-RTT", "50.5"),
        ("RTT", "999999"),
        ("Device-Memory", "0"),
        ("Sec-CH-Device-Memory", "-4"),
        ("Device-Memory", "Infinity"),
        ("Device-Memory", "99999"),
    ]);
    assert_eq!(bad, ClientHintsSnapshot::default());
    assert_eq!(bad.device_tier(), DeviceTier::Standard);
}

#[test]
fn media_env_propagates_device_tier_from_client_hints() {
    assert_eq!(MediaEnv::default().device_tier, DeviceTier::Standard);

    let constrained = ClientHintsSnapshot::from_headers([("Save-Data", "on")]);
    assert_eq!(constrained.media.device_tier, DeviceTier::Constrained);
    assert_eq!(constrained.to_media_env().device_tier, DeviceTier::Constrained);

    let high = ClientHintsSnapshot::from_headers([
        ("ECT", "4g"),
        ("RTT", "40"),
        ("Device-Memory", "8"),
        ("Sec-CH-Prefers-Color-Scheme", "\"dark\""),
    ]);
    let env = high.to_media_env();
    assert_eq!(env.device_tier, DeviceTier::High);
    assert!(env.dark_mode);
    assert_eq!(
        MediaEnv::from_client_hints([("ECT", "4g"), ("RTT", "40"), ("Device-Memory", "8")]).device_tier,
        DeviceTier::High
    );

    // Mutating snapshot fields after construction is reflected by `to_media_env()`.
    let mut mutated = high;
    mutated.save_data = true;
    assert_eq!(mutated.to_media_env().device_tier, DeviceTier::Constrained);
}
