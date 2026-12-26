//! Production [`UpdateApplier`] wrapping [`DesktopSwapper`] for standalone desktop native updates.
//!
//! Enforces:
//! - Installer-only formats (`Dmg`, `Pkg`, `Deb`, `Rpm`, `Msix`, `ExeInstaller`) fail closed.
//! - Unresolved pending swap journals reject new swaps (never deleting an active backup).
//! - `ApplyMode::Immediate` executes the full recovery lifecycle (`swap_and_verify` with health
//!   watchdog + automatic backup restoration on launch error, non-zero exit, or watchdog timeout).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::crypto::verify_sha256_file;
use crate::error::UpdaterError;
use crate::native::materialize::validate_raw_executable_file;
use crate::native::swap::{DesktopSwapper, SwapPlan, SwapReconcileResult, SwapTargetKind};
use crate::policy::DEFAULT_HEALTH_WATCHDOG_MS;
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
        }
    }

    /// Overrides the launch-and-verify callback used by [`ApplyMode::Immediate`].
    #[must_use]
    pub fn with_launcher(mut self, launcher: SwapLauncherFn) -> Self {
        self.launcher = launcher;
        self
    }

    /// Borrows the underlying [`DesktopSwapper`].
    #[must_use]
    pub fn swapper(&self) -> &DesktopSwapper {
        &self.swapper
    }

    /// Reconciles any pending swap journal on startup before accepting new swaps.
    pub fn reconcile_startup(&self) -> Result<Option<ActiveSlotInfo>, UpdaterError> {
        self.reconcile_on_boot()
    }

    fn effective_target(&self, staged: &StagedPayload) -> (PathBuf, SwapTargetKind) {
        if staged.staged_path.is_dir() && self.target_path.is_file() {
            #[cfg(target_os = "windows")]
            if let Some(parent) = self.target_path.parent() {
                return (parent.to_path_buf(), SwapTargetKind::WindowsStagedDir);
            }
        }
        (self.target_path.clone(), self.kind)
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
        let (_, eff_kind) = self.effective_target(staged);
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
        let (target_path, eff_kind) = self.effective_target(staged);
        let plan = SwapPlan {
            backup_path: backup_path_for(&target_path),
            target_path,
            staged_path: staged.staged_path.clone(),
            from_version: from_version.clone(),
            to_version: staged.version.clone(),
            kind: eff_kind,
            created_unix_s: now_s,
        };

        if mode == ApplyMode::Immediate {
            let marker = self.swapper.healthy_marker_path();
            let launcher = Arc::clone(&self.launcher);
            let outcome = self
                .swapper
                .swap_and_verify(&plan, |target| launcher(target, eff_kind, &marker))?;
            return match outcome {
                SwapReconcileResult::ConfirmedHealthy { version } => {
                    *self
                        .current_version
                        .lock()
                        .unwrap_or_else(|e| e.into_inner()) = version.clone();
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
                    *self
                        .current_version
                        .lock()
                        .unwrap_or_else(|e| e.into_inner()) = restored_version.clone();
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
                SwapReconcileResult::Clean => Ok(ApplyOutcome {
                    phase: UpdatePhase::Idle,
                    active_slot: None,
                    message: Some("native swap reconciled cleanly".into()),
                }),
            };
        }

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

fn default_launch_and_verify(
    target: &Path,
    kind: SwapTargetKind,
    healthy_marker: &Path,
) -> Result<i32, UpdaterError> {
    let mut cmd = match kind {
        SwapTargetKind::MacOsAppBundle => {
            #[cfg(target_os = "macos")]
            {
                let mut c = Command::new("open");
                c.arg("-n").arg(target);
                c
            }
            #[cfg(not(target_os = "macos"))]
            {
                Command::new(target)
            }
        }
        SwapTargetKind::WindowsStagedDir => {
            let exe = find_first_exe(target).ok_or_else(|| {
                UpdaterError::NotFound(format!(
                    "no executable found inside swapped directory `{}`",
                    target.display()
                ))
            })?;
            Command::new(exe)
        }
        SwapTargetKind::LinuxAppImage
        | SwapTargetKind::LinuxAppImageOrBinary
        | SwapTargetKind::SingleBinary => Command::new(target),
    };

    let mut child = cmd.spawn().map_err(|e| {
        UpdaterError::Io(format!(
            "failed to launch updated target `{}`: {e}",
            target.display()
        ))
    })?;

    let deadline = Instant::now() + Duration::from_millis(u64::from(DEFAULT_HEALTH_WATCHDOG_MS));
    while Instant::now() < deadline {
        if healthy_marker.is_file() {
            return Ok(0);
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if healthy_marker.is_file() {
                    return Ok(0);
                }
                return Ok(status.code().unwrap_or(1));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(UpdaterError::Io(format!("wait on updated child failed: {e}"))),
        }
    }

    if healthy_marker.is_file() {
        return Ok(0);
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(UpdaterError::StateError(format!(
        "updated target `{}` failed to write healthy.marker within {DEFAULT_HEALTH_WATCHDOG_MS} ms",
        target.display()
    )))
}

fn find_first_exe(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file()
            && p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        {
            return Some(p);
        }
    }
    None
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
