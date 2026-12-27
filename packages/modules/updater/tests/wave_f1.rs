//! Astra Wave F1 comprehensive regression suite:
//! - P0.1: AppImage archive vs inner `APPDIR` executable identity + unified Linux descriptor-required
//!   entrypoint resolution + Unix execute-permission validation.
//! - P0.2: Identical shell executable bytes bound by `launcher_pid` + `expected_config_sha256` +
//!   release identity; idempotent in-process reconciliation; identity checked BEFORE rollback;
//!   corrupt/overflow `swap_gen.txt` fail-closed.
//! - P0.3: Single pre-OTA native recovery (`reconcile_native_boot_before_ota` /
//!   `nv_updater_reconcile_native_boot`) preserving v2 OTA slots and rebuilding ALL config fields.
//! - P0.4 & P0.5: BOM-less UTF-8 Windows detached swapper + `swap.lock` + `HandedOff` with live
//!   `helper_pid` + distinct `old_entrypoint` / `new_entrypoint`.
//! - P0.8: Prepared OTA boot transaction (`prepare` -> `commit` / `abort` / `mark_healthy`).
//! - P1.1 & P1.2: Replayable `SwapPhase::Confirming`, rejected `installed.archive` never returned
//!   via delta fallback, single persistent `native_state.json` writer.
//! - P2.2: Canonical typed `InstallRootDescriptor::new` + `InstallRootTargetKind`.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use nativeview_abi::NvModStatus;
use nativeview_assets::{ASSET_FLAG_BUNDLED, AssetManifest, AssetManifestEntry};
use nativeview_resources::AssetSourceChain;
use nativeview_updater::config::{
    UPDATER_CONFIG_FILENAME, UpdaterRuntimeConfig, set_embedded_config_json,
};
use nativeview_updater::crypto::{sha256_hex_bytes, sha256_hex_file};
use nativeview_updater::error::UpdaterError;
use nativeview_updater::factory::{
    build_production_engine_for_origin, reconcile_native_boot_before_ota, resolve_delta_base_path,
};
use nativeview_updater::native::{
    DEFAULT_NATIVE_MAX_BOOT_ATTEMPTS, DefaultPayloadStager, DesktopSwapApplier, DesktopSwapper,
    INSTALL_ROOT_MARKER_FILENAME, INSTALLED_ARCHIVE_FILENAME, InstallRootDescriptor,
    InstallRootTargetKind, NATIVE_BASE_SUBDIR, NativeStateRecord, NoopSwapVerifier,
    PENDING_ARCHIVE_FILENAME, PendingSwapRecord, ProcessBootIdentity, SwapPhase, SwapPlan,
    SwapReconcileResult, SwapTargetKind, clear_all_active_native_swap_generations,
    compute_running_appimage_sha256, encode_nvdelta, load_native_state, next_swap_generation,
    persist_native_state_atomic, verify_linux_install_dir,
};
use nativeview_updater::ota::boot_tx::{
    clear_prepared_ota_boots, nv_updater_abort_ota_boot, nv_updater_commit_ota_boot,
    nv_updater_mark_ota_boot_healthy, nv_updater_prepare_ota_boot,
};
use nativeview_updater::ota::hot_swap::OTA_ASSET_SOURCE_NAME;
use nativeview_updater::ota::slots::{OtaSlotManager, SlotId};
use nativeview_updater::{
    FeedFetcher, InstallOrigin, PayloadFormat, PayloadStager, UpdateInfo, UpdateKind,
};

struct MapFetcher(HashMap<String, Vec<u8>>);
impl FeedFetcher for MapFetcher {
    fn fetch_bytes(&self, url: &str, _max_bytes: usize) -> Result<Vec<u8>, UpdaterError> {
        self.0
            .get(url)
            .cloned()
            .ok_or_else(|| UpdaterError::NotFound(format!("missing fixture URL `{url}`")))
    }
}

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

