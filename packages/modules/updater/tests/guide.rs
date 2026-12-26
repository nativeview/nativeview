//! Compiled and executed code snippets for `packages/modules/updater/docs/*.mdx`.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::fs;
use std::sync::Arc;

use nativeview_updater::crypto::sha256_hex_bytes;
use nativeview_updater::ota::slots::OtaSlotManager;
use nativeview_updater::{
    DirectUpdaterEngine, PayloadFormat, UpdateInfo, UpdateKind, UpdatePhase, UpdaterRouter,
};

mod quickstart {
    // #region quickstart
    use nativeview_updater::{
        ApplyMode, DirectUpdaterEngine, UpdateCheckOptions, UpdaterError,
    };

    pub fn run_update_cycle(engine: &DirectUpdaterEngine) -> Result<bool, UpdaterError> {
        // Confirm the running build booted cleanly before checking for newer releases.
        engine.mark_healthy_sync()?;

        let options = UpdateCheckOptions {
            channel: Some("stable".into()),
            force: false,
            include_ota: true,
            include_native: true,
            allow_prerelease: false,
        };

        let Some(info) = engine.check_sync(&options)? else {
            return Ok(false);
        };

        engine.download_sync(&info.update_id)?;
        engine.apply_sync(&info.update_id, ApplyMode::OnNextRestart)?;
        Ok(true)
    }
    // #endregion quickstart
}

mod events {
    // #region events
    use nativeview_updater::{
        DirectUpdaterEngine, UpdatePhase, UpdaterError,
    };

    pub fn stage_with_progress(
        engine: &DirectUpdaterEngine,
        update_id: &str,
        total_bytes: u64,
    ) -> Result<UpdatePhase, UpdaterError> {
        // Progress updates are throttled automatically by interval and byte delta.
        let now_ms = engine.monotonic_ms();
        engine.record_download_progress_at(
            update_id,
            total_bytes / 2,
            Some(total_bytes),
            false,
            now_ms,
            true,
        );

        let state = engine.current_state_snapshot();
        if state.phase == UpdatePhase::Downloading {
            engine.cancel_download_sync(update_id)?;
        }
        Ok(engine.current_phase())
    }
    // #endregion events
}

mod rollback_health {
    // #region rollback-health
    use nativeview_updater::{ActiveSlotInfo, DirectUpdaterEngine, UpdaterError};

    pub fn finish_startup(
        engine: &DirectUpdaterEngine,
        checks_passed: bool,
    ) -> Result<ActiveSlotInfo, UpdaterError> {
        if checks_passed {
            engine.mark_healthy_sync()
        } else {
            engine.rollback_sync(Some("startup self-check failed"))
        }
    }
    // #endregion rollback-health
}

mod custom_spi {
    // #region custom-spi
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    use nativeview_updater::error::UpdaterError;
    use nativeview_updater::{
        ActiveSlotInfo, ApplyMode, ApplyOutcome, CheckContext, InstallOrigin, PayloadStager,
        ProviderCapabilities, StageProgressFn, StagedPayload, UpdateApplier, UpdateInfo,
        UpdateKind, UpdatePhase, UpdateProvider, UpdaterRouter,
    };

    pub struct CustomReleaseProvider {
        pub next_release: UpdateInfo,
    }

    impl UpdateProvider for CustomReleaseProvider {
        fn id(&self) -> &str {
            "custom-server"
        }

        fn supported_kinds(&self) -> &[UpdateKind] {
            &[UpdateKind::NativeFull, UpdateKind::Ota]
        }

        fn capabilities(&self) -> ProviderCapabilities {
            ProviderCapabilities {
                supports_deltas: false,
                supports_rollout: false,
                supports_signatures: true,
                supports_ota: true,
            }
        }

        fn check(&self, ctx: &CheckContext) -> Result<Option<UpdateInfo>, UpdaterError> {
            if self.next_release.sequence > ctx.current_sequence {
                Ok(Some(self.next_release.clone()))
            } else {
                Ok(None)
            }
        }
    }

    pub fn build_custom_router(
        provider: Arc<dyn UpdateProvider>,
        stager: Arc<dyn PayloadStager>,
        applier: Arc<dyn UpdateApplier>,
    ) -> UpdaterRouter {
        UpdaterRouter::builder()
            .with_channel("stable")
            .with_provider(provider)
            .with_stager(stager)
            .with_applier(applier)
            .build()
    }

    // Minimal placeholder types keep this example self-contained for custom appliers
    // such as Sparkle 2, Velopack, or an internal enterprise installer.
    pub struct StagingApplier;

    impl UpdateApplier for StagingApplier {
        fn id(&self) -> &str {
            "custom-applier"
        }

        fn can_apply(&self, kind: UpdateKind, _origin: InstallOrigin) -> bool {
            matches!(kind, UpdateKind::NativeFull | UpdateKind::Ota)
        }

