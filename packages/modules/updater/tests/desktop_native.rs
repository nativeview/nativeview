//! Integration tests for desktop `InstallOrigin` detection, `.nvdelta` zstd binary
//! reconstruction + fallback, detached desktop bundle swapping + crash rollback, and the
//! `DirectUpdaterEngine` + `UpdaterRouter` end-to-end pipeline.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use nativeview_updater::crypto::sha256_hex_bytes;
use nativeview_updater::error::UpdaterError;
use nativeview_updater::native::delta::{
    apply_delta, apply_delta_with_fallback, generate_delta, parse_delta_header,
};
use nativeview_updater::native::origin::{
    HostOsKind, OriginProbe, detect_install_origin, is_windows_apps_path,
};
use nativeview_updater::native::swap::{
    DesktopSwapper, MacOsPinnedVerifier, NoopSwapVerifier, SwapPlan, SwapReconcileResult,
    SwapTargetKind, SwapVerifier, parse_codesign_designated_requirement, parse_codesign_team_id,
    verify_macos_bundle_pinned,
};
use nativeview_updater::providers::TauriJsonProvider;
use nativeview_updater::{
    ActiveSlotInfo, ApplyMode, ApplyOutcome, DirectUpdaterEngine, FeedFetcher, InstallOrigin,
    PayloadStager, StageProgressFn, StagedPayload, UpdateApplier,
    UpdateCheckOptions, UpdateInfo, UpdateKind, UpdatePhase, UpdaterRouter,
};

struct StaticFetcher(Vec<u8>);
impl FeedFetcher for StaticFetcher {
    fn fetch_bytes(&self, _url: &str, max_bytes: usize) -> Result<Vec<u8>, UpdaterError> {
        if self.0.len() > max_bytes {
            return Err(UpdaterError::PayloadTooLarge {
                actual: self.0.len() as u64,
                max: max_bytes as u64,
            });
        }
        Ok(self.0.clone())
    }
}

struct MockProbe {
    os: HostOsKind,
    exe: Option<PathBuf>,
    envs: HashMap<String, String>,
    paths: Vec<PathBuf>,
    msix_name: Option<String>,
    msix_store: bool,
}

impl MockProbe {
    fn new(os: HostOsKind) -> Self {
        Self {
            os,
            exe: None,
            envs: HashMap::new(),
            paths: Vec::new(),
            msix_name: None,
            msix_store: false,
        }
    }
}

impl OriginProbe for MockProbe {
    fn os_kind(&self) -> HostOsKind {
        self.os
    }
    fn exe_path(&self) -> Option<PathBuf> {
        self.exe.clone()
    }
    fn env_var(&self, key: &str) -> Option<String> {
        self.envs.get(key).cloned()
    }
    fn path_exists(&self, path: &Path) -> bool {
        self.paths.iter().any(|p| p == path)
    }
    fn msix_package_full_name(&self) -> Option<String> {
        self.msix_name.clone()
    }
    fn is_microsoft_store_msix(&self) -> bool {
        self.msix_store
    }
}

