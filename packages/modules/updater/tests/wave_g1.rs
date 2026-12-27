//! Wave G1 regression suite covering all Dual-Model Re-Review #6 findings:
//! 1. Native rollback single-reconcile (`nv_updater_reconcile_native_boot_ex` + cached recovery),
//!    `relaunch_executable` handoff, and v2 OTA slot preservation during `AwaitingHealth` (`P0.3`/`B3`).
//! 2. AppImage stable build fingerprint independent of randomized `/tmp/.mount_*` `APPDIR` (`B6`).
//! 3. Deferred process `ACTIVE_BOOT_TOKEN` binding until commit + clear on abort (`P0.8`).
//! 4. Real `pwsh` execution of the Windows detached swapper & rollback scripts verifying CWD
//!    safety, `FileShare::ReadWrite` + `$fs.Lock(0, 1)`, BOM-less UTF-8 JSON, `Confirming`
//!    backup/journal preservation, and crash rollback (`B2`/`P0.4`/`P0.5`).
//! 5. Concurrent Unix parent `swap_and_verify_with_generation_and_commit` + child
//!    `confirm_health_with_commit` with `swap_generation` propagation & zero journal resurrection.
//! 6. Terminal platform store completion wired into `DirectUpdaterEngine` (both async and
//!    synchronous MSIX completion-during-apply latch).
//! 7. Verified OTA asset C ABI (`nv_updater_read_verified_ota_asset` / `nv_updater_free_buffer`)
//!    overriding bundled assets after commit and failing closed on tamper/traversal/size/abort.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use nativeview_abi::{NvHostStatus, NvModStatus};
use nativeview_assets::{ASSET_FLAG_BUNDLED, AssetManifest, AssetManifestEntry};
use nativeview_updater::config::{
    UPDATER_CONFIG_FILENAME, native_build_fingerprint_for, set_embedded_config_json,
};
use nativeview_updater::crypto::{sha256_hex_bytes, sha256_hex_file};
use nativeview_updater::error::UpdaterError;
use nativeview_updater::native::{
    DEFAULT_NATIVE_MAX_BOOT_ATTEMPTS, DesktopSwapper, INSTALL_ROOT_MARKER_FILENAME,
    InstallRootDescriptor, InstallRootTargetKind, NV_UPDATER_PLATFORM_COMPLETION_CANCELLED,
    NV_UPDATER_PLATFORM_COMPLETION_FAILED, NV_UPDATER_PLATFORM_COMPLETION_OK, NoopSwapVerifier,
    PendingSwapRecord, PlatformBridgeApplier, PlatformBridgeHandler, ProcessBootIdentity,
    SwapPhase, SwapPlan, SwapReconcileResult, SwapTargetKind,
    clear_all_active_native_swap_generations, nv_updater_report_platform_completion,
    register_owned_platform_bridge, unregister_platform_bridge,
};
use nativeview_updater::ota::boot_c_api::NV_UPDATER_BOOT_FLAG_OTA_SLOT;
use nativeview_updater::ota::boot_tx::{
    NV_UPDATER_NATIVE_BOOT_AWAITING_HEALTH, NV_UPDATER_NATIVE_BOOT_ROLLED_BACK,
    clear_prepared_ota_boots, nv_updater_abort_ota_boot, nv_updater_commit_ota_boot,
    nv_updater_free_buffer, nv_updater_prepare_ota_boot, nv_updater_read_verified_ota_asset,
    nv_updater_reconcile_native_boot_ex, nv_updater_relaunch_executable,
};
use nativeview_updater::ota::slots::{OtaSlotManager, SlotId};
use nativeview_updater::ota::{active_process_boot_token, clear_process_boot_tokens};
use nativeview_updater::{
    ApplyMode, CheckContext, DirectUpdaterEngine, InstallOrigin, PayloadFormat, PayloadStager,
    StageProgressFn, StagedPayload, UpdateCheckOptions, UpdateInfo, UpdateKind, UpdatePhase,
    UpdateProvider, UpdaterRouter,
};

static GLOBAL_TEST_LOCK: Mutex<()> = Mutex::new(());

fn valid_wasm(tag: u8) -> Vec<u8> {
    vec![0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00, 0x00, 0x02, tag, 0x01]
}

fn sha256_array(bytes: &[u8]) -> [u8; 32] {
    let hex = sha256_hex_bytes(bytes);
    let mut out = [0u8; 32];
    let (pairs, _) = hex.as_bytes().as_chunks::<2>();
    for (slot, chunk) in out.iter_mut().zip(pairs) {
        let s = core::str::from_utf8(chunk).expect("hex pair utf8");
        *slot = u8::from_str_radix(s, 16).expect("hex byte");
    }
    out
}

fn build_manifest(assets: &[(&str, &[u8])]) -> (Vec<u8>, String) {
    let entries = assets
        .iter()
        .map(|&(p, b)| {
            AssetManifestEntry::new(p, sha256_array(b), b.len() as u64, ASSET_FLAG_BUNDLED)
                .expect("manifest entry")
        })
        .collect();
    let raw = AssetManifest::new("", entries)
        .expect("manifest")
        .encode()
        .expect("encode manifest");
    let sha = sha256_hex_bytes(&raw);
    (raw, sha)
}

