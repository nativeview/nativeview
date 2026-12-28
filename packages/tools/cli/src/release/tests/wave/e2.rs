//! Targeted unit tests for Astra Wave E2 remediation:
//! - P0-E: Empty & non-empty `AssetManifest::base_url` OTA URL parity, non-empty manifest guard
//!   without `--assets-dir` unless `external_assets = true`, and non-empty `app_id` enforcement.
//! - P0-F: Pre-write conflict validation leaving existing feeds untouched, complete closed
//!   multi-provider `release-plan.json` (`.aab`/`.ipa`/`.apk`/installers/`.sig`/`SHA256SUMS.txt`).
//! - P1-10: Aligned `sw-manifest.json` `pwa/` precache URLs, mutable entrypoint `immutable = false`,
//!   and zero duplicate `sw-manifest.json` entries in `release-plan.json`.

use std::fs;

use nativeview_assets::{AssetManifest, AssetManifestEntry, ASSET_FLAG_BUNDLED};
use nativeview_hash::sha256_bytes;

use crate::net::MapEnv;
use crate::release::*;

use super::super::{minimal_valid_wasm, write_artifact};

fn write_test_guest(dir: &std::path::Path, tag: u8) -> (std::path::PathBuf, std::path::PathBuf) {
    fs::create_dir_all(dir).unwrap();
    let wasm_bytes = minimal_valid_wasm(tag);
    let wasm_path = dir.join("guest.wasm");
    fs::write(&wasm_path, &wasm_bytes).unwrap();
    let meta_path = dir.join("wasm-guest-meta.json");
    fs::write(
        &meta_path,
        serde_json::to_string_pretty(&WasmGuestMeta {
            schema_version: 1,
            guest_abi_version: 1,
            table_schema_hash: "0xdeadbeef".to_owned(),
            wasm: "guest.wasm".to_owned(),
            sha256: sha256_bytes_hex(&wasm_bytes),
            size_bytes: wasm_bytes.len() as u64,
            wasm_br: None,
            brotli_size_bytes: None,
            required_modules: Vec::new(),
        })
        .unwrap(),
    )
    .unwrap();
    (meta_path, wasm_path)
}

