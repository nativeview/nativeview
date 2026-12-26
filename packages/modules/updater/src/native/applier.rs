//! Production [`UpdateApplier`] wrapping [`DesktopSwapper`] for standalone desktop native updates.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::crypto::verify_sha256_file;
use crate::error::UpdaterError;
use crate::native::swap::{DesktopSwapper, SwapPlan, SwapReconcileResult, SwapTargetKind};
use crate::spec::{ActiveSlotInfo, ApplyMode, InstallOrigin, UpdateKind, UpdatePhase};
use crate::spi::{ApplyOutcome, StagedPayload, UpdateApplier};

/// Production [`UpdateApplier`] applying verified native updates via [`DesktopSwapper`].
pub struct DesktopSwapApplier {
    swapper: DesktopSwapper,
    target_path: PathBuf,
    kind: SwapTargetKind,
    current_version: Mutex<String>,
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
        }
    }

    /// Borrows the underlying [`DesktopSwapper`].
    #[must_use]
    pub fn swapper(&self) -> &DesktopSwapper {
        &self.swapper
    }

    fn backup_path(&self) -> PathBuf {
        PathBuf::from(format!("{}.nv_backup", self.target_path.display()))
    }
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
        if !staged.staged_path.exists() {
            return Err(UpdaterError::NotFound(format!(
                "staged native payload `{}` missing",
                staged.staged_path.display()
            )));
        }
        if staged.staged_path.is_file() && !staged.sha256_hex.is_empty() {
            verify_sha256_file(&staged.staged_path, &staged.sha256_hex)?;
        }
        self.swapper
            .verifier()
            .verify_bundle(&staged.staged_path, self.kind)
    }

    fn apply(&self, staged: &StagedPayload, mode: ApplyMode) -> Result<ApplyOutcome, UpdaterError> {
        if !matches!(mode, ApplyMode::Immediate | ApplyMode::OnNextRestart) {
            return Err(UpdaterError::Unsupported(format!(
                "DesktopSwapApplier does not support apply mode {mode:?}"
            )));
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
        let plan = SwapPlan {
            target_path: self.target_path.clone(),
            staged_path: staged.staged_path.clone(),
            backup_path: self.backup_path(),
            from_version,
            to_version: staged.version.clone(),
            kind: self.kind,
            created_unix_s: now_s,
        };
        let _record = self.swapper.perform_swap(&plan)?;
        *self
            .current_version
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = staged.version.clone();

        Ok(ApplyOutcome {
            phase: UpdatePhase::RestartRequired,
            active_slot: Some(ActiveSlotInfo {
                slot_name: "embedded".to_owned(),
                version: staged.version.clone(),
                sequence: staged.sequence,
                healthy: false,
                boot_attempts: 0,
                pending_slot: None,
                native_version: staged.version.clone(),
            }),
            message: Some("native bundle swapped; restart to launch updated version".into()),
        })
    }

    fn confirm_healthy(&self) -> Result<ActiveSlotInfo, UpdaterError> {
        let pending = self.swapper.read_pending()?;
        let Some(rec) = pending else {
            return Err(UpdaterError::Unsupported(
                "no pending desktop native swap to confirm healthy".into(),
            ));
        };
        self.swapper.mark_healthy()?;
        *self
            .current_version
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = rec.to_version.clone();
        Ok(ActiveSlotInfo {
            slot_name: "embedded".to_owned(),
            version: rec.to_version.clone(),
            sequence: 0,
            healthy: true,
            boot_attempts: 0,
            pending_slot: None,
            native_version: rec.to_version,
        })
    }

    fn reconcile_on_boot(&self) -> Result<Option<ActiveSlotInfo>, UpdaterError> {
        match self.swapper.reconcile_on_boot()? {
            SwapReconcileResult::Clean => Ok(None),
            SwapReconcileResult::ConfirmedHealthy { version } => {
                *self
                    .current_version
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = version.clone();
                Ok(Some(ActiveSlotInfo {
                    slot_name: "embedded".to_owned(),
                    version: version.clone(),
                    sequence: 0,
                    healthy: true,
                    boot_attempts: 0,
                    pending_slot: None,
                    native_version: version,
                }))
            }
            SwapReconcileResult::RolledBack {
                restored_version, ..
            } => {
                *self
                    .current_version
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = restored_version.clone();
                Ok(Some(ActiveSlotInfo {
                    slot_name: "embedded".to_owned(),
                    version: restored_version.clone(),
                    sequence: 0,
                    healthy: true,
                    boot_attempts: 0,
                    pending_slot: None,
                    native_version: restored_version,
                }))
            }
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
        SwapTargetKind::LinuxAppImageOrBinary
    }
}
