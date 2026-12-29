use std::fs;

use serde_json::Value;

use super::*;
use nativeview_web_delivery::boot_plan::PreconnectOrigin;
use nativeview_web_delivery::manifest::AssetRecord;

fn sample_manifest() -> AssetManifest {
    AssetManifest {
        wasm: Some(AssetRecord {
            path: "assets/app.aabbccddeeff.wasm".to_owned(),
            hash: "aabbccddeeff".to_owned(),
            raw_bytes: 4096,
            gz_bytes: Some(2048),
            br_bytes: Some(1600),
            integrity: None,
        }),
        ..AssetManifest::new(AssetRecord {
            path: "assets/app.112233445566.js".to_owned(),
            hash: "112233445566".to_owned(),
            raw_bytes: 1024,
            gz_bytes: Some(512),
            br_bytes: Some(400),
            integrity: None,
        })
    }
}

#[test]
fn cloudflare_and_netlify_emit_headers_with_immutable_dictionary_and_early_hints() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let manifest = sample_manifest();
    let opts = HostingConfigOptions::default();

    for adapter in [HostingAdapter::Cloudflare, HostingAdapter::Netlify] {
        let out = tmp.path().join(adapter.as_str());
        let outcome = emit_hosting_config(&out, &manifest, adapter, &opts).expect("emit");
        assert_eq!(outcome.written_files, vec![out.join("_headers")]);
        assert!(outcome.note.is_none());

        let headers = fs::read_to_string(out.join("_headers")).expect("read _headers");
        assert!(headers.contains("/assets/*\n  Cache-Control: public, max-age=31536000, immutable\n  Vary: Accept-Encoding, Available-Dictionary"));
        assert!(headers.contains("/assets/app.aabbccddeeff.wasm\n  Use-As-Dictionary: match=\"/assets/app.*.wasm\", id=\"aabbccddeeff\"\n\n"));
        assert_eq!(headers.matches("Vary:").count(), 1, "no duplicate Vary on .wasm:\n{headers}");
        assert!(headers.contains("/\n  Cache-Control: public, max-age=0, must-revalidate\n  Link: </assets/app.112233445566.js>; rel=modulepreload; crossorigin, </assets/app.aabbccddeeff.wasm>; rel=preload; as=fetch; crossorigin"));
        assert!(headers.contains("/index.html\n  Cache-Control: public, max-age=0, must-revalidate"));
    }
}

#[test]
fn vercel_and_headers_include_preconnect_origins_before_preloads() {
    let manifest = sample_manifest();
    let opts = HostingConfigOptions {
        preconnect_origins: vec![
            PreconnectOrigin::from_url("wss://api.example.com:443/ws", None).expect("origin"),
        ],
        ..HostingConfigOptions::default()
    };

    let expected_link = "<https://api.example.com>; rel=preconnect; crossorigin, \
        </assets/app.112233445566.js>; rel=modulepreload; crossorigin, \
        </assets/app.aabbccddeeff.wasm>; rel=preload; as=fetch; crossorigin";

    let headers = render_headers_file(&manifest, &opts);
    assert!(
        headers.contains(&format!("  Link: {expected_link}")),
        "expected preconnect in _headers:\n{headers}"
    );

    let vercel: Value =
        serde_json::from_str(&render_vercel_json(&manifest, &opts).expect("vercel"))
            .expect("json");
    let root_rule = &vercel["headers"].as_array().expect("arr")[2];
    assert_eq!(root_rule["headers"][1]["value"].as_str(), Some(expected_link));
}

