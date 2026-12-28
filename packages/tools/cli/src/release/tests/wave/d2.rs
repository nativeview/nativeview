//! Targeted unit tests for Astra Wave D2 remediation:
//! - P0-A/P1-2: Linux dual-format manifest (`tar.zst` + `AppImage`) with explicit `format` metadata.
//! - P0-E: Staging and registering ALL managed OTA assets (including nested same-basename files).
//! - P0-F: Conflict-rejecting `ReleasePublicationPlan::upsert_and_write` + `{{version}}` channel isolation.
//! - P2-4: Atomic signing rollback for both `force = false` and `force = true`.

use std::fs;

use nativeview_assets::{AssetManifest, AssetManifestEntry, ASSET_FLAG_BUNDLED};
use nativeview_hash::sha256_bytes;

use crate::net::MapEnv;
use crate::release::*;

use super::super::{minimal_valid_wasm, write_artifact};

#[test]
fn release_plan_rejects_conflicting_release_identity_and_preserves_existing_file() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("publish");

    let layout_v1 = ReleasePublicationLayout::from_base_url("https://cdn.acme.invalid", "stable", "1.0.0").unwrap();
    let mut plan_v1 = ReleasePublicationPlan::new("com.acme.studio", "stable", "1.0.0", &layout_v1);
    plan_v1.upsert_entry(ReleasePublicationEntry {
        relative_path: "latest.json".to_owned(),
        local_path: None,
        object_key: "latest.json".to_owned(),
        public_url: "https://cdn.acme.invalid/latest.json".to_owned(),
        sha256: "a".repeat(64),
        size_bytes: 12,
        immutable: false,
        target: None,
        arch: None,
        role: ReleaseArtifactRole::ReleaseAsset,
    })
    .unwrap();
    let plan_path = plan_v1.upsert_and_write(&dir).unwrap();
    let original_raw = fs::read_to_string(&plan_path).unwrap();

    // Same identity merges cleanly.
    let mut plan_v1_ota = ReleasePublicationPlan::new("com.acme.studio", "stable", "1.0.0", &layout_v1);
    plan_v1_ota.upsert_entry(ReleasePublicationEntry {
        relative_path: "ota-manifest.json".to_owned(),
        local_path: None,
        object_key: "ota-manifest.json".to_owned(),
        public_url: "https://cdn.acme.invalid/ota-manifest.json".to_owned(),
        sha256: "b".repeat(64),
        size_bytes: 16,
        immutable: false,
        target: None,
        arch: None,
        role: ReleaseArtifactRole::ReleaseAsset,
    })
    .unwrap();
    plan_v1_ota.upsert_and_write(&dir).unwrap();
    let merged = ReleasePublicationPlan::read_file(&plan_path).unwrap();
    assert_eq!(merged.files.len(), 2);

    // Different version MUST fail cleanly without clobbering existing plan!
    let layout_v2 = ReleasePublicationLayout::from_base_url("https://cdn.acme.invalid", "stable", "2.0.0").unwrap();
    let mut plan_v2 = ReleasePublicationPlan::new("com.acme.studio", "stable", "2.0.0", &layout_v2);
    plan_v2.upsert_entry(ReleasePublicationEntry {
        relative_path: "latest.json".to_owned(),
        local_path: None,
        object_key: "latest.json".to_owned(),
        public_url: "https://cdn.acme.invalid/latest.json".to_owned(),
        sha256: "c".repeat(64),
        size_bytes: 12,
        immutable: false,
        target: None,
        arch: None,
        role: ReleaseArtifactRole::ReleaseAsset,
    })
    .unwrap();
    let ver_err = plan_v2.upsert_and_write(&dir).unwrap_err();
    assert!(ver_err.contains("conflicting") && ver_err.contains("1.0.0") && ver_err.contains("2.0.0"), "{ver_err}");

    // Different channel MUST fail cleanly!
    let layout_beta = ReleasePublicationLayout::from_base_url("https://cdn.acme.invalid", "beta", "1.0.0").unwrap();
    let plan_beta = ReleasePublicationPlan::new("com.acme.studio", "beta", "1.0.0", &layout_beta);
    let ch_err = plan_beta.upsert_and_write(&dir).unwrap_err();
    assert!(ch_err.contains("conflicting") && ch_err.contains("beta"), "{ch_err}");

    // Different app_id MUST fail cleanly!
    let plan_other = ReleasePublicationPlan::new("com.other.app", "stable", "1.0.0", &layout_v1);
    let app_err = plan_other.upsert_and_write(&dir).unwrap_err();
    assert!(app_err.contains("conflicting") && app_err.contains("com.other.app"), "{app_err}");

    // Original merged plan on disk remains intact (2 files, version 1.0.0).
    let after = ReleasePublicationPlan::read_file(&plan_path).unwrap();
    assert_eq!(after.version, "1.0.0");
    assert_eq!(after.channel, "stable");
    assert_eq!(after.files.len(), 2);
    assert!(original_raw.contains("latest.json"));
}

