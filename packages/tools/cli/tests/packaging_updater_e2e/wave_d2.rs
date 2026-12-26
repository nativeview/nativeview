//! Wave D2 end-to-end checks for `packaging_updater_e2e.rs`:
//! - Conflicting `release-plan.json` rejection.
//! - Version-templated `{{version}}` channel isolation.
//! - Closed `release-plan.json` S3 deployment + nested same-basename asset preservation.
//! - Channel-isolated GitHub release tags (`v2.0.0-beta`).

use std::fs;
use std::path::Path;
use std::process::Command;

use nativeview_cli::release::{ReleasePublicationPlan, RELEASE_PLAN_FILENAME};

use super::helpers::run_nv;

fn path_str(path: &Path) -> &str {
    path.to_str().expect("utf-8 test path")
}

fn run_nv_expect_fail(cwd: &Path, args: &[&str], envs: &[(&str, &str)]) -> String {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_nv"));
    cmd.current_dir(cwd).args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("spawn nv binary");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        !out.status.success(),
        "expected nv {args:?} to fail, but it succeeded!\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    format!("{stdout}\n{stderr}")
}

pub fn verify_wave_d2_release_plan_and_channel_invariants(
    root: &Path,
    app_v2: &Path,
    pub_dir: &Path,
    priv_key: &Path,
    expected_asset_entries: &[(&str, &str)],
) {
    // 1. Verify ALL OTA asset blobs (including nested same-basename `icons/logo.png` + `media/logo.png`)
    //    are registered in `pub_dir/release-plan.json` with `immutable == true` and exact local_path.
    let plan_path = pub_dir.join(RELEASE_PLAN_FILENAME);
    let plan = ReleasePublicationPlan::read_file(&plan_path).expect("read stable release-plan.json");
    for (rel_path, sha) in expected_asset_entries {
        let expected_rel = format!("assets/{sha}/{rel_path}");
        let entry_opt = plan.files.iter().find(|e| e.relative_path == expected_rel);
        assert!(
            entry_opt.is_some(),
            "release-plan.json missing OTA asset entry '{expected_rel}': {plan:#?}"
        );
        let entry = entry_opt.expect("verified OTA asset entry");
        assert!(entry.immutable, "OTA asset entry '{expected_rel}' must be immutable");
        assert_eq!(entry.sha256, *sha);
        assert_eq!(entry.object_key, format!("2.0.0/assets/{sha}/{rel_path}"));
        assert_eq!(
            entry.local_path.as_deref(),
            Some(format!("2.0.0/assets/{sha}/{rel_path}").as_str())
        );
        assert!(
            pub_dir.join(entry.resolved_local_path()).is_file(),
            "staged OTA asset missing on disk at '{}'",
            pub_dir.join(entry.resolved_local_path()).display()
        );
    }

    // 2. Closed `release-plan.json` + nested same-basename S3 preservation:
    //    drop an unplanned stray file into `pub_dir` and verify `nv deploy s3 --dry-run`
    //    uploads BOTH `icons/logo.png` and `media/logo.png` AND ignores the stray file!
    let stray = pub_dir.join("unplanned-stray-debug.tar.zst");
    fs::write(&stray, b"stray-must-never-be-deployed").expect("write stray file");
    let s3_plan_out = run_nv(
        app_v2,
        &["deploy", "s3", "--artifacts", path_str(pub_dir), "--version", "2.0.0", "--dry-run"],
        &[
            ("NV_S3_BUCKET", "acme-releases-bucket"),
            ("NV_S3_ENDPOINT", "https://r2.acme.invalid"),
            ("NV_S3_ACCESS_KEY_ID", "AKIA_CLOSED_TEST"),
            ("NV_S3_SECRET_ACCESS_KEY", "SECRET_CLOSED_TEST"),
        ],
    );
    let _ = fs::remove_file(&stray);
    for (rel_path, sha) in expected_asset_entries {
        let key = format!("releases/acme/2.0.0/assets/{sha}/{rel_path}");
        assert!(
            s3_plan_out.contains(&key),
            "S3 deploy plan from release-plan.json missing nested asset key '{key}':\n{s3_plan_out}"
        );
    }
    assert!(
        !s3_plan_out.contains("unplanned-stray-debug.tar.zst"),
        "closed release-plan.json must NEVER sweep unplanned stray files:\n{s3_plan_out}"
    );

    // 3. Conflicting `release-plan.json` rejection: publishing a different version (2.1.0)
    //    into `pub_dir` MUST fail loudly and leave `pub_dir/release-plan.json` intact!
    let original_plan_bytes = fs::read(&plan_path).expect("read original release-plan.json");
    let conflict_art_dir = root.join("conflict-artifacts");
    fs::create_dir_all(&conflict_art_dir).expect("mkdir conflict-artifacts");
    fs::write(conflict_art_dir.join("acme-studio-2.1.0-linux-x86_64.tar.zst"), b"v210-tar")
        .expect("write conflict tar");
    let ver_conflict_err = run_nv_expect_fail(
        app_v2,
        &[
            "release", "manifest",
            "--artifacts", path_str(&conflict_art_dir),
            "--version", "2.1.0", "--sequence", "9", "--channel", "stable",
            "--base-url", "https://cdn.acme.invalid/releases",
            "--key-id", "prod-e2e", "--private-key", path_str(priv_key),
            "--out-dir", path_str(pub_dir),
        ],
        &[],
    );
    assert!(
        ver_conflict_err.contains("conflicting") && ver_conflict_err.contains("release-plan.json"),
        "expected conflicting release-plan.json error:\n{ver_conflict_err}"
    );
    assert_eq!(
        fs::read(&plan_path).expect("re-read release-plan.json"),
        original_plan_bytes,
        "conflicting manifest write must leave original release-plan.json untouched"
    );

    // 4. Version-templated `{{version}}` channel isolation + channel-isolated GitHub tag (`v2.0.0-beta`).
    let beta_tpl_art_dir = root.join("beta-tpl-artifacts");
    fs::create_dir_all(&beta_tpl_art_dir).expect("mkdir beta-tpl-artifacts");
    let beta_tar_name = "acme-studio-2.0.0-linux-x86_64.tar.zst";
    fs::write(beta_tpl_art_dir.join(beta_tar_name), b"beta-tpl-tar-bytes")
        .expect("write beta-tpl tar");
    let beta_tpl_pub = root.join("published-beta-tpl");
    fs::create_dir_all(&beta_tpl_pub).expect("mkdir published-beta-tpl");
    run_nv(
        app_v2,
        &[
            "release", "manifest",
            "--artifacts", path_str(&beta_tpl_art_dir),
            "--version", "2.0.0", "--sequence", "5", "--channel", "beta",
            "--base-url", "https://cdn.acme.invalid/releases/{{version}}",
            "--key-id", "prod-e2e", "--private-key", path_str(priv_key),
            "--out-dir", path_str(&beta_tpl_pub),
        ],
        &[],
    );
    let beta_tpl_plan = ReleasePublicationPlan::read_file(&beta_tpl_pub.join(RELEASE_PLAN_FILENAME))
        .expect("read beta templated release-plan.json");
    let beta_art = beta_tpl_plan
        .files
        .iter()
        .find(|f| f.relative_path == beta_tar_name)
        .expect("beta artifact entry");
    assert_eq!(beta_art.object_key, format!("beta/{beta_tar_name}"));
    assert_eq!(
        beta_art.public_url,
        format!("https://cdn.acme.invalid/releases/2.0.0/beta/{beta_tar_name}")
    );
    let beta_feed = beta_tpl_plan
        .files
        .iter()
        .find(|f| f.relative_path == "latest.json")
        .expect("beta feed entry");
    assert_eq!(beta_feed.object_key, "beta/latest.json");

    // Stage the beta archive inside `beta_tpl_pub` so `nv deploy github --dry-run` validates all files.
    fs::copy(beta_tpl_art_dir.join(beta_tar_name), beta_tpl_pub.join(beta_tar_name))
        .expect("stage beta tar");
    let gh_beta_out = run_nv(
        app_v2,
        &[
            "deploy", "github",
            "--artifacts", path_str(&beta_tpl_pub),
            "--version", "2.0.0", "--dry-run",
        ],
        &[("GITHUB_TOKEN", "ghp_BETA_TAG_ISOLATION_TEST")],
    );
    assert!(
        gh_beta_out.contains("v2.0.0-beta"),
        "beta GitHub deploy must isolate tag as v2.0.0-beta:\n{gh_beta_out}"
    );
}

