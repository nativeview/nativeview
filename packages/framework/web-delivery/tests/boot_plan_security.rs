//! Security regressions for `WebBootPlan` script JSON escaping and early-start URL validation.

use nativeview_web_delivery::boot_plan::{EarlyFetchSpec, EarlySyncSpec, SpeculationPolicy, WebBootPlan};
use nativeview_web_delivery::manifest::{AssetManifest, AssetRecord, JsFallbackAssets};

#[test]
fn early_start_rejects_backslash_protocol_relative_and_control_char_urls() {
    let mut plan = WebBootPlan::new("/");
    for bad in [
        "/\\evil.example/rpc",
        "\\evil.example/rpc",
        "\\\\evil.example/rpc",
        "/rpc/foo\\bar",
        "https://api.example.com\\evil",
        "//evil.example/rpc",
        "\r\n/rpc/a",
        "/rpc/a\r\n",
        "\t/rpc/a",
        "/rpc/a\x00",
        "/rpc/a\u{0085}",
    ] {
        plan.add_early_fetch(EarlyFetchSpec::get(bad));
    }
    assert_eq!(plan.early_start_script_tag(), None);
}

#[test]
fn script_json_escapes_unicode_line_and_paragraph_separators() {
    // 1. Early-start JSON payload
    let early_plan = WebBootPlan::new("/")
        .with_early_get_fetch("/rpc/x?q=a\u{2028}b\u{2029}c")
        .with_early_sync(
            EarlySyncSpec::ws("wss://sync.example.com/room")
                .with_protocols(["p\u{2028}1", "p\u{2029}2"]),
        );
    let early_tag = early_plan.early_start_script_tag().expect("early tag");
    assert!(!early_tag.contains('\u{2028}'), "raw U+2028 leaked: {early_tag}");
    assert!(!early_tag.contains('\u{2029}'), "raw U+2029 leaked: {early_tag}");
    assert!(early_tag.contains(r"\u2028"), "{early_tag}");
    assert!(early_tag.contains(r"\u2029"), "{early_tag}");

    // 2. Speculation Rules JSON payload
    let spec = SpeculationPolicy::ModeratePrerender {
        exclude_paths: vec!["/a\u{2028}b\u{2029}c".to_owned()],
    };
    let spec_tag = spec.script_tag().expect("spec tag");
    assert!(!spec_tag.contains('\u{2028}'), "raw U+2028 leaked: {spec_tag}");
    assert!(!spec_tag.contains('\u{2029}'), "raw U+2029 leaked: {spec_tag}");
    assert!(spec_tag.contains(r"\u2028"), "{spec_tag}");
    assert!(spec_tag.contains(r"\u2029"), "{spec_tag}");

    // 3. Dual-engine WASM preload script JSON payload
    let rec = |path: &str| AssetRecord {
        path: path.to_owned(),
        hash: "112233445566".to_owned(),
        raw_bytes: 128,
        gz_bytes: None,
        br_bytes: None,
        integrity: None,
    };
    let mut manifest = AssetManifest::new(rec("assets/app.js"));
    manifest.wasm = Some(rec("assets/a\u{2028}b\u{2029}.wasm"));
    manifest.js_fallback = Some(JsFallbackAssets {
        shim: rec("assets/shim.js"),
        app: rec("assets/fallback.js"),
        shared: None,
        chunks: Default::default(),
    });
    let dual_tag = WebBootPlan::from_manifest(&manifest, "/")
        .dual_wasm_preload_script_tag()
        .expect("dual wasm preload tag");
    assert!(!dual_tag.contains('\u{2028}'), "raw U+2028 leaked: {dual_tag}");
    assert!(!dual_tag.contains('\u{2029}'), "raw U+2029 leaked: {dual_tag}");
    assert!(dual_tag.contains(r"\u2028"), "{dual_tag}");
    assert!(dual_tag.contains(r"\u2029"), "{dual_tag}");
}

#[test]
fn early_start_and_speculation_script_tags_forward_and_escape_optional_nonce() {
    let plan = WebBootPlan::new("/")
        .with_early_get_fetch("/rpc/ping?q=AQ")
        .with_speculation(SpeculationPolicy::ModeratePrefetch);

    let early = plan
        .early_start_script_tag_with_nonce(Some("n\"<1>"))
        .expect("early nonced");
    assert!(early.starts_with(r#"<script data-nv-early nonce="n&quot;&lt;1&gt;">"#), "{early}");

    let early_ctrl = plan
        .early_start_script_tag_with_nonce(Some("bad\r\nnonce"))
        .expect("early ctrl stripped");
    assert!(early_ctrl.starts_with("<script data-nv-early>"), "{early_ctrl}");

    let spec = plan
        .speculation_script_tag_with_nonce(Some("nonce-42"))
        .expect("spec nonced");
    assert!(
        spec.starts_with(r#"<script type="speculationrules" nonce="nonce-42">"#),
        "{spec}"
    );

    let spec_ctrl = plan
        .speculation_script_tag_with_nonce(Some("bad\nnonce"))
        .expect("spec ctrl stripped");
    assert!(spec_ctrl.starts_with(r#"<script type="speculationrules">"#), "{spec_ctrl}");
}

#[test]
fn boot_plan_favicon_rejects_unsafe_base_path_and_unsafe_hrefs() {
    for bad_base in ["//evil.example", "https://", "javascript:alert(1)", "https://user:pass@evil.example"] {
        let plan = WebBootPlan::new(bad_base).with_favicon("icon.png");
        assert_eq!(
            plan.resolved_favicon_href(),
            None,
            "unsafe base_path {bad_base:?} must not produce a resolved favicon"
        );
        assert!(
            !plan.head_link_entries().iter().any(|(_, _, tag)| tag.contains("rel=\"icon\"")),
            "unsafe base_path {bad_base:?} leaked favicon into head_link_entries"
        );
    }

    for bad_icon in [
        "javascript:alert(1)",
        "//evil.example/icon.ico",
        "data:image/svg+xml,<svg/>",
        "data:image/png;",
        "\u{00A0}/icon.png",
        "https://user:pass@evil.example/icon.png",
    ] {
        let plan = WebBootPlan::new("/").with_favicon(bad_icon);
        assert_eq!(plan.favicon, None, "with_favicon accepted {bad_icon:?}");
        assert_eq!(plan.resolved_favicon_href(), None);

        let mut direct = WebBootPlan::new("/");
        direct.favicon = Some(bad_icon.to_owned());
        assert_eq!(direct.resolved_favicon_href(), None, "direct favicon accepted {bad_icon:?}");
    }

    let ok = WebBootPlan::new("/docs").with_favicon("  favicon.svg  ");
    assert_eq!(ok.resolved_favicon_href().as_deref(), Some("/docs/favicon.svg"));
    let ok_data = WebBootPlan::new("/docs").with_favicon("data:image/png;base64,AAAA");
    assert_eq!(ok_data.resolved_favicon_href().as_deref(), Some("data:image/png;base64,AAAA"));
}

#[test]
fn font_preload_link_tag_trims_ascii_spaces() {
    use nativeview_web_delivery::font::FontPreload;

    let tag = FontPreload {
        href: "  /fonts/inter.woff2  ".to_owned(),
        mime: "  font/woff2  ".to_owned(),
    }
    .to_link_tag();
    assert_eq!(
        tag,
        r#"<link rel="preload" href="/fonts/inter.woff2" as="font" type="font/woff2" crossorigin fetchpriority="high">"#
    );
}