#[test]
fn g1_1_native_awaiting_health_preserves_v2_ota_slots_and_reconcile_ex_caches_for_prepare() {
    let _guard = GLOBAL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    clear_all_active_native_swap_generations();
    clear_prepared_ota_boots();
    clear_process_boot_tokens();

    let tmp = tempfile::tempdir().expect("wave_g1");
    let data_dir = tmp.path().join("data");
    let install_dir = tmp.path().join("app_root");
    let backup_dir = PathBuf::from(format!("{}.nv_backup", install_dir.display()));
    fs::create_dir_all(&install_dir).expect("wave_g1");
    fs::create_dir_all(&backup_dir).expect("wave_g1");

    let v3_bin = install_dir.join("app");
    let v2_bin = backup_dir.join("app");
    fs::write(&v3_bin, b"\x7fELF\x02\x01\x01\x00-v3-bin").expect("wave_g1");
    fs::write(&v2_bin, b"\x7fELF\x02\x01\x01\x00-v2-bin").expect("wave_g1");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&v3_bin, fs::Permissions::from_mode(0o755)).expect("wave_g1");
        fs::set_permissions(&v2_bin, fs::Permissions::from_mode(0o755)).expect("wave_g1");
    }
    let desc_v3 = InstallRootDescriptor::new(
        "com.acme.preserve", "3.0.0", "app", None, InstallRootTargetKind::LinuxInstallDir,
    ).expect("wave_g1");
    let desc_v2 = InstallRootDescriptor::new(
        "com.acme.preserve", "2.0.0", "app", None, InstallRootTargetKind::LinuxInstallDir,
    ).expect("wave_g1");
    fs::write(install_dir.join(INSTALL_ROOT_MARKER_FILENAME), desc_v3.to_json()).expect("wave_g1");
    fs::write(backup_dir.join(INSTALL_ROOT_MARKER_FILENAME), desc_v2.to_json()).expect("wave_g1");

    // Seed v2's OTA slot A on disk.
    let mut ota_v2 = OtaSlotManager::open_scoped(
        &data_dir, "com.acme.preserve", "stable", "2.0.0", 20, None, "fp-v2",
    ).expect("wave_g1");
    let wasm_v2 = valid_wasm(42);
    let wasm_v2_sha = sha256_hex_bytes(&wasm_v2);
    ota_v2.stage_and_activate("ota-v2-slot", "2.0.1", 5, &wasm_v2, &wasm_v2_sha, &[]).expect("wave_g1");
    let resolved_v2 = ota_v2.resolve_boot_slot().expect("wave_g1");
    ota_v2.mark_healthy_with_token(&resolved_v2.boot_token).expect("wave_g1");
    drop(ota_v2);

    let v2_cfg_json = format!(
        r#"{{"enabled":true,"app_id":"com.acme.preserve","native_version":"2.0.0","native_sequence":20,"native_build_fingerprint":"fp-v2","channel":"stable","data_dir":"{}","target_path":"{}","app_store_id":"222"}}"#,
        data_dir.to_string_lossy().replace('\\', "\\\\"),
        install_dir.to_string_lossy().replace('\\', "\\\\"),
    );
    fs::write(backup_dir.join(UPDATER_CONFIG_FILENAME), &v2_cfg_json).expect("wave_g1");
    let v3_cfg_json = format!(
        r#"{{"enabled":true,"app_id":"com.acme.preserve","native_version":"3.0.0","native_sequence":30,"native_build_fingerprint":"fp-v3","channel":"stable","data_dir":"{}","target_path":"{}","app_store_id":"333"}}"#,
        data_dir.to_string_lossy().replace('\\', "\\\\"),
        install_dir.to_string_lossy().replace('\\', "\\\\"),
    );
    fs::write(install_dir.join(UPDATER_CONFIG_FILENAME), &v3_cfg_json).expect("wave_g1");

    // Phase A: v3 boots in `AwaitingHealth` (boot_attempts = 0 -> 1).
    let swapper = DesktopSwapper::new(data_dir.join("swap"), Box::new(NoopSwapVerifier));
    let cur_sha = std::env::current_exe().ok().and_then(|p| sha256_hex_file(&p).ok());
    swapper.write_pending(&PendingSwapRecord {
        target_path: install_dir.clone(),
        backup_path: backup_dir.clone(),
        from_version: "2.0.0".into(),
        to_version: "3.0.0".into(),
        target_version: "3.0.0".into(),
        to_sequence: 30,
        to_sha256: None,
        expected_exe_sha256: cur_sha.clone(),
        expected_appimage_sha256: None,
        expected_config_sha256: None,
        launcher_pid: Some(0),
        helper_pid: None,
        old_entrypoint: Some(install_dir.join("app")),
        new_entrypoint: Some(install_dir.join("app")),
        archive_path: None,
        kind: SwapTargetKind::LinuxInstallDir,
        phase: SwapPhase::Verifying,
        healthy_marker_path: swapper.healthy_marker_path(),
        swap_generation: 1,
        boot_attempts: 0,
        max_boot_attempts: DEFAULT_NATIVE_MAX_BOOT_ATTEMPTS,
        created_unix_s: 1_760_000_001,
    }).expect("wave_g1");

    set_embedded_config_json(Some(v3_cfg_json.as_bytes())).expect("wave_g1");
    let mut rb = [0u8; 512];
    let mut rl = 0usize;
    // SAFETY: Valid stack buffer and length pointer.
    let rc_await = unsafe { nv_updater_reconcile_native_boot_ex(rb.as_mut_ptr(), rb.len(), &mut rl) };
    assert_eq!(rc_await, NV_UPDATER_NATIVE_BOOT_AWAITING_HEALTH);
    assert_eq!(rl, 0);

    // Prepare OTA during v3's AwaitingHealth -> v3 boots embedded (flags == 0) AND v2's OTA slot A
    // stays 100% intact on disk!
    let (mut tok, mut flags) = (0u64, 0u32);
    let (mut wb, mut ab, mut tb, mut ws, mut asb) = ([0u8; 512], [0u8; 512], [0u8; 128], [0u8; 96], [0u8; 96]);
    let (mut wl, mut al, mut tl, mut wsl, mut asl) = (0usize, 0usize, 0usize, 0usize, 0usize);
    // SAFETY: Valid stack buffers.
    let rc_prep_v3 = unsafe {
        nv_updater_prepare_ota_boot(
            &mut tok, wb.as_mut_ptr(), wb.len(), &mut wl, ab.as_mut_ptr(), ab.len(), &mut al,
            tb.as_mut_ptr(), tb.len(), &mut tl, ws.as_mut_ptr(), ws.len(), &mut wsl,
            asb.as_mut_ptr(), asb.len(), &mut asl, &mut flags,
        )
    };
    assert_eq!(rc_prep_v3, NvModStatus::Ok as i32);
    assert_eq!(tok, 0, "v3 awaiting health should run embedded bundle");
    assert_eq!(flags & NV_UPDATER_BOOT_FLAG_OTA_SLOT, 0);
    assert!(data_dir.join("slots/a/app.wasm").is_file(), "v2 slot A app.wasm MUST NOT be wiped!");

    // Phase B: v3 crashes across MAX_BOOT_ATTEMPTS -> next boot rolls back to v2!
    clear_all_active_native_swap_generations();
    clear_prepared_ota_boots();
    let mut pending = swapper.read_pending().expect("wave_g1").expect("wave_g1");
    pending.boot_attempts = DEFAULT_NATIVE_MAX_BOOT_ATTEMPTS;
    swapper.write_pending(&pending).expect("wave_g1");
    set_embedded_config_json(Some(v3_cfg_json.as_bytes())).expect("wave_g1");

    // SAFETY: Valid stack buffer and length pointer.
    let rc_rb = unsafe { nv_updater_reconcile_native_boot_ex(rb.as_mut_ptr(), rb.len(), &mut rl) };
    assert_eq!(rc_rb, NV_UPDATER_NATIVE_BOOT_ROLLED_BACK);
    let relaunch_str = core::str::from_utf8(&rb[..rl]).expect("wave_g1");
    assert!(
        relaunch_str.ends_with("app"),
        "expected restored relaunch executable path, got `{relaunch_str}`"
    );

    // Calling `nv_updater_prepare_ota_boot` right after `_ex` reuses the cached recovery (restored
    // v2 config!) instead of double-reconciling with v3's embedded config, so v2's OTA slot boots!
    // SAFETY: Valid stack buffers.
    let rc_prep_v2 = unsafe {
        nv_updater_prepare_ota_boot(
            &mut tok, wb.as_mut_ptr(), wb.len(), &mut wl, ab.as_mut_ptr(), ab.len(), &mut al,
            tb.as_mut_ptr(), tb.len(), &mut tl, ws.as_mut_ptr(), ws.len(), &mut wsl,
            asb.as_mut_ptr(), asb.len(), &mut asl, &mut flags,
        )
    };
    assert_eq!(rc_prep_v2, NvModStatus::Ok as i32);
    assert!(tok >= 1, "restored v2 OTA slot must be prepared and intact");
    assert_ne!(flags & NV_UPDATER_BOOT_FLAG_OTA_SLOT, 0);
    assert_eq!(core::str::from_utf8(&tb[..tl]).expect("wave_g1"), "a:ota-v2-slot:5");

    clear_prepared_ota_boots();
    clear_process_boot_tokens();
    set_embedded_config_json(None).expect("wave_g1");
}

