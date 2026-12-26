//! Production [`UpdateApplier`] wrapping [`DesktopSwapper`] for standalone desktop native updates.
//!
//! Enforces:
//! - Installer-only formats (`Dmg`, `Pkg`, `Deb`, `Rpm`, `Msix`, `ExeInstaller`) fail closed.
//! - App-owned install-root verification (`validate_app_owned_install_root`) for whole-directory
//!   targets (`WindowsStagedDir`, `LinuxInstallDir`) — never blindly replacing `current_exe().parent()`
//!   or shared/system directories.
//! - Generation-bound health confirmation (`confirm_health`) so the old v1 process cannot confirm
//!   an unbooted v2 replacement.
//! - Preserving verified release archives at `<data_dir>/native_base/installed.archive` and
//!   persisting `<data_dir>/native_state.json` strictly on confirmed native updates.

use std::fs;
use std::path::{Path, PathBuf};
#[cfg(target_os = "windows")]
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::crypto::{sha256_hex_file, verify_sha256_file};
use crate::error::UpdaterError;
#[cfg(target_os = "windows")]
use crate::native::launch::{compute_expected_exe_sha256, resolve_windows_relaunch_exe};
use crate::native::launch::default_launch_and_verify;
use crate::native::materialize::validate_raw_executable_file;
use crate::native::state::{
    INSTALLED_ARCHIVE_FILENAME, NATIVE_BASE_SUBDIR, NativeStateRecord, PENDING_ARCHIVE_FILENAME,
    extract_native_archive_path, persist_native_state_atomic, validate_app_owned_install_root,
};
use crate::native::swap::{DesktopSwapper, SwapPlan, SwapReconcileResult, SwapTargetKind};
#[cfg(target_os = "windows")]
use crate::native::state::{DEFAULT_NATIVE_MAX_BOOT_ATTEMPTS, next_swap_generation};
#[cfg(target_os = "windows")]
use crate::native::swap::{PendingSwapRecord, SwapPhase};
use crate::spec::{
    ActiveSlotInfo, ApplyMode, InstallOrigin, PayloadFormat, UpdateKind, UpdatePhase,
};
use crate::spi::{ApplyOutcome, StagedPayload, UpdateApplier};

/// Injectable launcher callback invoked by [`DesktopSwapApplier`] during [`ApplyMode::Immediate`]
/// to launch the swapped artifact and wait for either `healthy.marker` or early process failure.
pub type SwapLauncherFn =
    Arc<dyn Fn(&Path, SwapTargetKind, &Path) -> Result<i32, UpdaterError> + Send + Sync>;

/// Production [`UpdateApplier`] applying verified native updates via [`DesktopSwapper`].
pub struct DesktopSwapApplier {
    swapper: DesktopSwapper,
    target_path: PathBuf,
    kind: SwapTargetKind,
    current_version: Mutex<String>,
    launcher: SwapLauncherFn,
    has_custom_launcher: bool,
    data_dir: Option<PathBuf>,
    expected_app_id: Option<String>,
}

impl DesktopSwapApplier {
    /// Creates a [`DesktopSwapApplier`] targeting `target_path` with `swapper`.
    #[must_use]
    pub fn new(
        swapper: DesktopSwapper,
        target_path: impl Into<PathBuf>,
        kind: SwapTargetKind,
        current_version: impl Into<String>,
    ) -> Self {
        Self {
            swapper,
            target_path: target_path.into(),
            kind,
            current_version: Mutex::new(current_version.into()),
            launcher: Arc::new(default_launch_and_verify),
            has_custom_launcher: false,
            data_dir: None,
            expected_app_id: None,
        }
    }

    /// Overrides the launch-and-verify callback used by [`ApplyMode::Immediate`].
    #[must_use]
    pub fn with_launcher(mut self, launcher: SwapLauncherFn) -> Self {
        self.launcher = launcher;
        self.has_custom_launcher = true;
        self
    }

    /// Configures `<data_dir>` for persisting `native_state.json` and `native_base/installed.archive`.
    #[must_use]
    pub fn with_data_dir(mut self, data_dir: impl Into<PathBuf>) -> Self {
        self.data_dir = Some(data_dir.into());
        self
    }

