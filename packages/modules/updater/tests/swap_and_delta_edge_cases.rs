//! Failure-mode & edge-case tests for:
//! - P0-7: Durable phase-aware `DesktopSwapper` (launch failure rollback, first/second rename
//!   failure, backup restore failure preserving `pending.json`, crash-before-rename recovery,
//!   watchdog timeout, and Windows PowerShell `try/catch` wrapping both `Move-Item` & `Start-Process`).
//! - P1-19: `MacOsPinnedVerifier` fail-closed designated requirement extraction.
//! - P2: Shared `NVDELTA1` `MAX_DELTA_TARGET_BYTES` / `MAX_DELTA_BASE_BYTES` caps.

use std::fs;
use std::path::Path;

use nativeview_updater::error::UpdaterError;
use nativeview_updater::native::delta::{
    MAX_DELTA_BASE_BYTES, MAX_DELTA_TARGET_BYTES, NVDELTA_MAGIC, NVDELTA_VERSION, create_delta,
    parse_delta_header, validate_delta_sizes,
};
use nativeview_updater::native::swap::{
    DesktopSwapper, NoopSwapVerifier, PendingSwapRecord, SwapPhase, SwapPlan, SwapReconcileResult,
    SwapTargetKind, extract_required_designated_requirement,
};

#[test]
fn swapper_launch_error_rolls_back_and_never_propagates_before_restore() {
    let tmp = tempfile::tempdir().unwrap();
    let state_dir = tmp.path().join("state");
    let live_app = tmp.path().join("App.app");
    let staged_app = tmp.path().join("App-v2.app");
    let backup_app = tmp.path().join("App.app.nv_backup");

    fs::create_dir_all(&live_app).unwrap();
    fs::write(live_app.join("ver.txt"), "1.0.0").unwrap();
    fs::create_dir_all(&staged_app).unwrap();
    fs::write(staged_app.join("ver.txt"), "2.0.0").unwrap();

    let swapper = DesktopSwapper::new(&state_dir, Box::new(NoopSwapVerifier));
    let plan = SwapPlan {
        target_path: live_app.clone(),
        staged_path: staged_app,
        backup_path: backup_app.clone(),
        from_version: "1.0.0".into(),
        to_version: "2.0.0".into(),
        kind: SwapTargetKind::MacOsAppBundle,
        created_unix_s: 1_750_000_000,
    };

    // Launch returns Err(Io): swap_and_verify MUST catch it, restore backup, and return RolledBack!
    let res = swapper
        .swap_and_verify(&plan, |_| {
            Err(UpdaterError::Io("ENOEXEC: corrupted binary".into()))
        })
        .unwrap();
    assert_eq!(
        res,
        SwapReconcileResult::RolledBack {
            restored_version: "1.0.0".into(),
            failed_version: "2.0.0".into(),
        }
    );
    assert_eq!(fs::read_to_string(live_app.join("ver.txt")).unwrap(), "1.0.0");
    assert!(!backup_app.exists());
    assert!(!swapper.pending_path().exists());
}

#[test]
fn swapper_watchdog_timeout_without_healthy_marker_rolls_back() {
    let tmp = tempfile::tempdir().unwrap();
    let state_dir = tmp.path().join("state");
    let live_app = tmp.path().join("App.bin");
    let staged_app = tmp.path().join("App-v2.bin");
    let backup_app = tmp.path().join("App.bin.nv_backup");

    fs::write(&live_app, b"v1-bin").unwrap();
    fs::write(&staged_app, b"v2-bin").unwrap();

    let swapper = DesktopSwapper::new(&state_dir, Box::new(NoopSwapVerifier));
    let plan = SwapPlan {
        target_path: live_app.clone(),
        staged_path: staged_app,
        backup_path: backup_app.clone(),
        from_version: "1.0.0".into(),
        to_version: "2.0.0".into(),
        kind: SwapTargetKind::LinuxAppImageOrBinary,
        created_unix_s: 1_750_000_001,
    };

    // New process exits 0 (or times out) WITHOUT creating healthy.marker -> MUST roll back!
    let res = swapper.swap_and_verify(&plan, |_| Ok(0)).unwrap();
    assert_eq!(
        res,
        SwapReconcileResult::RolledBack {
            restored_version: "1.0.0".into(),
            failed_version: "2.0.0".into(),
        }
    );
    assert_eq!(fs::read(&live_app).unwrap(), b"v1-bin");
    assert!(!swapper.pending_path().exists());
}

