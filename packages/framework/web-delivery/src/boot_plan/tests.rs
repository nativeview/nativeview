use super::*;
use crate::manifest::AssetRecord;

fn sample_manifest() -> AssetManifest {
    AssetManifest {
        chunks: vec![AssetRecord {
            path: "assets/chunk.77889900aabb.js".to_owned(),
            hash: "77889900aabb".to_owned(),
            raw_bytes: 512,
            gz_bytes: None,
            br_bytes: None,
            integrity: None,
        }],
        wasm: Some(AssetRecord {
            path: "assets/app.aabbccddeeff.wasm".to_owned(),
            hash: "aabbccddeeff".to_owned(),
            raw_bytes: 4096,
            gz_bytes: None,
            br_bytes: None,
            integrity: None,
        }),
        ..AssetManifest::new(AssetRecord {
            path: "assets/app.112233445566.js".to_owned(),
            hash: "112233445566".to_owned(),
            raw_bytes: 1024,
            gz_bytes: None,
            br_bytes: None,
            integrity: None,
        })
    }
}

#[test]
fn preconnect_origin_normalizes_schemes_ports_ipv6_same_origin_and_rejects_bad_urls() {
    assert_eq!(
        PreconnectOrigin::from_url("wss://API.Example.COM:443/ws?token=1", None),
        Some(PreconnectOrigin {
            origin: "https://api.example.com".to_owned(),
            crossorigin: true,
        })
    );
    assert_eq!(
        PreconnectOrigin::from_url("ws://localhost:8080/ws", None),
        Some(PreconnectOrigin {
            origin: "http://localhost:8080".to_owned(),
            crossorigin: true,
        })
    );
    assert_eq!(
        PreconnectOrigin::from_url("http://example.com:80/api", None),
        Some(PreconnectOrigin {
            origin: "http://example.com".to_owned(),
            crossorigin: true,
        })
    );
    assert_eq!(
        PreconnectOrigin::from_url("https://[::1]:8443/rpc", None),
        Some(PreconnectOrigin {
            origin: "https://[::1]:8443".to_owned(),
            crossorigin: true,
        })
    );
    assert_eq!(
        PreconnectOrigin::from_url(
            "wss://app.example.com:443/sync",
            Some("https://app.example.com/")
        ),
        None
    );
    for bad in [
        "",
        "/rpc/users",
        "./api",
        "api.example.com",
        "ftp://files.example.com",
        "javascript:alert(1)",
        "https://user:pass@api.example.com",
        "https://api.example.com\r\nX-Evil: 1",
        "https://api.example.com:0",
        "https://api.example.com:99999",
        "https://api.example.com:abc",
        "https://bad host.com",
    ] {
        assert_eq!(
            PreconnectOrigin::from_url(bad, None),
            None,
            "expected None for {bad:?}"
        );
    }
}

#[test]
fn boot_plan_deduplicates_preconnect_and_orders_link_header_and_head_html() {
    let manifest = sample_manifest();
    let plan = WebBootPlan::from_manifest(&manifest, "/")
        .with_preconnect_url("wss://api.example.com:443/ws", None)
        .with_preconnect_url("https://api.example.com/v1", None)
        .with_preconnect_url("http://cdn.example.com:8080/assets", None);

    assert_eq!(plan.preconnect_origins.len(), 2);

    let link = plan.early_hints_link_header();
    assert_eq!(
        link,
        "<https://api.example.com>; rel=preconnect; crossorigin, \
         <http://cdn.example.com:8080>; rel=preconnect; crossorigin, \
         </assets/app.112233445566.js>; rel=modulepreload; crossorigin, \
         </assets/chunk.77889900aabb.js>; rel=modulepreload; crossorigin, \
         </assets/app.aabbccddeeff.wasm>; rel=preload; as=fetch; crossorigin"
    );

    let head = plan.head_html();
    let lines: Vec<&str> = head.lines().collect();
    assert_eq!(
        lines[0],
        "<link rel=\"preconnect\" href=\"https://api.example.com\" crossorigin>"
    );
    assert_eq!(
        lines[1],
        "<link rel=\"preconnect\" href=\"http://cdn.example.com:8080\" crossorigin>"
    );
    assert!(lines[2].starts_with("<link rel=\"modulepreload\" href=\"/assets/app.112233445566.js\""));
    assert!(lines[3].starts_with("<link rel=\"modulepreload\" href=\"/assets/chunk.77889900aabb.js\""));
    assert!(lines[4].starts_with("<link rel=\"preload\" href=\"/assets/app.aabbccddeeff.wasm\" as=\"fetch\""));
    assert_eq!(
        lines[5],
        r#"<script type="speculationrules">{"prefetch":[{"where":{"and":[{"href_matches":"/*"},{"not":{"href_matches":"/rpc/*"}},{"not":{"selector_matches":"[data-nv-hard-nav], [data-nv-hard-nav=\"true\"], [download], [rel~=nofollow]"}}]},"eagerness":"moderate"}]}</script>"#
    );
    assert!(!head.contains("data-nv-early"));
}