    /// Configures the expected `app_id` verified against `.nv-install-root` before whole-directory swaps.
    #[must_use]
    pub fn with_expected_app_id(mut self, app_id: impl Into<String>) -> Self {
        self.expected_app_id = Some(app_id.into());
        self
    }

    /// Updates the in-memory current version label (e.g. after post-rollback config reload).
    pub fn set_current_version(&self, version: impl Into<String>) {
        *self
            .current_version
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = version.into();
    }

    /// Borrows the underlying [`DesktopSwapper`].
    #[must_use]
    pub fn swapper(&self) -> &DesktopSwapper {
        &self.swapper
    }

    /// Reconciles any pending swap journal on startup before accepting new swaps.
    ///
    /// Propagates journal/restoration/promotion errors directly to callers (never silently swallowed).
    pub fn reconcile_startup(&self) -> Result<SwapReconcileResult, UpdaterError> {
        let cur = std::env::current_exe().ok();
        self.reconcile_startup_for_exe(cur.as_deref())
    }

    /// Reconciles any pending swap journal on startup for an explicit `running_exe_path`.
    pub fn reconcile_startup_for_exe(
        &self,
        running_exe_path: Option<&Path>,
    ) -> Result<SwapReconcileResult, UpdaterError> {
        let res = self.swapper.reconcile_on_boot_for_exe(running_exe_path)?;
        match &res {
            SwapReconcileResult::ConfirmedHealthy { version } => {
                self.set_current_version(version.clone());
                self.promote_pending_archive()?;
            }
            SwapReconcileResult::RolledBack {
                restored_version, ..
            } => {
                self.set_current_version(restored_version.clone());
                self.discard_pending_archive();
            }
            SwapReconcileResult::Clean
            | SwapReconcileResult::NotReplacementProcess
            | SwapReconcileResult::AwaitingHealth { .. } => {}
        }
        Ok(res)
    }

    fn effective_target(
        &self,
        staged: &StagedPayload,
    ) -> Result<(PathBuf, SwapTargetKind), UpdaterError> {
        let expected_app_id = self.expected_app_id.as_deref();
        if staged.staged_path.is_dir() {
            match self.kind {
                SwapTargetKind::MacOsAppBundle => {
                    return Ok((self.target_path.clone(), SwapTargetKind::MacOsAppBundle));
                }
                SwapTargetKind::LinuxAppImage | SwapTargetKind::LinuxAppImageOrBinary => {
                    return Err(UpdaterError::Unsupported(format!(
                        "refusing to replace AppImage `{}` with multi-file directory `{}`",
                        self.target_path.display(),
                        staged.staged_path.display()
                    )));
                }
                SwapTargetKind::WindowsStagedDir | SwapTargetKind::LinuxInstallDir => {
                    let _ = validate_app_owned_install_root(&self.target_path, expected_app_id)?;
                    return Ok((self.target_path.clone(), self.kind));
                }
                SwapTargetKind::SingleBinary => {
                    let parent = self.target_path.parent().ok_or_else(|| {
                        UpdaterError::Unsupported(format!(
                            "cannot resolve install root parent for `{}`",
                            self.target_path.display()
                        ))
                    })?;
                    let _ = validate_app_owned_install_root(parent, expected_app_id)?;
                    #[cfg(target_os = "windows")]
                    let dir_kind = SwapTargetKind::WindowsStagedDir;
                    #[cfg(not(target_os = "windows"))]
                    let dir_kind = SwapTargetKind::LinuxInstallDir;
                    return Ok((parent.to_path_buf(), dir_kind));
                }
            }
        }

        if matches!(
            self.kind,
            SwapTargetKind::WindowsStagedDir | SwapTargetKind::LinuxInstallDir
        ) {
            let _ = validate_app_owned_install_root(&self.target_path, expected_app_id)?;
        }
        Ok((self.target_path.clone(), self.kind))
    }