pub fn exercise_ota_slot_promotion_and_crash_rollback(
    root: &Path,
    update_id: &str,
    wasm_bytes: &[u8],
    wasm_sha: &str,
    assets_manifest_path: &Path,
    assets: &[(&str, &[u8])],
) {
    use nativeview_hash::sha256_hex;
    use nativeview_updater::ota::slots::{BootToken, OtaSlotManager, SlotId};
    use nativeview_updater::MAX_BOOT_ATTEMPTS;

    let asset_manifest_bytes = fs::read(assets_manifest_path).expect("read assets.nvmanifest");
    let asset_manifest_sha = sha256_hex(&asset_manifest_bytes);
    let mut slots = OtaSlotManager::open_scoped(
        root.join("ota-slot-test"), "com.acme.studio", "stable", "1.0.0", 1, None, "fp-e2e-1",
    )
    .expect("open scoped OtaSlotManager");
    let slot_a = slots
        .stage_and_activate_with_assets_manifest(
            update_id, "2.0.0", 2, wasm_bytes, wasm_sha,
            Some(&asset_manifest_bytes), Some(&asset_manifest_sha),
            assets,
        )
        .expect("stage authenticated slot A");
    assert_eq!(slot_a, SlotId::A);
    let boot_a = slots.resolve_boot_slot().expect("resolve boot slot A");
    assert_eq!(boot_a.slot, Some(SlotId::A));
    let forged_token = BootToken {
        slot: boot_a.boot_token.slot,
        update_id: boot_a.boot_token.update_id.clone(),
        generation: boot_a.boot_token.generation.wrapping_add(99),
    };
    assert!(slots.mark_healthy_with_token(&forged_token).is_err(), "forged BootToken must fail");
    slots.mark_healthy_with_token(&boot_a.boot_token).expect("valid BootToken promotes slot A");
    assert_eq!(slots.state().active_slot, Some(SlotId::A));

    let bad_wasm = b"\0asm\x01\x00\x00\x00\x00\x09\x04name\x01\x03bad".to_vec();
    slots
        .stage_and_activate("ota-2.0.1-bad", "2.0.1", 3, &bad_wasm, &sha256_hex(&bad_wasm), &[])
        .expect("stage bad slot B");
    for _ in 0..MAX_BOOT_ATTEMPTS {
        assert_eq!(
            slots.resolve_boot_slot().expect("resolve boot slot B").slot,
            Some(SlotId::B)
        );
    }
    let rollback = slots.resolve_boot_slot().expect("rollback after crash budget");
    assert_eq!(rollback.slot, Some(SlotId::A));
    assert!(slots.state().is_blacklisted("ota-2.0.1-bad"));
}