#[test]
fn version_templated_base_url_isolates_non_stable_channel_from_stable() {
    let stable = ReleasePublicationLayout::from_base_url(
        "https://cdn.acme.invalid/releases/{{version}}",
        "stable",
        "2.0.0",
    )
    .unwrap();
    let beta = ReleasePublicationLayout::from_base_url(
        "https://cdn.acme.invalid/releases/{{version}}",
        "beta",
        "2.0.0",
    )
    .unwrap();

    assert_eq!(stable.artifact_url("Acme.dmg"), "https://cdn.acme.invalid/releases/2.0.0/Acme.dmg");
    assert_eq!(stable.feed_url("latest.json"), "https://cdn.acme.invalid/releases/2.0.0/latest.json");
    assert_eq!(stable.artifact_object_key("Acme.dmg"), "Acme.dmg");
    assert_eq!(stable.feed_object_key("latest.json"), "latest.json");

    assert_eq!(beta.artifact_url("Acme.dmg"), "https://cdn.acme.invalid/releases/2.0.0/beta/Acme.dmg");
    assert_eq!(beta.feed_url("latest.json"), "https://cdn.acme.invalid/releases/2.0.0/beta/latest.json");
    assert_eq!(beta.artifact_object_key("Acme.dmg"), "beta/Acme.dmg");
    assert_eq!(beta.feed_object_key("latest.json"), "beta/latest.json");
    assert_ne!(stable.artifact_object_key("Acme.dmg"), beta.artifact_object_key("Acme.dmg"));
    assert_ne!(stable.feed_object_key("latest.json"), beta.feed_object_key("latest.json"));
    assert_eq!(
        beta.url_to_object_key(&beta.artifact_url("Acme.dmg")).as_deref(),
        Some("beta/Acme.dmg")
    );
    assert_eq!(
        beta.url_to_object_key(&beta.feed_url("latest.json")).as_deref(),
        Some("beta/latest.json")
    );
}