#[test]
fn g1_2_appimage_fingerprint_stable_across_random_mount_paths() {
    let tmp = tempfile::tempdir().expect("wave_g1");
    let appimage = tmp.path().join("Studio.AppImage");
    fs::write(&appimage, b"\x7fELF-appimage-outer-content").expect("wave_g1");

    let mount_a = tmp.path().join(".mount_StudioA12345/usr/bin/studio");
    let mount_b = tmp.path().join(".mount_StudioZ98765/usr/bin/studio");
    fs::create_dir_all(mount_a.parent().expect("wave_g1")).expect("wave_g1");
    fs::create_dir_all(mount_b.parent().expect("wave_g1")).expect("wave_g1");
    fs::write(&mount_a, b"inner-bin").expect("wave_g1");
    fs::write(&mount_b, b"inner-bin").expect("wave_g1");

    let fp_a = native_build_fingerprint_for(Some(&appimage), Some(&mount_a));
    let fp_b = native_build_fingerprint_for(Some(&appimage), Some(&mount_b));
    assert_eq!(fp_a, fp_b);
    assert!(fp_a.starts_with("appimage:"));
    assert!(!fp_a.contains(".mount_"));
}

#[test]
fn g1_3_prepare_leaves_boot_token_unbound_until_commit_and_abort_clears_it() {
    let _guard = GLOBAL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    clear_prepared_ota_boots();
    clear_process_boot_tokens();

    let tmp = tempfile::tempdir().expect("wave_g1");
    let data_dir = tmp.path().join("data");
    let cfg_json = format!(
        r#"{{"enabled":true,"app_id":"com.acme.tok","native_version":"1.0.0","native_build_fingerprint":"fp-tok","data_dir":"{}","app_store_id":"123"}}"#,
        data_dir.to_string_lossy().replace('\\', "\\\\")
    );
    set_embedded_config_json(Some(cfg_json.as_bytes())).expect("wave_g1");

    let mut mgr = OtaSlotManager::open_scoped(
        &data_dir, "com.acme.tok", "stable", "1.0.0", 0, None, "fp-tok",
    ).expect("wave_g1");
    let wasm = valid_wasm(11);
    let wsha = sha256_hex_bytes(&wasm);
    mgr.stage_and_activate("ota-defer-1", "1.1.0", 1, &wasm, &wsha, &[]).expect("wave_g1");

    let (mut tok, mut flags) = (0u64, 0u32);
    let (mut wb, mut ab, mut tb, mut ws, mut asb) = ([0u8; 512], [0u8; 512], [0u8; 128], [0u8; 96], [0u8; 96]);
    let (mut wl, mut al, mut tl, mut wsl, mut asl) = (0usize, 0usize, 0usize, 0usize, 0usize);

    // Prepare MUST NOT bind ACTIVE_BOOT_TOKEN yet!
    // SAFETY: Valid stack buffers.
    let rc = unsafe {
        nv_updater_prepare_ota_boot(
            &mut tok, wb.as_mut_ptr(), wb.len(), &mut wl, ab.as_mut_ptr(), ab.len(), &mut al,
            tb.as_mut_ptr(), tb.len(), &mut tl, ws.as_mut_ptr(), ws.len(), &mut wsl,
            asb.as_mut_ptr(), asb.len(), &mut asl, &mut flags,
        )
    };
    assert_eq!(rc, NvModStatus::Ok as i32);
    assert!(tok >= 1);
    assert_eq!(
        active_process_boot_token(),
        None,
        "ACTIVE_BOOT_TOKEN must stay unbound during prepare"
    );

    // Commit binds ACTIVE_BOOT_TOKEN!
    assert_eq!(nv_updater_commit_ota_boot(tok), NvModStatus::Ok as i32);
    let bound = active_process_boot_token().expect("commit must bind ACTIVE_BOOT_TOKEN");
    assert_eq!(bound.update_id, "ota-defer-1");

    // Abort clears ACTIVE_BOOT_TOKEN!
    assert_eq!(nv_updater_abort_ota_boot(tok), NvModStatus::Ok as i32);
    assert_eq!(
        active_process_boot_token(),
        None,
        "abort must clear matching ACTIVE_BOOT_TOKEN"
    );

    clear_prepared_ota_boots();
    clear_process_boot_tokens();
    set_embedded_config_json(None).expect("wave_g1");
}