#[test]
fn p0_1_and_p2_2_appimage_identity_and_descriptor_required_linux_exec_bits() {
    clear_all_active_native_swap_generations();
    let tmp = tempfile::tempdir().unwrap();

    // P2.2: Canonical constructor rejects empty version; parser rejects missing/invalid target_kind.
    assert!(InstallRootDescriptor::new(
        "com.acme.app",
        "",
        "bin/app",
        None,
        InstallRootTargetKind::LinuxInstallDir,
    )
    .is_err());
    assert!(InstallRootDescriptor::from_json_bytes(
        br#"{"schema_version":1,"app_id":"com.acme.app","version":"1.0.0","executable":"app"}"#
    )
    .is_err());
    assert!(InstallRootDescriptor::from_json_bytes(
        br#"{"schema_version":1,"app_id":"com.acme.app","version":"","executable":"app","target_kind":"linux_install_dir"}"#
    )
    .is_err());
    let desc = InstallRootDescriptor::new(
        "com.acme.app",
        "1.0.0",
        "usr/bin/app",
        Some("usr/lib".into()),
        InstallRootTargetKind::LinuxInstallDir,
    )
    .unwrap();
    assert_eq!(
        InstallRootDescriptor::from_json_bytes(desc.to_json().as_bytes()).unwrap(),
        desc
    );

    // P0.1: Descriptor-free Linux directory MUST fail even if it has an executable ELF!
    let no_desc = tmp.path().join("no_desc");
    fs::create_dir_all(&no_desc).unwrap();
    let no_desc_exe = no_desc.join("app");
    fs::write(&no_desc_exe, b"\x7fELF\x02\x01\x01\x00").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&no_desc_exe, fs::Permissions::from_mode(0o755)).unwrap();
    }
    assert!(verify_linux_install_dir(&no_desc).is_err());

    // P0.1: Non-executable (0o644) declared entrypoint rejected on Unix!
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir = tmp.path().join("no_exec_bit");
        fs::create_dir_all(dir.join("usr/bin")).unwrap();
        let exe = dir.join("usr/bin/app");
        fs::write(&exe, b"\x7fELF\x02\x01\x01\x00").unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o644)).unwrap();
        fs::write(dir.join(INSTALL_ROOT_MARKER_FILENAME), desc.to_json()).unwrap();
        assert!(verify_linux_install_dir(&dir).is_err());
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
        verify_linux_install_dir(&dir).unwrap();
    }

    // P0.1: AppImage outer archive vs mounted APPDIR inner binary identity!
    let live_ai = tmp.path().join("Acme.AppImage");
    let staged_ai = tmp.path().join("Acme_v2.AppImage");
    let appdir = tmp.path().join("mount_appdir");
    fs::create_dir_all(appdir.join("usr/bin")).unwrap();
    let inner_bin = appdir.join("usr/bin/acme");
    fs::write(&live_ai, b"\x7fELF-appimage-v1-outer").unwrap();
    fs::write(&staged_ai, b"\x7fELF-appimage-v2-outer").unwrap();
    fs::write(&inner_bin, b"\x7fELF-inner-usr-bin-different-bytes").unwrap();

    // compute_running_appimage_sha256 verifies inner_bin is inside APPDIR and hashes outer APPIMAGE!
    let v2_outer_sha = sha256_hex_bytes(b"\x7fELF-appimage-v2-outer");
    assert_eq!(
        compute_running_appimage_sha256(Some(&inner_bin), Some(&staged_ai), Some(&appdir))
            .as_deref(),
        Some(v2_outer_sha.as_str())
    );
    // Unrelated binary outside APPDIR is rejected!
    let outsider = tmp.path().join("outsider");
    fs::write(&outsider, b"\x7fELF-other").unwrap();
    assert_eq!(
        compute_running_appimage_sha256(Some(&outsider), Some(&staged_ai), Some(&appdir)),
        None
    );

    let swapper = DesktopSwapper::new(tmp.path().join("ai_swap"), Box::new(NoopSwapVerifier));
    let plan = SwapPlan {
        target_path: live_ai.clone(),
        staged_path: staged_ai.clone(),
        backup_path: PathBuf::from(format!("{}.nv_backup", live_ai.display())),
        from_version: "1.0.0".into(),
        to_version: "2.0.0".into(),
        kind: SwapTargetKind::LinuxAppImage,
        created_unix_s: 1_760_000_000,
    };
    let rec = swapper.perform_swap(&plan).unwrap();
    assert_eq!(rec.expected_appimage_sha256.as_deref(), Some(v2_outer_sha.as_str()));

    // Replacement running inner_bin inside APPDIR with APPIMAGE == live_ai matches and confirms!
    let v2_id = ProcessBootIdentity::for_executable(
        std::process::id().wrapping_add(11),
        Some(&inner_bin),
        Some(&live_ai),
        Some(&appdir),
        None,
    );
    assert_eq!(
        swapper.reconcile_on_boot_with_identity(&v2_id).unwrap(),
        SwapReconcileResult::AwaitingHealth {
            generation: rec.swap_generation
        }
    );
    swapper.confirm_health().unwrap();
}