#[test]
fn swapper_first_rename_and_second_rename_failures_leave_target_intact() {
    let tmp = tempfile::tempdir().unwrap();
    let state_dir = tmp.path().join("state");
    let live_app = tmp.path().join("App.app");
    let staged_app = tmp.path().join("App-v2.app");
    fs::create_dir_all(&live_app).unwrap();
    fs::write(live_app.join("ver.txt"), "1.0.0").unwrap();
    fs::create_dir_all(&staged_app).unwrap();
    fs::write(staged_app.join("ver.txt"), "2.0.0").unwrap();

    let swapper = DesktopSwapper::new(&state_dir, Box::new(NoopSwapVerifier));

    // 1. First rename failure (backup parent directory does not exist).
    let bad_backup = tmp.path().join("nonexistent_parent").join("backup.app");
    let plan_first_fail = SwapPlan {
        target_path: live_app.clone(),
        staged_path: staged_app.clone(),
        backup_path: bad_backup,
        from_version: "1.0.0".into(),
        to_version: "2.0.0".into(),
        kind: SwapTargetKind::MacOsAppBundle,
        created_unix_s: 1_750_000_002,
    };
    assert!(matches!(
        swapper.perform_swap(&plan_first_fail),
        Err(UpdaterError::Io(_))
    ));
    assert_eq!(fs::read_to_string(live_app.join("ver.txt")).unwrap(), "1.0.0");
    assert!(!swapper.pending_path().exists());

    // 2. Second rename failure: use a custom verifier that deletes staged right before rename
    //    so `target -> backup` succeeds and `staged -> target` fails, triggering immediate restore!
    struct DeleteStagedOnStrip;
    impl nativeview_updater::native::SwapVerifier for DeleteStagedOnStrip {
        fn verify_bundle(&self, p: &Path, _: SwapTargetKind) -> Result<(), UpdaterError> {
            if p.exists() { Ok(()) } else { Err(UpdaterError::NotFound("missing".into())) }
        }
        fn strip_quarantine(&self, p: &Path, _: SwapTargetKind) -> Result<(), UpdaterError> {
            fs::remove_dir_all(p)?;
            Ok(())
        }
    }
    let swapper2 = DesktopSwapper::new(&state_dir, Box::new(DeleteStagedOnStrip));
    let backup_ok = tmp.path().join("App.app.nv_backup");
    let plan_second_fail = SwapPlan {
        target_path: live_app.clone(),
        staged_path: staged_app,
        backup_path: backup_ok.clone(),
        from_version: "1.0.0".into(),
        to_version: "2.0.0".into(),
        kind: SwapTargetKind::MacOsAppBundle,
        created_unix_s: 1_750_000_003,
    };
    assert!(matches!(
        swapper2.perform_swap(&plan_second_fail),
        Err(UpdaterError::Io(_))
    ));
    // Backup must have been restored immediately and pending.json cleaned up.
    assert_eq!(fs::read_to_string(live_app.join("ver.txt")).unwrap(), "1.0.0");
    assert!(!backup_ok.exists());
    assert!(!swapper2.pending_path().exists());
}