#[test]
fn install_origin_detector_covers_all_desktop_and_mobile_origins() {
    let mut p = MockProbe::new(HostOsKind::MacOs);
    p.exe = Some(PathBuf::from("/Applications/Demo.app/Contents/MacOS/Demo"));
    p.paths.push(PathBuf::from(
        "/Applications/Demo.app/Contents/_MASReceipt/receipt",
    ));
    assert_eq!(detect_install_origin(&p), InstallOrigin::MacAppStore);

    let mut p = MockProbe::new(HostOsKind::MacOs);
    p.exe = Some(PathBuf::from(
        "/opt/homebrew/Caskroom/demo/1.0/Demo.app/Contents/MacOS/Demo",
    ));
    assert_eq!(detect_install_origin(&p), InstallOrigin::Homebrew);

    let mut p = MockProbe::new(HostOsKind::MacOs);
    p.exe = Some(PathBuf::from(
        "/private/var/folders/xx/AppTranslocation/UUID/d/Demo.app/Contents/MacOS/Demo",
    ));
    assert_eq!(detect_install_origin(&p), InstallOrigin::AppTranslocation);

    let mut p = MockProbe::new(HostOsKind::Windows);
    p.msix_name = Some("Acme.Demo_1.0.0_x64__abc".into());
    p.msix_store = true;
    assert_eq!(detect_install_origin(&p), InstallOrigin::MicrosoftStore);
    p.msix_store = false;
    assert_eq!(detect_install_origin(&p), InstallOrigin::MsixSideload);

    let mut p = MockProbe::new(HostOsKind::Windows);
    p.exe = Some(PathBuf::from(
        "C:\\Users\\dev\\AppData\\Local\\Microsoft\\WinGet\\Packages\\Acme.Demo\\demo.exe",
    ));
    assert_eq!(detect_install_origin(&p), InstallOrigin::WinGet);

    let mut p = MockProbe::new(HostOsKind::Windows);
    p.exe = Some(PathBuf::from("C:\\Users\\dev\\scoop\\apps\\demo\\current\\demo.exe"));
    assert_eq!(detect_install_origin(&p), InstallOrigin::Scoop);

    let mut p = MockProbe::new(HostOsKind::Linux);
    p.paths.push(PathBuf::from("/.flatpak-info"));
    assert_eq!(detect_install_origin(&p), InstallOrigin::Flatpak);

    let mut p = MockProbe::new(HostOsKind::Linux);
    p.envs.insert("SNAP".into(), "/snap/demo/current".into());
    assert_eq!(detect_install_origin(&p), InstallOrigin::Snap);

    let mut p = MockProbe::new(HostOsKind::Linux);
    p.envs.insert("APPIMAGE".into(), "/opt/demo/Demo.AppImage".into());
    assert_eq!(detect_install_origin(&p), InstallOrigin::AppImage);

    let mut p = MockProbe::new(HostOsKind::Linux);
    p.exe = Some(PathBuf::from("/usr/bin/demo"));
    p.paths.push(PathBuf::from("/var/lib/dpkg/status"));
    assert_eq!(detect_install_origin(&p), InstallOrigin::SystemPackageManager);

    let mut p = MockProbe::new(HostOsKind::Linux);
    p.exe = Some(PathBuf::from("/opt/demo/apps/demo"));
    assert_eq!(detect_install_origin(&p), InstallOrigin::Standalone);

    let mut p = MockProbe::new(HostOsKind::MacOs);
    p.exe = Some(PathBuf::from(
        "/Applications/Demo.app/Contents/MacOS/Demo",
    ));
    p.envs.insert("HOMEBREW_PREFIX".into(), String::new());
    assert_eq!(
        detect_install_origin(&p),
        InstallOrigin::Standalone,
        "empty HOMEBREW_PREFIX must not classify standalone apps as Homebrew"
    );
    p.envs.insert("HOMEBREW_PREFIX".into(), "/Applications".into());
    p.exe = Some(PathBuf::from("/ApplicationsExtra/Demo"));
    assert_eq!(
        detect_install_origin(&p),
        InstallOrigin::Standalone,
        "HOMEBREW_PREFIX must require path separator boundary"
    );
    assert!(is_windows_apps_path(Path::new(
        "C:\\Program Files\\WindowsApps\\Acme.Demo_1.0\\demo.exe"
    )));
    assert!(!is_windows_apps_path(Path::new("C:\\Program Files\\Demo\\demo.exe")));

    assert_eq!(
        detect_install_origin(&MockProbe::new(HostOsKind::Ios)),
        InstallOrigin::IosAppStore
    );
    assert_eq!(
        detect_install_origin(&MockProbe::new(HostOsKind::Android)),
        InstallOrigin::GooglePlay
    );
    assert_eq!(
        detect_install_origin(&MockProbe::new(HostOsKind::Web)),
        InstallOrigin::WebPwa
    );
}