#[test]
fn p0_2_identical_shell_bytes_idempotent_reconcile_and_checked_swap_gen() {
    clear_all_active_native_swap_generations();
    let tmp = tempfile::tempdir().unwrap();
    let state_dir = tmp.path().join("swap_state");

    // Checked swap_gen.txt: corrupt file errors instead of resetting to 0!
    fs::create_dir_all(&state_dir).unwrap();
    fs::write(state_dir.join("swap_gen.txt"), b"not-a-number\n").unwrap();
    assert!(next_swap_generation(&state_dir).is_err());
    fs::write(state_dir.join("swap_gen.txt"), format!("{}\n", u64::MAX)).unwrap();
    assert!(next_swap_generation(&state_dir).is_err());
    fs::remove_file(state_dir.join("swap_gen.txt")).unwrap();

    // Two releases with IDENTICAL host shell executable bytes, differing only in config!
    let identical_shell = b"\x7fELF\x02\x01\x01\x00-shared-host-shell-bytes";
    let live_dir = tmp.path().join("install");
    let staged_dir = tmp.path().join("staged_v2");
    fs::create_dir_all(&live_dir).unwrap();
    fs::create_dir_all(&staged_dir).unwrap();
    let live_exe = live_dir.join("shell");
    let staged_exe = staged_dir.join("shell");
    fs::write(&live_exe, identical_shell).unwrap();
    fs::write(&staged_exe, identical_shell).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&live_exe, fs::Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(&staged_exe, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let v1_cfg_path = tmp.path().join("v1_running_cfg.json");
    let v1_cfg = r#"{"enabled":true,"app_id":"com.acme.same","native_version":"1.0.0","native_sequence":1,"app_store_id":"111"}"#;
    let v2_cfg = r#"{"enabled":true,"app_id":"com.acme.same","native_version":"2.0.0","native_sequence":2,"app_store_id":"111"}"#;
    fs::write(&v1_cfg_path, v1_cfg).unwrap();
    fs::write(live_dir.join(UPDATER_CONFIG_FILENAME), v1_cfg).unwrap();
    fs::write(staged_dir.join(UPDATER_CONFIG_FILENAME), v2_cfg).unwrap();
    let d1 = InstallRootDescriptor::new("com.acme.same", "1.0.0", "shell", None, InstallRootTargetKind::LinuxInstallDir).unwrap();
    let d2 = InstallRootDescriptor::new("com.acme.same", "2.0.0", "shell", None, InstallRootTargetKind::LinuxInstallDir).unwrap();
    fs::write(live_dir.join(INSTALL_ROOT_MARKER_FILENAME), d1.to_json()).unwrap();
    fs::write(staged_dir.join(INSTALL_ROOT_MARKER_FILENAME), d2.to_json()).unwrap();

    let swapper = DesktopSwapper::new(&state_dir, Box::new(NoopSwapVerifier));
    let plan = SwapPlan {
        target_path: live_dir.clone(),
        staged_path: staged_dir,
        backup_path: PathBuf::from(format!("{}.nv_backup", live_dir.display())),
        from_version: "1.0.0".into(),
        to_version: "2.0.0".into(),
        kind: SwapTargetKind::LinuxInstallDir,
        created_unix_s: 1_760_000_010,
    };
    let rec = swapper.perform_swap_with_metadata(&plan, 2, None).unwrap();
    assert_eq!(rec.launcher_pid, Some(std::process::id()));

    // Old launcher process (same PID AND identical shell bytes!) MUST get NotReplacementProcess!
    let launcher_id = ProcessBootIdentity::for_executable(
        std::process::id(),
        Some(&live_exe),
        None,
        None,
        Some(&live_dir.join(UPDATER_CONFIG_FILENAME)),
    );
    assert_eq!(
        swapper.reconcile_on_boot_with_identity(&launcher_id).unwrap(),
        SwapReconcileResult::NotReplacementProcess
    );
    // Another v1 process (different PID, identical shell bytes, v1 config) MUST ALSO fail identity!
    let other_v1 = ProcessBootIdentity::for_executable(
        std::process::id().wrapping_add(7),
        Some(&live_exe),
        None,
        None,
        Some(&v1_cfg_path),
    );
    assert_eq!(
        swapper.reconcile_on_boot_with_identity(&other_v1).unwrap(),
        SwapReconcileResult::NotReplacementProcess
    );

    // Even if boot_attempts == max_boot_attempts, launcher_pid MUST NEVER trigger rollback!
    let mut maxed = swapper.read_pending().unwrap().unwrap();
    maxed.boot_attempts = maxed.max_boot_attempts;
    swapper.write_pending(&maxed).unwrap();
    assert_eq!(
        swapper.reconcile_on_boot_with_identity(&launcher_id).unwrap(),
        SwapReconcileResult::NotReplacementProcess
    );
    assert!(swapper.read_pending().unwrap().is_some());

    // Reset boot_attempts to 0 and simulate idempotent repeated reconciliation in the SAME process!
    maxed.boot_attempts = 0;
    maxed.launcher_pid = Some(0);
    swapper.write_pending(&maxed).unwrap();
    let v2_this_proc = ProcessBootIdentity::for_executable(
        std::process::id(),
        Some(&live_exe),
        None,
        None,
        Some(&live_dir.join(UPDATER_CONFIG_FILENAME)),
    );
    let r1 = swapper.reconcile_on_boot_with_identity(&v2_this_proc).unwrap();
    let r2 = swapper.reconcile_on_boot_with_identity(&v2_this_proc).unwrap();
    let r3 = swapper.reconcile_on_boot_with_identity(&v2_this_proc).unwrap();
    assert_eq!(r1, SwapReconcileResult::AwaitingHealth { generation: rec.swap_generation });
    assert_eq!(r2, r1);
    assert_eq!(r3, r1);
    // boot_attempts incremented ONCE despite 3 reconciliations in the same process!
    assert_eq!(swapper.read_pending().unwrap().unwrap().boot_attempts, 1);
}

#[test]
fn p0_3_pre_ota_native_rollback_preserves_v2_ota_slots_and_rebuilds_full_config() {
    clear_all_active_native_swap_generations();
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let install_dir = tmp.path().join("app_root");
    let backup_dir = PathBuf::from(format!("{}.nv_backup", install_dir.display()));
    fs::create_dir_all(&install_dir).unwrap();
    fs::create_dir_all(&backup_dir).unwrap();
    fs::write(install_dir.join("app"), b"\x7fELF-v3").unwrap();
    fs::write(backup_dir.join("app"), b"\x7fELF-v2").unwrap();

    // Seed v2 OTA slot BEFORE v3 fails!
    let mut ota_v2 = OtaSlotManager::open_scoped(
        &data_dir,
        "com.acme.fullcfg",
        "v2-ota-ch",
        "2.0.0",
        20,
        None,
        "fp-v2",
    )
    .unwrap();
    let wasm = valid_wasm(7);
    let wsha = sha256_hex_bytes(&wasm);
    ota_v2
        .stage_and_activate("ota-keep-v2", "2.0.1", 5, &wasm, &wsha, &[])
        .unwrap();
    drop(ota_v2);

    // Restored v2 config has distinct channel, ota_channel, host_modules, store hint, fingerprint.
    let v2_cfg_json = r#"{
        "enabled": true,
        "app_id": "com.acme.fullcfg",
        "native_version": "2.0.0",
        "native_sequence": 20,
        "native_build_fingerprint": "fp-v2",
        "channel": "v2-stable",
        "ota_channel": "v2-ota-ch",
        "host_modules": ["updater", "http", "v2-mod"],
        "app_store_id": "222222"
    }"#;
    fs::write(backup_dir.join(UPDATER_CONFIG_FILENAME), v2_cfg_json).unwrap();

    let swapper = DesktopSwapper::new(data_dir.join("swap"), Box::new(NoopSwapVerifier));
    let cur_sha = std::env::current_exe()
        .ok()
        .and_then(|p| sha256_hex_file(&p).ok());
    swapper
        .write_pending(&PendingSwapRecord {
            target_path: install_dir.clone(),
            backup_path: backup_dir,
            from_version: "2.0.0".into(),
            to_version: "3.0.0".into(),
            target_version: "3.0.0".into(),
            to_sequence: 30,
            to_sha256: None,
            expected_exe_sha256: cur_sha,
            expected_appimage_sha256: None,
            expected_config_sha256: None,
            launcher_pid: Some(0),
            helper_pid: None,
            old_entrypoint: None,
            new_entrypoint: None,
            archive_path: None,
            kind: SwapTargetKind::LinuxInstallDir,
            phase: SwapPhase::Verifying,
            healthy_marker_path: swapper.healthy_marker_path(),
            swap_generation: next_swap_generation(swapper.state_dir()).unwrap(),
            boot_attempts: DEFAULT_NATIVE_MAX_BOOT_ATTEMPTS,
            max_boot_attempts: DEFAULT_NATIVE_MAX_BOOT_ATTEMPTS,
            created_unix_s: 1_760_000_020,
        })
        .unwrap();

    let v3_cfg = UpdaterRuntimeConfig {
        enabled: true,
        app_id: "com.acme.fullcfg".into(),
        native_version: "3.0.0".into(),
        native_sequence: 30,
        native_build_fingerprint: Some("fp-v3".into()),
        channel: "v3-canary".into(),
        ota_channel: Some("v3-ota-ch".into()),
        host_modules: vec!["updater".into(), "v3-only".into()],
        app_store_id: Some("333333".into()),
        data_dir: Some(data_dir.clone()),
        target_path: Some(install_dir),
        ..UpdaterRuntimeConfig::default()
    };

    let rec = reconcile_native_boot_before_ota(v3_cfg.clone()).unwrap();
    assert!(matches!(rec.outcome, SwapReconcileResult::RolledBack { .. }));
    assert_eq!(rec.effective_config.native_version, "2.0.0");
    assert_eq!(rec.effective_config.channel, "v2-stable");
    assert_eq!(rec.effective_config.ota_channel.as_deref(), Some("v2-ota-ch"));
    assert_eq!(rec.effective_config.app_store_id.as_deref(), Some("222222"));
    assert_eq!(rec.effective_config.host_modules, vec!["updater", "http", "v2-mod"]);

    // Building engine now opens OTA with restored v2 scope — v2's OTA slot is PRESERVED!
    let engine = build_production_engine_for_origin(
        rec.effective_config,
        Arc::new(MapFetcher(HashMap::new())),
        InstallOrigin::Standalone,
    )
    .unwrap();
    assert_eq!(engine.native_identity().native_version, "2.0.0");
    assert_eq!(engine.native_identity().channel, "v2-stable");
    assert_eq!(engine.native_identity().ota_channel.as_deref(), Some("v2-ota-ch"));
    let ota_after = OtaSlotManager::open_scoped(
        &data_dir,
        "com.acme.fullcfg",
        "v2-ota-ch",
        "2.0.0",
        20,
        None,
        "fp-v2",
    )
    .unwrap();
    assert!(!ota_after.invalidated_on_open());
    assert_eq!(ota_after.state().pending_slot, Some(SlotId::A));
}

