use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use nativeview_cli::manifest::{ManifestAppInfo, NvManifest};
use nativeview_web_delivery::manifest::{AssetManifest, AssetRecord, ASSET_MANIFEST_FILENAME};

use super::*;
use crate::build::package::archive::read_tar_zst_entries;
use crate::build::package::zip::read_zip_entries;
use crate::build::web_bundle::BuiltWebBundle;

fn sample_web_manifest(strategy: &str) -> NvManifest {
    NvManifest::parse_toml(&format!(
        r#"
[app]
name = "Acme Web"
id = "com.acme.web"
executable = "acme-web"

[web.extension]
popup = "popup.html"
service_worker = "background.js"

[package.web]
formats = ["sw-manifest", "tar.zst", "zip"]
sw_strategy = "{strategy}"
sw_cache_prefix = "acme-cache"
"#
    ))
    .expect("parse web manifest")
}

#[test]
fn web_packager_emits_sw_manifest_sw_js_pwa_tar_zst_and_mv3_extension_zip() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let pwa_dir = tmp.path().join("pwa");
    let ext_dir = tmp.path().join("extension");
    let out_dir = tmp.path().join("dist");
    fs::create_dir_all(pwa_dir.join("assets")).unwrap();
    fs::create_dir_all(&ext_dir).unwrap();

    fs::write(pwa_dir.join("index.html"), "<!doctype html><html><body>Acme</body></html>").unwrap();
    fs::write(pwa_dir.join("manifest.webmanifest"), r#"{"name":"Acme Web"}"#).unwrap();
    fs::write(pwa_dir.join("assets/app.abcd1234.js"), "export default () => {};\n").unwrap();
    fs::write(pwa_dir.join("assets/app.abcd1234.js.br"), b"compressed-br").unwrap();
    fs::write(pwa_dir.join("assets/app.abcd1234.js.gz"), b"compressed-gz").unwrap();
    fs::write(pwa_dir.join("assets/app.ef567890.wasm"), b"\x00asm\x01\x00\x00\x00").unwrap();
    fs::write(pwa_dir.join("assets.nvmanifest"), b"NVAM0001test-assets").unwrap();
    fs::write(pwa_dir.join("_headers"), "/*\n  X-Test: 1\n").unwrap();

    let assets_manifest = AssetManifest {
        schema_version: 1,
        entry: AssetRecord {
            path: "assets/app.abcd1234.js".to_owned(),
            hash: "abcd1234".to_owned(),
            raw_bytes: 25,
            br_bytes: Some(13),
            gz_bytes: Some(13),
            integrity: None,
        },
        chunks: Vec::new(),
        wasm: Some(AssetRecord {
            path: "assets/app.ef567890.wasm".to_owned(),
            hash: "ef567890".to_owned(),
            raw_bytes: 8,
            br_bytes: None,
            gz_bytes: None,
            integrity: None,
        }),
        wasm_chunks: BTreeMap::new(),
        js_fallback: None,
        assets: BTreeMap::new(),
        dictionaries: Vec::new(),
        fonts: Vec::new(),
        images: BTreeMap::new(),
    };
    fs::write(
        pwa_dir.join(ASSET_MANIFEST_FILENAME),
        serde_json::to_string_pretty(&assets_manifest).unwrap(),
    )
    .unwrap();

    fs::write(ext_dir.join("manifest.json"), r#"{"manifest_version":3,"name":"Acme Web"}"#).unwrap();
    fs::write(ext_dir.join("popup.html"), "<html><body>Popup</body></html>").unwrap();
    fs::write(ext_dir.join("background.js"), "console.log('mv3');\n").unwrap();

    let bundle = BuiltWebBundle { pwa_dir: pwa_dir.clone(), extension_dir: Some(ext_dir) };
    let manifest = sample_web_manifest("stale-while-revalidate");
    let info = ManifestAppInfo::new("acme-web", "3.2.1", "acme_web");

    let packaged = package_web_app(&WebPackageSpec {
        bundle: &bundle,
        out_dir: &out_dir,
        manifest: &manifest,
        info: &info,
        host_modules: &[],
        formats: &[],
    })
    .expect("package web app");

    // 1. Verify `sw-manifest.json` uses unified host.js schema & excludes `.br`/`.gz`/`_headers`/`sw.js`/`sw-manifest.json`.
    assert!(packaged.sw_manifest_path.is_file());
    let parsed_sw: SwManifest =
        serde_json::from_str(&fs::read_to_string(&packaged.sw_manifest_path).unwrap())
            .expect("parse sw-manifest.json");
    assert_eq!(parsed_sw.schema_version, SW_MANIFEST_SCHEMA_VERSION);
    assert_eq!(parsed_sw.version, "3.2.1");
    assert_eq!(parsed_sw.strategy, "stale-while-revalidate");
    assert_eq!(parsed_sw.cache_prefix(), "acme-cache");
    assert_eq!(parsed_sw.revision.len(), 64);
    assert!(parsed_sw.cache_name.starts_with("acme-cache-"));
    assert_eq!(
        parsed_sw.wasm_hash.as_deref(),
        Some(sha256_hex(b"\x00asm\x01\x00\x00\x00").as_str())
    );
    assert_eq!(
        parsed_sw.assets_hash.as_deref(),
        Some(sha256_hex(b"NVAM0001test-assets").as_str())
    );
    assert_eq!(parsed_sw.assets_manifest_url.as_deref(), Some("/assets.nvmanifest"));

    let sw_js_bytes = fs::read(&packaged.sw_script_path).expect("read sw.js bytes");
    assert_eq!(parsed_sw.sw_hash.as_deref(), Some(sha256_hex(&sw_js_bytes).as_str()));

    // Verify `release::build_sw_manifest_from_dir` produces the exact same schema & hashes.
    let from_release = nativeview_cli::release::build_sw_manifest_from_dir(
        &pwa_dir,
        "3.2.1",
        "stale-while-revalidate",
        "",
        "acme-cache",
    )
    .expect("release sw manifest");
    assert_eq!(from_release, parsed_sw);

    let urls: Vec<&str> = parsed_sw.precache.iter().map(|e| e.url.as_str()).collect();
    assert!(urls.contains(&"/index.html"), "urls: {urls:?}");
    assert!(urls.contains(&"/manifest.webmanifest"), "urls: {urls:?}");
    assert!(urls.contains(&"/assets/app.abcd1234.js"), "urls: {urls:?}");
    assert!(urls.contains(&"/assets/app.ef567890.wasm"), "urls: {urls:?}");
    assert!(!urls.iter().any(|u| u.ends_with(".br") || u.ends_with(".gz")));
    assert!(!urls.contains(&"/_headers"));
    assert!(!urls.contains(&"/sw.js"));
    assert!(!urls.contains(&"/sw-manifest.json"));

    // 2. Verify `sw.js` dynamically loads `./sw-manifest.json`, supports strategies, and `NV_SKIP_WAITING`.
    let sw_js = fs::read_to_string(&packaged.sw_script_path).expect("read sw.js");
    assert!(sw_js.contains("NV_SKIP_WAITING"));
    assert!(sw_js.contains("self.skipWaiting()"));
    assert!(sw_js.contains("stale-while-revalidate"));
    assert!(sw_js.contains("cache-first"));
    assert!(sw_js.contains("network-first"));
    assert!(sw_js.contains("./sw-manifest.json"));
    assert!(sw_js.contains("acme-cache"));
    assert!(!sw_js.contains("/assets/app.abcd1234.js"), "sw.js must not bake per-asset precache URLs");
    assert!(!sw_js.contains(&parsed_sw.revision), "sw.js must not bake per-asset revision hash");

    // 3. Verify distributable PWA `.tar.zst` includes `sw-manifest.json` and `sw.js`.
    let tar_art = packaged
        .artifacts
        .iter()
        .find(|a| a.format == PackageFormat::TarZst)
        .expect("pwa tar.zst");
    assert_eq!(tar_art.filename, "acme-web-v3.2.1-web-pwa.tar.zst");
    let tar_entries = read_tar_zst_entries(&tar_art.path).expect("read pwa tar.zst");
    let tar_paths: Vec<&str> = tar_entries.iter().map(|e| e.path.as_str()).collect();
    assert!(tar_paths.contains(&"sw-manifest.json"), "tar_paths: {tar_paths:?}");
    assert!(tar_paths.contains(&"sw.js"), "tar_paths: {tar_paths:?}");
    assert!(tar_paths.contains(&"index.html"), "tar_paths: {tar_paths:?}");
    assert!(tar_paths.contains(&"assets/app.abcd1234.js"), "tar_paths: {tar_paths:?}");

    // 4. Verify MV3 extension `.zip`.
    let zip_art = packaged
        .artifacts
        .iter()
        .find(|a| a.format == PackageFormat::Zip)
        .expect("extension zip");
    assert_eq!(zip_art.filename, "acme-web-v3.2.1-web-extension.zip");
    let zip_entries = read_zip_entries(&zip_art.path).expect("read extension zip");
    let zip_paths: Vec<&str> = zip_entries.iter().map(|e| e.path.as_str()).collect();
    assert!(zip_paths.contains(&"manifest.json"));
    assert!(zip_paths.contains(&"popup.html"));
    assert!(zip_paths.contains(&"background.js"));

    // 5. Re-running produces identical revision hash (deterministic even with sw.js/sw-manifest.json present).
    let rev2 = build_sw_manifest(&pwa_dir, &manifest, &info).expect("second sw manifest").revision;
    assert_eq!(rev2, parsed_sw.revision);

    // 6. Dry-run plan covers all configured strategies and outputs.
    let net_first = sample_web_manifest("network-first");
    let plan = format_web_package_plan(Path::new("/tmp/web-out"), &net_first, &info, &[])
        .expect("web plan");
    assert!(plan.contains("sw_strategy   network-first"));
    assert!(plan.contains("cache_prefix  acme-cache"));
    assert!(plan.contains("acme-web-v3.2.1-web-pwa.tar.zst"));
    assert!(plan.contains("acme-web-v3.2.1-web-extension.zip"));
}

#[test]
fn web_three_pwa_variants_separate_code_revision_from_assets_hash() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let manifest = NvManifest::parse_toml(
        r#"
[app]
name = "Acme Web"
id = "com.acme.web"
executable = "acme-web"

[updater]
enabled = true
channel = "stable"
endpoints = ["https://updates.acme.invalid/{{channel}}/latest.json"]

[updater.pubkeys]
prod = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="

[package.web]
formats = ["sw-manifest", "tar.zst"]
sw_strategy = "stale-while-revalidate"
sw_cache_prefix = "acme-cache"
"#,
    )
    .expect("parse web manifest");
    let info = ManifestAppInfo::new("acme-web", "1.0.0", "acme_web");

    let build_variant = |name: &str, js_body: &[u8], wasm_body: &[u8], asset_body: &[u8]| {
        let pwa = tmp.path().join(name).join("pwa");
        let out = tmp.path().join(name).join("dist");
        fs::create_dir_all(pwa.join("assets")).unwrap();
        fs::write(pwa.join("index.html"), b"<!doctype html><h1>Acme</h1>").unwrap();
        fs::write(pwa.join("assets/app.js"), js_body).unwrap();
        fs::write(pwa.join("assets/app.wasm"), wasm_body).unwrap();
        fs::write(pwa.join("assets/banner.png"), asset_body).unwrap();
        let pkg = package_web_app(&WebPackageSpec {
            bundle: &BuiltWebBundle { pwa_dir: pwa.clone(), extension_dir: None },
            out_dir: &out,
            manifest: &manifest,
            info: &info,
            host_modules: &["updater".to_owned()],
            formats: &[],
        })
        .expect("package web variant");
        assert!(pwa.join("nv_updater_config.json").is_file());
        let sw_js = fs::read_to_string(&pkg.sw_script_path).expect("read sw.js");
        let code_rev = pkg.sw_manifest.code_revision.as_deref().expect("code_revision present");
        assert!(sw_js.contains(code_rev), "sw.js must embed code_revision");
        assert!(
            !sw_js.contains(pkg.sw_manifest.assets_hash.as_deref().unwrap()),
            "sw.js must NOT embed assets_hash"
        );
        pkg.sw_manifest
    };

    let m_v1 = build_variant("v1", b"export default () => 42;\n", b"\x00asm\x01\x00\x00\x00", b"png-v1");
    let m_v1a = build_variant("v1a", b"export default () => 42;\n", b"\x00asm\x01\x00\x00\x00", b"png-v1a-updated");
    let m_v2 = build_variant("v2", b"export default () => 99;\n", b"\x00asm\x01\x00\x00\x00\x00", b"png-v1a-updated");

    // v1 -> v1a (asset-only): sw_hash, code_revision, wasm_hash stay identical; assets_hash changes!
    assert_eq!(m_v1.sw_hash, m_v1a.sw_hash, "sw_hash must stay identical on asset-only change");
    assert_eq!(m_v1.code_revision, m_v1a.code_revision, "code_revision must stay identical on asset-only change");
    assert_eq!(m_v1.wasm_hash, m_v1a.wasm_hash, "wasm_hash must stay identical on asset-only change");
    assert_ne!(m_v1.assets_hash, m_v1a.assets_hash, "assets_hash must change when a static asset changes");
    assert_ne!(m_v1.revision, m_v1a.revision, "overall manifest revision must change");

    // v1a -> v2 (WASM/JS code change): sw_hash, code_revision, and wasm_hash all change!
    assert_ne!(m_v1a.sw_hash, m_v2.sw_hash, "sw_hash must change when WASM/JS code changes");
    assert_ne!(m_v1a.code_revision, m_v2.code_revision, "code_revision must change when WASM/JS code changes");
    assert_ne!(m_v1a.wasm_hash, m_v2.wasm_hash, "wasm_hash must change when WASM changes");
}

