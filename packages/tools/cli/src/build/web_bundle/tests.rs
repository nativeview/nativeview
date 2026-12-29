use super::*;

#[test]
fn stages_well_known_associations_and_smart_app_banner() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let index_path = tmp.path().join("index.html");
    fs::write(
        &index_path,
        "<!doctype html>\n<html>\n<head>\n<title>Demo</title>\n</head>\n<body></body>\n</html>\n",
    )
    .expect("write index.html");

    let manifest = NvManifest::parse_toml(
        r#"
[app]
name = "Demo App"
id = "com.example.demo"

[apple]
team_id = "Y4P7CCCTTK"
app_store_id = "6740012345"
associated_domains = ["applinks:example.com"]

[apple.app_clip]
associated_domains = ["appclips:example.com"]

[android]
sha256_cert_fingerprints = ["aa:bb:cc:dd:ee:ff:00:11:22:33:44:55:66:77:88:99:aa:bb:cc:dd:ee:ff:00:11:22:33:44:55:66:77:88:99"]

[[android.app_links]]
host = "example.com"
"#,
    )
    .expect("valid manifest");
    let info = ManifestAppInfo::new("demo", "0.1.0", "demo");

    stage_web_associations(tmp.path(), "index.html", &manifest, &info)
        .expect("stage associations");

    // Verify .well-known/apple-app-site-association
    let aasa_raw = fs::read_to_string(tmp.path().join(".well-known/apple-app-site-association"))
        .expect("read aasa");
    let aasa: serde_json::Value = serde_json::from_str(&aasa_raw).expect("valid aasa json");
    assert_eq!(
        aasa["applinks"]["details"][0]["appIDs"][0].as_str(),
        Some("Y4P7CCCTTK.com.example.demo")
    );
    assert_eq!(
        aasa["appclips"]["apps"][0].as_str(),
        Some("Y4P7CCCTTK.com.example.demo.Clip")
    );

    // Verify .well-known/assetlinks.json
    let al_raw = fs::read_to_string(tmp.path().join(".well-known/assetlinks.json"))
        .expect("read assetlinks");
    let al: serde_json::Value = serde_json::from_str(&al_raw).expect("valid assetlinks json");
    assert_eq!(
        al[0]["relation"][0].as_str(),
        Some("delegate_permission/common.handle_all_urls")
    );
    assert_eq!(al[0]["target"]["namespace"].as_str(), Some("android_app"));
    assert_eq!(al[0]["target"]["package_name"].as_str(), Some("com.example.demo"));
    assert_eq!(
        al[0]["target"]["sha256_cert_fingerprints"][0].as_str(),
        Some("AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99")
    );

    // Verify Smart App Banner injected into index.html
    let html = fs::read_to_string(&index_path).expect("read index.html");
    let expected_meta = "<meta name=\"apple-itunes-app\" content=\"app-id=6740012345, app-clip-bundle-id=com.example.demo.Clip, app-clip-display=card\">";
    assert!(html.contains(expected_meta), "missing banner meta in:\n{html}");
    assert!(html.find(expected_meta).expect("banner") < html.find("</head>").expect("head"));

    // Verify idempotency on re-staging
    stage_web_associations(tmp.path(), "index.html", &manifest, &info)
        .expect("re-stage associations");
    let html_again = fs::read_to_string(&index_path).expect("read index.html again");
    assert_eq!(html_again, html);
    assert_eq!(html_again.matches("apple-itunes-app").count(), 1);
}