    fn stage_pending_archive(&self, staged: &StagedPayload) -> Result<Option<String>, UpdaterError> {
        let fallback_sha = (!staged.sha256_hex.is_empty()).then(|| staged.sha256_hex.clone());
        let Some(ref data_dir) = self.data_dir else {
            return Ok(fallback_sha);
        };
        let src = extract_native_archive_path(staged.metadata_json.as_deref())
            .filter(|p| p.is_file())
            .or_else(|| staged.staged_path.is_file().then(|| staged.staged_path.clone()));
        let Some(src) = src else {
            return Ok(fallback_sha);
        };
        let base_dir = data_dir.join(NATIVE_BASE_SUBDIR);
        fs::create_dir_all(&base_dir)?;
        let tmp = base_dir.join(format!("{PENDING_ARCHIVE_FILENAME}.tmp"));
        fs::copy(&src, &tmp)?;
        if let Ok(f) = fs::File::open(&tmp) {
            f.sync_all()?;
        }
        let archive_sha = sha256_hex_file(&tmp)?;
        fs::rename(&tmp, base_dir.join(PENDING_ARCHIVE_FILENAME))?;
        Ok(Some(archive_sha))
    }

    fn promote_pending_archive(&self) -> Result<(), UpdaterError> {
        let Some(ref data_dir) = self.data_dir else {
            return Ok(());
        };
        let base = data_dir.join(NATIVE_BASE_SUBDIR);
        let pending = base.join(PENDING_ARCHIVE_FILENAME);
        if pending.is_file() {
            fs::rename(&pending, base.join(INSTALLED_ARCHIVE_FILENAME))?;
        }
        Ok(())
    }

    fn discard_pending_archive(&self) {
        if let Some(ref data_dir) = self.data_dir {
            let _ = fs::remove_file(data_dir.join(NATIVE_BASE_SUBDIR).join(PENDING_ARCHIVE_FILENAME));
        }
    }

    fn persist_confirmed_native_state(
        &self,
        version: &str,
        sequence: u64,
        sha256: Option<String>,
    ) -> Result<(), UpdaterError> {
        if let Some(ref data_dir) = self.data_dir {
            persist_native_state_atomic(
                data_dir,
                &NativeStateRecord {
                    native_version: version.to_owned(),
                    native_sequence: sequence,
                    native_artifact_sha256: sha256,
                },
            )?;
        }
        Ok(())
    }

    #[cfg(target_os = "windows")]
    fn apply_windows_detached(
        &self,
        plan: &SwapPlan,
        staged: &StagedPayload,
        archive_sha: Option<String>,
        mode: ApplyMode,
    ) -> Result<ApplyOutcome, UpdaterError> {
        self.swapper.verifier().verify_bundle(&plan.staged_path, plan.kind)?;
        let relaunch_exe = resolve_windows_relaunch_exe(&plan.target_path, plan.kind)?;
        let expected_exe_sha256 = compute_expected_exe_sha256(&plan.staged_path, plan.kind)?;
        let record = PendingSwapRecord {
            target_path: plan.target_path.clone(),
            backup_path: plan.backup_path.clone(),
            from_version: plan.from_version.clone(),
            to_version: plan.to_version.clone(),
            target_version: plan.to_version.clone(),
            to_sequence: staged.sequence,
            to_sha256: archive_sha,
            expected_exe_sha256,
            kind: plan.kind,
            phase: SwapPhase::Staged,
            healthy_marker_path: self.swapper.healthy_marker_path(),
            swap_generation: next_swap_generation(self.swapper.state_dir())?,
            boot_attempts: 0,
            max_boot_attempts: DEFAULT_NATIVE_MAX_BOOT_ATTEMPTS,
            created_unix_s: plan.created_unix_s,
        };
        self.swapper.write_pending(&record)?;
        let no_relaunch = mode == ApplyMode::OnNextRestart;
        let script = self.swapper.build_windows_detached_swap_script_with_mode(
            plan,
            std::process::id(),
            &relaunch_exe,
            no_relaunch,
        )?;
        let spawn_res = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
            ])
            .arg(&script)
            .spawn();
        if let Err(err) = spawn_res {
            let _ = fs::remove_file(self.swapper.pending_path());
            self.discard_pending_archive();
            return Err(UpdaterError::Io(format!(
                "failed to launch detached Windows swap script: {err}"
            )));
        }
        Ok(ApplyOutcome {
            phase: UpdatePhase::RestartRequired,
            active_slot: None,
            message: Some(if no_relaunch {
                "detached Windows swap script armed (-NoRelaunch); exit app to complete upgrade on next restart".into()
            } else {
                "detached Windows swap script armed; exit app to complete native upgrade".into()
            }),
        })
    }
}

