//! Unit tests for Astra Wave F2 findings:
//! - P0.9: Fresh empty OTA publication directory stages `.wasm`, `assets.nvmanifest`, managed
//!   asset blobs, `ota-manifest.json`, and `release-plan.json` with verified SHA-256 digests.
//! - P0.10: Same `(app_id, channel, version)` with conflicting immutable binary digest and
//!   updated Web tree fails BEFORE touching a single previously published file.
//! - P1.6: Web-only `run_manifest` produces aligned `pwa/sw-manifest.json` + `release-plan.json`
//!   without bogus `latest.json`, and single-sourced SW `cache_prefix` / `cache_name` matches `sw.js`.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use nativeview_assets::{AssetManifest, AssetManifestEntry, ASSET_FLAG_BUNDLED};
use nativeview_hash::sha256_bytes;

use crate::net::MapEnv;
use crate::release::*;

use super::super::{minimal_valid_wasm, write_artifact};

fn snapshot_dir_files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(base: &Path, cur: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        let mut entries: Vec<_> = fs::read_dir(cur).unwrap().flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                walk(base, &p, out);
            } else if p.is_file() {
                let rel = p
                    .strip_prefix(base)
                    .unwrap()
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                out.insert(rel, fs::read(&p).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

#[test]
fn ota_fresh_empty_out_dir_stages_wasm_manifest_and_all_managed_blobs() {
    let tmp = tempfile::tempdir().unwrap();
    let env = MapEnv::default();

    let src_dir = tmp.path().join("inputs");
    let assets_dir = src_dir.join("assets");
    fs::create_dir_all(assets_dir.join("icons")).unwrap();

    let wasm_bytes = minimal_valid_wasm(9);
    let wasm_path = src_dir.join("acme_guest.wasm");
    fs::write(&wasm_path, &wasm_bytes).unwrap();
    let meta_path = src_dir.join("wasm-guest-meta.json");
    fs::write(
        &meta_path,
        serde_json::to_string_pretty(&WasmGuestMeta {
            schema_version: 1,
            guest_abi_version: 1,
            table_schema_hash: "0x0123456789abcdef".to_owned(),
            wasm: "acme_guest.wasm".to_owned(),
            sha256: sha256_bytes_hex(&wasm_bytes),
            size_bytes: wasm_bytes.len() as u64,
            wasm_br: None,
            brotli_size_bytes: None,
            required_modules: Vec::new(),
        })
        .unwrap(),
    )
    .unwrap();

    let logo = b"PNG-FRESH-OTA-LOGO".to_vec();
    fs::write(assets_dir.join("icons/logo.png"), &logo).unwrap();
    let nv_man = AssetManifest::new(
        "",
        vec![AssetManifestEntry::new(
            "icons/logo.png",
            sha256_bytes(&logo),
            logo.len() as u64,
            ASSET_FLAG_BUNDLED,
        )
        .unwrap()],
    )
    .unwrap();
    let nv_man_bytes = nv_man.encode().unwrap();
    let nv_man_path = src_dir.join("assets.nvmanifest");
    fs::write(&nv_man_path, &nv_man_bytes).unwrap();

    // Publish into a brand-new, initially non-existent/empty output directory!
    let fresh_out = tmp.path().join("fresh-ota-pub");
    run_ota_manifest(
        &OtaManifestOptions {
            app_id: "com.acme.studio".to_owned(),
            guest_meta_path: meta_path,
            wasm_path: Some(wasm_path),
            assets_manifest_path: Some(nv_man_path),
            assets_dir: Some(assets_dir),
            external_assets: false,
            version: "2.0.0".to_owned(),
            sequence: 4,
            channel: Some("stable".to_owned()),
            base_url: "https://cdn.acme.invalid/releases".to_owned(),
            min_native_version: "1.0.0".to_owned(),
            max_native_version: None,
            nv_abi_version: None,
            guest_abi_version: None,
            extra_required_modules: Vec::new(),
            notes: None,
            mandatory: false,
            rollout_percent: 100,
            expires_hours: 24,
            published_at: Some(1_750_000_000),
            fallback_store_url: None,
            key_id: None,
            private_key: None,
            out: fresh_out.join("ota-manifest.json"),
            dry_run: false,
        },
        &env,
    )
    .unwrap();

    let plan = ReleasePublicationPlan::read_file(&fresh_out.join(RELEASE_PLAN_FILENAME)).unwrap();
    assert_eq!(plan.files.len(), 4, "expected wasm + assets.nvmanifest + blob + ota-manifest.json: {:?}", plan.files);
    for entry in &plan.files {
        let local_file = fresh_out.join(entry.resolved_local_path());
        assert!(
            local_file.is_file(),
            "planned OTA file '{}' missing at '{}'",
            entry.relative_path,
            local_file.display()
        );
        let (actual_sha, actual_size) = sha256_file_hex(&local_file).unwrap();
        assert_eq!(actual_sha, entry.sha256);
        assert_eq!(actual_size, entry.size_bytes);
    }
    assert_eq!(fs::read(fresh_out.join("2.0.0/acme_guest.wasm")).unwrap(), wasm_bytes);
    assert_eq!(fs::read(fresh_out.join("2.0.0/assets.nvmanifest")).unwrap(), nv_man_bytes);
}

#[test]
fn same_version_changed_digest_conflict_leaves_every_published_file_untouched() {
    let tmp = tempfile::tempdir().unwrap();
    let env = MapEnv::default();
    let out_dir = tmp.path().join("publish");

    let mac_a = tmp.path().join("mac-a");
    let dmg_a = write_artifact(&mac_a, "Acme-2.0.0-macos-arm64.dmg", "dmg", "macos", "aarch64", b"dmg-v2-orig");
    let pm_a = mac_a.join("package-artifacts.json");
    fs::write(
        &pm_a,
        serde_json::to_string_pretty(&ReleasePackageManifest {
            schema_version: 1,
            app_name: "Acme".to_owned(),
            app_id: "com.acme.studio".to_owned(),
            version: "2.0.0".to_owned(),
            channel: "stable".to_owned(),
            artifacts: vec![dmg_a],
        })
        .unwrap(),
    )
    .unwrap();

    let web_a = tmp.path().join("web-a");
    fs::create_dir_all(&web_a).unwrap();
    fs::write(web_a.join("index.html"), b"<h1>v2-orig</h1>").unwrap();
    fs::write(web_a.join("app.js"), b"console.log('orig');").unwrap();

    run_manifest(
        &ManifestOptions {
            package_manifests: vec![pm_a],
            artifact_dirs: Vec::new(),
            version: None,
            app_id: None,
            sequence: 2,
            channel: Some("stable".to_owned()),
            base_url: "https://cdn.acme.invalid/releases".to_owned(),
            notes: None,
            rollout_percent: 100,
            mandatory: false,
            expires_hours: 24,
            published_at: Some(1_750_000_000),
            key_id: None,
            delta_dir: None,
            private_key: None,
            out: out_dir.join("latest.json"),
            sparkle: Some(SparkleEmitConfig {
                out: out_dir.join("appcast.xml"),
                title: None,
                link: None,
                minimum_system_version: None,
                build_number: None,
            }),
            appinstaller: None,
            sw_manifest: Some(SwManifestEmitConfig {
                out: out_dir.join("sw-manifest.json"),
                web_dir: web_a,
                base_url: None,
                cache_prefix: None,
            }),
            dry_run: false,
        },
        &env,
    )
    .unwrap();

    let before = snapshot_dir_files(&out_dir);
    assert!(before.contains_key("latest.json"));
    assert!(before.contains_key("appcast.xml"));
    assert!(before.contains_key("pwa/index.html"));
    assert!(before.contains_key("pwa/sw-manifest.json"));
    assert!(before.contains_key(RELEASE_PLAN_FILENAME));

    // Re-run for the EXACT SAME (app_id, channel, version = 2.0.0) with a CHANGED immutable DMG
    // digest AND updated Web tree!
    let mac_b = tmp.path().join("mac-b");
    let dmg_b = write_artifact(&mac_b, "Acme-2.0.0-macos-arm64.dmg", "dmg", "macos", "aarch64", b"dmg-v2-MUTATED");
    let pm_b = mac_b.join("package-artifacts.json");
    fs::write(
        &pm_b,
        serde_json::to_string_pretty(&ReleasePackageManifest {
            schema_version: 1,
            app_name: "Acme".to_owned(),
            app_id: "com.acme.studio".to_owned(),
            version: "2.0.0".to_owned(),
            channel: "stable".to_owned(),
            artifacts: vec![dmg_b],
        })
        .unwrap(),
    )
    .unwrap();

    let web_b = tmp.path().join("web-b");
    fs::create_dir_all(&web_b).unwrap();
    fs::write(web_b.join("index.html"), b"<h1>v2-CORRUPTED</h1>").unwrap();
    fs::write(web_b.join("app.js"), b"console.log('corrupted');").unwrap();

    let err = run_manifest(
        &ManifestOptions {
            package_manifests: vec![pm_b],
            artifact_dirs: Vec::new(),
            version: None,
            app_id: None,
            sequence: 3,
            channel: Some("stable".to_owned()),
            base_url: "https://cdn.acme.invalid/releases".to_owned(),
            notes: None,
            rollout_percent: 100,
            mandatory: false,
            expires_hours: 24,
            published_at: Some(1_750_000_000),
            key_id: None,
            delta_dir: None,
            private_key: None,
            out: out_dir.join("latest.json"),
            sparkle: Some(SparkleEmitConfig {
                out: out_dir.join("appcast.xml"),
                title: None,
                link: None,
                minimum_system_version: None,
                build_number: None,
            }),
            appinstaller: None,
            sw_manifest: Some(SwManifestEmitConfig {
                out: out_dir.join("sw-manifest.json"),
                web_dir: web_b,
                base_url: None,
                cache_prefix: None,
            }),
            dry_run: false,
        },
        &env,
    )
    .unwrap_err();
    assert!(err.contains("conflicting SHA-256"), "{err}");

    let after = snapshot_dir_files(&out_dir);
    assert_eq!(after, before, "conflicting same-version rebuild must leave EVERY published file byte-for-byte unchanged");
}

#[test]
fn web_only_manifest_aligns_cache_prefix_with_sw_js_and_omits_bogus_latest_json() {
    let tmp = tempfile::tempdir().unwrap();
    let env = MapEnv::default();
    let web_dir = tmp.path().join("web/pwa");
    let out_dir = tmp.path().join("publish");
    fs::create_dir_all(&web_dir).unwrap();
    fs::write(web_dir.join("index.html"), b"<!doctype html><h1>Acme</h1>").unwrap();
    fs::write(web_dir.join("app.wasm"), b"\0asm\x01\x00\x00\x00").unwrap();
    fs::write(
        web_dir.join("sw.js"),
        b"const NV_CACHE_PREFIX = \"nv-com-acme-studio\";\nconst NV_SW_STRATEGY = \"cache-first\";\n",
    )
    .unwrap();

    assert_eq!(
        resolve_sw_cache_prefix(None, Some("com.acme.studio")),
        "nv-com-acme-studio"
    );
    assert_eq!(
        resolve_sw_cache_prefix(Some("custom-cache"), Some("com.acme.studio")),
        "custom-cache"
    );

    let rep = run_manifest(
        &ManifestOptions {
            package_manifests: Vec::new(),
            artifact_dirs: Vec::new(),
            version: Some("2.0.0".to_owned()),
            app_id: Some("com.acme.studio".to_owned()),
            sequence: 5,
            channel: Some("stable".to_owned()),
            base_url: "https://cdn.acme.invalid/releases".to_owned(),
            notes: None,
            rollout_percent: 100,
            mandatory: false,
            expires_hours: 24,
            published_at: Some(1_750_000_000),
            key_id: None,
            delta_dir: None,
            private_key: None,
            out: out_dir.join("latest.json"),
            sparkle: None,
            appinstaller: None,
            sw_manifest: Some(SwManifestEmitConfig {
                out: out_dir.join("sw-manifest.json"),
                web_dir: web_dir.clone(),
                base_url: None,
                cache_prefix: None,
            }),
            dry_run: false,
        },
        &env,
    )
    .unwrap();

    assert!(rep.manifest_json.is_empty());
    assert!(!out_dir.join("latest.json").exists(), "web-only release must not emit empty latest.json");
    let sw_doc: SwManifest =
        serde_json::from_str(&fs::read_to_string(out_dir.join("pwa/sw-manifest.json")).unwrap())
            .unwrap();
    assert_eq!(sw_doc.cache_prefix(), "nv-com-acme-studio");
    assert_eq!(sw_doc.strategy, "cache-first");
    assert!(sw_doc.precache.iter().all(|e| e.url.starts_with("https://cdn.acme.invalid/releases/pwa/")));

    // Contradictory explicit cache_prefix against embedded `sw.js` MUST fail loudly!
    let mismatch_err = run_manifest(
        &ManifestOptions {
            package_manifests: Vec::new(),
            artifact_dirs: Vec::new(),
            version: Some("2.0.0".to_owned()),
            app_id: Some("com.acme.studio".to_owned()),
            sequence: 6,
            channel: Some("stable".to_owned()),
            base_url: "https://cdn.acme.invalid/releases".to_owned(),
            notes: None,
            rollout_percent: 100,
            mandatory: false,
            expires_hours: 24,
            published_at: Some(1_750_000_000),
            key_id: None,
            delta_dir: None,
            private_key: None,
            out: tmp.path().join("pub-mismatch/latest.json"),
            sparkle: None,
            appinstaller: None,
            sw_manifest: Some(SwManifestEmitConfig {
                out: tmp.path().join("pub-mismatch/sw-manifest.json"),
                web_dir,
                base_url: None,
                cache_prefix: Some("wrong-prefix".to_owned()),
            }),
            dry_run: false,
        },
        &env,
    )
    .unwrap_err();
    assert!(mismatch_err.contains("cache prefix mismatch"), "{mismatch_err}");
}

#[test]
fn web_and_mobile_only_manifests_allow_omitted_base_url_while_desktop_feeds_still_require_it() {
    let tmp = tempfile::tempdir().unwrap();
    let env = MapEnv::default();

    // 1. Web-only manifest with empty base_url -> emits relative sw-manifest.json & release-plan.json!
    let web_dir = tmp.path().join("web/pwa");
    let web_out = tmp.path().join("pub-web");
    fs::create_dir_all(&web_dir).unwrap();
    fs::write(web_dir.join("index.html"), b"<!doctype html><h1>WebOnly</h1>").unwrap();
    fs::write(web_dir.join("app.wasm"), b"\0asm\x01\x00\x00\x00").unwrap();

    let web_rep = run_manifest(
        &ManifestOptions {
            package_manifests: Vec::new(),
            artifact_dirs: Vec::new(),
            version: Some("1.0.0".to_owned()),
            app_id: Some("com.acme.webonly".to_owned()),
            sequence: 1,
            channel: Some("stable".to_owned()),
            base_url: String::new(),
            notes: None,
            rollout_percent: 100,
            mandatory: false,
            expires_hours: 24,
            published_at: Some(1_750_000_000),
            key_id: None,
            delta_dir: None,
            private_key: None,
            out: web_out.join("latest.json"),
            sparkle: None,
            appinstaller: None,
            sw_manifest: Some(SwManifestEmitConfig {
                out: web_out.join("sw-manifest.json"),
                web_dir: web_dir.clone(),
                base_url: None,
                cache_prefix: None,
            }),
            dry_run: false,
        },
        &env,
    )
    .unwrap();
    assert!(web_rep.manifest_json.is_empty());
    assert!(!web_out.join("latest.json").exists());
    let sw_doc: SwManifest =
        serde_json::from_str(&fs::read_to_string(web_out.join("pwa/sw-manifest.json")).unwrap())
            .unwrap();
    assert!(
        sw_doc.precache.iter().all(|e| e.url.starts_with("/pwa/")),
        "expected relative /pwa/ URLs when base_url is omitted: {:?}",
        sw_doc.precache
    );
    let web_plan = ReleasePublicationPlan::read_file(&web_out.join(RELEASE_PLAN_FILENAME)).unwrap();
    assert!(web_plan.base_url.is_empty());
    assert!(web_plan.files.iter().any(|f| f.relative_path == "pwa/index.html" && f.public_url == "/pwa/index.html"));

    // 2. Mobile-only (iOS + Android) manifest with empty base_url -> emits release-plan.json without latest.json!
    let mob_in = tmp.path().join("mobile-in");
    let mob_out = tmp.path().join("pub-mobile");
    let ipa = write_artifact(&mob_in, "Acme-1.0.0.ipa", "ipa", "ios", "arm64", b"ipa-payload");
    let aab = write_artifact(&mob_in, "Acme-1.0.0.aab", "aab", "android", "universal", b"aab-payload");
    let mob_pm = mob_in.join("package-artifacts.json");
    fs::write(
        &mob_pm,
        serde_json::to_string_pretty(&ReleasePackageManifest {
            schema_version: 1,
            app_name: "AcmeMobile".to_owned(),
            app_id: "com.acme.mobile".to_owned(),
            version: "1.0.0".to_owned(),
            channel: "stable".to_owned(),
            artifacts: vec![ipa, aab],
        })
        .unwrap(),
    )
    .unwrap();
    let mob_rep = run_manifest(
        &ManifestOptions {
            package_manifests: vec![mob_pm],
            artifact_dirs: Vec::new(),
            version: None,
            app_id: None,
            sequence: 2,
            channel: None,
            base_url: String::new(),
            notes: None,
            rollout_percent: 100,
            mandatory: false,
            expires_hours: 24,
            published_at: Some(1_750_000_000),
            key_id: None,
            delta_dir: None,
            private_key: None,
            out: mob_out.join("latest.json"),
            sparkle: None,
            appinstaller: None,
            sw_manifest: None,
            dry_run: false,
        },
        &env,
    )
    .unwrap();
    assert!(mob_rep.manifest_json.is_empty());
    assert!(!mob_out.join("latest.json").exists());
    let mob_plan = ReleasePublicationPlan::read_file(&mob_out.join(RELEASE_PLAN_FILENAME)).unwrap();
    assert_eq!(mob_plan.files.len(), 2);
    assert!(mob_plan.files.iter().all(|f| f.role == ReleaseArtifactRole::StorePackage && f.public_url.starts_with("/1.0.0/")));

    // 3. Desktop native updater artifact with empty base_url MUST STILL fail clearly!
    let desk_in = tmp.path().join("desktop-in");
    let tar = write_artifact(&desk_in, "Acme-1.0.0-linux-x86_64.tar.zst", "tar-zst", "linux", "x86_64", b"tar-bytes");
    let desk_pm = desk_in.join("package-artifacts.json");
    fs::write(
        &desk_pm,
        serde_json::to_string_pretty(&ReleasePackageManifest {
            schema_version: 1,
            app_name: "AcmeDesk".to_owned(),
            app_id: "com.acme.desk".to_owned(),
            version: "1.0.0".to_owned(),
            channel: "stable".to_owned(),
            artifacts: vec![tar],
        })
        .unwrap(),
    )
    .unwrap();
    let desk_err = run_manifest(
        &ManifestOptions {
            package_manifests: vec![desk_pm],
            artifact_dirs: Vec::new(),
            version: None,
            app_id: None,
            sequence: 3,
            channel: None,
            base_url: String::new(),
            notes: None,
            rollout_percent: 100,
            mandatory: false,
            expires_hours: 24,
            published_at: Some(1_750_000_000),
            key_id: None,
            delta_dir: None,
            private_key: None,
            out: tmp.path().join("pub-desk/latest.json"),
            sparkle: None,
            appinstaller: None,
            sw_manifest: None,
            dry_run: false,
        },
        &env,
    )
    .unwrap_err();
    assert!(desk_err.contains("--base-url") && desk_err.contains("[updater].endpoints"), "{desk_err}");
}