#[test]
fn web_packager_preserves_custom_pwa_sw_and_composes_push_hooks_for_generated_sw() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let info = ManifestAppInfo::new("acme-web", "1.0.0", "acme_web");

    // 1. Custom authored [web.pwa].service_worker is NEVER overwritten by `nv package -t web`.
    let custom_pwa = tmp.path().join("custom-pwa");
    let custom_out = tmp.path().join("custom-out");
    fs::create_dir_all(&custom_pwa).unwrap();
    fs::write(custom_pwa.join("index.html"), "<!doctype html><h1>Custom</h1>").unwrap();
    let custom_sw = "// user-authored custom push worker\nself.addEventListener('push', () => {});\n";
    fs::write(custom_pwa.join("sw.js"), custom_sw).unwrap();
    let custom_manifest = NvManifest::parse_toml(
        r#"
[app]
name = "Acme"
[web.pwa]
service_worker = "custom-sw.js"
"#,
    )
    .expect("parse custom manifest");
    let custom_pkg = package_web_app(&WebPackageSpec {
        bundle: &BuiltWebBundle { pwa_dir: custom_pwa.clone(), extension_dir: None },
        out_dir: &custom_out,
        manifest: &custom_manifest,
        info: &info,
        host_modules: &[],
        formats: &[PackageFormat::SwManifest],
    })
    .expect("package custom sw");
    assert_eq!(fs::read_to_string(&custom_pkg.sw_script_path).unwrap(), custom_sw);
    assert_eq!(custom_pkg.sw_manifest.sw_hash.as_deref(), Some(sha256_hex(custom_sw.as_bytes()).as_str()));

    // 2. Generated [web.pwa].service_worker = true composes push + notificationclick hooks.
    let gen_pwa = tmp.path().join("gen-pwa");
    let gen_out = tmp.path().join("gen-out");
    fs::create_dir_all(&gen_pwa).unwrap();
    fs::write(gen_pwa.join("index.html"), "<!doctype html><h1>Gen</h1>").unwrap();
    let gen_manifest = NvManifest::parse_toml(
        r#"
[app]
name = "Acme"
[web.pwa]
service_worker = true
"#,
    )
    .expect("parse gen manifest");
    let gen_pkg = package_web_app(&WebPackageSpec {
        bundle: &BuiltWebBundle { pwa_dir: gen_pwa, extension_dir: None },
        out_dir: &gen_out,
        manifest: &gen_manifest,
        info: &info,
        host_modules: &[],
        formats: &[PackageFormat::SwManifest],
    })
    .expect("package gen sw");
    let gen_sw = fs::read_to_string(&gen_pkg.sw_script_path).unwrap();
    assert!(gen_sw.contains("NV_SKIP_WAITING"));
    assert!(gen_sw.contains("if (!isSameOriginSource(event.source)) return;"));
    assert!(gen_sw.contains("addEventListener(\"push\""));
    assert!(gen_sw.contains("addEventListener(\"notificationclick\""));
    assert!(gen_sw.contains("resolveSameOriginUrlOrNull(n.url)"));
}