#[test]
fn ota_empty_base_url_derives_consistent_urls_and_enforces_assets_dir_and_app_id() {
    let tmp = tempfile::tempdir().unwrap();
    let env = MapEnv::default();
    let (meta_path, wasm_path) = write_test_guest(&tmp.path().join("guest"), 5);

    let assets_dir = tmp.path().join("ota-assets");
    fs::create_dir_all(assets_dir.join("icons")).unwrap();
    let logo = b"PNG-EMPTY-BASE-LOGO".to_vec();
    let logo_sha = sha256_bytes_hex(&logo);
    fs::write(assets_dir.join("icons/logo.png"), &logo).unwrap();

    // Empty `AssetManifest::base_url` -> runtime derives `<parent_of_assets_url>/assets/<sha256>/<rel>`.
    let empty_base_manifest = AssetManifest::new(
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
    let manifest_path = tmp.path().join("assets.nvmanifest");
    fs::write(&manifest_path, empty_base_manifest.encode().unwrap()).unwrap();

    let base_opts = |app_id: &str, adir: Option<std::path::PathBuf>, ext: bool, out: std::path::PathBuf| {
        OtaManifestOptions {
            app_id: app_id.to_owned(),
            guest_meta_path: meta_path.clone(),
            wasm_path: Some(wasm_path.clone()),
            assets_manifest_path: Some(manifest_path.clone()),
            assets_dir: adir,
            external_assets: ext,
            version: "2.0.0".to_owned(),
            sequence: 3,
            channel: Some("beta".to_owned()),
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
            out,
            dry_run: false,
        }
    };

    // 1. Empty `app_id` MUST be rejected (no wildcard app_id).
    let pub_dir = tmp.path().join("pub-empty-base");
    let app_err = run_ota_manifest(
        &base_opts("", Some(assets_dir.clone()), false, pub_dir.join("ota-manifest.json")),
        &env,
    )
    .unwrap_err();
    assert!(app_err.contains("non-empty `app_id`"), "{app_err}");

    // 2. Non-empty `assets.nvmanifest` WITHOUT `--assets-dir` and WITHOUT `--external-assets` MUST fail!
    let omit_err = run_ota_manifest(
        &base_opts("com.acme.studio", None, false, pub_dir.join("ota-manifest.json")),
        &env,
    )
    .unwrap_err();
    assert!(omit_err.contains("--assets-dir") && omit_err.contains("--external-assets"), "{omit_err}");

    // 3. With `--external-assets`, omitting `--assets-dir` is explicitly allowed.
    let ext_dir = tmp.path().join("pub-external");
    run_ota_manifest(
        &base_opts("com.acme.studio", None, true, ext_dir.join("ota-manifest.json")),
        &env,
    )
    .unwrap();

    // 4. With `--assets-dir` and empty `AssetManifest::base_url`, blob is staged and registered at
    //    `<parent_of_assets_url>/assets/<sha256>/<rel_path>`!
    run_ota_manifest(
        &base_opts("com.acme.studio", Some(assets_dir), false, pub_dir.join("ota-manifest.json")),
        &env,
    )
    .unwrap();
    let plan = ReleasePublicationPlan::read_file(&pub_dir.join(RELEASE_PLAN_FILENAME)).unwrap();
    assert_eq!(plan.app_id, "com.acme.studio");
    let asset_entry = plan
        .files
        .iter()
        .find(|f| f.relative_path == format!("assets/{logo_sha}/icons/logo.png"))
        .expect("empty-base OTA asset entry in release-plan.json");
    assert_eq!(
        asset_entry.public_url,
        format!("https://cdn.acme.invalid/releases/beta/2.0.0/assets/{logo_sha}/icons/logo.png")
    );
    assert_eq!(
        asset_entry.object_key,
        format!("beta/2.0.0/assets/{logo_sha}/icons/logo.png")
    );
    assert!(pub_dir.join(asset_entry.resolved_local_path()).is_file());
}

#[test]
fn pre_write_conflict_validation_leaves_existing_feeds_and_sidecars_untouched() {
    let tmp = tempfile::tempdir().unwrap();
    let env = MapEnv::default();
    let out_dir = tmp.path().join("publish");

    let mac_v1 = tmp.path().join("mac-v1");
    let dmg_v1 = write_artifact(&mac_v1, "Acme-1.0.0-macos-arm64.dmg", "dmg", "macos", "aarch64", b"dmg-v1");
    let pm_v1 = mac_v1.join("package-artifacts.json");
    fs::write(
        &pm_v1,
        serde_json::to_string_pretty(&ReleasePackageManifest {
            schema_version: 1,
            app_name: "Acme".to_owned(),
            app_id: "com.acme.studio".to_owned(),
            version: "1.0.0".to_owned(),
            channel: "stable".to_owned(),
            artifacts: vec![dmg_v1],
        })
        .unwrap(),
    )
    .unwrap();

    let web_v1 = tmp.path().join("web-v1");
    fs::create_dir_all(&web_v1).unwrap();
    fs::write(web_v1.join("index.html"), b"<h1>v1</h1>").unwrap();

    run_manifest(
        &ManifestOptions {
            package_manifests: vec![pm_v1],
            artifact_dirs: Vec::new(),
            version: None,
            app_id: None,
            sequence: 1,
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
                web_dir: web_v1,
                base_url: None,
                cache_prefix: None,
            }),
            dry_run: false,
        },
        &env,
    )
    .unwrap();

    let orig_latest = fs::read(out_dir.join("latest.json")).unwrap();
    let orig_appcast = fs::read(out_dir.join("appcast.xml")).unwrap();
    let orig_sw = fs::read(out_dir.join("sw-manifest.json")).unwrap();
    let orig_pwa_index = fs::read(out_dir.join("pwa/index.html")).unwrap();
    let orig_plan = fs::read(out_dir.join(RELEASE_PLAN_FILENAME)).unwrap();

    // Now attempt to publish a CONFLICTING v2.0.0 release with sparkle + sw-manifest into `out_dir`!
    let mac_v2 = tmp.path().join("mac-v2");
    let dmg_v2 = write_artifact(&mac_v2, "Acme-2.0.0-macos-arm64.dmg", "dmg", "macos", "aarch64", b"dmg-v2");
    let pm_v2 = mac_v2.join("package-artifacts.json");
    fs::write(
        &pm_v2,
        serde_json::to_string_pretty(&ReleasePackageManifest {
            schema_version: 1,
            app_name: "Acme".to_owned(),
            app_id: "com.acme.studio".to_owned(),
            version: "2.0.0".to_owned(),
            channel: "stable".to_owned(),
            artifacts: vec![dmg_v2],
        })
        .unwrap(),
    )
    .unwrap();
    let web_v2 = tmp.path().join("web-v2");
    fs::create_dir_all(&web_v2).unwrap();
    fs::write(web_v2.join("index.html"), b"<h1>CORRUPTED-V2</h1>").unwrap();

    let err = run_manifest(
        &ManifestOptions {
            package_manifests: vec![pm_v2],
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
                web_dir: web_v2,
                base_url: None,
                cache_prefix: None,
            }),
            dry_run: false,
        },
        &env,
    )
    .unwrap_err();
    assert!(err.contains("conflicting existing release-plan.json"), "{err}");

    // EVERY SINGLE existing file on disk MUST remain byte-for-byte untouched!
    assert_eq!(fs::read(out_dir.join("latest.json")).unwrap(), orig_latest);
    assert_eq!(fs::read(out_dir.join("appcast.xml")).unwrap(), orig_appcast);
    assert_eq!(fs::read(out_dir.join("sw-manifest.json")).unwrap(), orig_sw);
    assert_eq!(fs::read(out_dir.join("pwa/index.html")).unwrap(), orig_pwa_index);
    assert_eq!(fs::read(out_dir.join(RELEASE_PLAN_FILENAME)).unwrap(), orig_plan);
}