#[test]
fn linux_manifest_emits_dual_tar_zst_and_appimage_entries_with_exact_format_metadata() {
    let tmp = tempfile::tempdir().unwrap();
    let env = MapEnv::default();

    // 1. Both `.tar.zst` and `.AppImage` present for linux-x86_64.
    let dual_dir = tmp.path().join("dual");
    let tar_zst = write_artifact(&dual_dir, "Acme-2.0.0-linux-x86_64.tar.zst", "tar-zst", "linux", "x86_64", b"tar-bytes");
    let appimg = write_artifact(&dual_dir, "Acme-2.0.0-linux-x86_64.AppImage", "appimage", "linux", "x86_64", b"appimage-bytes");
    let dual_pm = dual_dir.join("package-artifacts.json");
    fs::write(
        &dual_pm,
        serde_json::to_string_pretty(&ReleasePackageManifest {
            schema_version: 1,
            app_name: "Acme".to_owned(),
            app_id: "com.acme.studio".to_owned(),
            version: "2.0.0".to_owned(),
            channel: "stable".to_owned(),
            artifacts: vec![tar_zst, appimg.clone()],
        })
        .unwrap(),
    )
    .unwrap();

    let dual_rep = run_manifest(
        &ManifestOptions {
            package_manifests: vec![dual_pm],
            artifact_dirs: Vec::new(),
            version: None,
            app_id: None,
            sequence: 2,
            channel: None,
            base_url: "https://cdn.acme.invalid/releases".to_owned(),
            notes: None,
            rollout_percent: 100,
            mandatory: false,
            expires_hours: 24,
            published_at: Some(1_750_000_000),
            key_id: None,
            delta_dir: None,
            private_key: None,
            out: tmp.path().join("out-dual/latest.json"),
            sparkle: None,
            appinstaller: None,
            sw_manifest: None,
            dry_run: true,
        },
        &env,
    )
    .unwrap();
    let primary = &dual_rep.payload.platforms["linux-x86_64"];
    assert_eq!(primary.format.as_deref(), Some("tar.zst"));
    assert!(primary.url.ends_with("Acme-2.0.0-linux-x86_64.tar.zst"));
    let secondary = &dual_rep.payload.platforms["linux-x86_64-appimage"];
    assert_eq!(secondary.format.as_deref(), Some("appimage"));
    assert!(secondary.url.ends_with("Acme-2.0.0-linux-x86_64.AppImage"));

    // 2. AppImage-only Linux inventory promotes AppImage to `linux-x86_64` with `format: "appimage"`.
    let sole_dir = tmp.path().join("sole");
    let sole_appimg = write_artifact(&sole_dir, "Acme-2.0.0-linux-x86_64.AppImage", "appimage", "linux", "x86_64", b"appimage-sole");
    let sole_pm = sole_dir.join("package-artifacts.json");
    fs::write(
        &sole_pm,
        serde_json::to_string_pretty(&ReleasePackageManifest {
            schema_version: 1,
            app_name: "Acme".to_owned(),
            app_id: "com.acme.studio".to_owned(),
            version: "2.0.0".to_owned(),
            channel: "stable".to_owned(),
            artifacts: vec![sole_appimg],
        })
        .unwrap(),
    )
    .unwrap();
    let sole_rep = run_manifest(
        &ManifestOptions {
            package_manifests: vec![sole_pm],
            artifact_dirs: Vec::new(),
            version: None,
            app_id: None,
            sequence: 2,
            channel: None,
            base_url: "https://cdn.acme.invalid/releases".to_owned(),
            notes: None,
            rollout_percent: 100,
            mandatory: false,
            expires_hours: 24,
            published_at: Some(1_750_000_000),
            key_id: None,
            delta_dir: None,
            private_key: None,
            out: tmp.path().join("out-sole/latest.json"),
            sparkle: None,
            appinstaller: None,
            sw_manifest: None,
            dry_run: true,
        },
        &env,
    )
    .unwrap();
    assert_eq!(sole_rep.payload.platforms["linux-x86_64"].format.as_deref(), Some("appimage"));
    assert!(!sole_rep.payload.platforms.contains_key("linux-x86_64-appimage"));
}