#[test]
fn g1_4_windows_powershell_swap_and_rollback_scripts_verified_with_real_pwsh() {
    let pwsh_available = Command::new("pwsh")
        .args(["-NoProfile", "-NonInteractive", "-Command", "Write-Output ok"])
        .output()
        .is_ok_and(|o| o.status.success());

    let tmp = tempfile::tempdir().expect("wave_g1");
    let state_dir = tmp.path().join("state");
    let target = tmp.path().join("InstallDir");
    let staged = tmp.path().join("StagedDir");
    let backup = tmp.path().join("InstallDir.nv_backup");
    fs::create_dir_all(&state_dir).expect("wave_g1");
    fs::create_dir_all(&target).expect("wave_g1");
    fs::create_dir_all(&staged).expect("wave_g1");
    fs::write(target.join("ver.txt"), b"v1").expect("wave_g1");
    fs::write(staged.join("ver.txt"), b"v2").expect("wave_g1");

    let swapper = DesktopSwapper::new(&state_dir, Box::new(NoopSwapVerifier));
    let marker = swapper.healthy_marker_path();
    let plan = SwapPlan {
        target_path: target.clone(),
        staged_path: staged.clone(),
        backup_path: backup.clone(),
        from_version: "1.0.0".into(),
        to_version: "2.0.0".into(),
        kind: SwapTargetKind::WindowsStagedDir,
        created_unix_s: 1_760_000_100,
    };

    // Inspect generated script properties regardless of pwsh availability.
    let sample = swapper
        .build_windows_detached_swap_script_for_handoff(
            &plan,
            999_999,
            &target.join("old.exe"),
            &target.join("new.exe"),
            42,
            false,
        )
        .expect("wave_g1");
    assert!(sample.contains("Set-Location -LiteralPath"));
    assert!(sample.contains("[System.IO.FileShare]::ReadWrite"));
    assert!(sample.contains("$fs.Lock(0, 1)"));
    assert!(sample.contains("$fs.Unlock(0, 1)"));
    assert!(sample.contains("System.Text.UTF8Encoding($false)"));
    assert!(sample.contains("confirming"));
    assert!(
        sample.contains("elseif (Test-Path -LiteralPath"),
        "swap catch block must recover cleanly when first Move-Item fails before backup exists"
    );

    if !pwsh_available {
        return;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        // Helper to write a pending.json in HandedOff phase.
        let write_handed_off = |sw: &DesktopSwapper, p: &SwapPlan, generation: u64| {
            sw.write_pending(&PendingSwapRecord {
                target_path: p.target_path.clone(),
                backup_path: p.backup_path.clone(),
                from_version: "1.0.0".into(),
                to_version: "2.0.0".into(),
                target_version: "2.0.0".into(),
                to_sequence: 2,
                to_sha256: None,
                expected_exe_sha256: None,
                expected_appimage_sha256: None,
                expected_config_sha256: None,
                launcher_pid: Some(999_999),
                helper_pid: None,
                old_entrypoint: None,
                new_entrypoint: None,
                archive_path: None,
                kind: SwapTargetKind::WindowsStagedDir,
                phase: SwapPhase::HandedOff,
                healthy_marker_path: sw.healthy_marker_path(),
                swap_generation: generation,
                boot_attempts: 0,
                max_boot_attempts: 2,
                created_unix_s: 1_760_000_100,
            }).expect("wave_g1");
        };

        // Scenario A: Healthy child writes `healthy.marker` AND transitions `pending.json` to
        // `confirming` (without retiring it yet) -> script MUST exit 0 and PRESERVE backup & pending!
        let confirming_child = staged.join("run_confirming.sh");
        fs::write(
            &confirming_child,
            format!(
                "#!/bin/sh\n\
                 printf '{{\"target_path\":\"{}\",\"backup_path\":\"{}\",\"from_version\":\"1.0.0\",\"to_version\":\"2.0.0\",\"target_version\":\"2.0.0\",\"to_sequence\":2,\"kind\":\"windows_dir\",\"phase\":\"confirming\",\"healthy_marker_path\":\"{}\",\"swap_generation\":42,\"boot_attempts\":1,\"max_boot_attempts\":2,\"created_unix_s\":1760000100}}' > '{}'\n\
                 printf 'healthy\\n' > '{}'\n",
                target.display(),
                backup.display(),
                marker.display(),
                swapper.pending_path().display(),
                marker.display(),
            ),
        ).expect("wave_g1");
        fs::set_permissions(&confirming_child, fs::Permissions::from_mode(0o755)).expect("wave_g1");

        write_handed_off(&swapper, &plan, 42);
        let script_confirming = swapper
            .build_windows_detached_swap_script_for_handoff(
                &plan,
                999_999,
                &target.join("noop_old.sh"),
                &target.join("run_confirming.sh"),
                42,
                false,
            )
            .expect("wave_g1");
        let out_a = Command::new("pwsh")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script_confirming])
            .output()
            .expect("run pwsh confirming test");
        assert!(
            out_a.status.success(),
            "pwsh confirming script failed: stdout={} stderr={}",
            String::from_utf8_lossy(&out_a.stdout),
            String::from_utf8_lossy(&out_a.stderr)
        );
        assert_eq!(fs::read(target.join("ver.txt")).expect("wave_g1"), b"v2");
        assert!(backup.is_dir(), "Confirming phase MUST preserve $backup!");
        assert!(swapper.pending_path().is_file(), "Confirming phase MUST preserve pending.json!");
        let pending_raw = fs::read(swapper.pending_path()).expect("wave_g1");
        assert!(!pending_raw.starts_with(b"\xEF\xBB\xBF"), "pending.json must be BOM-less UTF-8");

        // Scenario B: Crashing child exits without writing healthy.marker -> script restores v1!
        let tmp_b = tempfile::tempdir().expect("wave_g1");
        let st_b = tmp_b.path().join("state");
        let tgt_b = tmp_b.path().join("App");
        let stg_b = tmp_b.path().join("App.staged");
        let bak_b = tmp_b.path().join("App.nv_backup");
        fs::create_dir_all(&st_b).expect("wave_g1");
        fs::create_dir_all(&tgt_b).expect("wave_g1");
        fs::create_dir_all(&stg_b).expect("wave_g1");
        fs::write(tgt_b.join("ver.txt"), b"v1-good").expect("wave_g1");
        fs::write(stg_b.join("ver.txt"), b"v2-crash").expect("wave_g1");
        let old_sh = tgt_b.join("old.sh");
        let crash_sh = stg_b.join("crash.sh");
        fs::write(&old_sh, "#!/bin/sh\nexit 0\n").expect("wave_g1");
        fs::write(&crash_sh, "#!/bin/sh\nexit 1\n").expect("wave_g1");
        fs::set_permissions(&old_sh, fs::Permissions::from_mode(0o755)).expect("wave_g1");
        fs::set_permissions(&crash_sh, fs::Permissions::from_mode(0o755)).expect("wave_g1");
        let sw_b = DesktopSwapper::new(&st_b, Box::new(NoopSwapVerifier));
        let plan_b = SwapPlan {
            target_path: tgt_b.clone(),
            staged_path: stg_b.clone(),
            backup_path: bak_b.clone(),
            from_version: "1.0.0".into(),
            to_version: "2.0.0".into(),
            kind: SwapTargetKind::WindowsStagedDir,
            created_unix_s: 1_760_000_101,
        };
        write_handed_off(&sw_b, &plan_b, 43);
        let script_crash = sw_b
            .build_windows_detached_swap_script_for_handoff(
                &plan_b, 999_999, &tgt_b.join("old.sh"), &tgt_b.join("crash.sh"), 43, false,
            )
            .expect("wave_g1");
        let out_b = Command::new("pwsh")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script_crash])
            .output()
            .expect("run pwsh crash rollback test");
        assert!(
            out_b.status.success(),
            "pwsh crash rollback script failed: stderr={}",
            String::from_utf8_lossy(&out_b.stderr)
        );
        assert_eq!(fs::read(tgt_b.join("ver.txt")).expect("wave_g1"), b"v1-good");
        assert!(!sw_b.pending_path().exists());

        // Scenario C: Dedicated Windows detached rollback script (`OnNextRestart` recovery).
        let tmp_c = tempfile::tempdir().expect("wave_g1");
        let st_c = tmp_c.path().join("state");
        let tgt_c = tmp_c.path().join("App");
        let bak_c = tmp_c.path().join("App.nv_backup");
        fs::create_dir_all(&st_c).expect("wave_g1");
        fs::create_dir_all(&tgt_c).expect("wave_g1");
        fs::create_dir_all(&bak_c).expect("wave_g1");
        fs::write(tgt_c.join("ver.txt"), b"v2-broken").expect("wave_g1");
        fs::write(bak_c.join("ver.txt"), b"v1-restored").expect("wave_g1");
        let sw_c = DesktopSwapper::new(&st_c, Box::new(NoopSwapVerifier));
        let plan_c = SwapPlan {
            target_path: tgt_c.clone(),
            staged_path: tmp_c.path().join("unused"),
            backup_path: bak_c.clone(),
            from_version: "1.0.0".into(),
            to_version: "2.0.0".into(),
            kind: SwapTargetKind::WindowsStagedDir,
            created_unix_s: 1_760_000_102,
        };
        write_handed_off(&sw_c, &plan_c, 44);
        let rb_script = sw_c
            .build_windows_detached_rollback_script(&tgt_c, &bak_c, 999_999, None, 44, true)
            .expect("wave_g1");
        let out_c = Command::new("pwsh")
            .args(["-NoProfile", "-NonInteractive", "-Command", &rb_script])
            .output()
            .expect("run pwsh detached rollback script");
        assert!(
            out_c.status.success(),
            "pwsh detached rollback failed: stderr={}",
            String::from_utf8_lossy(&out_c.stderr)
        );
        assert_eq!(fs::read(tgt_c.join("ver.txt")).expect("wave_g1"), b"v1-restored");
        assert!(!bak_c.exists());
        assert!(!sw_c.pending_path().exists());

        // Scenario D (N2): Dedicated Windows detached rollback script with `no_relaunch: false`
        // restores `target` AND launches `old_exe` cleanly ONCE (zero double-launch!).
        let tmp_d = tempfile::tempdir().expect("wave_g1");
        let st_d = tmp_d.path().join("state");
        let tgt_d = tmp_d.path().join("App");
        let bak_d = tmp_d.path().join("App.nv_backup");
        let launch_log = tmp_d.path().join("old_exe_launched.log");
        fs::create_dir_all(&st_d).expect("wave_g1");
        fs::create_dir_all(&tgt_d).expect("wave_g1");
        fs::create_dir_all(&bak_d).expect("wave_g1");
        fs::write(tgt_d.join("ver.txt"), b"v3-broken").expect("wave_g1");
        fs::write(bak_d.join("ver.txt"), b"v2-restored").expect("wave_g1");
        let old_exe_in_backup = bak_d.join("old_app.sh");
        fs::write(
            &old_exe_in_backup,
            format!("#!/bin/sh\necho launched >> '{}'\n", launch_log.display()),
        )
        .expect("wave_g1");
        fs::set_permissions(&old_exe_in_backup, fs::Permissions::from_mode(0o755)).expect("wave_g1");
        let sw_d = DesktopSwapper::new(&st_d, Box::new(NoopSwapVerifier));
        let plan_d = SwapPlan {
            target_path: tgt_d.clone(),
            staged_path: tmp_d.path().join("unused"),
            backup_path: bak_d.clone(),
            from_version: "2.0.0".into(),
            to_version: "3.0.0".into(),
            kind: SwapTargetKind::WindowsStagedDir,
            created_unix_s: 1_760_000_103,
        };
        write_handed_off(&sw_d, &plan_d, 45);
        let restored_old_exe = tgt_d.join("old_app.sh");
        let rb_relaunch_script = sw_d
            .build_windows_detached_rollback_script(
                &tgt_d,
                &bak_d,
                999_999,
                Some(&restored_old_exe),
                45,
                false,
            )
            .expect("wave_g1");
        let out_d = Command::new("pwsh")
            .args(["-NoProfile", "-NonInteractive", "-Command", &rb_relaunch_script])
            .output()
            .expect("run pwsh detached rollback with relaunch");
        assert!(
            out_d.status.success(),
            "pwsh detached rollback+relaunch failed: stderr={}",
            String::from_utf8_lossy(&out_d.stderr)
        );
        assert_eq!(fs::read(tgt_d.join("ver.txt")).expect("wave_g1"), b"v2-restored");
        assert!(!bak_d.exists());
        assert!(!sw_d.pending_path().exists());
        // Wait briefly for the detached `Start-Process` child to finish writing its marker.
        let wait_deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !launch_log.is_file() && std::time::Instant::now() < wait_deadline {
            thread::sleep(std::time::Duration::from_millis(20));
        }
        // Give a small extra grace window to catch any accidental second launch.
        thread::sleep(std::time::Duration::from_millis(100));
        let log_content = fs::read_to_string(&launch_log).expect("old_exe launch marker written");
        let launch_lines: Vec<&str> = log_content.lines().collect();
        assert_eq!(
            launch_lines,
            vec!["launched"],
            "detached rollback script must launch old_exe exactly once"
        );
    }
}