#[test]
fn p0_4_and_p0_5_bom_interoperability_handed_off_liveness_and_distinct_entrypoints() {
    clear_all_active_native_swap_generations();
    let tmp = tempfile::tempdir().unwrap();
    let state_dir = tmp.path().join("win_state");
    let target = tmp.path().join("WinApp");
    fs::create_dir_all(&target).unwrap();

    let swapper = DesktopSwapper::new(&state_dir, Box::new(NoopSwapVerifier));
    let plan = SwapPlan {
        target_path: target.clone(),
        staged_path: tmp.path().join("WinApp.staged"),
        backup_path: tmp.path().join("WinApp.nv_backup"),
        from_version: "1.0.0".into(),
        to_version: "2.0.0".into(),
        kind: SwapTargetKind::WindowsStagedDir,
        created_unix_s: 1_760_000_030,
    };

    // P0.4 + P0.5: Detached script uses BOM-less UTF-8, swap.lock, phase/gen checks, and distinct entrypoints!
    let script = swapper
        .build_windows_detached_swap_script_for_handoff(
            &plan,
            1234,
            Path::new("C:\\App\\old_name.exe"),
            Path::new("C:\\App\\new_name.exe"),
            7,
            false,
        )
        .unwrap();
    assert!(!script.contains("Set-Content -Encoding UTF8"));
    assert!(script.contains("System.Text.UTF8Encoding($false)"));
    assert!(script.contains("[System.IO.File]::ReadAllText("));
    assert!(script.contains("[System.IO.File]::WriteAllText("));
    assert!(script.contains("[System.IO.File]::Open("));
    assert!(script.contains("swap_generation"));
    assert!(script.contains("C:\\App\\new_name.exe"));
    assert!(script.contains("C:\\App\\old_name.exe"));

    // P0.5: HandedOff with a LIVE helper_pid is NOT deleted as abandoned!
    let rec = PendingSwapRecord {
        target_path: target.clone(),
        backup_path: plan.backup_path.clone(),
        from_version: "1.0.0".into(),
        to_version: "2.0.0".into(),
        target_version: "2.0.0".into(),
        to_sequence: 2,
        to_sha256: None,
        expected_exe_sha256: None,
        expected_appimage_sha256: None,
        expected_config_sha256: None,
        launcher_pid: Some(999_999),
        helper_pid: Some(std::process::id()), // demonstrably alive!
        old_entrypoint: Some(PathBuf::from("C:\\App\\old_name.exe")),
        new_entrypoint: Some(PathBuf::from("C:\\App\\new_name.exe")),
        archive_path: None,
        kind: SwapTargetKind::WindowsStagedDir,
        phase: SwapPhase::HandedOff,
        healthy_marker_path: swapper.healthy_marker_path(),
        swap_generation: 7,
        boot_attempts: 0,
        max_boot_attempts: 2,
        created_unix_s: 1_760_000_030,
    };
    swapper.write_pending(&rec).unwrap();
    // Writer MUST emit strictly BOM-less UTF-8!
    let written = fs::read(swapper.pending_path()).unwrap();
    assert!(!written.starts_with(b"\xEF\xBB\xBF"));
    // Reader also tolerates a leading BOM if an external tool ever wrote one!
    let mut with_bom = b"\xEF\xBB\xBF".to_vec();
    with_bom.extend_from_slice(&written);
    fs::write(swapper.pending_path(), &with_bom).unwrap();
    assert_eq!(swapper.read_pending().unwrap().unwrap().swap_generation, 7);

    // Live helper_pid prevents cleanup!
    assert_eq!(
        swapper.reconcile_on_boot_for_exe(None).unwrap(),
        SwapReconcileResult::NotReplacementProcess
    );
    assert!(swapper.pending_path().is_file());

    // Dead helper_pid (None) with no backup cleans up abandoned pre-rename handoff!
    let mut dead_rec = rec;
    dead_rec.helper_pid = None;
    swapper.write_pending(&dead_rec).unwrap();
    assert_eq!(
        swapper.reconcile_on_boot_for_exe(None).unwrap(),
        SwapReconcileResult::Clean
    );
    assert!(!swapper.pending_path().exists());
}