#[test]
fn ota_manifest_stages_and_registers_all_nested_same_basename_assets_in_release_plan() {
    let tmp = tempfile::tempdir().unwrap();
    let env = MapEnv::default();

    let pub_dir = tmp.path().join("publish");
    fs::create_dir_all(&pub_dir).unwrap();
    let wasm_bytes = minimal_valid_wasm(9);
    let wasm_path = tmp.path().join("guest.wasm");
    fs::write(&wasm_path, &wasm_bytes).unwrap();
    let meta_path = tmp.path().join("wasm-guest-meta.json");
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

    // Two nested assets sharing basename `logo.png`!
    let assets_dir = tmp.path().join("ota-assets");
    fs::create_dir_all(assets_dir.join("icons")).unwrap();
    fs::create_dir_all(assets_dir.join("media")).unwrap();
    let icon_logo = b"PNG-ICON-LOGO-DATA".to_vec();
    let media_logo = b"PNG-MEDIA-LOGO-DIFFERENT-DATA".to_vec();
    fs::write(assets_dir.join("icons/logo.png"), &icon_logo).unwrap();
    fs::write(assets_dir.join("media/logo.png"), &media_logo).unwrap();
    let icon_sha = sha256_bytes_hex(&icon_logo);
    let media_sha = sha256_bytes_hex(&media_logo);

    let nv_manifest = AssetManifest::new(
        "https://cdn.acme.invalid/releases/beta/2.0.0/assets",
        vec![
            AssetManifestEntry::new("icons/logo.png", sha256_bytes(&icon_logo), icon_logo.len() as u64, ASSET_FLAG_BUNDLED).unwrap(),
            AssetManifestEntry::new("media/logo.png", sha256_bytes(&media_logo), media_logo.len() as u64, ASSET_FLAG_BUNDLED).unwrap(),
        ],
    )
    .unwrap();
    let assets_manifest_path = tmp.path().join("assets.nvmanifest");
    fs::write(&assets_manifest_path, nv_manifest.encode().unwrap()).unwrap();

    let ota_out = pub_dir.join("ota-manifest.json");
    run_ota_manifest(
        &OtaManifestOptions {
            app_id: "com.acme.studio".to_owned(),
            guest_meta_path: meta_path,
            wasm_path: Some(wasm_path),
            assets_manifest_path: Some(assets_manifest_path),
            assets_dir: Some(assets_dir),
            external_assets: false,
            version: "2.0.0".to_owned(),
            sequence: 4,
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
            out: ota_out.clone(),
            dry_run: false,
        },
        &env,
    )
    .unwrap();

    // Both content-addressed files MUST be staged into `pub_dir` without manual copying!
    let staged_icon = pub_dir.join(format!("2.0.0/assets/{icon_sha}/icons/logo.png"));
    let staged_media = pub_dir.join(format!("2.0.0/assets/{media_sha}/media/logo.png"));
    assert_eq!(fs::read(&staged_icon).unwrap(), icon_logo);
    assert_eq!(fs::read(&staged_media).unwrap(), media_logo);

    // And BOTH MUST be registered in `release-plan.json` with distinct channel-isolated object_keys!
    let plan = ReleasePublicationPlan::read_file(&pub_dir.join(RELEASE_PLAN_FILENAME)).unwrap();
    let icon_entry = plan
        .files
        .iter()
        .find(|f| f.relative_path == format!("assets/{icon_sha}/icons/logo.png"))
        .expect("icon asset entry in release-plan.json");
    assert_eq!(icon_entry.object_key, format!("beta/2.0.0/assets/{icon_sha}/icons/logo.png"));
    assert_eq!(icon_entry.local_path.as_deref(), Some(format!("2.0.0/assets/{icon_sha}/icons/logo.png").as_str()));
    assert_eq!(icon_entry.sha256, icon_sha);
    assert!(icon_entry.immutable);

    let media_entry = plan
        .files
        .iter()
        .find(|f| f.relative_path == format!("assets/{media_sha}/media/logo.png"))
        .expect("media asset entry in release-plan.json");
    assert_eq!(media_entry.object_key, format!("beta/2.0.0/assets/{media_sha}/media/logo.png"));
    assert_eq!(media_entry.local_path.as_deref(), Some(format!("2.0.0/assets/{media_sha}/media/logo.png").as_str()));
    assert_eq!(media_entry.sha256, media_sha);
    assert!(media_entry.immutable);
}

#[test]
fn sign_atomic_force_rolls_back_previous_files_and_cleans_temps_on_mid_batch_failure() {
    let tmp = tempfile::tempdir().unwrap();
    let kp = generate_ed25519_keypair().unwrap();
    let env = MapEnv::default();

    let dir = tmp.path().join("dist");
    fs::create_dir_all(&dir).unwrap();
    let a = dir.join("a.bin");
    fs::write(&a, b"payload-a").unwrap();

    // Pre-existing valid signature for a.bin that must be restored if SHA256SUMS.txt rename fails!
    let a_sig = sig_path_for(&a);
    fs::write(&a_sig, "OLD-SIG-SENTINEL\n").unwrap();

    // Put a non-empty directory at `SHA256SUMS.txt` so `fs::rename(tmp, sums_path)` fails mid-batch
    // AFTER `a.bin.sig` has already been overwritten during `force = true`!
    let sums_dir = dir.join(SHA256SUMS_FILENAME);
    fs::create_dir_all(&sums_dir).unwrap();
    fs::write(sums_dir.join("blocker"), b"x").unwrap();

    let err = run_sign(
        &SignOptions {
            inputs: vec![dir.clone()],
            sums_out: None,
            private_key: Some(PrivateKeySource::Secret(crate::net::SecretValue::new("KEY", kp.pkcs8_pem))),
            force: true,
            dry_run: false,
        },
        &env,
    )
    .unwrap_err();
    assert!(err.contains("failed publishing"), "{err}");

    // Rollback MUST have restored `a.bin.sig` from `.nvbak` and cleaned up all `.nvtmp`/`.nvbak` files!
    assert_eq!(fs::read_to_string(&a_sig).unwrap(), "OLD-SIG-SENTINEL\n");
    let leftovers: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".nvtmp") || n.ends_with(".nvbak"))
        .collect();
    assert!(leftovers.is_empty(), "leftover staging/backup files: {leftovers:?}");
}