#[test]
fn nvdelta_roundtrip_and_corrupt_delta_fallback() {
    let mut base = vec![0u8; 256 * 1024];
    let mut x = 0x1234_5678_9ABC_DEF0u64;
    for chunk in base.chunks_mut(8) {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let bytes = x.to_le_bytes();
        chunk.copy_from_slice(&bytes[..chunk.len()]);
    }
    let mut target = base.clone();
    for i in (1024..2048).step_by(7) {
        target[i] ^= 0x5A;
    }
    target.splice(128 * 1024..128 * 1024, vec![0xABu8; 2048]);

    let delta = generate_delta(&base, &target, 9).unwrap();
    let header = parse_delta_header(&delta).unwrap();
    assert_eq!(header.base_len.raw(), base.len() as u64);
    assert_eq!(header.target_len.raw(), target.len() as u64);
    assert!(
        delta.len() < target.len() / 10,
        "expected >90% delta savings, got {} vs {}",
        delta.len(),
        target.len()
    );

    let reconstructed = apply_delta(&base, &delta).unwrap();
    assert_eq!(reconstructed, target);

    let mut corrupt = delta.clone();
    let last = corrupt.len() - 1;
    corrupt[last] ^= 0xFF;
    assert!(matches!(
        apply_delta(&base, &corrupt),
        Err(UpdaterError::DeltaApplyFailed(_))
    ));

    let expected_sha = sha256_hex_bytes(&target);
    let (via_delta, used_delta) = apply_delta_with_fallback(&base, &delta, &expected_sha, || {
        Err(UpdaterError::StateError("should not fetch full".into()))
    })
    .unwrap();
    assert!(used_delta);
    assert_eq!(via_delta, target);

    let (via_full, used_delta_2) = apply_delta_with_fallback(&base, &corrupt, &expected_sha, || {
        Ok(target.clone())
    })
    .unwrap();
    assert!(!used_delta_2);
    assert_eq!(via_full, target);
}

struct RejectTamperedVerifier;
impl SwapVerifier for RejectTamperedVerifier {
    fn verify_bundle(&self, staged_path: &Path, _kind: SwapTargetKind) -> Result<(), UpdaterError> {
        if fs::read_to_string(staged_path.join("version.txt"))
            .unwrap_or_default()
            .contains("tampered")
        {
            return Err(UpdaterError::InvalidSignature(
                "codesign rejected tampered bundle".into(),
            ));
        }
        Ok(())
    }
    fn strip_quarantine(&self, _: &Path, _: SwapTargetKind) -> Result<(), UpdaterError> {
        Ok(())
    }
}

