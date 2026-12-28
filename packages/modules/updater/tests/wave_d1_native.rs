//! Wave D1 native desktop regression tests:
//! - P0-A: `SwapTargetKind::LinuxInstallDir`, multi-file Linux `.tar.zst` materialization + ELF
//!   verification, real install layout detection (`APPIMAGE`, `.app`, app-owned install dir,
//!   standalone binary), and `NvManifestProvider` `appimage` format preference.
//! - P0-B: First-launch `reconcile_startup()` returning `AwaitingHealth { generation }` without
//!   rolling back, crash rollback after `max_boot_attempts`, generation-bound `confirm_health`
//!   blocking old v1 from confirming unbooted v2, factory error propagation, and `apply_sync`
//!   never advancing `native_version`/`native_sequence` on `RolledBack`/`Failed`.
//! - P0-C: App-owned install root validation refusing shared/system/unmarked dirs.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nativeview_codec::json::push_string;
use nativeview_updater::config::UpdaterRuntimeConfig;
use nativeview_updater::crypto::{
    NATIVE_MANIFEST_DOMAIN, TrustedPublicKey, sha256_hex_bytes, sign_ed25519_domain_from_seed,
};
use nativeview_updater::error::UpdaterError;
use nativeview_updater::factory::{
    build_production_engine_for_origin, resolve_installed_target_for_os,
};
use nativeview_updater::native::{
    DesktopSwapApplier, DesktopSwapper, INSTALL_ROOT_MARKER_FILENAME, INSTALL_ROOT_SCHEMA_VERSION,
    InstallRootDescriptor, InstallRootTargetKind, NoopSwapVerifier, OsSwapVerifier,
    PendingSwapRecord, SwapPhase, SwapPlan, SwapReconcileResult, SwapTargetKind, SwapVerifier,
    clear_all_active_native_swap_generations, is_shared_or_system_dir, load_native_state,
    materialize_native_payload, validate_app_owned_install_root, verify_linux_install_dir,
};
use nativeview_updater::providers::{NvManifestMode, NvManifestProvider};
use nativeview_updater::{
    ApplyMode, CheckContext, DirectUpdaterEngine, FeedFetcher, HostAbiInfo, InstallOrigin,
    PayloadFormat, PayloadStager, ProviderCapabilities, StagedPayload, UpdateApplier,
    UpdateCheckOptions, UpdateInfo, UpdateKind, UpdatePhase, UpdateProvider, UpdaterRouter,
};

fn build_tar_zst(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut tar = Vec::new();
    for &(name, data) in entries {
        let mut hdr = [0u8; 512];
        hdr[..name.len()].copy_from_slice(name.as_bytes());
        hdr[100..108].copy_from_slice(b"0000755\0");
        hdr[108..116].copy_from_slice(b"0000000\0");
        hdr[116..124].copy_from_slice(b"0000000\0");
        let size_oct = format!("{:011o}\0", data.len());
        hdr[124..136].copy_from_slice(size_oct.as_bytes());
        hdr[136..148].copy_from_slice(b"00000000000\0");
        hdr[148..156].fill(b' ');
        hdr[156] = b'0';
        hdr[257..263].copy_from_slice(b"ustar\0");
        hdr[263..265].copy_from_slice(b"00");
        let sum: u32 = hdr.iter().map(|&b| u32::from(b)).sum();
        let sum_oct = format!("{sum:06o}\0 ");
        hdr[148..156].copy_from_slice(sum_oct.as_bytes());
        tar.extend_from_slice(&hdr);
        tar.extend_from_slice(data);
        let pad = (512 - (data.len() % 512)) % 512;
        tar.resize(tar.len() + pad, 0);
    }
    tar.resize(tar.len() + 1024, 0);
    zstd::stream::encode_all(tar.as_slice(), 3).expect("zstd encode")
}

struct StaticFetcher(Vec<u8>);
impl FeedFetcher for StaticFetcher {
    fn fetch_bytes(&self, _: &str, _: usize) -> Result<Vec<u8>, UpdaterError> {
        Ok(self.0.clone())
    }
}