pub struct PreparedOtaAssets {
    pub assets_dir: std::path::PathBuf,
    pub assets_manifest_path: std::path::PathBuf,
    pub greeting_bytes: Vec<u8>,
    pub greeting_sha: String,
    pub icon_logo_bytes: Vec<u8>,
    pub icon_logo_sha: String,
    pub media_logo_bytes: Vec<u8>,
    pub media_logo_sha: String,
}

/// Prepares `ota-assets/` containing `greeting.txt` plus nested same-basename `icons/logo.png`
/// and `media/logo.png` along with `assets.nvmanifest` (without copying blobs into `pub_dir`, so
/// `nv release ota` must stage and register all of them in `release-plan.json`).
pub fn prepare_nested_ota_assets(
    root: &Path,
    version_dir: &Path,
    server_base_url: &str,
) -> PreparedOtaAssets {
    use nativeview_assets::{AssetManifest, AssetManifestEntry, ASSET_FLAG_BUNDLED};
    use nativeview_hash::{sha256_bytes, sha256_hex};

    let assets_dir = root.join("ota-assets");
    fs::create_dir_all(assets_dir.join("icons")).expect("mkdir ota icons");
    fs::create_dir_all(assets_dir.join("media")).expect("mkdir ota media");
    let greeting_bytes = b"hello-ota-v2-verified".to_vec();
    let icon_logo_bytes = b"PNG-ICON-LOGO-V2".to_vec();
    let media_logo_bytes = b"PNG-MEDIA-LOGO-V2-DIFFERENT".to_vec();
    fs::write(assets_dir.join("greeting.txt"), &greeting_bytes).expect("write greeting");
    fs::write(assets_dir.join("icons/logo.png"), &icon_logo_bytes).expect("write icon logo");
    fs::write(assets_dir.join("media/logo.png"), &media_logo_bytes).expect("write media logo");

    let asset_manifest = AssetManifest::new(
        format!("{server_base_url}/2.0.0/assets"),
        vec![
            AssetManifestEntry::new(
                "greeting.txt",
                sha256_bytes(&greeting_bytes),
                greeting_bytes.len() as u64,
                ASSET_FLAG_BUNDLED,
            )
            .expect("valid greeting asset entry"),
            AssetManifestEntry::new(
                "icons/logo.png",
                sha256_bytes(&icon_logo_bytes),
                icon_logo_bytes.len() as u64,
                ASSET_FLAG_BUNDLED,
            )
            .expect("valid icons/logo.png asset entry"),
            AssetManifestEntry::new(
                "media/logo.png",
                sha256_bytes(&media_logo_bytes),
                media_logo_bytes.len() as u64,
                ASSET_FLAG_BUNDLED,
            )
            .expect("valid media/logo.png asset entry"),
        ],
    )
    .expect("asset manifest");
    let assets_manifest_path = version_dir.join("assets.nvmanifest");
    fs::write(&assets_manifest_path, asset_manifest.encode().expect("encode NVAM0001"))
        .expect("write assets.nvmanifest");
    PreparedOtaAssets {
        assets_dir,
        assets_manifest_path,
        greeting_sha: sha256_hex(&greeting_bytes),
        icon_logo_sha: sha256_hex(&icon_logo_bytes),
        media_logo_sha: sha256_hex(&media_logo_bytes),
        greeting_bytes,
        icon_logo_bytes,
        media_logo_bytes,
    }
}
