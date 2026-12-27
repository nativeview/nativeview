//! Astra Wave E1 comprehensive regression tests:
//! - P0-A & P0-C: Typed `.nv-install-root` (`InstallRootDescriptor`) ownership validation,
//!   exact Linux entrypoint verification (excluding `.so`/`.dylib`/`.dll`), `LD_LIBRARY_PATH`
//!   and `CFBundleExecutable` direct launch commands, Windows detached swap phase journal, and
//!   Windows `-NoRelaunch` (`OnNextRestart`).
//! - P0-B: Replacement-process SHA-256 identity (`NotReplacementProcess` blocks old v1 from
//!   binding or confirming v2), persistent cross-process monotonic `swap_gen.txt` under
//!   `swap.lock`, and post-rollback `nv_updater_config.json` identity reload in `factory.rs`.
//! - P0-E: Canonical shared `resolve_ota_asset_url` for both empty and non-empty `base_url`.
//! - P1-1 & P1-2: Dynamic delta base resolution (`native_base/installed.archive`) AFTER
//!   confirmation on the SAME engine instance, archive promotion error propagation, and
//!   confirmed `to_sha256` preservation across `mark_healthy_sync`.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use nativeview_updater::config::{UPDATER_CONFIG_FILENAME, UpdaterRuntimeConfig};
use nativeview_updater::crypto::{sha256_hex_bytes, sha256_hex_file};
use nativeview_updater::error::UpdaterError;
use nativeview_updater::factory::build_production_engine_for_origin;
use nativeview_updater::native::{
    DEFAULT_NATIVE_MAX_BOOT_ATTEMPTS, DefaultPayloadStager, DesktopSwapApplier, DesktopSwapper,
    INSTALL_ROOT_MARKER_FILENAME, INSTALL_ROOT_SCHEMA_VERSION, INSTALLED_ARCHIVE_FILENAME,
    InstallRootDescriptor, InstallRootTargetKind, NATIVE_BASE_SUBDIR, NativeStateRecord,
    NoopSwapVerifier, PendingSwapRecord, SwapPhase, SwapPlan, SwapReconcileResult, SwapTargetKind,
    build_launch_command, clear_all_active_native_swap_generations, encode_nvdelta,
    is_shared_library_filename, load_native_state, next_swap_generation,
    persist_native_state_atomic, validate_app_owned_install_root, verify_linux_install_dir,
};
use nativeview_updater::{
    ApplyMode, DirectUpdaterEngine, FeedFetcher, InstallOrigin, PayloadFormat, PayloadStager,
    StagedPayload, UpdateApplier, UpdateInfo, UpdateKind, UpdaterRouter, resolve_ota_asset_url,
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

#[test]
fn p0_b_replacement_process_identity_persistent_swap_gen_and_post_rollback_config_reload() {
    clear_all_active_native_swap_generations();
    let tmp = tempfile::tempdir().unwrap();
    let state_dir = tmp.path().join("swap_state");

    let v1_exe_copy = tmp.path().join("v1_running.bin");
    let live_bin = tmp.path().join("app.bin");
    let staged_v2 = tmp.path().join("app_v2.bin");
    let staged_v3 = tmp.path().join("app_v3.bin");

    let v1_bytes = b"\x7fELF\x02\x01\x01\x00-version-1-binary";
    let v2_bytes = b"\x7fELF\x02\x01\x01\x00-version-2-binary";
    let v3_bytes = b"\x7fELF\x02\x01\x01\x00-version-3-broken";
    fs::write(&v1_exe_copy, v1_bytes).unwrap();
    fs::write(&live_bin, v1_bytes).unwrap();
    fs::write(&staged_v2, v2_bytes).unwrap();
    fs::write(&staged_v3, v3_bytes).unwrap();

    // 1. Persistent monotonic swap_gen.txt across fresh DesktopSwapper instances.
    let g1 = next_swap_generation(&state_dir).unwrap();
    let g2 = next_swap_generation(&state_dir).unwrap();
    assert!(g1 >= 1 && g2 == g1 + 1);

    let swapper1 = DesktopSwapper::new(&state_dir, Box::new(NoopSwapVerifier));
    let plan_v2 = SwapPlan {
        target_path: live_bin.clone(),
        staged_path: staged_v2.clone(),
        backup_path: PathBuf::from(format!("{}.nv_backup", live_bin.display())),
        from_version: "1.0.0".into(),
        to_version: "2.0.0".into(),
        kind: SwapTargetKind::SingleBinary,
        created_unix_s: 1_750_000_001,
    };
    let rec_v2 = swapper1
        .perform_swap_with_metadata(&plan_v2, 2, Some(sha256_hex_bytes(v2_bytes)))
        .unwrap();
    assert_eq!(rec_v2.swap_generation, g2 + 1);
    assert_eq!(
        rec_v2.expected_exe_sha256.as_deref(),
        Some(sha256_hex_bytes(v2_bytes).as_str())
    );

    // 2. Old v1 process calls reconcile_on_boot_for_exe -> MUST return NotReplacementProcess,
    //    MUST NOT increment boot_attempts, MUST NOT bind generation, and MUST NOT confirm health!
    let swapper_v1_proc = DesktopSwapper::new(&state_dir, Box::new(NoopSwapVerifier));
    assert_eq!(
        swapper_v1_proc
            .reconcile_on_boot_for_exe(Some(&v1_exe_copy))
            .unwrap(),
        SwapReconcileResult::NotReplacementProcess
    );
    assert_eq!(
        swapper_v1_proc.read_pending().unwrap().unwrap().boot_attempts,
        0
    );
    assert!(matches!(
        swapper_v1_proc.confirm_health(),
        Err(UpdaterError::StateError(_))
    ));

    // 3. Real v2 process (`live_bin`) reconciles -> AwaitingHealth, then confirms health cleanly!
    let swapper_v2_proc = DesktopSwapper::new(&state_dir, Box::new(NoopSwapVerifier));
    assert_eq!(
        swapper_v2_proc
            .reconcile_on_boot_for_exe(Some(&live_bin))
            .unwrap(),
        SwapReconcileResult::AwaitingHealth {
            generation: rec_v2.swap_generation
        }
    );
    let confirmed = swapper_v2_proc.confirm_health().unwrap();
    assert_eq!(confirmed.to_version, "2.0.0");
    assert!(swapper_v2_proc.read_pending().unwrap().is_none());

    // 4. Stage v3 -> generation strictly increases (never resets to 1), exhaust boot attempts ->
    //    factory rolls back AND reloads restored v2 `nv_updater_config.json` identity!
    let install_dir = tmp.path().join("install_v2");
    let backup_dir = PathBuf::from(format!("{}.nv_backup", install_dir.display()));
    let data_dir = tmp.path().join("factory_data");
    fs::create_dir_all(&install_dir).unwrap();
    fs::create_dir_all(&backup_dir).unwrap();
    fs::write(install_dir.join("app"), v3_bytes).unwrap();
    fs::write(backup_dir.join("app"), v2_bytes).unwrap();
    let restored_v2_cfg = r#"{
        "enabled": true,
        "app_id": "com.acme.reload",
        "native_version": "2.0.0",
        "native_sequence": 20,
        "app_store_id": "123456"
    }"#;
    fs::write(backup_dir.join(UPDATER_CONFIG_FILENAME), restored_v2_cfg).unwrap();

    let factory_swap = DesktopSwapper::new(data_dir.join("swap"), Box::new(NoopSwapVerifier));
    let g_v3 = next_swap_generation(factory_swap.state_dir()).unwrap();
    let cur_exe_sha = std::env::current_exe()
        .ok()
        .and_then(|p| sha256_hex_file(&p).ok());
    factory_swap
        .write_pending(&PendingSwapRecord {
            target_path: install_dir.clone(),
            backup_path: backup_dir.clone(),
            from_version: "2.0.0".into(),
            to_version: "3.0.0".into(),
            target_version: "3.0.0".into(),
            to_sequence: 30,
            to_sha256: Some(sha256_hex_bytes(v3_bytes)),
            expected_exe_sha256: cur_exe_sha,
            expected_appimage_sha256: None,
            expected_config_sha256: None,
            launcher_pid: Some(0),
            helper_pid: None,
            old_entrypoint: None,
            new_entrypoint: None,
            archive_path: None,
            kind: SwapTargetKind::LinuxInstallDir,
            phase: SwapPhase::Verifying,
            healthy_marker_path: factory_swap.healthy_marker_path(),
            swap_generation: g_v3,
            boot_attempts: DEFAULT_NATIVE_MAX_BOOT_ATTEMPTS,
            max_boot_attempts: DEFAULT_NATIVE_MAX_BOOT_ATTEMPTS,
            created_unix_s: 1_750_000_050,
        })
        .unwrap();

    // Launch factory with stale v3 config in memory -> rollback restores backup_dir (v2) AND
    // reloads `nv_updater_config.json` from the restored install so identity is v2 (seq 20)!
    let v3_cfg = UpdaterRuntimeConfig {
        enabled: true,
        app_id: "com.acme.reload".into(),
        native_version: "3.0.0".into(),
        native_sequence: 30,
        app_store_id: Some("123456".into()),
        data_dir: Some(data_dir),
        target_path: Some(install_dir.clone()),
        ..UpdaterRuntimeConfig::default()
    };
    let engine = build_production_engine_for_origin(
        v3_cfg,
        Arc::new(MapFetcher(HashMap::new())),
        InstallOrigin::Standalone,
    )
    .unwrap();
    assert_eq!(engine.native_identity().native_version, "2.0.0");
    assert_eq!(engine.native_identity().native_sequence, 20);
    assert_eq!(fs::read(install_dir.join("app")).unwrap(), v2_bytes);
}