#[test]
fn desktop_swapper_live_swap_tamper_rejection_and_crash_rollback_in_tempdir() {
    let tmp = tempfile::tempdir().unwrap();
    let state_dir = tmp.path().join("state");
    let live_app = tmp.path().join("Demo.app");
    let backup_app = tmp.path().join("Demo.app.nv_backup");

    fs::create_dir_all(&live_app).unwrap();
    fs::write(live_app.join("version.txt"), "1.0.0").unwrap();

    // 1. Tampered staged bundle is rejected before touching live v1.0.0.
    let tampered_stage = tmp.path().join("Demo-tampered.app");
    fs::create_dir_all(&tampered_stage).unwrap();
    fs::write(tampered_stage.join("version.txt"), "2.0.0-tampered").unwrap();

    let strict_swapper = DesktopSwapper::new(&state_dir, Box::new(RejectTamperedVerifier));
    let tampered_plan = SwapPlan {
        target_path: live_app.clone(),
        staged_path: tampered_stage,
        backup_path: backup_app.clone(),
        from_version: "1.0.0".into(),
        to_version: "2.0.0-tampered".into(),
        kind: SwapTargetKind::MacOsAppBundle,
        created_unix_s: 1_750_000_000,
    };
    assert!(matches!(
        strict_swapper.perform_swap(&tampered_plan),
        Err(UpdaterError::InvalidSignature(_))
    ));
    assert_eq!(fs::read_to_string(live_app.join("version.txt")).unwrap(), "1.0.0");

    // 2. Healthy live swap 1.0.0 -> 2.0.0.
    let stage_v2 = tmp.path().join("Demo-2.0.0.app");
    fs::create_dir_all(&stage_v2).unwrap();
    fs::write(stage_v2.join("version.txt"), "2.0.0").unwrap();

    let swapper = DesktopSwapper::new(&state_dir, Box::new(NoopSwapVerifier));
    let plan_v2 = SwapPlan {
        target_path: live_app.clone(),
        staged_path: stage_v2,
        backup_path: backup_app.clone(),
        from_version: "1.0.0".into(),
        to_version: "2.0.0".into(),
        kind: SwapTargetKind::MacOsAppBundle,
        created_unix_s: 1_750_000_010,
    };
    let marker = swapper.healthy_marker_path();
    let res_v2 = swapper
        .swap_and_verify(&plan_v2, |target| {
            assert_eq!(fs::read_to_string(target.join("version.txt")).unwrap(), "2.0.0");
            fs::write(&marker, b"ok").unwrap();
            Ok(0)
        })
        .unwrap();
    assert_eq!(
        res_v2,
        SwapReconcileResult::ConfirmedHealthy {
            version: "2.0.0".into()
        }
    );
    assert_eq!(fs::read_to_string(live_app.join("version.txt")).unwrap(), "2.0.0");
    assert!(!backup_app.exists());

    // 3. Crash rollback 2.0.0 -> 2.0.1-bad (exits 42 before creating healthy.marker).
    let stage_bad = tmp.path().join("Demo-2.0.1-bad.app");
    fs::create_dir_all(&stage_bad).unwrap();
    fs::write(stage_bad.join("version.txt"), "2.0.1-bad").unwrap();

    let plan_bad = SwapPlan {
        target_path: live_app.clone(),
        staged_path: stage_bad,
        backup_path: backup_app.clone(),
        from_version: "2.0.0".into(),
        to_version: "2.0.1-bad".into(),
        kind: SwapTargetKind::MacOsAppBundle,
        created_unix_s: 1_750_000_020,
    };
    let res_bad = swapper
        .swap_and_verify(&plan_bad, |target| {
            assert_eq!(
                fs::read_to_string(target.join("version.txt")).unwrap(),
                "2.0.1-bad"
            );
            Ok(42)
        })
        .unwrap();
    assert_eq!(
        res_bad,
        SwapReconcileResult::RolledBack {
            restored_version: "2.0.0".into(),
            failed_version: "2.0.1-bad".into(),
        }
    );
    assert_eq!(fs::read_to_string(live_app.join("version.txt")).unwrap(), "2.0.0");

    // 4. Windows detached PID-wait swapper script generation with -LiteralPath, smart quote
    //    escaping, control-char rejection, and health-marker watchdog rollback.
    let ps = swapper
        .build_windows_detached_swap_script(
            &plan_bad,
            4242,
            Path::new("C:\\Program Files\\O'Brien\u{2019}s [Demo]\\demo.exe"),
        )
        .unwrap();
    assert!(ps.contains("Wait-Process -Id 4242"));
    assert!(ps.contains("Test-Path -LiteralPath"));
    assert!(ps.contains("Remove-Item -LiteralPath"));
    assert!(ps.contains("Move-Item -LiteralPath"));
    assert!(ps.contains("O''Brien\u{2019}\u{2019}s [Demo]"));
    assert!(ps.contains("Start-Process -FilePath"));
    assert!(ps.contains("-PassThru"));
    assert!(ps.contains("$proc.HasExited"));
    assert!(ps.contains("healthy.marker"));

    // Control chars / newlines / NUL in paths must be rejected to prevent injection.
    for bad_path in [
        "C:\\App\\demo.exe\nStart-Process calc",
        "C:\\App\\demo.exe\rStart-Process calc",
        "C:\\App\\demo\0.exe",
    ] {
        assert!(
            swapper
                .build_windows_detached_swap_script(&plan_bad, 4242, Path::new(bad_path))
                .is_err(),
            "expected control-char path to be rejected"
        );
    }
}