#[test]
fn p0_8_prepared_ota_boot_transaction_commit_abort_and_token_health() {
    clear_prepared_ota_boots();
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("ota_tx_data");

    let cfg_json = format!(
        r#"{{"enabled":true,"app_id":"com.acme.tx","native_version":"1.0.0","native_build_fingerprint":"fp-tx","data_dir":"{}","app_store_id":"123"}}"#,
        data_dir.to_string_lossy().replace('\\', "\\\\")
    );
    set_embedded_config_json(Some(cfg_json.as_bytes())).unwrap();

    let mut mgr = OtaSlotManager::open_scoped(
        &data_dir,
        "com.acme.tx",
        "stable",
        "1.0.0",
        0,
        None,
        "fp-tx",
    )
    .unwrap();
    let wasm = valid_wasm(9);
    let wsha = sha256_hex_bytes(&wasm);
    let icon = b"PNG-VERIFIED-TX-ASSET";
    let manifest = AssetManifest::new(
        "",
        vec![
            AssetManifestEntry::new("nested/icon.png", sha256_array(icon), icon.len() as u64, ASSET_FLAG_BUNDLED)
                .unwrap(),
        ],
    )
    .unwrap()
    .encode()
    .unwrap();
    let msha = sha256_hex_bytes(&manifest);
    mgr.stage_and_activate_with_assets_manifest(
        "ota-tx-1",
        "1.1.0",
        1,
        &wasm,
        &wsha,
        Some(&manifest),
        Some(&msha),
        &[("nested/icon.png", icon)],
    )
    .unwrap();

    AssetSourceChain::global().unregister(OTA_ASSET_SOURCE_NAME);
    let (mut tok, mut flags) = (0u64, 0u32);
    let (mut wb, mut ab, mut tb, mut ws, mut asb) = ([0u8; 512], [0u8; 512], [0u8; 128], [0u8; 96], [0u8; 96]);
    let (mut wl, mut al, mut tl, mut wsl, mut asl) = (0usize, 0usize, 0usize, 0usize, 0usize);

    // 1. Prepare does NOT activate AssetSourceChain yet, and uncommitted token refuses mark_healthy!
    // SAFETY: Valid stack buffers.
    let rc = unsafe {
        nv_updater_prepare_ota_boot(
            &mut tok,
            wb.as_mut_ptr(), wb.len(), &mut wl,
            ab.as_mut_ptr(), ab.len(), &mut al,
            tb.as_mut_ptr(), tb.len(), &mut tl,
            ws.as_mut_ptr(), ws.len(), &mut wsl,
            asb.as_mut_ptr(), asb.len(), &mut asl,
            &mut flags,
        )
    };
    assert_eq!(rc, NvModStatus::Ok as i32);
    assert!(tok >= 1);
    assert!(AssetSourceChain::global().load("asset://nested/icon.png").is_none());
    assert_ne!(nv_updater_mark_ota_boot_healthy(tok), NvModStatus::Ok as i32);

    // 2. Commit activates VerifiedSlotAssetSource and enables exact-token health confirmation!
    assert_eq!(nv_updater_commit_ota_boot(tok), NvModStatus::Ok as i32);
    let loaded = AssetSourceChain::global()
        .load("asset://nested/icon.png")
        .expect("asset source active")
        .expect("verified bytes");
    assert_eq!(&*loaded.bytes, icon);
    assert_eq!(nv_updater_mark_ota_boot_healthy(tok), NvModStatus::Ok as i32);

    // 3. Stage v2, prepare, then ABORT before commit -> rolls back slot B cleanly!
    let wasm2 = valid_wasm(10);
    let wsha2 = sha256_hex_bytes(&wasm2);
    mgr.stage_and_activate("ota-tx-2", "1.2.0", 2, &wasm2, &wsha2, &[]).unwrap();
    let mut tok2 = 0u64;
    // SAFETY: Valid stack buffers.
    let rc2 = unsafe {
        nv_updater_prepare_ota_boot(
            &mut tok2,
            wb.as_mut_ptr(), wb.len(), &mut wl,
            ab.as_mut_ptr(), ab.len(), &mut al,
            tb.as_mut_ptr(), tb.len(), &mut tl,
            ws.as_mut_ptr(), ws.len(), &mut wsl,
            asb.as_mut_ptr(), asb.len(), &mut asl,
            &mut flags,
        )
    };
    assert_eq!(rc2, NvModStatus::Ok as i32);
    assert_eq!(nv_updater_abort_ota_boot(tok2), NvModStatus::Ok as i32);
    let mgr_after = OtaSlotManager::open_scoped(
        &data_dir,
        "com.acme.tx",
        "stable",
        "1.0.0",
        0,
        None,
        "fp-tx",
    )
    .unwrap();
    assert_eq!(mgr_after.state().pending_slot, None);
    assert!(mgr_after.state().is_blacklisted("ota-tx-2"));
    assert_eq!(mgr_after.state().active_slot, Some(SlotId::A));

    AssetSourceChain::global().unregister(OTA_ASSET_SOURCE_NAME);
    set_embedded_config_json(None).unwrap();
}