#[test]
fn p0_a_and_p0_c_install_root_descriptor_linux_entrypoint_macos_direct_launch_and_win_phases() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("acme-studio");
    fs::create_dir_all(root.join("usr/lib")).unwrap();
    let root_exe = root.join("acme-studio");
    fs::write(&root_exe, b"\x7fELF\x02\x01\x01\x00main").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&root_exe, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fs::write(root.join("usr/lib/libnativeview_updater.so"), b"\x7fELF\x02\x01\x01\x00so").unwrap();

    // 1. Bare `nv_updater_config.json` without `.nv-install-root` MUST be rejected!
    fs::write(root.join(UPDATER_CONFIG_FILENAME), b"{\"app_id\":\"com.acme.studio\"}").unwrap();
    assert!(matches!(
        validate_app_owned_install_root(&root, Some("com.acme.studio")),
        Err(UpdaterError::Unsupported(_))
    ));

    // 2. Non-JSON legacy `.nv-install-root` MUST be rejected!
    fs::write(root.join(INSTALL_ROOT_MARKER_FILENAME), b"1").unwrap();
    assert!(matches!(
        validate_app_owned_install_root(&root, Some("com.acme.studio")),
        Err(UpdaterError::Unsupported(_))
    ));

    // 3. Wrong schema_version, traversal executable, or mismatched app_id MUST be rejected!
    let bad_schema = InstallRootDescriptor {
        schema_version: 2,
        app_id: "com.acme.studio".into(),
        version: "1.0.0".into(),
        executable: "acme-studio".into(),
        lib_dir: Some("usr/lib".into()),
        target_kind: InstallRootTargetKind::LinuxInstallDir,
    };
    fs::write(root.join(INSTALL_ROOT_MARKER_FILENAME), bad_schema.to_json()).unwrap();
    assert!(validate_app_owned_install_root(&root, Some("com.acme.studio")).is_err());

    let bad_trav = InstallRootDescriptor {
        schema_version: INSTALL_ROOT_SCHEMA_VERSION,
        app_id: "com.acme.studio".into(),
        version: "1.0.0".into(),
        executable: "../escape".into(),
        lib_dir: None,
        target_kind: InstallRootTargetKind::LinuxInstallDir,
    };
    fs::write(root.join(INSTALL_ROOT_MARKER_FILENAME), bad_trav.to_json()).unwrap();
    assert!(validate_app_owned_install_root(&root, Some("com.acme.studio")).is_err());

    let valid_desc = InstallRootDescriptor {
        schema_version: INSTALL_ROOT_SCHEMA_VERSION,
        app_id: "com.acme.studio".into(),
        version: "1.0.0".into(),
        executable: "acme-studio".into(),
        lib_dir: Some("usr/lib".into()),
        target_kind: InstallRootTargetKind::LinuxInstallDir,
    };
    fs::write(root.join(INSTALL_ROOT_MARKER_FILENAME), valid_desc.to_json()).unwrap();

    // Mismatched expected app_id rejected; matching app_id accepted!
    assert!(validate_app_owned_install_root(&root, Some("com.other.app")).is_err());
    let parsed = validate_app_owned_install_root(&root, Some("com.acme.studio")).unwrap();
    assert_eq!(parsed, valid_desc);

    // 4. Linux install dir verification rejects shared-library-only dirs and verifies declared exe!
    assert!(is_shared_library_filename(Path::new("libfoo.so")));
    assert!(is_shared_library_filename(Path::new("libfoo.so.1.2")));
    assert!(is_shared_library_filename(Path::new("libfoo.dylib")));
    assert!(is_shared_library_filename(Path::new("helper.dll")));
    assert!(!is_shared_library_filename(Path::new("acme-studio")));

    let so_only = tmp.path().join("so-only");
    fs::create_dir_all(so_only.join("usr/lib")).unwrap();
    fs::write(so_only.join("usr/lib/libfoo.so"), b"\x7fELF\x02\x01\x01\x00").unwrap();
    assert!(
        verify_linux_install_dir(&so_only).is_err(),
        "directory containing only .so shared libraries must be rejected"
    );

    verify_linux_install_dir(&root).unwrap();

    // Corrupt declared executable (even though usr/lib/*.so has \x7fELF) -> MUST fail!
    fs::write(root.join("acme-studio"), b"not-an-elf").unwrap();
    assert!(verify_linux_install_dir(&root).is_err());
    fs::write(root.join("acme-studio"), b"\x7fELF\x02\x01\x01\x00main").unwrap();

    // 5. Linux launch command resolves declared executable & prepends usr/lib to LD_LIBRARY_PATH!
    let linux_cmd = build_launch_command(&root, SwapTargetKind::LinuxInstallDir).unwrap();
    assert_eq!(linux_cmd.get_program(), root.join("acme-studio").as_os_str());
    let ld_env = linux_cmd
        .get_envs()
        .find(|(k, _)| *k == "LD_LIBRARY_PATH")
        .and_then(|(_, v)| v)
        .expect("LD_LIBRARY_PATH set");
    assert!(
        ld_env
            .to_string_lossy()
            .starts_with(root.join("usr/lib").to_string_lossy().as_ref())
    );

    // 6. macOS launch command resolves Contents/MacOS/<CFBundleExecutable> directly (no bare `open -n`)!
    let app_bundle = tmp.path().join("Studio.app");
    fs::create_dir_all(app_bundle.join("Contents/MacOS")).unwrap();
    fs::write(
        app_bundle.join("Contents/Info.plist"),
        r#"<?xml version="1.0"?><plist version="1.0"><dict><key>CFBundleExecutable</key><string>StudioBin</string></dict></plist>"#,
    )
    .unwrap();
    let mac_exe = app_bundle.join("Contents/MacOS/StudioBin");
    fs::write(&mac_exe, [0xCF, 0xFA, 0xED, 0xFE, 0, 0, 0, 0]).unwrap();
    let mac_cmd = build_launch_command(&app_bundle, SwapTargetKind::MacOsAppBundle).unwrap();
    assert_eq!(mac_cmd.get_program(), mac_exe.as_os_str());

    // 7. Windows detached PowerShell script updates pending.json phases & supports -NoRelaunch!
    let swapper = DesktopSwapper::new(tmp.path().join("win_swap"), Box::new(NoopSwapVerifier));
    let plan = SwapPlan {
        target_path: tmp.path().join("WinApp"),
        staged_path: tmp.path().join("WinApp.staged"),
        backup_path: tmp.path().join("WinApp.nv_backup"),
        from_version: "1.0.0".into(),
        to_version: "2.0.0".into(),
        kind: SwapTargetKind::WindowsStagedDir,
        created_unix_s: 1_750_000_000,
    };
    let ps_imm = swapper
        .build_windows_detached_swap_script_with_mode(&plan, 1234, Path::new("C:\\App\\app.exe"), false)
        .unwrap();
    for required in [
        "Set-NvPhase 'backing_up'",
        "Set-NvPhase 'swapping'",
        "Set-NvPhase 'launching'",
        "Set-NvPhase 'rolling_back'",
        "param([switch]$NoRelaunch)",
    ] {
        assert!(ps_imm.contains(required), "missing `{required}` in PS script");
    }
    assert!(!ps_imm.ends_with("-NoRelaunch"));

    let ps_next = swapper
        .build_windows_detached_swap_script_with_mode(&plan, 1234, Path::new("C:\\App\\app.exe"), true)
        .unwrap();
    assert!(ps_next.ends_with("-NoRelaunch"));
}