#[test]
fn macos_codesign_pinning_parsers_and_adhoc_opt_in() {
    let dev_stderr = "Executable=/Applications/App.app/Contents/MacOS/App\n\
                      Identifier=com.acme.app\n\
                      TeamIdentifier=ABCDE12345\n";
    assert_eq!(parse_codesign_team_id(dev_stderr).as_deref(), Some("ABCDE12345"));

    let adhoc_stderr = "Executable=/tmp/App.app/Contents/MacOS/App\nTeamIdentifier=not set\n";
    assert_eq!(parse_codesign_team_id(adhoc_stderr), None);

    let req_stdout = "designated => identifier \"com.acme.app\" and anchor apple generic and certificate leaf[subject.OU] = ABCDE12345\n";
    assert_eq!(
        parse_codesign_designated_requirement(req_stdout).as_deref(),
        Some("identifier \"com.acme.app\" and anchor apple generic and certificate leaf[subject.OU] = ABCDE12345")
    );

    #[cfg(target_os = "macos")]
    {
        let tmp = tempfile::tempdir().unwrap();
        let make_signed_bin = |name: &str| {
            let p = tmp.path().join(name);
            // Copy `/usr/bin/true` so `codesign` operates on a real Mach-O binary.
            fs::copy("/usr/bin/true", &p).unwrap();
            let status = std::process::Command::new("codesign")
                .args(["--force", "--sign", "-"])
                .arg(&p)
                .status()
                .unwrap();
            assert!(status.success());
            p
        };
        let cur_bin = make_signed_bin("cur_bin");
        let staged_bin = make_signed_bin("staged_bin");

        // Production mode fails closed when reference bundle has no Team ID (ad-hoc).
        assert!(matches!(
            verify_macos_bundle_pinned(&staged_bin, Some(&cur_bin), false),
            Err(UpdaterError::InvalidSignature(_))
        ));

        // Explicit test opt-in accepts valid ad-hoc signed staged binary.
        let test_verifier = MacOsPinnedVerifier::allow_adhoc_for_testing(Some(cur_bin.clone()));
        test_verifier
            .verify_bundle(&staged_bin, SwapTargetKind::MacOsAppBundle)
            .unwrap();

        // Tampering with the ad-hoc signed binary fails strict codesign verification even with opt-in.
        let mut bytes = fs::read(&staged_bin).unwrap();
        bytes.extend_from_slice(b"TAMPERED");
        fs::write(&staged_bin, bytes).unwrap();
        assert!(matches!(
            test_verifier.verify_bundle(&staged_bin, SwapTargetKind::MacOsAppBundle),
            Err(UpdaterError::InvalidSignature(_))
        ));
    }
}

struct MockStager;
impl PayloadStager for MockStager {
    fn id(&self) -> &str {
        "mock-stager"
    }
    fn stage(
        &self,
        info: &UpdateInfo,
        staging_dir: &Path,
        cancel: &AtomicBool,
        on_progress: &StageProgressFn<'_>,
    ) -> Result<StagedPayload, UpdaterError> {
        fs::create_dir_all(staging_dir)?;
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            return Err(UpdaterError::Cancelled);
        }
        on_progress(500, Some(1000), false);
        on_progress(1000, Some(1000), false);
        let dest = staging_dir.join(format!("{}.pkg", info.update_id));
        fs::write(&dest, b"staged-bytes")?;
        Ok(StagedPayload {
            update_id: info.update_id.clone(),
            kind: info.kind,
            format: info.format,
            version: info.version.clone(),
            sequence: info.sequence,
            staged_path: dest,
            sha256_hex: sha256_hex_bytes(b"staged-bytes"),
            used_delta: false,
            metadata_json: None,
        })
    }
}