fn backup_path_for(target: &Path) -> PathBuf {
    PathBuf::from(format!("{}.nv_backup", target.display()))
}

impl UpdateApplier for DesktopSwapApplier {
    fn id(&self) -> &str {
        "desktop-swap-applier"
    }

    fn can_apply(&self, kind: UpdateKind, origin: InstallOrigin) -> bool {
        matches!(kind, UpdateKind::NativeFull | UpdateKind::NativeDelta)
            && matches!(origin, InstallOrigin::Standalone | InstallOrigin::AppImage)
    }

    fn preflight_verify(&self, staged: &StagedPayload) -> Result<(), UpdaterError> {
        if staged.format.is_installer_only() {
            return Err(UpdaterError::Unsupported(format!(
                "DesktopSwapApplier refuses installer-only format `{:?}`",
                staged.format
            )));
        }
        if !staged.staged_path.exists() {
            return Err(UpdaterError::NotFound(format!(
                "staged native payload `{}` missing",
                staged.staged_path.display()
            )));
        }
        if matches!(staged.format, PayloadFormat::RawBinary | PayloadFormat::AppImage)
            && staged.staged_path.is_file()
        {
            validate_raw_executable_file(&staged.staged_path)?;
        }
        if staged.staged_path.is_file() && !staged.sha256_hex.is_empty() {
            verify_sha256_file(&staged.staged_path, &staged.sha256_hex)?;
        }
        let (_, eff_kind) = self.effective_target(staged)?;
        self.swapper
            .verifier()
            .verify_bundle(&staged.staged_path, eff_kind)
    }

    fn apply(&self, staged: &StagedPayload, mode: ApplyMode) -> Result<ApplyOutcome, UpdaterError> {
        if !matches!(mode, ApplyMode::Immediate | ApplyMode::OnNextRestart) {
            return Err(UpdaterError::Unsupported(format!(
                "DesktopSwapApplier does not support apply mode {mode:?}"
            )));
        }
        if staged.format.is_installer_only() {
            return Err(UpdaterError::Unsupported(format!(
                "DesktopSwapApplier refuses installer-only format `{:?}`",
                staged.format
            )));
        }
        if self.swapper.read_pending()?.is_some() {
            return Err(UpdaterError::StateError(
                "unresolved pending native swap exists; reconcile or confirm healthy before applying another update"
                    .into(),
            ));
        }

        let from_version = self
            .current_version
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let now_s = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::ZERO)
            .as_secs();
        let (target_path, eff_kind) = self.effective_target(staged)?;
        let plan = SwapPlan {
            backup_path: backup_path_for(&target_path),
            target_path,
            staged_path: staged.staged_path.clone(),
            from_version: from_version.clone(),
            to_version: staged.version.clone(),
            kind: eff_kind,
            created_unix_s: now_s,
        };

        let archive_sha = self.stage_pending_archive(staged)?;

        #[cfg(target_os = "windows")]
        if matches!(mode, ApplyMode::Immediate | ApplyMode::OnNextRestart)
            && !self.has_custom_launcher
        {
            return self.apply_windows_detached(&plan, staged, archive_sha, mode);
        }