#[test]
fn p0_e_resolve_ota_asset_url_consistent_for_empty_and_non_empty_base_url() {
    let sha = sha256_hex_bytes(b"icon-bytes");
    let sha_upper = sha.to_ascii_uppercase();

    // Non-empty base_url -> `<trimmed_base>/<sha256_hex>/<rel_path>`.
    let with_base = resolve_ota_asset_url(
        "https://cdn.example.com/ota/1.2.0/assets.nvmanifest",
        "https://assets.example.com/cdn/",
        "icons/app.png",
        &sha_upper,
    )
    .unwrap();
    assert_eq!(
        with_base,
        format!("https://assets.example.com/cdn/{sha}/icons/app.png")
    );

    // Empty base_url -> `<parent_of_assets_manifest_url>/assets/<sha256_hex>/<rel_path>`.
    let without_base = resolve_ota_asset_url(
        "https://cdn.example.com/ota/1.2.0/assets.nvmanifest",
        "",
        "icons/app.png",
        &sha,
    )
    .unwrap();
    assert_eq!(
        without_base,
        format!("https://cdn.example.com/ota/1.2.0/assets/{sha}/icons/app.png")
    );

    // Reject traversal or invalid digest.
    assert!(resolve_ota_asset_url("https://cdn.example.com/a", "", "../evil.png", &sha).is_err());
    assert!(resolve_ota_asset_url("https://cdn.example.com/a", "", "ok.png", "not-hex").is_err());
}