#[test]
fn vercel_emits_equivalent_json_rules() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let manifest = sample_manifest();
    let opts = HostingConfigOptions::default();

    let outcome =
        emit_hosting_config(tmp.path(), &manifest, HostingAdapter::Vercel, &opts).expect("emit");
    assert_eq!(outcome.written_files, vec![tmp.path().join("vercel.json")]);
    assert!(outcome.note.is_none());

    let raw = fs::read_to_string(tmp.path().join("vercel.json")).expect("read vercel.json");
    let doc: Value = serde_json::from_str(&raw).expect("valid json");
    let rules = doc["headers"].as_array().expect("headers array");
    assert_eq!(rules.len(), 4);
    assert_eq!(rules[0]["source"].as_str(), Some("/assets/(.*)"));
    assert_eq!(rules[0]["headers"][0]["value"].as_str(), Some(IMMUTABLE_CACHE_CONTROL));
    assert_eq!(rules[1]["source"].as_str(), Some("/assets/app\\.aabbccddeeff\\.wasm"));
    assert_eq!(rules[1]["headers"].as_array().expect("wasm headers").len(), 1);
    assert_eq!(rules[1]["headers"][0]["key"].as_str(), Some("Use-As-Dictionary"));
    assert_eq!(
        rules[1]["headers"][0]["value"].as_str(),
        Some("match=\"/assets/app.*.wasm\", id=\"aabbccddeeff\"")
    );
    assert_eq!(rules[2]["source"].as_str(), Some("/"));
    assert_eq!(rules[2]["headers"][1]["key"].as_str(), Some("Link"));
    assert!(
        rules[2]["headers"][1]["value"]
            .as_str()
            .expect("link")
            .contains("rel=modulepreload; crossorigin")
    );
    assert_eq!(rules[3]["source"].as_str(), Some("/index\\.html"));
}

#[test]
fn empty_assets_subdir_emits_per_file_rules_and_normalizes_base_paths_and_escaping() {
    let mut manifest = sample_manifest();
    manifest.entry.path = "app.112233445566.js".to_owned();
    manifest.wasm.as_mut().expect("wasm").path = "app.aabbccddeeff.wasm".to_owned();

    let opts_empty = HostingConfigOptions {
        base_path: ".".to_owned(),
        assets_subdir: String::new(),
        html_routes: vec!["/".to_owned(), "/index.html".to_owned()],
        enable_dictionaries: true,
        preconnect_origins: Vec::new(),
        ..HostingConfigOptions::default()
    };
    let hdrs = render_headers_file(&manifest, &opts_empty);
    assert!(!hdrs.contains("/*"), "must not emit wildcard immutable rule:\n{hdrs}");
    assert!(!hdrs.contains("./"), "base_path '.' must normalize to '/':\n{hdrs}");
    assert!(hdrs.contains("/app.112233445566.js\n  Cache-Control: public, max-age=31536000, immutable\n  Vary: Accept-Encoding"));
    assert!(hdrs.contains("/app.aabbccddeeff.wasm\n  Cache-Control: public, max-age=31536000, immutable\n  Use-As-Dictionary: match=\"/app.*.wasm\", id=\"aabbccddeeff\"\n  Vary: Accept-Encoding, Available-Dictionary"));

    let vercel_empty: Value =
        serde_json::from_str(&render_vercel_json(&manifest, &opts_empty).expect("vercel"))
            .expect("json");
    let sources: Vec<&str> = vercel_empty["headers"]
        .as_array()
        .expect("arr")
        .iter()
        .filter_map(|r| r["source"].as_str())
        .collect();
    assert!(!sources.contains(&"/(.*)"), "must not emit catch-all immutable rule");
    assert!(sources.contains(&"/app\\.112233445566\\.js"));
    assert!(sources.contains(&"/app\\.aabbccddeeff\\.wasm"));

    // `base_path = "docs"` normalizes to `/docs` and metacharacters escape cleanly in vercel.json.
    let docs_manifest = sample_manifest();
    let docs_opts = HostingConfigOptions {
        base_path: "docs".to_owned(),
        assets_subdir: "assets".to_owned(),
        html_routes: vec!["/".to_owned(), "/a+b(1)?c:d{e}*f\\g.html".to_owned()],
        enable_dictionaries: true,
        preconnect_origins: Vec::new(),
        ..HostingConfigOptions::default()
    };
    let docs_hdrs = render_headers_file(&docs_manifest, &docs_opts);
    assert!(docs_hdrs.contains("/docs/assets/*\n"));
    assert!(docs_hdrs.contains("/docs/assets/app.aabbccddeeff.wasm\n  Use-As-Dictionary: match=\"/docs/assets/app.*.wasm\""));
    assert!(docs_hdrs.contains("/docs/\n  Cache-Control: public, max-age=0, must-revalidate"));

    let docs_vercel: Value =
        serde_json::from_str(&render_vercel_json(&docs_manifest, &docs_opts).expect("vercel"))
            .expect("json");
    let docs_sources: Vec<&str> = docs_vercel["headers"]
        .as_array()
        .expect("arr")
        .iter()
        .filter_map(|r| r["source"].as_str())
        .collect();
    assert!(docs_sources.contains(&"/docs/assets/(.*)"));
    assert!(docs_sources.contains(&"/docs/a\\+b\\(1\\)\\?c\\:d\\{e\\}\\*f\\\\g\\.html"));

    // CRLF injection payloads cannot break `_headers` or `vercel.json`.
    let evil_opts = HostingConfigOptions {
        base_path: "/ok\r\nX-Injected: 1".to_owned(),
        assets_subdir: "assets".to_owned(),
        html_routes: vec!["/\r\nX-Route: 1".to_owned()],
        enable_dictionaries: true,
        preconnect_origins: Vec::new(),
        ..HostingConfigOptions::default()
    };
    let safe_hdrs = render_headers_file(&docs_manifest, &evil_opts);
    assert!(!safe_hdrs.contains("X-Injected"));
    assert!(!safe_hdrs.contains("X-Route"));
    assert!(!safe_hdrs.contains('\r'));
    assert!(render_vercel_json(&docs_manifest, &evil_opts).is_err());
}

