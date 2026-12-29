use std::collections::BTreeMap;

use nativeview_web_delivery::boot_plan::{SpeculationPolicy, WebBootPlan};
use nativeview_web_delivery::manifest::{AssetRecord, JsFallbackAssets};

use super::*;

#[test]
fn link_idempotency_checks_rel_and_href_pairs_case_insensitively() {
    let plan = WebBootPlan::new("./")
        .with_preconnect_url("https://api.example.com", None)
        .with_preconnect_url("https://cdn.example.com", None)
        .with_speculation(SpeculationPolicy::Disabled);

    let html = r#"<!doctype html>
<html>
<head>
  <link rel="dns-prefetch" href="https://api.example.com">
  <link rel="canonical" href="https://api.example.com">
  <link href="https://cdn.example.com" rel="dns-prefetch PRECONNECT">
</head>
<body></body>
</html>
"#;

    let once = rewrite_standalone_html_with_plan(html, "app", &plan);
    assert!(
        once.contains(r#"<link rel="preconnect" href="https://api.example.com" crossorigin>"#),
        "preconnect for api.example.com was wrongly suppressed: {once}"
    );
    assert_eq!(
        once.matches("https://cdn.example.com").count(),
        1,
        "existing multi-token PRECONNECT for cdn.example.com should not be duplicated: {once}"
    );

    let twice = rewrite_standalone_html_with_plan(&once, "app", &plan);
    assert_eq!(twice, once);
}

#[test]
fn early_start_script_is_injected_idempotently_and_omitted_when_empty() {
    let html = "<!doctype html><html><head><title>App</title></head><body></body></html>";
    let empty = WebBootPlan::new("./").with_speculation(SpeculationPolicy::Disabled);
    let untouched = rewrite_standalone_html_with_plan(html, "app", &empty);
    assert!(!untouched.contains("data-nv-early"));

    let plan = WebBootPlan::new("./")
        .with_early_rpc_query("https://api.example.com", "/rpc", "demo.v1.Items/List", "GCo")
        .with_speculation(SpeculationPolicy::Disabled);
    let once = rewrite_standalone_html_with_plan(html, "app", &plan);
    assert_eq!(once.matches("<script data-nv-early>").count(), 1);
    assert!(once.contains(r#"<link rel="preconnect" href="https://api.example.com" crossorigin>"#));
    assert!(!once.contains("speculationrules"));

    let twice = rewrite_standalone_html_with_plan(&once, "app", &plan);
    assert_eq!(twice, once);
}

#[test]
fn favicon_link_is_injected_idempotently_with_mime_type() {
    let html = "<!doctype html><html><head><title>App</title></head><body></body></html>";
    let plan = WebBootPlan::new("/")
        .with_favicon("assets/favicon.svg")
        .with_speculation(SpeculationPolicy::Disabled);
    let once = rewrite_standalone_html_with_plan(html, "app", &plan);
    assert!(once.contains(r#"<link rel="icon" type="image/svg+xml" href="/assets/favicon.svg">"#));
    let twice = rewrite_standalone_html_with_plan(&once, "app", &plan);
    assert_eq!(twice, once);
}

#[test]
fn emit_js_fallback_boot_module_supports_dual_and_js_only_modes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let fb = JsFallbackAssets {
        shim: AssetRecord {
            path: "assets/shim.111111111111.js".to_owned(),
            hash: "111111111111".to_owned(),
            raw_bytes: 100,
            gz_bytes: None,
            br_bytes: None,
            integrity: Some("sha384-shimDigest".to_owned()),
        },
        app: AssetRecord {
            path: "assets/demo.fallback.222222222222.js".to_owned(),
            hash: "222222222222".to_owned(),
            raw_bytes: 200,
            gz_bytes: None,
            br_bytes: None,
            integrity: Some("sha384-appDigest".to_owned()),
        },
        shared: None,
        chunks: BTreeMap::new(),
    };

    let dual = emit_js_fallback_boot_module(
        dir.path(),
        "assets",
        "demo",
        Some("./demo.abcdef123456.js"),
        &fb,
        true,
        true,
    )
    .expect("emit dual boot");
    assert!(dual.path.starts_with("assets/demo.boot."));
    assert!(dual.path.ends_with(".js"));
    assert!(dual.br_bytes.is_some());
    let dual_js = std::fs::read_to_string(dir.path().join(&dual.path)).expect("read dual boot");
    assert!(dual_js.contains("typeof WebAssembly===\"object\""), "{dual_js}");
    assert!(dual_js.contains("import(\"./demo.abcdef123456.js\")"), "{dual_js}");
    assert!(
        dual_js.contains("l(\"./shim.111111111111.js\",\"sha384-shimDigest\")"),
        "{dual_js}"
    );
    assert!(
        dual_js.contains("l(\"./demo.fallback.222222222222.js\",\"sha384-appDigest\")"),
        "{dual_js}"
    );
    assert!(dual_js.contains("globalThis.__rt.initWbg()"), "{dual_js}");

    let js_only = emit_js_fallback_boot_module(
        dir.path(),
        "assets",
        "demo",
        None,
        &fb,
        false,
        false,
    )
    .expect("emit js-only boot");
    let js_only_src =
        std::fs::read_to_string(dir.path().join(&js_only.path)).expect("read js-only boot");
    assert!(!js_only_src.contains("typeof WebAssembly"), "{js_only_src}");
    assert!(js_only_src.contains("globalThis.__rt.initWbg()"), "{js_only_src}");
}

#[test]
fn emit_js_fallback_boot_module_uses_esm_import_and_load_chunk_when_split() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut chunks = BTreeMap::new();
    chunks.insert(
        "lazy".to_owned(),
        AssetRecord {
            path: "assets/chunk_lazy.333333333333.js".to_owned(),
            hash: "333333333333".to_owned(),
            raw_bytes: 150,
            gz_bytes: None,
            br_bytes: None,
            integrity: Some("sha384-lazyDigest".to_owned()),
        },
    );
    let fb = JsFallbackAssets {
        shim: AssetRecord {
            path: "assets/shim.111111111111.js".to_owned(),
            hash: "111111111111".to_owned(),
            raw_bytes: 100,
            gz_bytes: None,
            br_bytes: None,
            integrity: Some("sha384-shimDigest".to_owned()),
        },
        app: AssetRecord {
            path: "assets/demo.fallback.222222222222.js".to_owned(),
            hash: "222222222222".to_owned(),
            raw_bytes: 200,
            gz_bytes: None,
            br_bytes: None,
            integrity: Some("sha384-appDigest".to_owned()),
        },
        shared: Some(AssetRecord {
            path: "assets/shared.444444444444.js".to_owned(),
            hash: "444444444444".to_owned(),
            raw_bytes: 80,
            gz_bytes: None,
            br_bytes: None,
            integrity: Some("sha384-sharedDigest".to_owned()),
        }),
        chunks,
    };
    let rec = emit_js_fallback_boot_module(
        dir.path(),
        "assets",
        "demo",
        Some("./demo.abcdef123456.js"),
        &fb,
        false,
        true,
    )
    .expect("emit split esm boot");
    let js = std::fs::read_to_string(dir.path().join(&rec.path)).expect("read boot");
    assert!(js.contains("await import(\"./demo.fallback.222222222222.js\")"), "{js}");
    assert!(js.contains("chunk_lazy.333333333333.js"), "{js}");
    assert!(js.contains("sha384-lazyDigest"), "{js}");
    assert!(js.contains("h.loadChunk"), "{js}");
    assert!(js.contains("globalThis.__rt.initWbg()"), "{js}");
    assert!(!js.contains("document.createElement(\"script\")"), "{js}");
}