        if mode == ApplyMode::Immediate {
            let marker = self.swapper.healthy_marker_path();
            let launcher = Arc::clone(&self.launcher);
            let outcome = self.swapper.swap_and_verify_with_metadata(
                &plan,
                staged.sequence,
                archive_sha.clone(),
                |target| launcher(target, eff_kind, &marker),
            )?;
            return match outcome {
                SwapReconcileResult::ConfirmedHealthy { version } => {
                    self.set_current_version(version.clone());
                    self.promote_pending_archive()?;
                    self.persist_confirmed_native_state(&version, staged.sequence, archive_sha)?;
                    Ok(ApplyOutcome {
                        phase: UpdatePhase::Idle,
                        active_slot: Some(ActiveSlotInfo {
                            slot_name: "embedded".to_owned(),
                            version: version.clone(),
                            sequence: staged.sequence,
                            healthy: true,
                            boot_attempts: 0,
                            pending_slot: None,
                            native_version: version,
                        }),
                        message: Some("native bundle swapped and verified healthy".into()),
                    })
                }
                SwapReconcileResult::RolledBack {
                    restored_version,
                    failed_version,
                } => {
                    self.set_current_version(restored_version.clone());
                    self.discard_pending_archive();
                    Ok(ApplyOutcome {
                        phase: UpdatePhase::RolledBack,
                        active_slot: Some(ActiveSlotInfo {
                            slot_name: "embedded".to_owned(),
                            version: restored_version.clone(),
                            sequence: 0,
                            healthy: true,
                            boot_attempts: 0,
                            pending_slot: None,
                            native_version: restored_version.clone(),
                        }),
                        message: Some(format!(
                            "native update `{failed_version}` failed health verification; rolled back to `{restored_version}`"
                        )),
                    })
                }
                SwapReconcileResult::Clean
                | SwapReconcileResult::NotReplacementProcess
                | SwapReconcileResult::AwaitingHealth { .. } => Ok(ApplyOutcome {
                    phase: UpdatePhase::Idle,
                    active_slot: None,
                    message: Some("native swap reconciled".into()),
                }),
            };
        }

        let _record =
            self.swapper
                .perform_swap_with_metadata(&plan, staged.sequence, archive_sha)?;

        Ok(ApplyOutcome {
            phase: UpdatePhase::RestartRequired,
            active_slot: Some(ActiveSlotInfo {
                slot_name: "embedded".to_owned(),
                version: staged.version.clone(),
                sequence: staged.sequence,
                healthy: false,
                boot_attempts: 0,
                pending_slot: None,
                native_version: from_version,
            }),
            message: Some("native bundle swapped; restart to launch updated version".into()),
        })
    }

    fn confirm_healthy(&self) -> Result<ActiveSlotInfo, UpdaterError> {
        let rec = self.swapper.confirm_health()?;
        self.set_current_version(rec.to_version.clone());
        self.promote_pending_archive()?;
        self.persist_confirmed_native_state(&rec.to_version, rec.to_sequence, rec.to_sha256)?;
        Ok(ActiveSlotInfo {
            slot_name: "embedded".to_owned(),
            version: rec.to_version.clone(),
            sequence: rec.to_sequence,
            healthy: true,
            boot_attempts: 0,
            pending_slot: None,
            native_version: rec.to_version,
        })
    }

    fn reconcile_on_boot(&self) -> Result<Option<ActiveSlotInfo>, UpdaterError> {
        match self.reconcile_startup()? {
            SwapReconcileResult::Clean
            | SwapReconcileResult::NotReplacementProcess
            | SwapReconcileResult::AwaitingHealth { .. } => Ok(None),
            SwapReconcileResult::ConfirmedHealthy { version }
            | SwapReconcileResult::RolledBack {
                restored_version: version,
                ..
            } => Ok(Some(ActiveSlotInfo {
                slot_name: "embedded".to_owned(),
                version: version.clone(),
                sequence: 0,
                healthy: true,
                boot_attempts: 0,
                pending_slot: None,
                native_version: version,
            })),
        }
    }
}

/// Returns the default [`SwapTargetKind`] for the compiled host OS.
#[must_use]
pub const fn default_swap_target_kind() -> SwapTargetKind {
    #[cfg(target_os = "macos")]
    {
        SwapTargetKind::MacOsAppBundle
    }
    #[cfg(target_os = "windows")]
    {
        SwapTargetKind::WindowsStagedDir
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        SwapTargetKind::LinuxAppImage
    }
}