#[test]
fn attach_dual_boot_rewrites_index_and_excludes_fallback_from_preloads() {
    use nativeview_web_delivery::manifest::{AssetManifest, AssetRecord, JsFallbackAssets};

    let tmp = tempfile::tempdir().expect("tempdir");
    let pwa = tmp.path();
    fs::create_dir_all(pwa.join("assets")).expect("mkdir assets");
    fs::write(
        pwa.join("index.html"),
        "<!doctype html><html><head><title>App</title></head><body><script type=\"module\">import init from \"./pkg/demo_app.js\";init();</script></body></html>",
    )
    .expect("write index");

    let base_manifest = AssetManifest {
        wasm: Some(AssetRecord {
            path: "assets/demo_app.111111111111.wasm".to_owned(),
            hash: "111111111111".to_owned(),
            raw_bytes: 1000,
            gz_bytes: Some(500),
            br_bytes: Some(400),
            integrity: Some("sha384-wasm".to_owned()),
        }),
        ..AssetManifest::new(AssetRecord {
            path: "assets/demo_app.222222222222.js".to_owned(),
            hash: "222222222222".to_owned(),
            raw_bytes: 200,
            gz_bytes: Some(100),
            br_bytes: Some(80),
            integrity: Some("sha384-glue".to_owned()),
        })
    };
    let fb = JsFallbackAssets {
        shim: AssetRecord {
            path: "assets/shim.aaaaaaaaaaaa.js".to_owned(),
            hash: "aaaaaaaaaaaa".to_owned(),
            raw_bytes: 50000,
            gz_bytes: Some(15000),
            br_bytes: Some(12000),
            integrity: Some("sha384-shim".to_owned()),
        },
        app: AssetRecord {
            path: "assets/demo_app.fallback.bbbbbbbbbbbb.js".to_owned(),
            hash: "bbbbbbbbbbbb".to_owned(),
            raw_bytes: 200000,
            gz_bytes: Some(60000),
            br_bytes: Some(45000),
            integrity: Some("sha384-app".to_owned()),
        },
        shared: None,
        chunks: std::collections::BTreeMap::new(),
    };

    let dual = fallback::attach_dual_boot_to_release_manifest(
        base_manifest,
        pwa,
        "demo_app",
        &WebSection::default(),
        fb,
    )
    .expect("attach dual boot");

    assert!(dual.entry.path.starts_with("assets/demo_app.boot."));
    assert_eq!(dual.chunks.len(), 1);
    assert_eq!(dual.chunks[0].path, "assets/demo_app.222222222222.js");
    assert!(dual.js_fallback.is_some());
    assert!(pwa.join(&dual.entry.path).is_file());
    assert!(pwa.join("assets.manifest.json").is_file());

    let html = fs::read_to_string(pwa.join("index.html")).expect("read html");
    assert!(html.contains(&format!("import init from \"./{}\"", dual.entry.path)), "{html}");
    assert!(!html.contains("shim.aaaaaaaaaaaa.js"), "fallback shim must not be preloaded: {html}");
    assert!(!html.contains("fallback.bbbbbbbbbbbb.js"), "fallback app must not be preloaded: {html}");
}