struct MockApplier;
impl UpdateApplier for MockApplier {
    fn id(&self) -> &str {
        "mock-applier"
    }
    fn can_apply(&self, kind: UpdateKind, _origin: InstallOrigin) -> bool {
        matches!(kind, UpdateKind::NativeFull | UpdateKind::NativeDelta)
    }
    fn preflight_verify(&self, staged: &StagedPayload) -> Result<(), UpdaterError> {
        if !staged.staged_path.is_file() {
            return Err(UpdaterError::NotFound("staged missing".into()));
        }
        Ok(())
    }
    fn apply(&self, staged: &StagedPayload, _mode: ApplyMode) -> Result<ApplyOutcome, UpdaterError> {
        Ok(ApplyOutcome {
            phase: UpdatePhase::RestartRequired,
            active_slot: Some(ActiveSlotInfo {
                slot_name: "a".into(),
                version: staged.version.clone(),
                sequence: staged.sequence,
                healthy: false,
                boot_attempts: 0,
                pending_slot: Some("a".into()),
                native_version: "1.0.0".into(),
            }),
            message: None,
        })
    }
    fn confirm_healthy(&self) -> Result<ActiveSlotInfo, UpdaterError> {
        Ok(ActiveSlotInfo {
            slot_name: "a".into(),
            version: "1.4.2".into(),
            sequence: 11,
            healthy: true,
            boot_attempts: 0,
            pending_slot: None,
            native_version: "1.0.0".into(),
        })
    }
    fn reconcile_on_boot(&self) -> Result<Option<ActiveSlotInfo>, UpdaterError> {
        Ok(None)
    }
}

#[test]
fn direct_updater_engine_end_to_end_pipeline() {
    let tmp = tempfile::tempdir().unwrap();
    let tauri_json = br#"{"version":"1.4.2","platforms":{"macos-arm64":{"url":"https://cdn.example.invalid/app.tar.gz","signature":"sig"}}}"#;
    let router = Arc::new(
        UpdaterRouter::builder()
            .with_target_platform("macos-arm64")
            .with_provider(Arc::new(TauriJsonProvider::new(
                "tauri",
                "https://updates.example.invalid/latest.json",
                Arc::new(StaticFetcher(tauri_json.to_vec())),
            )))
            .with_stager(Arc::new(MockStager))
            .with_applier(Arc::new(MockApplier))
            .build(),
    );

    let engine = DirectUpdaterEngine::new(router, tmp.path().join("stage"), "1.0.0");
    let opts = UpdateCheckOptions {
        channel: None,
        force: true,
        include_ota: true,
        include_native: true,
        allow_prerelease: false,
    };

    let info = engine.check_sync(&opts).unwrap().unwrap();
    assert_eq!(info.version, "1.4.2");
    assert_eq!(engine.current_phase(), UpdatePhase::Available);

    let staged_path = engine.download_sync(&info.update_id).unwrap();
    assert!(Path::new(&staged_path).is_file());
    assert_eq!(engine.current_phase(), UpdatePhase::ReadyToApply);

    let state = engine
        .apply_sync(&info.update_id, ApplyMode::OnNextRestart)
        .unwrap();
    assert_eq!(state.phase, UpdatePhase::RestartRequired);

    let healthy = engine.mark_healthy_sync().unwrap();
    assert!(healthy.healthy);
    assert_eq!(healthy.version, "1.4.2");

    // Stale error_message from a Failed transition must clear on subsequent non-error phases.
    let failing_router = Arc::new(
        UpdaterRouter::builder()
            .with_target_platform("macos-arm64")
            .with_provider(Arc::new(TauriJsonProvider::new(
                "tauri-bad",
                "https://updates.example.invalid/latest.json",
                Arc::new(StaticFetcher(b"{not-valid-json".to_vec())),
            )))
            .build(),
    );
    let err_engine = DirectUpdaterEngine::new(failing_router, tmp.path().join("stage2"), "1.0.0");
    assert!(err_engine.check_sync(&opts).is_err());
    assert_eq!(err_engine.current_phase(), UpdatePhase::Failed);
    assert!(err_engine.current_state_snapshot().error_message.is_some());
    let _ = err_engine.mark_healthy_sync().unwrap();
    assert_eq!(err_engine.current_phase(), UpdatePhase::Idle);
    assert_eq!(err_engine.current_state_snapshot().error_message, None);
}