#[test]
fn speculation_policy_escapes_script_breakout_and_supports_prerender_and_disabled() {
    assert_eq!(SpeculationPolicy::Disabled.script_tag(), None);

    let prerender = SpeculationPolicy::ModeratePrerender {
        exclude_paths: vec![
            "/logout".to_owned(),
            "/evil</script><script>alert(1)</script>".to_owned(),
            "/bad\r\npath".to_owned(),
        ],
    };
    let tag = prerender.script_tag().expect("prerender tag");
    assert!(tag.starts_with("<script type=\"speculationrules\">"));
    assert!(tag.ends_with("</script>"));
    assert!(!tag.contains("</script><script>"), "script breakout leaked: {tag}");
    assert!(tag.contains("\\u003c/script\\u003e"));
    assert!(!tag.contains("bad\r\npath"));
    assert!(tag.contains("\"/logout\""));

    let inner = tag
        .strip_prefix("<script type=\"speculationrules\">")
        .unwrap()
        .strip_suffix("</script>")
        .unwrap();
    let parsed: serde_json::Value = serde_json::from_str(inner).expect("valid json");
    assert!(parsed["prerender"].is_array());
}

#[test]
fn ipv6_validation_canonicalization_and_head_link_tag_validation() {
    assert_eq!(
        PreconnectOrigin::from_url("https://[0:0:0:0:0:0:0:1]:443/api", None),
        Some(PreconnectOrigin {
            origin: "https://[::1]".to_owned(),
            crossorigin: true,
        })
    );
    let plan = WebBootPlan::new("/")
        .with_preconnect_url("https://[0:0:0:0:0:0:0:1]/a", None)
        .with_preconnect_url("https://[::1]/b", None);
    assert_eq!(plan.preconnect_origins.len(), 1);
    assert_eq!(plan.preconnect_origins[0].origin, "https://[::1]");

    for bad in [
        "https://[:::]/",
        "https://[::1::2]/",
        "https://[]/",
        "https://[gggg]/",
    ] {
        assert_eq!(
            PreconnectOrigin::from_url(bad, None),
            None,
            "expected None for {bad:?}"
        );
    }

    let mut raw_plan = WebBootPlan::new("/");
    for bad_origin in [
        "javascript:alert(1)",
        "ftp://files.example.com",
        "https://evil.example.com\r\nX-Bad: 1",
        "https://[:::]/",
    ] {
        let direct = PreconnectOrigin {
            origin: bad_origin.to_owned(),
            crossorigin: true,
        };
        assert_eq!(
            direct.head_link_tag(),
            None,
            "expected None for {bad_origin:?}"
        );
        raw_plan.preconnect_origins.push(direct);
    }
    let deserialized: PreconnectOrigin =
        serde_json::from_str(r#"{"origin":"javascript:alert(1)","crossorigin":false}"#)
            .expect("deserialize");
    assert_eq!(deserialized.head_link_tag(), None);
    raw_plan.preconnect_origins.push(deserialized);
    assert!(raw_plan.head_link_entries().is_empty());
}

#[test]
fn early_start_script_emits_fetches_sync_auto_preconnect_and_escapes_breakout() {
    // Omitted when empty.
    let empty = WebBootPlan::new("/");
    assert_eq!(empty.early_start_script_tag(), None);

    let plan = WebBootPlan::new("/")
        .with_early_rpc_query("https://api.example.com/", "/rpc", "demo.v1.Issues/List", "GCo")
        .with_early_get_fetch("/rpc/demo.v1.Me/Get?q=")
        .with_early_fetch(
            EarlyFetchSpec::post_b64("/rpc/demo.v1.Auth/Refresh", "AQID")
                .with_credentials(EarlyCredentials::Include),
        )
        .with_early_sync(
            EarlySyncSpec::ws("wss://sync.example.com:443/room/1")
                .with_webtransport_url("https://wt.example.com:8443/room/1")
                .with_protocols(["nv-sync-v1"]),
        );

    // Auto-preconnect derived from cross-origin fetch + sync URLs (relative URL skipped).
    let origins: Vec<&str> = plan
        .preconnect_origins
        .iter()
        .map(|o| o.origin.as_str())
        .collect();
    assert_eq!(
        origins,
        vec![
            "https://api.example.com",
            "https://wt.example.com:8443",
            "https://sync.example.com",
        ]
    );

    let tag = plan.early_start_script_tag().expect("early start tag");
    assert!(tag.starts_with("<script data-nv-early>"));
    assert!(tag.ends_with(");</script>"));
    assert!(tag.contains("window.__nvEarly"));
    assert!(tag.contains("https://api.example.com/rpc/demo.v1.Issues/List?q=GCo"));
    assert!(tag.contains("/rpc/demo.v1.Me/Get?q="));
    assert!(tag.contains("AQID"));
    assert!(tag.contains("https://wt.example.com:8443/room/1"));
    assert!(tag.contains("wss://sync.example.com:443/room/1"));
    assert!(tag.contains("nv-sync-v1"));

    // Script breakout escaping: `</script>` and `<!--` cannot break out of `<script>`.
    let evil = WebBootPlan::new("/")
        .with_early_get_fetch("/rpc/x?q=</script><script>alert(1)</script>")
        .with_early_sync(EarlySyncSpec::ws("wss://sync.example.com/<!--evil-->"));
    let evil_tag = evil.early_start_script_tag().expect("evil tag");
    assert!(!evil_tag.contains("</script><script>"));
    assert!(evil_tag.contains("\\u003c/script\\u003e"));
    assert!(evil_tag.contains("\\u003c!--evil--\\u003e"));
}

fn extract_early_json(tag: &str) -> serde_json::Value {
    let start = tag.rfind("})(").expect("IIFE invocation") + 3;
    let end = tag.rfind(");</script>").expect("script close");
    serde_json::from_str(&tag[start..end]).expect("valid early config json")
}

#[test]
fn early_start_validates_url_schemes_and_base64_bodies() {
    let mut plan = WebBootPlan::new("/");
    for bad_fetch in [
        "javascript:alert(1)",
        "JavaScript:void(0)",
        "data:text/plain,hello",
        "file:///etc/passwd",
        "ftp://files.example.com/a",
        "//evil.example.com/rpc/x",
        "http:evil.example.com",
        "https://bad host.com/rpc/x",
        "wss://sync.example.com/ws",
    ] {
        plan.add_early_fetch(EarlyFetchSpec::get(bad_fetch));
    }
    // Invalid base64 POST bodies are dropped cleanly.
    plan.add_early_fetch(EarlyFetchSpec::post_b64("/rpc/bad1", "not!valid!b64!"));
    plan.add_early_fetch(EarlyFetchSpec::post_b64("/rpc/bad2", "abc"));
    plan.add_early_fetch(EarlyFetchSpec::post_b64("/rpc/bad3", "A=B="));

    // Invalid sync schemes are rejected (http/ws for webtransport, http/https for ws).
    plan.set_early_sync(
        EarlySyncSpec::ws("https://not-a-ws.example.com/room")
            .with_webtransport_url("http://insecure-wt.example.com/room"),
    );
    assert_eq!(plan.early_start_script_tag(), None);

    // Valid fetch URLs (absolute http/https + relative paths) and valid sync schemes pass.
    let valid = WebBootPlan::new("/")
        .with_early_get_fetch("https://api.example.com/rpc/a")
        .with_early_get_fetch("http://localhost:8080/rpc/b")
        .with_early_get_fetch("/rpc/c?next=http://nested")
        .with_early_get_fetch("./rpc/d")
        .with_early_fetch(EarlyFetchSpec::post_b64("/rpc/e", "YQ=="))
        .with_early_fetch(EarlyFetchSpec::post_b64("/rpc/empty-post", ""))
        .with_early_sync(
            EarlySyncSpec::ws("ws://localhost:8080/room")
                .with_webtransport_url("https://wt.example.com:8443/room"),
        );

    let tag = valid.early_start_script_tag().expect("valid early tag");
    let cfg = extract_early_json(&tag);
    let fetches = cfg["f"].as_array().expect("fetches array");
    let urls: Vec<&str> = fetches.iter().map(|f| f["u"].as_str().unwrap()).collect();
    assert_eq!(
        urls,
        vec![
            "https://api.example.com/rpc/a",
            "http://localhost:8080/rpc/b",
            "/rpc/c?next=http://nested",
            "./rpc/d",
            "/rpc/e",
            "/rpc/empty-post",
        ]
    );
    assert_eq!(fetches[4]["b"], "YQ==");
    assert!(fetches[5].get("b").is_none(), "empty POST body omits wire b");
    assert_eq!(cfg["s"]["wt"], "https://wt.example.com:8443/room");
    assert_eq!(cfg["s"]["ws"], "ws://localhost:8080/room");
}

#[test]
fn sync_only_boot_config_omits_absent_fields_and_escapes_protocols() {
    let protocol = "</ScRiPt>\\\"é";
    let plan = WebBootPlan::new("/").with_early_sync(
        EarlySyncSpec::ws("wss://sync.example.com/room")
            .with_protocols(["", "  ", protocol, "nv-sync"]),
    );
    let tag = plan.early_start_script_tag().expect("sync-only tag");
    assert_eq!(
        extract_early_json(&tag),
        serde_json::json!({
            "s": {"ws": "wss://sync.example.com/room", "p": [protocol, "nv-sync"]}
        }),
    );
    assert_eq!(
        tag.as_bytes()
            .windows(8)
            .filter(|w| w.eq_ignore_ascii_case(b"</script"))
            .count(),
        1
    );
}

#[test]
fn early_start_cache_modes_deduplication_and_iife_hardening() {
    let plan = WebBootPlan::new("/")
        .with_early_get_fetch("/rpc/dup")
        .with_early_fetch(
            EarlyFetchSpec::get("/rpc/dup").with_cache_mode(EarlyCacheMode::Default),
        )
        .with_early_fetch(EarlyFetchSpec::post_b64("/rpc/dup", "AQID"))
        .with_early_fetch(
            EarlyFetchSpec::get("/rpc/cached").with_cache_mode(EarlyCacheMode::Default),
        )
        .with_early_sync(
            EarlySyncSpec::ws("wss://sync.example.com/room")
                .with_webtransport_url("https://wt.example.com/room"),
        );

    let tag = plan.early_start_script_tag().expect("early tag");
    let cfg = extract_early_json(&tag);
    let fetches = cfg["f"].as_array().expect("fetches array");
    // Duplicate (GET, /rpc/dup) collapsed; (POST, /rpc/dup) kept alongside GET.
    assert_eq!(fetches.len(), 3);
    assert_eq!(fetches[0]["m"], "GET");
    assert_eq!(fetches[0]["u"], "/rpc/dup");
    assert_eq!(fetches[0]["cm"], "no-cache");
    assert_eq!(fetches[1]["m"], "POST");
    assert_eq!(fetches[1]["u"], "/rpc/dup");
    assert_eq!(fetches[1]["cm"], "no-store");
    assert_eq!(fetches[1]["b"], "AQID");
    assert_eq!(fetches[2]["m"], "GET");
    assert_eq!(fetches[2]["u"], "/rpc/cached");
    assert_eq!(fetches[2]["cm"], "default");

    // IIFE hardening assertions:
    // - POST always sets content-type and stores cm + b on E.f[k]
    assert!(tag.contains(r#"if(m!=="GET"){h["content-type"]=a;"#));
    assert!(tag.contains("E.f[k]={p:p,ac:ac,t:t,c:c,a:a,cm:cm,b:d};"));
    // - Pre-existing E.f[k] is aborted/cleared before overwrite
    assert!(tag.contains(r#"prev.ac.abort("replaced")"#));
    // - WebTransport catches both ready and closed
    assert!(tag.contains("wt.ready.catch(function(){});wt.closed.catch(function(){});"));
    // - WS buffer cap, offered subprotocols (`p`), and early close/error timer cleanup
    assert!(tag.contains("var sp=Array.isArray(S.p)?S.p:[],ws=sp.length?new WebSocket(S.ws,sp):new WebSocket(S.ws);"));
    assert!(tag.contains("es={k:\"ws\",w:ws,q:q,p:sp,t:0}"));
    assert!(tag.contains("q.length<64&&qb+n<=4194304"));
    assert!(tag.contains("ws.onclose=clr;ws.onerror=clr;"));

    // Backwards-compatible JSON deserialization when `cache_mode` is omitted.
    let deser: EarlyFetchSpec = serde_json::from_str(
        r#"{"url":"/rpc/x","method":"Get","credentials":"SameOrigin","accept":"application/cbor","body_b64":null}"#,
    )
    .expect("deserialize without cache_mode");
    assert_eq!(deser.cache_mode, None);
    assert_eq!(deser.effective_cache_mode(), EarlyCacheMode::NoCache);
}

#[test]
fn hydration_modes_and_island_assets_emit_head_html_and_early_hints_with_dedup_and_sri() {
    let parent = sample_manifest();
    let island = IslandAssetSpec::new("examples/_islands/studio/dist/shell.abc123.js")
        .with_wasm("examples/_islands/studio/dist/shell.998877.wasm")
        .with_js_integrity("sha384-islandJs")
        .with_wasm_integrity("sha384-islandWasm");

    // 1. Full mode: preloads parent manifest + registered islands (deduplicating repeats).
    let full = WebBootPlan::from_manifest(&parent, "/nv")
        .with_preconnect_url("https://api.example.com/v1", None)
        .with_favicon("assets/favicon.svg")
        .with_island(island.clone())
        .with_island(island.clone());
    assert_eq!(full.hydration_mode, WebHydrationMode::Full);
    assert_eq!(full.islands.len(), 1);

    let full_head = full.head_html();
    assert!(full_head.contains("<link rel=\"preconnect\" href=\"https://api.example.com\" crossorigin>"));
    assert!(full_head.contains("<link rel=\"modulepreload\" href=\"/nv/assets/app.112233445566.js\">"));
    assert!(full_head.contains("<link rel=\"preload\" href=\"/nv/assets/app.aabbccddeeff.wasm\" as=\"fetch\" crossorigin>"));
    assert!(full_head.contains("<link rel=\"modulepreload\" href=\"/nv/examples/_islands/studio/dist/shell.abc123.js\" integrity=\"sha384-islandJs\" crossorigin=\"anonymous\">"));
    assert!(full_head.contains("<link rel=\"preload\" href=\"/nv/examples/_islands/studio/dist/shell.998877.wasm\" as=\"fetch\" integrity=\"sha384-islandWasm\" crossorigin>"));
    assert!(full_head.contains("<link rel=\"icon\" type=\"image/svg+xml\" href=\"/nv/assets/favicon.svg\">"));
    assert!(full_head.contains("<script type=\"speculationrules\">"));

    let full_link = full.early_hints_link_header();
    assert!(full_link.contains("</nv/assets/app.112233445566.js>; rel=modulepreload; crossorigin"));
    assert!(full_link.contains("</nv/examples/_islands/studio/dist/shell.abc123.js>; rel=modulepreload; crossorigin"));
    assert!(full_link.contains("</nv/examples/_islands/studio/dist/shell.998877.wasm>; rel=preload; as=fetch; crossorigin"));

    // 2. IslandsOnly mode: skips parent manifest, preloads ONLY registered islands.
    let islands_only = WebBootPlan::from_manifest(&parent, "/nv")
        .with_hydration_mode(WebHydrationMode::IslandsOnly)
        .with_island(island.clone())
        .with_favicon("/favicon.ico");
    let io_head = islands_only.head_html();
    assert!(!io_head.contains("app.112233445566.js"), "{io_head}");
    assert!(!io_head.contains("app.aabbccddeeff.wasm"), "{io_head}");
    assert!(io_head.contains("shell.abc123.js"), "{io_head}");
    assert!(io_head.contains("shell.998877.wasm"), "{io_head}");
    assert!(io_head.contains("<link rel=\"icon\" type=\"image/x-icon\" href=\"/favicon.ico\">"));
    assert!(io_head.contains("<script type=\"speculationrules\">"));

    let io_link = islands_only.early_hints_link_header();
    assert!(!io_link.contains("app.112233445566.js"), "{io_link}");
    assert_eq!(
        io_link,
        "</nv/examples/_islands/studio/dist/shell.abc123.js>; rel=modulepreload; crossorigin, \
         </nv/examples/_islands/studio/dist/shell.998877.wasm>; rel=preload; as=fetch; crossorigin"
    );

    // Convenience constructor `islands_only` + `with_island_manifest` keeps default speculation.
    let via_ctor = WebBootPlan::islands_only("/sub").with_island_manifest(&parent);
    assert_eq!(via_ctor.hydration_mode, WebHydrationMode::IslandsOnly);
    assert_eq!(via_ctor.speculation, SpeculationPolicy::ModeratePrefetch);
    assert!(via_ctor.head_html().contains("/sub/assets/app.112233445566.js"));
    assert!(via_ctor.head_html().contains("/sub/assets/app.aabbccddeeff.wasm"));

    // 3. Static mode: skips both parent manifest and islands, keeps preconnect + favicon + speculation.
    let static_doc = WebBootPlan::static_document("/nv")
        .with_preconnect_url("https://cdn.example.com", None)
        .with_favicon("assets/icon.png")
        .with_island(island);
    assert_eq!(static_doc.hydration_mode, WebHydrationMode::Static);
    assert_eq!(static_doc.speculation, SpeculationPolicy::ModeratePrefetch);
    let st_head = static_doc.head_html();
    assert!(st_head.contains("<link rel=\"preconnect\" href=\"https://cdn.example.com\" crossorigin>"));
    assert!(st_head.contains("<link rel=\"icon\" type=\"image/png\" href=\"/nv/assets/icon.png\">"));
    assert!(st_head.contains("<script type=\"speculationrules\">"));
    assert!(!st_head.contains("modulepreload"), "{st_head}");
    assert!(!st_head.contains("as=\"fetch\""), "{st_head}");
    assert_eq!(
        static_doc.early_hints_link_header(),
        "<https://cdn.example.com>; rel=preconnect; crossorigin"
    );
}

#[test]
fn adaptive_boot_policy_probe_size_nonce_and_constrained_tier_suppression() {
    let default_plan = WebBootPlan::new("/");
    assert_eq!(default_plan.adaptive_boot, AdaptiveBootPolicy::Enabled);
    let probe = default_plan
        .adaptive_boot_script_tag(None)
        .expect("default adaptive probe");
    assert!(probe.starts_with("<script data-nv-device-tier>"));
    assert!(probe.ends_with("</script>"));
    let probe_js_len = adaptive::ADAPTIVE_PROBE_PREFIX_JS.len()
        + adaptive::ADAPTIVE_SPEC_SUPPRESS_JS.len()
        + "}catch{}".len();
    assert!(
        probe_js_len < 600,
        "probe JS exceeded 600 B budget: {probe_js_len} B"
    );
    assert!(probe.contains("deviceTier"));
    assert!(probe.contains("nvTier"));
    assert!(probe.contains("speculationrules"));

    // CSP nonce is attached and HTML-escaped; control characters are rejected.
    let nonced = default_plan
        .adaptive_boot_script_tag(Some("abc\"<>123"))
        .expect("nonced probe");
    assert!(
        nonced.starts_with("<script data-nv-device-tier nonce=\"abc&quot;&lt;&gt;123\">"),
        "{nonced}"
    );
    let bad_nonce = default_plan
        .adaptive_boot_script_tag(Some("bad\r\nnonce"))
        .expect("bad nonce stripped");
    assert!(bad_nonce.starts_with("<script data-nv-device-tier>"));

    // Disabled emits nothing; Force emits deterministic tier script.
    let disabled = WebBootPlan::new("/").with_adaptive_boot(AdaptiveBootPolicy::Disabled);
    assert_eq!(disabled.adaptive_boot_script_tag(None), None);
    assert!(!disabled.head_html().contains("data-nv-device-tier"));

    let forced_high = WebBootPlan::new("/").with_adaptive_boot(AdaptiveBootPolicy::Force(DeviceTier::High));
    let forced_tag = forced_high.adaptive_boot_script_tag(Some("n1")).expect("forced");
    assert!(forced_tag.contains("nonce=\"n1\""));
    assert!(forced_tag.contains("\"high\""));
    assert!(!forced_tag.contains("speculationrules"));

    let forced_low = WebBootPlan::new("/").with_adaptive_boot(AdaptiveBootPolicy::Force(DeviceTier::Constrained));
    let forced_low_tag = forced_low.adaptive_boot_script_tag(None).expect("forced constrained");
    assert!(forced_low_tag.contains("\"constrained\""));
    assert!(forced_low_tag.contains("speculationrules"));

    // Server-side `for_device_tier(DeviceTier::Constrained)` disables speculation and skips
    // non-critical chunk & font preloads while keeping critical entry + wasm preloads.
    let mut manifest = sample_manifest();
    manifest.fonts.push(crate::font::FontAssetRecord {
        family: "Inter".to_owned(),
        weight: "400".to_owned(),
        style: "normal".to_owned(),
        display: crate::font::FontDisplay::Swap,
        mime: "font/woff2".to_owned(),
        format: "woff2".to_owned(),
        unicode_range: None,
        critical: true,
        delivery: crate::font::FontDelivery::External {
            asset: AssetRecord {
                path: "assets/inter.123456789abc.woff2".to_owned(),
                hash: "123456789abc".to_owned(),
                raw_bytes: 50_000,
                gz_bytes: None,
                br_bytes: None,
                integrity: None,
            },
        },
    });

    let constrained = WebBootPlan::from_manifest(&manifest, "/")
        .for_device_tier(DeviceTier::Constrained);
    assert_eq!(constrained.speculation, SpeculationPolicy::Disabled);
    assert_eq!(constrained.speculation_script_tag(), None);

    let head = constrained.head_html();
    assert!(head.contains("app.112233445566.js"), "critical entry missing: {head}");
    assert!(head.contains("app.aabbccddeeff.wasm"), "critical wasm missing: {head}");
    assert!(!head.contains("chunk.77889900aabb.js"), "non-critical chunk should be skipped: {head}");
    assert!(!head.contains("inter.123456789abc.woff2"), "non-critical font should be skipped: {head}");
    assert!(!head.contains("speculationrules"), "speculation should be disabled: {head}");
    assert!(head.contains("data-nv-device-tier"), "adaptive probe should still emit: {head}");

    let hints = constrained.early_hints_link_header();
    assert!(hints.contains("/assets/app.112233445566.js"), "{hints}");
    assert!(hints.contains("/assets/app.aabbccddeeff.wasm"), "{hints}");
    assert!(!hints.contains("chunk.77889900aabb.js"), "{hints}");
    assert!(!hints.contains("inter.123456789abc.woff2"), "{hints}");
}

#[test]
fn with_initial_chunks_preloads_only_route_mounted_chunks_and_emits_boot_script() {
    let mut manifest = sample_manifest();
    manifest.wasm_chunks.insert(
        "docs_progress".to_owned(),
        AssetRecord {
            path: "assets/chunk_docs_progress.111111111111.wasm".to_owned(),
            hash: "111111111111".to_owned(),
            raw_bytes: 20_000,
            gz_bytes: None,
            br_bytes: None,
            integrity: Some("sha384-progressDigest".to_owned()),
        },
    );
    manifest.wasm_chunks.insert(
        "docs_benchmarks".to_owned(),
        AssetRecord {
            path: "assets/chunk_docs_benchmarks.222222222222.wasm".to_owned(),
            hash: "222222222222".to_owned(),
            raw_bytes: 25_000,
            gz_bytes: None,
            br_bytes: None,
            integrity: Some("sha384-benchDigest".to_owned()),
        },
    );

    let plan = WebBootPlan::from_manifest(&manifest, "/")
        .with_initial_chunks(&["docs_progress", "docs_progress", "unknown_chunk"])
        .with_speculation(SpeculationPolicy::Disabled);

    let head = plan.head_html();
    assert!(
        head.contains(r#"<link rel="preload" href="/assets/chunk_docs_progress.111111111111.wasm" as="fetch" integrity="sha384-progressDigest" crossorigin>"#),
        "route-mounted chunk must be preloaded with SRI: {head}"
    );
    assert!(
        !head.contains("chunk_docs_benchmarks"),
        "unmounted chunk must NOT be preloaded: {head}"
    );
    assert!(
        head.contains(r#"<script data-nv-chunks>(document.__nvHost??={})._initialChunks=["docs_progress"];</script>"#),
        "route-mounted chunks script missing: {head}"
    );

    let hints = plan.early_hints_link_header();
    assert!(
        hints.contains("</assets/chunk_docs_progress.111111111111.wasm>; rel=preload; as=fetch; crossorigin"),
        "{hints}"
    );
    assert!(!hints.contains("chunk_docs_benchmarks"), "{hints}");

    // Static pages omit initial chunk preloads and scripts.
    let static_plan = WebBootPlan::from_manifest(&manifest, "/")
        .with_hydration_mode(WebHydrationMode::Static)
        .with_initial_chunks(&["docs_progress"]);
    assert_eq!(static_plan.initial_chunks_script_tag(), None);
    assert!(!static_plan.head_html().contains("chunk_docs_progress"));
}