#[test]
fn swapper_crash_before_rename_recovers_cleanly_and_restore_failure_preserves_journal() {
    let tmp = tempfile::tempdir().unwrap();
    let state_dir = tmp.path().join("state");
    let live_app = tmp.path().join("App.app");
    let backup_app = tmp.path().join("App.app.nv_backup");

    fs::create_dir_all(&live_app).unwrap();
    fs::write(live_app.join("ver.txt"), "1.0.0").unwrap();

    let swapper = DesktopSwapper::new(&state_dir, Box::new(NoopSwapVerifier));

    // 1. Crash between journal creation (BackingUp) and first rename (no backup yet, live intact).
    let pre_rename_rec = PendingSwapRecord {
        target_path: live_app.clone(),
        backup_path: backup_app.clone(),
        from_version: "1.0.0".into(),
        to_version: "2.0.0".into(),
        target_version: "2.0.0".into(),
        to_sequence: 2,
        to_sha256: None,
        expected_exe_sha256: None,
        expected_appimage_sha256: None,
        expected_config_sha256: None,
        launcher_pid: None,
        helper_pid: None,
        old_entrypoint: None,
        new_entrypoint: None,
        archive_path: None,
        kind: SwapTargetKind::MacOsAppBundle,
        phase: SwapPhase::BackingUp,
        healthy_marker_path: swapper.healthy_marker_path(),
        swap_generation: 10,
        boot_attempts: 0,
        max_boot_attempts: 2,
        created_unix_s: 1_750_000_010,
    };
    swapper.write_pending(&pre_rename_rec).unwrap();
    assert_eq!(swapper.reconcile_on_boot().unwrap(), SwapReconcileResult::Clean);
    assert!(!swapper.pending_path().exists());
    assert_eq!(fs::read_to_string(live_app.join("ver.txt")).unwrap(), "1.0.0");

    // 2. Backup restore failure MUST preserve pending.json in RollingBack phase!
    //    Simulate missing backup after boot_attempts exhausted max_boot_attempts.
    let restore_fail_rec = PendingSwapRecord {
        target_path: live_app.clone(),
        backup_path: backup_app.clone(),
        from_version: "1.0.0".into(),
        to_version: "2.0.0".into(),
        target_version: "2.0.0".into(),
        to_sequence: 2,
        to_sha256: None,
        expected_exe_sha256: None,
        expected_appimage_sha256: None,
        expected_config_sha256: None,
        launcher_pid: None,
        helper_pid: None,
        old_entrypoint: None,
        new_entrypoint: None,
        archive_path: None,
        kind: SwapTargetKind::MacOsAppBundle,
        phase: SwapPhase::Verifying,
        healthy_marker_path: swapper.healthy_marker_path(),
        swap_generation: 11,
        boot_attempts: 2,
        max_boot_attempts: 2,
        created_unix_s: 1_750_000_011,
    };
    swapper.write_pending(&restore_fail_rec).unwrap();
    assert!(swapper.reconcile_on_boot().is_err());
    // Journal MUST still exist on disk in RollingBack phase!
    let preserved = swapper.read_pending().unwrap().expect("pending.json preserved");
    assert_eq!(preserved.phase, SwapPhase::RollingBack);

    // Once backup is present again, subsequent boot recovers cleanly!
    fs::create_dir_all(&backup_app).unwrap();
    fs::write(backup_app.join("ver.txt"), "1.0.0-backup").unwrap();
    assert_eq!(
        swapper.reconcile_on_boot().unwrap(),
        SwapReconcileResult::RolledBack {
            restored_version: "1.0.0".into(),
            failed_version: "2.0.0".into(),
        }
    );
    assert_eq!(
        fs::read_to_string(live_app.join("ver.txt")).unwrap(),
        "1.0.0-backup"
    );
    assert!(!swapper.pending_path().exists());
}

#[test]
fn windows_powershell_script_wraps_move_and_launch_in_recovery_try_catch() {
    let tmp = tempfile::tempdir().unwrap();
    let swapper = DesktopSwapper::new(tmp.path().join("state"), Box::new(NoopSwapVerifier));
    let plan = SwapPlan {
        target_path: tmp.path().join("App"),
        staged_path: tmp.path().join("App.staged"),
        backup_path: tmp.path().join("App.backup"),
        from_version: "1.0.0".into(),
        to_version: "2.0.0".into(),
        kind: SwapTargetKind::WindowsStagedDir,
        created_unix_s: 1_750_000_020,
    };
    let ps = swapper
        .build_windows_detached_swap_script(&plan, 999, Path::new("C:\\App\\app.exe"))
        .unwrap();

    let swap_try_pos = ps.find("Set-NvPhase 'backing_up'").expect("swap try block");
    let swap_catch_pos = ps[swap_try_pos..]
        .find("} catch {")
        .map(|off| swap_try_pos + off)
        .expect("swap catch block");
    let swap_move_pos = ps[swap_try_pos..swap_catch_pos]
        .find("Move-Item -LiteralPath")
        .expect("Move-Item inside swap try");
    assert!(swap_move_pos > 0);
    let start_pos = ps.find("$proc = Start-Process").expect("Start-Process inside launch try");
    let watchdog_pos = ps[start_pos..].find("healthy.marker").map(|off| start_pos + off).expect("watchdog marker");
    let healthy_branch_pos = ps[watchdog_pos..].find("if ($healthy)").map(|off| watchdog_pos + off).expect("healthy branch outside rollback");
    assert!(swap_catch_pos < start_pos && start_pos < watchdog_pos && watchdog_pos < healthy_branch_pos);
    // Rollback recovery after healthy branch restores backup and relaunches.
    let rollback_tail = &ps[healthy_branch_pos..];
    assert!(rollback_tail.contains("Move-Item -LiteralPath"));
    assert!(rollback_tail.contains("Start-Process -FilePath"));
}