#[test]
fn stages_origin_root_pwa_service_worker_generated_and_custom_and_injects_registration() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let web_src = tmp.path().join("web");
    let stage = tmp.path().join("stage");
    fs::create_dir_all(&web_src).expect("web_src");
    fs::create_dir_all(&stage).expect("stage");
    let index_html = "<!doctype html><html><head><title>PWA</title></head><body><div id=\"app\"></div></body></html>";
    fs::write(stage.join("index.html"), index_html).expect("write index");

    let info = ManifestAppInfo::new("demo-pwa", "1.2.3", "demo_pwa");

    // 1. Auto-generated push + NV_SKIP_WAITING origin-root sw.js.
    let gen_manifest = NvManifest::parse_toml(
        r#"
[app]
name = "Demo PWA"

[web.pwa]
scope = "/app/"
service_worker = true
"#,
    )
    .expect("valid manifest");

    pwa::stage_web_pwa_service_worker(&stage, &web_src, tmp.path(), "index.html", &gen_manifest, &info)
        .expect("stage generated sw");
    let sw_js = fs::read_to_string(stage.join("sw.js")).expect("read staged sw.js");
    assert!(sw_js.contains("NV_SKIP_WAITING"));
    assert!(sw_js.contains("self.clients.claim()"));
    assert!(sw_js.contains("addEventListener(\"push\""));
    assert!(sw_js.contains("addEventListener(\"notificationclick\""));
    assert!(sw_js.contains("resolved.origin === scopeOrigin()"));

    let registered_html = fs::read_to_string(stage.join("index.html")).expect("read index");
    assert!(registered_html.contains("data-nv-sw-register"));
    assert!(registered_html.contains("navigator.serviceWorker.register(\"/sw.js\",{scope:\"/app/\"})"));

    // Idempotent on re-run.
    pwa::stage_web_pwa_service_worker(&stage, &web_src, tmp.path(), "index.html", &gen_manifest, &info)
        .expect("re-stage");
    assert_eq!(
        fs::read_to_string(stage.join("index.html")).expect("read index 2"),
        registered_html
    );

    // 2. Custom authored sw.js staged to origin root.
    fs::write(web_src.join("custom-sw.js"), "self.addEventListener('activate', () => {});\n")
        .expect("write custom sw");
    let custom_manifest = NvManifest::parse_toml(
        r#"
[web]
service_worker = "custom-sw.js"
"#,
    )
    .expect("valid custom sw manifest");
    pwa::stage_web_pwa_service_worker(&stage, &web_src, tmp.path(), "index.html", &custom_manifest, &info)
        .expect("stage custom sw");
    assert_eq!(
        fs::read_to_string(stage.join("sw.js")).expect("read custom sw"),
        "self.addEventListener('activate', () => {});\n"
    );

    // 3. Nested subpath HTML computes relative `../sw.js` and `../` scope.
    fs::create_dir_all(stage.join("sub")).expect("mkdir sub");
    fs::write(stage.join("sub/index.html"), index_html).expect("write nested index");
    let subpath_manifest = NvManifest::parse_toml(
        r#"
[web.pwa]
service_worker = true
"#,
    )
    .expect("subpath manifest");
    pwa::stage_web_pwa_service_worker(
        &stage,
        &web_src,
        tmp.path(),
        "sub/index.html",
        &subpath_manifest,
        &info,
    )
    .expect("stage subpath sw");
    let nested_html = fs::read_to_string(stage.join("sub/index.html")).expect("read nested");
    assert!(
        nested_html.contains("navigator.serviceWorker.register(\"../sw.js\",{scope:\"../\"})"),
        "expected relative ../sw.js registration in nested html:\n{nested_html}"
    );
}

#[test]
fn configured_pwa_icons_normalize_dot_slash_and_error_when_missing() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let web_src = tmp.path().join("web");
    let stage = tmp.path().join("stage");
    fs::create_dir_all(web_src.join("icons")).expect("mkdir icons");
    fs::create_dir_all(&stage).expect("mkdir stage");
    fs::write(web_src.join("icons/maskable.png"), b"png-bytes").expect("write icon");

    let ok_manifest = NvManifest::parse_toml(
        r#"
[[web.pwa.icons]]
src = "./icons/maskable.png"
sizes = "512x512"
purpose = "maskable"
"#,
    )
    .expect("valid manifest");
    pwa::stage_web_pwa_configured_icons(&stage, &web_src, tmp.path(), &ok_manifest)
        .expect("stage ./icons/maskable.png");
    assert_eq!(
        fs::read(stage.join("icons/maskable.png")).expect("read staged icon"),
        b"png-bytes"
    );

    let missing_manifest = NvManifest::parse_toml(
        r#"
[[web.pwa.icons]]
src = "icons/does-not-exist.png"
sizes = "192x192"
"#,
    )
    .expect("valid manifest");
    let err = pwa::stage_web_pwa_configured_icons(&stage, &web_src, tmp.path(), &missing_manifest)
        .unwrap_err();
    assert!(err.contains("does-not-exist.png"), "expected clear missing icon error: {err}");
}