#[test]
fn p1_1_and_p1_2_confirming_replay_and_rejected_installed_archive_not_reused_as_delta_base() {
    clear_all_active_native_swap_generations();
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let live_bin = tmp.path().join("app.bin");
    let backup_bin = tmp.path().join("app.bin.nv_backup");
    fs::write(&live_bin, b"\x7fELF-v2").unwrap();
    fs::write(&backup_bin, b"\x7fELF-v1").unwrap();

    // Seed pending.archive and an interrupted SwapPhase::Confirming journal!
    let base_dir = data_dir.join(NATIVE_BASE_SUBDIR);
    fs::create_dir_all(&base_dir).unwrap();
    let archive_bytes = b"confirmed-v2-archive-bytes";
    let archive_sha = sha256_hex_bytes(archive_bytes);
    let pending_archive = base_dir.join(PENDING_ARCHIVE_FILENAME);
    fs::write(&pending_archive, archive_bytes).unwrap();

    let swapper = DesktopSwapper::new(data_dir.join("swap"), Box::new(NoopSwapVerifier));
    swapper
        .write_pending(&PendingSwapRecord {
            target_path: live_bin.clone(),
            backup_path: backup_bin.clone(),
            from_version: "1.0.0".into(),
            to_version: "2.0.0".into(),
            target_version: "2.0.0".into(),
            to_sequence: 42,
            to_sha256: Some(archive_sha.clone()),
            expected_exe_sha256: None,
            expected_appimage_sha256: None,
            expected_config_sha256: None,
            launcher_pid: None,
            helper_pid: None,
            old_entrypoint: None,
            new_entrypoint: None,
            archive_path: Some(pending_archive.clone()),
            kind: SwapTargetKind::SingleBinary,
            phase: SwapPhase::Confirming,
            healthy_marker_path: swapper.healthy_marker_path(),
            swap_generation: 9,
            boot_attempts: 1,
            max_boot_attempts: 2,
            created_unix_s: 1_760_000_040,
        })
        .unwrap();

    // Startup reconciliation replays Confirming -> promotes installed.archive + writes native_state.json
    // + deletes backup & pending.json!
    let applier = DesktopSwapApplier::new(
        DesktopSwapper::new(data_dir.join("swap"), Box::new(NoopSwapVerifier)),
        &live_bin,
        SwapTargetKind::SingleBinary,
        "1.0.0",
    )
    .with_data_dir(&data_dir);
    assert_eq!(
        applier.reconcile_startup().unwrap(),
        SwapReconcileResult::ConfirmedHealthy {
            version: "2.0.0".into()
        }
    );
    assert!(!backup_bin.exists());
    assert!(base_dir.join(INSTALLED_ARCHIVE_FILENAME).is_file());
    let saved = load_native_state(&data_dir).unwrap().unwrap();
    assert_eq!(saved.native_version, "2.0.0");
    assert_eq!(saved.native_sequence, 42);
    assert_eq!(saved.native_artifact_sha256.as_deref(), Some(archive_sha.as_str()));

    // P1.1: Corrupt installed.archive so it fails digest verification -> fallback MUST NOT return
    // installed.archive again!
    let installed_archive = base_dir.join(INSTALLED_ARCHIVE_FILENAME);
    fs::write(&installed_archive, b"tampered-archive").unwrap();
    persist_native_state_atomic(
        &data_dir,
        &NativeStateRecord {
            native_version: "2.0.0".into(),
            native_sequence: 42,
            native_artifact_sha256: Some(archive_sha),
        },
    )
    .unwrap();
    assert_eq!(
        resolve_delta_base_path(&data_dir, Some(&(tmp.path().join("Dir"), SwapTargetKind::LinuxInstallDir))),
        None
    );

    let v3_bytes = b"\x7fELF-v3-full".to_vec();
    let v3_sha = sha256_hex_bytes(&v3_bytes);
    let bad_delta = encode_nvdelta(b"tampered-archive", &v3_bytes, 3).unwrap();
    let mut routes = HashMap::new();
    routes.insert("https://cdn.example.com/v3.nvdelta".into(), bad_delta);
    routes.insert("https://cdn.example.com/v3.bin".into(), v3_bytes.clone());
    let stager = DefaultPayloadStager::new(Arc::new(MapFetcher(routes)), Vec::new())
        .with_data_dir(&data_dir)
        // Even if caller explicitly misconfigures current_artifact_path = installed.archive, it is rejected!
        .with_current_artifact_path(Some(installed_archive));
    let info = UpdateInfo {
        update_id: "nat-v3".into(),
        kind: UpdateKind::NativeDelta,
        version: "3.0.0".into(),
        sequence: 43,
        release_notes: None,
        published_at_unix_s: None,
        download_size_bytes: v3_bytes.len() as u64,
        delta_size_bytes: Some(64),
        mandatory: false,
        sha256_hex: v3_sha,
        download_url: "https://cdn.example.com/v3.bin".into(),
        delta_url: Some("https://cdn.example.com/v3.nvdelta".into()),
        delta_sha256_hex: None,
        signature: None,
        delta_signature: None,
        assets_url: None,
        assets_sha256_hex: None,
        provider_id: "test".into(),
        format: PayloadFormat::RawBinary,
    };
    let staged = stager
        .stage(&info, &tmp.path().join("stg"), &AtomicBool::new(false), &|_, _, _| {})
        .unwrap();
    assert!(!staged.used_delta, "rejected installed.archive must NEVER be reused via fallback");
}