#[test]
fn macos_designated_requirement_extractor_fails_closed() {
    let valid = "designated => identifier \"com.acme.app\" and anchor apple generic and certificate leaf[subject.OU] = ABCDE12345\n";
    assert_eq!(
        extract_required_designated_requirement(true, valid, "").unwrap(),
        "identifier \"com.acme.app\" and anchor apple generic and certificate leaf[subject.OU] = ABCDE12345"
    );

    // Non-zero exit fails closed.
    assert!(matches!(
        extract_required_designated_requirement(false, valid, "codesign error"),
        Err(UpdaterError::InvalidSignature(_))
    ));
    // Missing/unparseable DR fails closed (never falls back to Team-ID-only!).
    assert!(matches!(
        extract_required_designated_requirement(true, "Executable=/Applications/App.app\n", ""),
        Err(UpdaterError::InvalidSignature(_))
    ));
    // cdhash DR fails closed.
    assert!(matches!(
        extract_required_designated_requirement(
            true,
            "designated => cdhash H\"0123456789abcdef\"\n",
            ""
        ),
        Err(UpdaterError::InvalidSignature(_))
    ));
}

#[test]
fn nvdelta_enforces_shared_max_target_and_base_limits_on_encode_and_decode() {
    // Shared cap validation rejects anything > MAX_DELTA_TARGET_BYTES / MAX_DELTA_BASE_BYTES.
    assert!(validate_delta_sizes(1024, 1024).is_ok());
    assert!(matches!(
        validate_delta_sizes(MAX_DELTA_BASE_BYTES + 1, 1024),
        Err(UpdaterError::PayloadTooLarge { .. })
    ));
    assert!(matches!(
        validate_delta_sizes(1024, MAX_DELTA_TARGET_BYTES + 1),
        Err(UpdaterError::PayloadTooLarge { .. })
    ));

    // Decoder rejects headers exceeding MAX_DELTA_TARGET_BYTES or MAX_DELTA_BASE_BYTES.
    let mut header_buf = vec![0u8; 96];
    header_buf[0..8].copy_from_slice(NVDELTA_MAGIC);
    header_buf[8..12].copy_from_slice(&NVDELTA_VERSION.to_le_bytes());
    header_buf[12..16].copy_from_slice(&20u32.to_le_bytes());
    header_buf[16..24].copy_from_slice(&(1024u64).to_le_bytes());
    header_buf[24..32].copy_from_slice(&(MAX_DELTA_TARGET_BYTES + 1).to_le_bytes());
    assert!(matches!(
        parse_delta_header(&header_buf),
        Err(UpdaterError::DeltaApplyFailed(_))
    ));

    header_buf[16..24].copy_from_slice(&(MAX_DELTA_BASE_BYTES + 1).to_le_bytes());
    header_buf[24..32].copy_from_slice(&(1024u64).to_le_bytes());
    assert!(matches!(
        parse_delta_header(&header_buf),
        Err(UpdaterError::DeltaApplyFailed(_))
    ));

    // Normal create_delta alias works cleanly.
    let delta = create_delta(b"hello-v1-base", b"hello-v2-target", 3).unwrap();
    assert_eq!(parse_delta_header(&delta).unwrap().target_len.raw(), 15);
}