#[test]
fn static_adapter_writes_no_files_and_returns_informational_note() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let manifest = sample_manifest();
    let outcome = emit_hosting_config(
        tmp.path(),
        &manifest,
        HostingAdapter::Static,
        &HostingConfigOptions::default(),
    )
    .expect("static emit");
    assert!(outcome.written_files.is_empty());
    assert!(!tmp.path().join("_headers").exists());
    assert!(!tmp.path().join("vercel.json").exists());
    let note = outcome.note.expect("informational note");
    assert!(note.contains("immutable"));
    assert!(note.contains(".br"));
}

#[test]
fn hosting_emits_mutable_sw_cache_headers_and_manifest_content_type() {
    let manifest = sample_manifest();
    let opts = HostingConfigOptions {
        sw_path: Some("/sw.js".to_owned()),
        sw_scope: Some("/".to_owned()),
        manifest_path: Some("/manifest.webmanifest".to_owned()),
        ..HostingConfigOptions::default()
    };
    let headers = render_headers_file(&manifest, &opts);
    assert!(headers.contains("/sw.js\n  Cache-Control: no-cache, no-store, must-revalidate\n  Service-Worker-Allowed: /"));
    assert!(headers.contains("/manifest.webmanifest\n  Content-Type: application/manifest+json; charset=utf-8\n  Cache-Control: public, max-age=0, must-revalidate"));

    let vercel: Value =
        serde_json::from_str(&render_vercel_json(&manifest, &opts).expect("vercel"))
            .expect("json");
    let rules = vercel["headers"].as_array().expect("rules");
    let sw_rule = rules.iter().find(|r| r["source"].as_str() == Some("/sw\\.js")).expect("sw rule");
    assert_eq!(sw_rule["headers"][0]["value"].as_str(), Some(SW_MUTABLE_CACHE_CONTROL));
    assert_eq!(sw_rule["headers"][1]["key"].as_str(), Some("Service-Worker-Allowed"));
    let mf_rule = rules
        .iter()
        .find(|r| r["source"].as_str() == Some("/manifest\\.webmanifest"))
        .expect("manifest rule");
    assert_eq!(mf_rule["headers"][0]["value"].as_str(), Some(WEB_MANIFEST_CONTENT_TYPE));
}