#[test]
fn p0_a_linux_install_dir_materialization_verification_layout_and_appimage_preference() {
    let tmp = tempfile::tempdir().unwrap();

    // 1. Multi-file Linux .tar.zst (ELF binary + usr/lib/ + .nv-install-root + config) -> LinuxInstallDir!
    let tar_desc = InstallRootDescriptor::new(
        "com.acme.demo",
        "1.0.0",
        "my-app",
        Some("usr/lib".into()),
        InstallRootTargetKind::LinuxInstallDir,
    )
    .unwrap()
    .to_json();
    let good_tar = build_tar_zst(&[
        ("my-app", b"\x7fELF\x02\x01\x01\x00binary"),
        ("usr/lib/libfoo.so", b"\x7fELF\x02\x01\x01\x00shared"),
        ("nv_updater_config.json", b"{\"app_id\":\"com.acme.demo\"}"),
        (INSTALL_ROOT_MARKER_FILENAME, tar_desc.as_bytes()),
    ]);
    let tar_path = tmp.path().join("linux-tree.tar.zst");
    fs::write(&tar_path, &good_tar).unwrap();
    let mat = materialize_native_payload(
        &tar_path,
        PayloadFormat::TarZst,
        &tmp.path().join("extract_good"),
        None,
    )
    .unwrap();
    assert_eq!(mat.target_kind_hint, Some(SwapTargetKind::LinuxInstallDir));
    assert!(mat.path.is_dir());
    assert!(verify_linux_install_dir(&mat.path).is_ok());
    assert!(OsSwapVerifier.verify_bundle(&mat.path, SwapTargetKind::LinuxInstallDir).is_ok());

    // 2. Multi-file Linux .tar.zst WITHOUT any ELF or #! executable MUST fail!
    let bad_tar = build_tar_zst(&[
        ("README.txt", b"hello"),
        ("nv_updater_config.json", b"{}"),
    ]);
    let bad_path = tmp.path().join("no-elf.tar.zst");
    fs::write(&bad_path, &bad_tar).unwrap();
    assert!(
        materialize_native_payload(
            &bad_path,
            PayloadFormat::TarZst,
            &tmp.path().join("extract_bad"),
            None,
        )
        .is_err()
    );

    // 3. Layout detection: APPIMAGE, owned LinuxInstallDir, owned WindowsStagedDir, standalone.
    let (ai_p, ai_k) =
        resolve_installed_target_for_os(None, Some(Path::new("/tmp/x")), Some("/opt/App.AppImage"), false)
            .unwrap();
    assert_eq!(ai_p, PathBuf::from("/opt/App.AppImage"));
    assert_eq!(ai_k, SwapTargetKind::LinuxAppImage);

    let linux_owned = tmp.path().join("acme-linux");
    fs::create_dir_all(&linux_owned).unwrap();
    let linux_exe = linux_owned.join("acme");
    fs::write(&linux_exe, b"\x7fELF").unwrap();
    let linux_desc = InstallRootDescriptor {
        schema_version: INSTALL_ROOT_SCHEMA_VERSION,
        app_id: "com.acme.linux".into(),
        version: "1.0.0".into(),
        executable: "acme".into(),
        lib_dir: Some("usr/lib".into()),
        target_kind: InstallRootTargetKind::LinuxInstallDir,
    };
    fs::write(linux_owned.join(INSTALL_ROOT_MARKER_FILENAME), linux_desc.to_json()).unwrap();
    let (lp, lk) = resolve_installed_target_for_os(None, Some(&linux_exe), None, false).unwrap();
    assert_eq!(lp, linux_owned);
    assert_eq!(lk, SwapTargetKind::LinuxInstallDir);

    let win_owned = tmp.path().join("acme-win");
    fs::create_dir_all(&win_owned).unwrap();
    let win_exe = win_owned.join("acme.exe");
    fs::write(&win_exe, b"MZ").unwrap();
    let win_desc = InstallRootDescriptor {
        schema_version: INSTALL_ROOT_SCHEMA_VERSION,
        app_id: "com.acme.win".into(),
        version: "1.0.0".into(),
        executable: "acme.exe".into(),
        lib_dir: None,
        target_kind: InstallRootTargetKind::WindowsStagedDir,
    };
    fs::write(win_owned.join(INSTALL_ROOT_MARKER_FILENAME), win_desc.to_json()).unwrap();
    let (wp, wk) = resolve_installed_target_for_os(None, Some(&win_exe), None, true).unwrap();
    assert_eq!(wp, win_owned);
    assert_eq!(wk, SwapTargetKind::WindowsStagedDir);

    // 4. NvManifestProvider prefers AppImage entry when preferred_format == AppImage.
    let seed = [71u8; 32];
    let sha_a = sha256_hex_bytes(b"tar-zst");
    let sha_b = sha256_hex_bytes(b"appimage");
    let payload = format!(
        r#"{{"version":"2.0.0","sequence":2,"expires_at":2500000000,"channel":"stable","platforms":{{"linux-x86_64":{{"url":"https://cdn.example.com/app.tar.zst","sha256":"{sha_a}","size_bytes":100,"format":"tar.zst"}},"linux-x86_64-appimage":{{"url":"https://cdn.example.com/app.AppImage","sha256":"{sha_b}","size_bytes":200,"format":"appimage"}}}}}}"#
    );
    let (sig, pub_bytes) =
        sign_ed25519_domain_from_seed(&seed, NATIVE_MANIFEST_DOMAIN, payload.as_bytes()).unwrap();
    let mut env = String::from("{\"key_id\":\"k1\",\"signature\":");
    push_string(&mut env, &sig);
    env.push_str(",\"payload\":");
    push_string(&mut env, &payload);
    env.push('}');
    let provider = NvManifestProvider::new(
        "nat",
        NvManifestMode::Native,
        "https://updates.example.com/latest.json",
        vec![TrustedPublicKey {
            key_id: "k1".into(),
            public_key: pub_bytes.into(),
        }],
        Arc::new(StaticFetcher(env.into_bytes())),
    )
    .with_preferred_format(Some(PayloadFormat::AppImage));

    let ctx = CheckContext {
        current_version: "1.0.0".into(),
        current_sequence: 1,
        native_version: "1.0.0".into(),
        target_platform: "linux-x86_64".into(),
        channel: "stable".into(),
        install_id: "id".into(),
        origin: InstallOrigin::AppImage,
        now_unix_s: 1_750_000_000,
        abi_info: HostAbiInfo::default(),
        options: UpdateCheckOptions {
            channel: None,
            force: true,
            include_ota: false,
            include_native: true,
            allow_prerelease: false,
        },
        blacklisted_ids: Vec::new(),
    };
    let info = provider.check(&ctx).unwrap().expect("appimage candidate");
    assert_eq!(info.format, PayloadFormat::AppImage);
    assert!(info.download_url.ends_with(".AppImage"));
}