#[test]
fn p1_1_and_p1_2_dynamic_delta_base_after_confirmation_and_mark_healthy_preserves_confirmed_digest() {
    clear_all_active_native_swap_generations();
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let staging_dir = tmp.path().join("staging");
    let live_bin = tmp.path().join("studio.bin");

    let v1_bytes = b"\x7fELF\x02\x01\x01\x00-studio-release-v1-payload".to_vec();
    let v2_bytes = b"\x7fELF\x02\x01\x01\x00-studio-release-v2-payload".to_vec();
    let v3_bytes = b"\x7fELF\x02\x01\x01\x00-studio-release-v3-payload".to_vec();
    let v2_sha = sha256_hex_bytes(&v2_bytes);
    let v3_sha = sha256_hex_bytes(&v3_bytes);
    let delta_2_to_3 = encode_nvdelta(&v2_bytes, &v3_bytes, 3).unwrap();
    let delta_sha = sha256_hex_bytes(&delta_2_to_3);

    fs::write(&live_bin, &v1_bytes).unwrap();

    // Pre-populate native_state.json with OLD v1 digest.
    let v1_sha = sha256_hex_bytes(&v1_bytes);
    persist_native_state_atomic(
        &data_dir,
        &NativeStateRecord {
            native_version: "1.0.0".into(),
            native_sequence: 1,
            native_artifact_sha256: Some(v1_sha.clone()),
        },
    )
    .unwrap();

    // Construct stager with `with_data_dir(&data_dir)` BEFORE `installed.archive` exists!
    let mut routes = HashMap::new();
    routes.insert("https://cdn.example.com/v2.bin".into(), v2_bytes.clone());
    routes.insert("https://cdn.example.com/v2_to_v3.nvdelta".into(), delta_2_to_3);
    // Intentionally omit full v3 URL so staging v3 ONLY succeeds if dynamic delta base works!
    let fetcher = Arc::new(MapFetcher(routes));
    let stager = Arc::new(
        DefaultPayloadStager::new(fetcher, Vec::new())
            .with_data_dir(&data_dir)
            .with_delta_enabled(true),
    );

    let swapper = DesktopSwapper::new(data_dir.join("swap"), Box::new(NoopSwapVerifier));
    let applier = Arc::new(
        DesktopSwapApplier::new(swapper, &live_bin, SwapTargetKind::SingleBinary, "1.0.0")
            .with_data_dir(&data_dir),
    );
    let router = Arc::new(
        UpdaterRouter::builder()
            .with_stager(Arc::clone(&stager) as Arc<dyn PayloadStager>)
            .with_applier(Arc::clone(&applier) as Arc<dyn UpdateApplier>)
            .build(),
    );
    let engine = DirectUpdaterEngine::new(router, &staging_dir, "1.0.0").with_data_dir(&data_dir);

    // 1. Stage v2 (full) & apply OnNextRestart.
    let cancel = AtomicBool::new(false);
    let v2_info = UpdateInfo {
        update_id: "nat-v2".into(),
        kind: UpdateKind::NativeFull,
        version: "2.0.0".into(),
        sequence: 2,
        release_notes: None,
        published_at_unix_s: None,
        download_size_bytes: v2_bytes.len() as u64,
        delta_size_bytes: None,
        mandatory: false,
        sha256_hex: v2_sha.clone(),
        download_url: "https://cdn.example.com/v2.bin".into(),
        delta_url: None,
        delta_sha256_hex: None,
        signature: None,
        delta_signature: None,
        assets_url: None,
        assets_sha256_hex: None,
        provider_id: "test".into(),
        format: PayloadFormat::RawBinary,
    };
    let staged_v2: StagedPayload = stager
        .stage(&v2_info, &staging_dir, &cancel, &|_, _, _| {})
        .unwrap();
    applier.apply(&staged_v2, ApplyMode::OnNextRestart).unwrap();

    // 2. Simulate v2 boot reconciliation + engine.mark_healthy_sync():
    //    MUST promote installed.archive AND preserve v2_sha (NOT overwrite with v1_sha!).
    let rec = applier.reconcile_startup_for_exe(Some(&live_bin)).unwrap();
    assert!(matches!(rec, SwapReconcileResult::AwaitingHealth { .. }));
    let confirmed = engine.mark_healthy_sync().unwrap();
    assert!(confirmed.healthy);
    assert_eq!(confirmed.native_version, "2.0.0");

    let saved = load_native_state(&data_dir).unwrap().expect("native_state.json");
    assert_eq!(saved.native_version, "2.0.0");
    assert_eq!(saved.native_sequence, 2);
    assert_eq!(
        saved.native_artifact_sha256.as_deref(),
        Some(v2_sha.as_str()),
        "mark_healthy_sync must preserve confirmed to_sha256 instead of overwriting with old v1 digest"
    );
    assert_eq!(
        engine.native_identity().native_artifact_sha256.as_deref(),
        Some(v2_sha.as_str())
    );
    assert!(
        data_dir
            .join(NATIVE_BASE_SUBDIR)
            .join(INSTALLED_ARCHIVE_FILENAME)
            .is_file()
    );

    // 3. On the SAME stager instance (created before confirmation!), stage v3 using `.nvdelta`:
    //    MUST dynamically resolve `<data_dir>/native_base/installed.archive` and verify its SHA-256!
    let v3_info = UpdateInfo {
        update_id: "nat-v3".into(),
        kind: UpdateKind::NativeDelta,
        version: "3.0.0".into(),
        sequence: 3,
        release_notes: None,
        published_at_unix_s: None,
        download_size_bytes: v3_bytes.len() as u64,
        delta_size_bytes: Some(128),
        mandatory: false,
        sha256_hex: v3_sha.clone(),
        download_url: "https://cdn.example.com/missing-full-v3.bin".into(),
        delta_url: Some("https://cdn.example.com/v2_to_v3.nvdelta".into()),
        delta_sha256_hex: Some(delta_sha),
        signature: None,
        delta_signature: None,
        assets_url: None,
        assets_sha256_hex: None,
        provider_id: "test".into(),
        format: PayloadFormat::RawBinary,
    };
    let staged_v3 = stager
        .stage(&v3_info, &staging_dir, &cancel, &|_, _, _| {})
        .unwrap();
    assert!(staged_v3.used_delta, "expected dynamic installed.archive delta reconstruction");
    assert_eq!(staged_v3.sha256_hex, v3_sha);
    assert_eq!(fs::read(&staged_v3.staged_path).unwrap(), v3_bytes);
}