#[test]
fn closed_release_plan_preserves_store_packages_installers_sidecars_and_unique_pwa_entries() {
    let tmp = tempfile::tempdir().unwrap();
    let env = MapEnv::default();
    let dist_dir = tmp.path().join("dist");
    let pub_dir = tmp.path().join("publish");
    fs::create_dir_all(&pub_dir).unwrap();

    let lin_tar = write_artifact(&dist_dir, "Acme-2.0.0-linux-x86_64.tar.zst", "tar-zst", "linux", "x86_64", b"tar");
    let lin_deb = write_artifact(&dist_dir, "Acme-2.0.0-linux-amd64.deb", "deb", "linux", "x86_64", b"deb");
    let aab = write_artifact(&dist_dir, "Acme-2.0.0.aab", "aab", "android", "universal", b"aab-bytes");
    let ipa = write_artifact(&dist_dir, "Acme-2.0.0.ipa", "ipa", "ios", "arm64", b"ipa-bytes");
    let pm = dist_dir.join("package-artifacts.json");
    fs::write(
        &pm,
        serde_json::to_string_pretty(&ReleasePackageManifest {
            schema_version: 1,
            app_name: "Acme".to_owned(),
            app_id: "com.acme.studio".to_owned(),
            version: "2.0.0".to_owned(),
            channel: "stable".to_owned(),
            artifacts: vec![lin_tar, lin_deb, aab, ipa],
        })
        .unwrap(),
    )
    .unwrap();

    // Stage SHA256SUMS.txt + .sig sidecar in pub_dir.
    fs::write(pub_dir.join("SHA256SUMS.txt"), b"0000  Acme-2.0.0-linux-x86_64.tar.zst\n").unwrap();
    fs::write(pub_dir.join("Acme-2.0.0-linux-x86_64.tar.zst.sig"), b"SIG\n").unwrap();

    let web_dir = tmp.path().join("pwa");
    fs::create_dir_all(&web_dir).unwrap();
    fs::write(web_dir.join("index.html"), b"<html></html>").unwrap();
    fs::write(web_dir.join("app.wasm"), b"\0asm\x01\x00\x00\x00").unwrap();
    fs::write(web_dir.join("app.0123456789abcdef.wasm"), b"\0asm\x01\x00\x00\x00").unwrap();
    fs::write(web_dir.join("sw.js"), b"// sw").unwrap();

    let rep = run_manifest(
        &ManifestOptions {
            package_manifests: vec![pm],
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
            out: pub_dir.join("latest.json"),
            sparkle: None,
            appinstaller: None,
            sw_manifest: Some(SwManifestEmitConfig {
                out: pub_dir.join("sw-manifest.json"),
                web_dir,
                base_url: None,
                cache_prefix: None,
            }),
            dry_run: false,
        },
        &env,
    )
    .unwrap();

    // `latest.json` MUST ONLY contain updater-eligible desktop payloads (no `.aab` / `.ipa`).
    assert!(rep.payload.platforms.contains_key("linux-x86_64"));
    assert!(!rep.payload.platforms.keys().any(|k| k.starts_with("android") || k.starts_with("ios")));

    // `release-plan.json` MUST contain ALL artifacts including `.deb`, `.aab`, `.ipa`, `.sig`, `SHA256SUMS.txt`, and `pwa/*`!
    let plan = ReleasePublicationPlan::read_file(&pub_dir.join(RELEASE_PLAN_FILENAME)).unwrap();
    let find = |rel: &str| plan.files.iter().find(|f| f.relative_path == rel);
    assert!(find("Acme-2.0.0-linux-x86_64.tar.zst").is_some());
    assert!(find("Acme-2.0.0-linux-amd64.deb").is_some());
    assert!(find("Acme-2.0.0-linux-x86_64.tar.zst.sig").is_some());
    assert!(find("SHA256SUMS.txt").is_some());
    assert_eq!(find("Acme-2.0.0.aab").expect("aab in plan").role, ReleaseArtifactRole::StorePackage);
    assert_eq!(find("Acme-2.0.0.ipa").expect("ipa in plan").role, ReleaseArtifactRole::StorePackage);

    // Zero duplicate `sw-manifest.json` entries in release-plan.json; mutable web entrypoints have `immutable == false`.
    let sw_entries: Vec<_> = plan
        .files
        .iter()
        .filter(|f| f.relative_path.ends_with("sw-manifest.json"))
        .collect();
    assert_eq!(sw_entries.len(), 1, "must not duplicate sw-manifest.json: {sw_entries:?}");
    assert_eq!(sw_entries[0].relative_path, "pwa/sw-manifest.json");
    assert!(!find("pwa/index.html").unwrap().immutable);
    assert!(!find("pwa/app.wasm").unwrap().immutable);
    assert!(!find("pwa/sw.js").unwrap().immutable);
    assert!(find("pwa/app.0123456789abcdef.wasm").unwrap().immutable);
}