#[test]
fn p0_b_first_launch_awaits_health_blocks_v1_confirm_rolls_back_on_crash_and_preserves_identity() {
    clear_all_active_native_swap_generations();
    let tmp = tempfile::tempdir().unwrap();
    let state_dir = tmp.path().join("swap");
    let live = tmp.path().join("app.bin");
    let staged = tmp.path().join("app_v2.bin");
    fs::write(&live, b"\x7fELF-v1").unwrap();
    fs::write(&staged, b"\x7fELF-v2").unwrap();

    let swapper = DesktopSwapper::new(&state_dir, Box::new(NoopSwapVerifier));
    let plan = SwapPlan {
        target_path: live.clone(),
        staged_path: staged.clone(),
        backup_path: PathBuf::from(format!("{}.nv_backup", live.display())),
        from_version: "1.0.0".into(),
        to_version: "2.0.0".into(),
        kind: SwapTargetKind::SingleBinary,
        created_unix_s: 1_750_000_000,
    };

    // 1. Old v1 performs swap (OnNextRestart). It MUST NOT be able to confirm health!
    let rec = swapper.perform_swap_with_metadata(&plan, 2, None).unwrap();
    assert_eq!(rec.boot_attempts, 0);
    assert_eq!(rec.max_boot_attempts, 2);
    assert!(matches!(swapper.confirm_health(), Err(UpdaterError::StateError(_))));
    assert_eq!(fs::read(&live).unwrap(), b"\x7fELF-v2");

    // 2. Boot 1 of v2: reconcile_on_boot_for_exe(v2) MUST return AwaitingHealth (NOT roll back!)
    //    and increment boot_attempts=1.
    let r1 = swapper.reconcile_on_boot_for_exe(Some(&live)).unwrap();
    assert_eq!(
        r1,
        SwapReconcileResult::AwaitingHealth {
            generation: rec.swap_generation
        }
    );
    assert_eq!(fs::read(&live).unwrap(), b"\x7fELF-v2");
    assert_eq!(swapper.read_pending().unwrap().unwrap().boot_attempts, 1);

    // 3. Boot 2 (simulated crash without confirm): boot_attempts -> 2, still AwaitingHealth.
    let r2 = swapper.reconcile_on_boot_for_exe(Some(&live)).unwrap();
    assert_eq!(
        r2,
        SwapReconcileResult::AwaitingHealth {
            generation: rec.swap_generation
        }
    );
    assert_eq!(swapper.read_pending().unwrap().unwrap().boot_attempts, 2);

    // 4. Boot 3 (boot_attempts >= max_boot_attempts): MUST restore backup to v1!
    let r3 = swapper.reconcile_on_boot_for_exe(Some(&live)).unwrap();
    assert_eq!(
        r3,
        SwapReconcileResult::RolledBack {
            restored_version: "1.0.0".into(),
            failed_version: "2.0.0".into(),
        }
    );
    assert_eq!(fs::read(&live).unwrap(), b"\x7fELF-v1");
    assert!(swapper.read_pending().unwrap().is_none());

    // 5. DirectUpdaterEngine::apply_sync MUST NOT advance native_version/native_sequence on RolledBack!
    let data_dir = tmp.path().join("engine_data");
    fs::write(&staged, b"\x7fELF-v2").unwrap();
    struct FixedStager(PathBuf, String);
    impl PayloadStager for FixedStager {
        fn id(&self) -> &str { "fixed" }
        fn stage(
            &self,
            info: &UpdateInfo,
            _: &Path,
            _: &std::sync::atomic::AtomicBool,
            _: &nativeview_updater::StageProgressFn<'_>,
        ) -> Result<StagedPayload, UpdaterError> {
            Ok(StagedPayload {
                update_id: info.update_id.clone(),
                kind: info.kind,
                format: info.format,
                version: info.version.clone(),
                sequence: info.sequence,
                staged_path: self.0.clone(),
                sha256_hex: self.1.clone(),
                used_delta: false,
                metadata_json: None,
            })
        }
    }
    struct FixedProvider(String);
    impl UpdateProvider for FixedProvider {
        fn id(&self) -> &str { "fixed-prov" }
        fn supported_kinds(&self) -> &[UpdateKind] { &[UpdateKind::NativeFull] }
        fn capabilities(&self) -> ProviderCapabilities { ProviderCapabilities::default() }
        fn check(&self, _: &CheckContext) -> Result<Option<UpdateInfo>, UpdaterError> {
            Ok(Some(UpdateInfo {
                update_id: "nat-2".into(),
                kind: UpdateKind::NativeFull,
                version: "2.0.0".into(),
                sequence: 2,
                release_notes: None,
                published_at_unix_s: None,
                download_size_bytes: 7,
                delta_size_bytes: None,
                mandatory: false,
                sha256_hex: self.0.clone(),
                download_url: "https://cdn.example.com/v2.bin".into(),
                delta_url: None,
                delta_sha256_hex: None,
                signature: None,
                delta_signature: None,
                assets_url: None,
                assets_sha256_hex: None,
                provider_id: "fixed-prov".into(),
                format: PayloadFormat::RawBinary,
            }))
        }
    }
    let v2_sha = sha256_hex_bytes(b"\x7fELF-v2");
    let applier_rb2 = DesktopSwapApplier::new(
        DesktopSwapper::new(data_dir.join("swap2"), Box::new(NoopSwapVerifier)),
        &live,
        SwapTargetKind::SingleBinary,
        "1.0.0",
    )
    .with_data_dir(&data_dir)
    .with_launcher(Arc::new(|_, _, _| Ok(77)));
    let router2 = Arc::new(
        UpdaterRouter::builder()
            .with_provider(Arc::new(FixedProvider(v2_sha.clone())))
            .with_stager(Arc::new(FixedStager(staged.clone(), v2_sha)))
            .with_applier(Arc::new(applier_rb2))
            .build(),
    );
    let engine = DirectUpdaterEngine::new(router2, tmp.path().join("stage2"), "1.0.0")
        .with_data_dir(&data_dir);
    engine
        .check_sync(&UpdateCheckOptions {
            channel: None,
            force: true,
            include_ota: false,
            include_native: true,
            allow_prerelease: false,
        })
        .unwrap();
    engine.download_sync("nat-2").unwrap();
    let applied = engine.apply_sync("nat-2", ApplyMode::Immediate).unwrap();
    assert_eq!(applied.phase, UpdatePhase::RolledBack);
    assert_eq!(engine.native_identity().native_version, "1.0.0");
    assert_eq!(engine.native_identity().native_sequence, 0);
    assert!(load_native_state(&data_dir).unwrap().is_none());

    // 6. Factory propagates startup reconciliation errors (missing backup and missing target in
    // RollingBack phase, i.e. genuinely unrecoverable).
    let broken_data = tmp.path().join("broken_factory_data");
    let broken_swap = DesktopSwapper::new(broken_data.join("swap"), Box::new(NoopSwapVerifier));
    let missing_target = tmp.path().join("missing_live_target");
    broken_swap
        .write_pending(&PendingSwapRecord {
            target_path: missing_target.clone(),
            backup_path: tmp.path().join("missing.nv_backup"),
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
            kind: SwapTargetKind::SingleBinary,
            phase: SwapPhase::RollingBack,
            healthy_marker_path: broken_swap.healthy_marker_path(),
            swap_generation: 99,
            boot_attempts: 2,
            max_boot_attempts: 2,
            created_unix_s: 1_750_000_000,
        })
        .unwrap();
    let cfg = UpdaterRuntimeConfig {
        enabled: true,
        app_id: "com.acme.broken".into(),
        native_version: "1.0.0".into(),
        app_store_id: Some("123456".into()),
        data_dir: Some(broken_data),
        target_path: Some(missing_target),
        ..UpdaterRuntimeConfig::default()
    };
    assert!(build_production_engine_for_origin(
        cfg,
        Arc::new(StaticFetcher(Vec::new())),
        InstallOrigin::Standalone,
    )
    .is_err());
}