        fn preflight_verify(&self, staged: &StagedPayload) -> Result<(), UpdaterError> {
            if staged.staged_path.is_file() {
                Ok(())
            } else {
                Err(UpdaterError::NotFound("staged file missing".into()))
            }
        }

        fn apply(
            &self,
            _staged: &StagedPayload,
            _mode: ApplyMode,
        ) -> Result<ApplyOutcome, UpdaterError> {
            Ok(ApplyOutcome {
                phase: UpdatePhase::RestartRequired,
                active_slot: None,
                message: None,
            })
        }

        fn confirm_healthy(&self) -> Result<ActiveSlotInfo, UpdaterError> {
            Err(UpdaterError::Unsupported("handled by slot manager".into()))
        }

        fn reconcile_on_boot(&self) -> Result<Option<ActiveSlotInfo>, UpdaterError> {
            Ok(None)
        }
    }

    pub struct FileStager(pub Vec<u8>);

    impl PayloadStager for FileStager {
        fn id(&self) -> &str {
            "file-stager"
        }

        fn stage(
            &self,
            info: &UpdateInfo,
            staging_dir: &Path,
            _cancel: &AtomicBool,
            on_progress: &StageProgressFn<'_>,
        ) -> Result<StagedPayload, UpdaterError> {
            std::fs::create_dir_all(staging_dir)?;
            let path = staging_dir.join(format!("{}.pkg", info.update_id));
            std::fs::write(&path, &self.0)?;
            let total = self.0.len() as u64;
            on_progress(total, Some(total), false);
            Ok(StagedPayload {
                update_id: info.update_id.clone(),
                kind: info.kind,
                format: info.format,
                version: info.version.clone(),
                sequence: info.sequence,
                staged_path: path,
                sha256_hex: info.sha256_hex.clone(),
                used_delta: false,
                metadata_json: None,
            })
        }
    }
    // #endregion custom-spi
}

fn sample_update_info(bytes: &[u8]) -> UpdateInfo {
    UpdateInfo {
        update_id: "release-2.1.0".into(),
        kind: UpdateKind::NativeFull,
        version: "2.1.0".into(),
        sequence: 21,
        release_notes: Some("Fixes startup layout glitch".into()),
        published_at_unix_s: Some(1_750_000_000),
        download_size_bytes: bytes.len() as u64,
        delta_size_bytes: None,
        mandatory: false,
        sha256_hex: sha256_hex_bytes(bytes),
        download_url: "https://updates.example.com/releases/2.1.0.tar.zst".into(),
        delta_url: None,
        delta_sha256_hex: None,
        signature: None,
        delta_signature: None,
        assets_url: None,
        assets_sha256_hex: None,
        provider_id: "custom-server".into(),
        format: PayloadFormat::TarZst,
    }
}

#[test]
fn guide_quickstart_events_and_custom_spi_run() {
    let tmp = tempfile::tempdir().unwrap();
    let payload = b"signed-release-archive".to_vec();
    let info = sample_update_info(&payload);

    let router = custom_spi::build_custom_router(
        Arc::new(custom_spi::CustomReleaseProvider {
            next_release: info.clone(),
        }),
        Arc::new(custom_spi::FileStager(payload.clone())),
        Arc::new(custom_spi::StagingApplier),
    );
    let engine = DirectUpdaterEngine::new(Arc::new(router), tmp.path().join("staging"), "2.0.0");

    assert!(quickstart::run_update_cycle(&engine).unwrap());
    assert_eq!(engine.current_phase(), UpdatePhase::RestartRequired);

    let phase = events::stage_with_progress(&engine, &info.update_id, payload.len() as u64)
        .unwrap();
    assert_eq!(phase, UpdatePhase::RestartRequired);
}

#[test]
fn guide_rollback_and_health_check_run() {
    let tmp = tempfile::tempdir().unwrap();
    let app_data = tmp.path();
    let mut mgr = OtaSlotManager::open(app_data, "2.0.0", "build-200").unwrap();

    // Minimal valid WebAssembly v1 header for a staged OTA slot.
    let wasm = vec![0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00];
    let sha = sha256_hex_bytes(&wasm);
    mgr.stage_and_activate("ota-2.0.1", "2.0.1", 2, &wasm, &sha, &[])
        .unwrap();
    mgr.resolve_boot_slot().unwrap();

    let router = Arc::new(UpdaterRouter::builder().build());
    let engine = DirectUpdaterEngine::new(router, tmp.path().join("staging"), "2.0.0")
        .with_ota_slot_manager(mgr);

    let slot = rollback_health::finish_startup(&engine, true).unwrap();
    assert!(slot.healthy);
    assert_eq!(slot.slot_name, "a");

    let rolled = rollback_health::finish_startup(&engine, false).unwrap();
    assert_eq!(rolled.slot_name, "embedded");
    assert_eq!(engine.current_phase(), UpdatePhase::RolledBack);

    // Ensure staging path cleanup leaves no stray errors.
    let _ = fs::remove_dir_all(tmp.path().join("staging"));
}