#[test]
fn g1_5_concurrent_unix_parent_and_child_confirm_never_resurrects_journal() {
    let _guard = GLOBAL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    clear_all_active_native_swap_generations();

    let tmp = tempfile::tempdir().expect("wave_g1");
    let state_dir = tmp.path().join("swap_state");
    let live_bin = tmp.path().join("app.bin");
    let staged_bin = tmp.path().join("app_v2.bin");
    let backup_bin = tmp.path().join("app.bin.nv_backup");
    fs::write(&live_bin, b"\x7fELF-v1").expect("wave_g1");
    fs::write(&staged_bin, b"\x7fELF-v2").expect("wave_g1");

    let swapper = DesktopSwapper::new(&state_dir, Box::new(NoopSwapVerifier));
    let plan = SwapPlan {
        target_path: live_bin.clone(),
        staged_path: staged_bin,
        backup_path: backup_bin.clone(),
        from_version: "1.0.0".into(),
        to_version: "2.0.0".into(),
        kind: SwapTargetKind::SingleBinary,
        created_unix_s: 1_760_000_200,
    };

    let parent_commit_calls = Arc::new(AtomicUsize::new(0));
    let child_commit_calls = Arc::new(AtomicUsize::new(0));
    let observed_gen = Arc::new(AtomicUsize::new(0));

    let st_clone = state_dir.clone();
    let bin_clone = live_bin.clone();
    let child_commits = Arc::clone(&child_commit_calls);
    let obs_gen = Arc::clone(&observed_gen);
    let parent_commits = Arc::clone(&parent_commit_calls);

    let outcome = swapper
        .swap_and_verify_with_generation_and_commit(
            &plan,
            2,
            None,
            None,
            move |_target, swap_gen| {
                obs_gen.store(swap_gen as usize, Ordering::SeqCst);
                let handle = thread::spawn(move || {
                    let child_sw = DesktopSwapper::new(&st_clone, Box::new(NoopSwapVerifier));
                    let child_id = ProcessBootIdentity::for_executable(
                        std::process::id().wrapping_add(55),
                        Some(&bin_clone),
                        None,
                        None,
                        None,
                    );
                    let r = child_sw.reconcile_on_boot_with_identity(&child_id).expect("wave_g1");
                    assert_eq!(r, SwapReconcileResult::AwaitingHealth { generation: swap_gen });
                    child_sw
                        .confirm_health_with_commit(|_| {
                            child_commits.fetch_add(1, Ordering::SeqCst);
                            Ok(())
                        })
                        .expect("wave_g1");
                });
                handle.join().expect("wave_g1");
                Ok(0)
            },
            move |_| {
                parent_commits.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        )
        .expect("wave_g1");

    assert_eq!(
        outcome,
        SwapReconcileResult::ConfirmedHealthy {
            version: "2.0.0".into()
        }
    );
    assert!(observed_gen.load(Ordering::SeqCst) >= 1);
    assert_eq!(child_commit_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        parent_commit_calls.load(Ordering::SeqCst),
        0,
        "parent must NOT re-run on_commit or resurrect pending.json after child confirmed"
    );
    assert!(!swapper.pending_path().exists());
    assert!(!backup_bin.exists());
}

struct StubStoreProvider;
impl UpdateProvider for StubStoreProvider {
    fn id(&self) -> &str { "stub-store" }
    fn supported_kinds(&self) -> &[UpdateKind] { &[UpdateKind::StoreNative] }
    fn capabilities(&self) -> nativeview_updater::ProviderCapabilities {
        nativeview_updater::ProviderCapabilities {
            supports_deltas: false,
            supports_rollout: false,
            supports_signatures: false,
            supports_ota: false,
        }
    }
    fn check(&self, _ctx: &CheckContext) -> Result<Option<UpdateInfo>, UpdaterError> {
        Ok(Some(UpdateInfo {
            update_id: "ms-store-2.0.0".into(),
            kind: UpdateKind::StoreNative,
            version: "2.0.0".into(),
            sequence: 2,
            release_notes: None,
            published_at_unix_s: None,
            download_size_bytes: 0,
            delta_size_bytes: None,
            mandatory: false,
            sha256_hex: String::new(),
            download_url: "ms-windows-store://pdp".into(),
            delta_url: None,
            delta_sha256_hex: None,
            signature: None,
            delta_signature: None,
            assets_url: None,
            assets_sha256_hex: None,
            provider_id: "stub-store".into(),
            format: PayloadFormat::Unknown,
        }))
    }
}

struct StubStoreStager;
impl PayloadStager for StubStoreStager {
    fn id(&self) -> &str { "stub-store-stager" }
    fn stage(
        &self,
        info: &UpdateInfo,
        _staging_dir: &Path,
        _cancel: &AtomicBool,
        _on_progress: &StageProgressFn<'_>,
    ) -> Result<StagedPayload, UpdaterError> {
        Ok(StagedPayload {
            update_id: info.update_id.clone(),
            kind: info.kind,
            format: info.format,
            version: info.version.clone(),
            sequence: info.sequence,
            staged_path: PathBuf::from("ms-store://staged"),
            sha256_hex: String::new(),
            used_delta: false,
            metadata_json: None,
        })
    }
}

#[test]
fn g1_6_platform_store_completion_updates_direct_engine_async_and_sync() {
    let _guard = GLOBAL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unregister_platform_bridge();

    struct MockStoreBridge {
        sync_fail_during_apply: AtomicBool,
    }
    impl PlatformBridgeHandler for MockStoreBridge {
        fn check_store_update(&self) -> Result<bool, UpdaterError> { Ok(true) }
        fn present_store_sheet(&self) -> Result<(), UpdaterError> {
            if self.sync_fail_during_apply.load(Ordering::Acquire) {
                let id = b"msix-sync";
                let err = b"msix sync install failed";
                // SAFETY: Valid UTF-8 slices for synchronous FFI call.
                unsafe {
                    nv_updater_report_platform_completion(
                        id.as_ptr(),
                        id.len(),
                        NV_UPDATER_PLATFORM_COMPLETION_FAILED,
                        err.as_ptr(),
                        err.len(),
                    );
                }
            }
            Ok(())
        }
    }

    let handler = Arc::new(MockStoreBridge {
        sync_fail_during_apply: AtomicBool::new(false),
    });
    let _bridge_guard = register_owned_platform_bridge(Arc::clone(&handler) as Arc<dyn PlatformBridgeHandler>);

    let tmp = tempfile::tempdir().expect("wave_g1");
    let router = Arc::new(
        UpdaterRouter::builder()
            .with_origin(InstallOrigin::MicrosoftStore)
            .with_provider(Arc::new(StubStoreProvider))
            .with_stager(Arc::new(StubStoreStager))
            .with_applier(Arc::new(PlatformBridgeApplier))
            .build(),
    );
    let engine = DirectUpdaterEngine::new(router, tmp.path().join("stg"), "1.0.0");

    // 1. Asynchronous completion after `apply_sync` returns `Applying`.
    let info = engine
        .check_sync(&UpdateCheckOptions {
            force: true,
            include_native: true,
            include_ota: false,
            ..UpdateCheckOptions::default()
        })
        .expect("wave_g1")
        .expect("store update");
    engine.download_sync(&info.update_id).expect("wave_g1");
    let st_applying = engine.apply_sync(&info.update_id, ApplyMode::StoreSheet).expect("wave_g1");
    assert_eq!(st_applying.phase, UpdatePhase::Applying);
    assert_eq!(engine.current_phase(), UpdatePhase::Applying);

    let id = b"ms-store";
    let err_msg = b"store network error";
    // SAFETY: Valid UTF-8 slices for synchronous FFI call.
    unsafe {
        nv_updater_report_platform_completion(
            id.as_ptr(), id.len(), NV_UPDATER_PLATFORM_COMPLETION_FAILED, err_msg.as_ptr(), err_msg.len(),
        );
    }
    assert_eq!(engine.current_phase(), UpdatePhase::Failed);
    assert_eq!(
        engine.current_state_snapshot().error_message.as_deref(),
        Some("store network error")
    );

    // Cancel and OK transitions also update engine state cleanly.
    engine.apply_sync(&info.update_id, ApplyMode::StoreSheet).expect("wave_g1");
    // SAFETY: Valid UTF-8 slices for synchronous FFI call.
    unsafe {
        nv_updater_report_platform_completion(
            id.as_ptr(), id.len(), NV_UPDATER_PLATFORM_COMPLETION_CANCELLED, core::ptr::null(), 0,
        );
    }
    assert_eq!(engine.current_phase(), UpdatePhase::Idle);

    engine.apply_sync(&info.update_id, ApplyMode::StoreSheet).expect("wave_g1");
    // SAFETY: Valid UTF-8 slices for synchronous FFI call.
    unsafe {
        nv_updater_report_platform_completion(
            id.as_ptr(), id.len(), NV_UPDATER_PLATFORM_COMPLETION_OK, core::ptr::null(), 0,
        );
    }
    assert_eq!(engine.current_phase(), UpdatePhase::UpToDate);
    assert_eq!(engine.current_state_snapshot().error_message, None);

    // 2. Synchronous MSIX failure reported INSIDE `present_store_sheet()` is NOT clobbered back to `Applying`!
    handler.sync_fail_during_apply.store(true, Ordering::Release);
    let sync_state = engine.apply_sync(&info.update_id, ApplyMode::StoreSheet).expect("wave_g1");
    assert_eq!(sync_state.phase, UpdatePhase::Failed);
    assert_eq!(sync_state.error_message.as_deref(), Some("msix sync install failed"));
    assert_eq!(engine.current_phase(), UpdatePhase::Failed);
}

#[test]
fn g1_7_read_verified_ota_asset_c_abi_overrides_and_fails_closed() {
    let _guard = GLOBAL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    clear_prepared_ota_boots();
    clear_process_boot_tokens();

    let tmp = tempfile::tempdir().expect("wave_g1");
    let data_dir = tmp.path().join("asset_cabi_data");
    let cfg_json = format!(
        r#"{{"enabled":true,"app_id":"com.acme.asset","native_version":"1.0.0","native_build_fingerprint":"fp-asset","data_dir":"{}","app_store_id":"123"}}"#,
        data_dir.to_string_lossy().replace('\\', "\\\\")
    );
    set_embedded_config_json(Some(cfg_json.as_bytes())).expect("wave_g1");

    let mut mgr = OtaSlotManager::open_scoped(
        &data_dir, "com.acme.asset", "stable", "1.0.0", 0, None, "fp-asset",
    ).expect("wave_g1");
    let wasm = valid_wasm(77);
    let wsha = sha256_hex_bytes(&wasm);
    let hero_bytes = b"\x89PNG-OTA-OVERRIDDEN-HERO";
    let (m_bytes, m_sha) = build_manifest(&[("images/hero.png", hero_bytes)]);
    mgr.stage_and_activate_with_assets_manifest(
        "ota-asset-1", "1.1.0", 1, &wasm, &wsha, Some(&m_bytes), Some(&m_sha),
        &[("images/hero.png", hero_bytes)],
    ).expect("wave_g1");

    let read_c_asset = |uri: &str, max_bytes: u64| -> (i32, Vec<u8>, u64) {
        let mut ptr: *mut u8 = core::ptr::null_mut();
        let mut len: usize = 0;
        let mut sz: u64 = 0;
        // SAFETY: Valid UTF-8 URI slice and writable output pointers.
        let rc = unsafe {
            nv_updater_read_verified_ota_asset(
                uri.as_ptr(), uri.len(), max_bytes, &mut ptr, &mut len, &mut sz,
            )
        };
        let bytes = if !ptr.is_null() && len > 0 {
            // SAFETY: Returned buffer is valid for `len` bytes until freed via `nv_updater_free_buffer`.
            unsafe {
                let v = core::slice::from_raw_parts(ptr, len).to_vec();
                nv_updater_free_buffer(ptr, len);
                v
            }
        } else {
            Vec::new()
        };
        (rc, bytes, sz)
    };

    let (mut tok, mut flags) = (0u64, 0u32);
    let (mut wb, mut ab, mut tb, mut ws, mut asb) = ([0u8; 512], [0u8; 512], [0u8; 128], [0u8; 96], [0u8; 96]);
    let (mut wl, mut al, mut tl, mut wsl, mut asl) = (0usize, 0usize, 0usize, 0usize, 0usize);
    // SAFETY: Valid stack buffers.
    let prep_rc = unsafe {
        nv_updater_prepare_ota_boot(
            &mut tok, wb.as_mut_ptr(), wb.len(), &mut wl, ab.as_mut_ptr(), ab.len(), &mut al,
            tb.as_mut_ptr(), tb.len(), &mut tl, ws.as_mut_ptr(), ws.len(), &mut wsl,
            asb.as_mut_ptr(), asb.len(), &mut asl, &mut flags,
        )
    };
    assert_eq!(prep_rc, NvModStatus::Ok as i32);

    // Before commit: asset override is NOT active (returns NV_ASSET_NOT_FOUND = 5).
    assert_eq!(read_c_asset("asset://images/hero.png", 1024).0, 5);

    // After commit: returns verified OTA bytes (NV_ASSET_OK = 0)!
    assert_eq!(nv_updater_commit_ota_boot(tok), NvModStatus::Ok as i32);
    let (rc_ok, got, sz) = read_c_asset("asset://images/hero.png", 1024);
    assert_eq!(rc_ok, 0);
    assert_eq!(got, hero_bytes);
    assert_eq!(sz, hero_bytes.len() as u64);

    // Unrelated bundled asset returns NV_ASSET_NOT_FOUND (5) so bundled assets fall through.
    assert_eq!(read_c_asset("asset://images/bundled_only.png", 1024).0, 5);
    // Non-asset URI returns NV_ASSET_NOT_HANDLED (1).
    assert_eq!(read_c_asset("https://example.com/a.png", 1024).0, 1);
    // Traversal fails closed (NV_ASSET_PATH_TRAVERSAL = 4).
    assert_eq!(read_c_asset("asset://../secret.txt", 1024).0, 4);
    // Byte cap exceeded fails closed (NV_ASSET_TOO_LARGE = 7).
    let (rc_big, _, big_sz) = read_c_asset("asset://images/hero.png", 4);
    assert_eq!(rc_big, 7);
    assert_eq!(big_sz, hero_bytes.len() as u64);

    // Tampering with the on-disk OTA asset fails closed (NV_ASSET_IO = 8)!
    let slot_hero = mgr.slot_assets_dir(SlotId::A).join("images/hero.png");
    fs::write(&slot_hero, b"\x89PNG-TAMPERED-HERO-BYTES").expect("wave_g1");
    assert_eq!(read_c_asset("asset://images/hero.png", 1024).0, 8);

    // Aborting boot clears the active asset override!
    assert_eq!(nv_updater_abort_ota_boot(tok), NvModStatus::Ok as i32);
    assert_eq!(read_c_asset("asset://images/hero.png", 1024).0, 5);

    clear_prepared_ota_boots();
    clear_process_boot_tokens();
    set_embedded_config_json(None).expect("wave_g1");
}

#[test]
fn wave_h_rolling_back_missing_backup_intact_target_recovers_clean_and_deletes_journal() {
    let _guard = GLOBAL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    clear_all_active_native_swap_generations();

    let tmp = tempfile::tempdir().expect("wave_h");
    let state_dir = tmp.path().join("swap");
    let target_dir = tmp.path().join("InstallDir");
    let missing_backup = tmp.path().join("InstallDir.nv_backup");
    fs::create_dir_all(&state_dir).expect("wave_h");
    fs::create_dir_all(&target_dir).expect("wave_h");
    fs::write(target_dir.join("ver.txt"), b"v1-intact").expect("wave_h");

    let swapper = DesktopSwapper::new(&state_dir, Box::new(NoopSwapVerifier));
    fs::write(swapper.healthy_marker_path(), b"stale\n").expect("wave_h");
    swapper
        .write_pending(&PendingSwapRecord {
            target_path: target_dir.clone(),
            backup_path: missing_backup,
            from_version: "1.0.0".into(),
            to_version: "2.0.0".into(),
            target_version: "2.0.0".into(),
            to_sequence: 2,
            to_sha256: None,
            expected_exe_sha256: None,
            expected_appimage_sha256: None,
            expected_config_sha256: None,
            launcher_pid: Some(0),
            helper_pid: None,
            old_entrypoint: None,
            new_entrypoint: None,
            archive_path: None,
            kind: SwapTargetKind::WindowsStagedDir,
            phase: SwapPhase::RollingBack,
            healthy_marker_path: swapper.healthy_marker_path(),
            swap_generation: 7,
            boot_attempts: 0,
            max_boot_attempts: DEFAULT_NATIVE_MAX_BOOT_ATTEMPTS,
            created_unix_s: 1_760_000_500,
        })
        .expect("wave_h");

    let outcome = swapper.reconcile_on_boot().expect("reconcile clean");
    assert_eq!(outcome, SwapReconcileResult::Clean);
    assert!(!swapper.pending_path().exists(), "pending.json must be deleted");
    assert!(!swapper.healthy_marker_path().exists(), "healthy.marker must be deleted");
    assert_eq!(fs::read(target_dir.join("ver.txt")).expect("wave_h"), b"v1-intact");
}

#[test]
fn wave_h_prepare_ota_boot_preflights_sha_buffers_and_relaunch_validates_args() {
    let _guard = GLOBAL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    clear_prepared_ota_boots();
    clear_process_boot_tokens();

    // Null / empty path returns InvalidArg from `nv_updater_relaunch_executable`.
    // SAFETY: Null pointer rejection test.
    assert_eq!(unsafe { nv_updater_relaunch_executable(core::ptr::null(), 0) }, NvModStatus::InvalidArg as i32);

    let tmp = tempfile::tempdir().expect("wave_h");
    let data_dir = tmp.path().join("sha_preflight_data");
    let cfg_json = format!(
        r#"{{"enabled":true,"app_id":"com.acme.shapreflight","native_version":"1.0.0","native_build_fingerprint":"fp-sha","data_dir":"{}","app_store_id":"123"}}"#,
        data_dir.to_string_lossy().replace('\\', "\\\\")
    );
    set_embedded_config_json(Some(cfg_json.as_bytes())).expect("wave_h");

    let mut mgr = OtaSlotManager::open_scoped(
        &data_dir, "com.acme.shapreflight", "stable", "1.0.0", 0, None, "fp-sha",
    ).expect("wave_h");
    let wasm = valid_wasm(91);
    let wsha = sha256_hex_bytes(&wasm);
    let (m_bytes, m_sha) = build_manifest(&[("a.txt", b"hello")]);
    mgr.stage_and_activate_with_assets_manifest(
        "ota-sha-1", "1.1.0", 1, &wasm, &wsha, Some(&m_bytes), Some(&m_sha), &[("a.txt", b"hello")],
    ).expect("wave_h");

    // Too-small SHA buffers MUST fail with BufferTooSmall BEFORE incrementing `boot_attempts`!
    let (mut tok, mut flags) = (0u64, 0u32);
    let (mut wb, mut ab, mut tb, mut ws_small, mut as_small) = ([0u8; 512], [0u8; 512], [0u8; 128], [0u8; 8], [0u8; 8]);
    let (mut wl, mut al, mut tl, mut wsl, mut asl) = (0usize, 0usize, 0usize, 0usize, 0usize);
    // SAFETY: Valid stack buffers.
    let rc_small = unsafe {
        nv_updater_prepare_ota_boot(
            &mut tok, wb.as_mut_ptr(), wb.len(), &mut wl, ab.as_mut_ptr(), ab.len(), &mut al,
            tb.as_mut_ptr(), tb.len(), &mut tl, ws_small.as_mut_ptr(), ws_small.len(), &mut wsl,
            as_small.as_mut_ptr(), as_small.len(), &mut asl, &mut flags,
        )
    };
    assert_eq!(rc_small, NvHostStatus::BufferTooSmall as i32);
    assert_eq!(tok, 0);
    assert_eq!(wsl, 64);
    assert_eq!(asl, 64);
    let check_mgr = OtaSlotManager::open_scoped(
        &data_dir, "com.acme.shapreflight", "stable", "1.0.0", 0, None, "fp-sha",
    ).expect("wave_h");
    assert_eq!(
        check_mgr.state().boot_attempts,
        0,
        "preflight failure on SHA buffer MUST NOT mutate boot_attempts"
    );

    clear_prepared_ota_boots();
    clear_process_boot_tokens();
    set_embedded_config_json(None).expect("wave_h");
}