#[test]
fn p0_c_install_root_ownership_rejects_shared_system_and_unmarked_portable_dirs() {
    for bad in [
        "/",
        "C:\\",
        "C:\\Windows",
        "C:\\Windows\\System32",
        "C:\\Program Files",
        "C:\\Program Files (x86)",
        "C:\\Users",
        "C:\\Users\\alice",
        "C:\\Users\\alice\\Desktop",
        "C:\\Users\\alice\\Downloads",
        "C:\\Users\\alice\\AppData\\Local\\Temp",
        "/usr",
        "/usr/bin",
        "/bin",
        "/tmp",
    ] {
        assert!(
            is_shared_or_system_dir(Path::new(bad)),
            "expected `{bad}` to be classified as shared/system"
        );
        assert!(matches!(
            validate_app_owned_install_root(Path::new(bad), None),
            Err(UpdaterError::Unsupported(_))
        ));
    }

    // Unmarked portable directory MUST be refused with Unsupported!
    let tmp = tempfile::tempdir().unwrap();
    let unmarked = tmp.path().join("portable-no-marker");
    fs::create_dir_all(&unmarked).unwrap();
    let exe = unmarked.join("app");
    fs::write(&exe, b"\x7fELF").unwrap();
    assert!(matches!(
        validate_app_owned_install_root(&unmarked, None),
        Err(UpdaterError::Unsupported(_))
    ));

    let staged_dir = tmp.path().join("staged-tree");
    fs::create_dir_all(&staged_dir).unwrap();
    fs::write(staged_dir.join("app"), b"\x7fELF-v2").unwrap();
    let applier = DesktopSwapApplier::new(
        DesktopSwapper::new(tmp.path().join("swap"), Box::new(NoopSwapVerifier)),
        &exe,
        SwapTargetKind::SingleBinary,
        "1.0.0",
    )
    .with_expected_app_id("com.acme.portable");
    let staged_payload = StagedPayload {
        update_id: "dir-upd".into(),
        kind: UpdateKind::NativeFull,
        format: PayloadFormat::TarZst,
        version: "2.0.0".into(),
        sequence: 2,
        staged_path: staged_dir,
        sha256_hex: String::new(),
        used_delta: false,
        metadata_json: None,
    };
    assert!(matches!(
        applier.preflight_verify(&staged_payload),
        Err(UpdaterError::Unsupported(_))
    ));
    assert!(matches!(
        applier.apply(&staged_payload, ApplyMode::OnNextRestart),
        Err(UpdaterError::Unsupported(_))
    ));

    // Adding a valid typed `.nv-install-root` makes the app-owned directory valid!
    let desc = InstallRootDescriptor {
        schema_version: INSTALL_ROOT_SCHEMA_VERSION,
        app_id: "com.acme.portable".into(),
        version: "1.0.0".into(),
        executable: "app".into(),
        lib_dir: None,
        target_kind: InstallRootTargetKind::LinuxInstallDir,
    };
    fs::write(unmarked.join(INSTALL_ROOT_MARKER_FILENAME), desc.to_json()).unwrap();
    assert!(validate_app_owned_install_root(&unmarked, Some("com.acme.portable")).is_ok());
    assert!(applier.preflight_verify(&staged_payload).is_ok());
}
