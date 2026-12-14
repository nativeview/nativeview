use std::collections::BTreeMap;

use super::*;
use crate::manifest::{ASSET_MANIFEST_SCHEMA_VERSION, AssetRecord};

fn sample_manifest() -> AssetManifest {
    AssetManifest {
        schema_version: ASSET_MANIFEST_SCHEMA_VERSION,
        entry: AssetRecord {
            path: "assets/app.112233445566.js".to_owned(),
            hash: "112233445566".to_owned(),
            raw_bytes: 1024,
            gz_bytes: None,
            br_bytes: None,
            integrity: None,
        },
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
        assets: BTreeMap::new(),
        dictionaries: Vec::new(),
        fonts: Vec::new(),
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
