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
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::crypto::verify_sha256_file;
use crate::error::UpdaterError;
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
use crate::native::verify::verify_linux_executable_file;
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
    has_custom_launcher: bool,
    data_dir: Option<PathBuf>,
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

    /// Borrows the underlying [`DesktopSwapper`].
    #[must_use]
    pub fn swapper(&self) -> &DesktopSwapper {
        &self.swapper
    }

    /// Reconciles any pending swap journal on startup before accepting new swaps.
    ///
    /// Propagates journal/restoration errors directly to callers (never silently swallowed).
    pub fn reconcile_startup(&self) -> Result<SwapReconcileResult, UpdaterError> {
        let res = self.swapper.reconcile_on_boot()?;
        match &res {
            SwapReconcileResult::ConfirmedHealthy { version } => {
                *self
                    .current_version
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = version.clone();
                self.promote_pending_archive();
            }
            SwapReconcileResult::RolledBack {
                restored_version, ..
            } => {
                *self
                    .current_version
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = restored_version.clone();
                self.discard_pending_archive();
            }
            SwapReconcileResult::Clean | SwapReconcileResult::AwaitingHealth { .. } => {}
        }
        Ok(res)
    }

    fn effective_target(
        &self,
        staged: &StagedPayload,
    ) -> Result<(PathBuf, SwapTargetKind), UpdaterError> {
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
                    validate_app_owned_install_root(&self.target_path)?;
                    return Ok((self.target_path.clone(), self.kind));
                }
                SwapTargetKind::SingleBinary => {
                    // NEVER blindly replace `current_exe().parent()`. Require verified app-owned
                    // install root (marker + non-shared/system path).
                    let parent = self.target_path.parent().ok_or_else(|| {
                        UpdaterError::Unsupported(format!(
                            "cannot resolve install root parent for `{}`",
                            self.target_path.display()
                        ))
                    })?;
                    validate_app_owned_install_root(parent)?;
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
            validate_app_owned_install_root(&self.target_path)?;
        }
        Ok((self.target_path.clone(), self.kind))
    }

    fn stage_pending_archive(&self, staged: &StagedPayload) -> Result<(), UpdaterError> {
        let Some(ref data_dir) = self.data_dir else { return Ok(()); };
        let src = extract_native_archive_path(staged.metadata_json.as_deref())
            .filter(|p| p.is_file())
            .or_else(|| staged.staged_path.is_file().then(|| staged.staged_path.clone()));
        let Some(src) = src else { return Ok(()); };
        let base_dir = data_dir.join(NATIVE_BASE_SUBDIR);
        fs::create_dir_all(&base_dir)?;
        let tmp = base_dir.join(format!("{PENDING_ARCHIVE_FILENAME}.tmp"));
        fs::copy(&src, &tmp)?;
        if let Ok(f) = fs::File::open(&tmp) { let _ = f.sync_all(); }
        fs::rename(&tmp, base_dir.join(PENDING_ARCHIVE_FILENAME))?;
        Ok(())
    }

    fn promote_pending_archive(&self) {
        let Some(ref data_dir) = self.data_dir else { return; };
        let base = data_dir.join(NATIVE_BASE_SUBDIR);
        let pending = base.join(PENDING_ARCHIVE_FILENAME);
        if pending.is_file() { let _ = fs::rename(&pending, base.join(INSTALLED_ARCHIVE_FILENAME)); }
    }

    fn discard_pending_archive(&self) {
        if let Some(ref data_dir) = self.data_dir {
            let _ = fs::remove_file(data_dir.join(NATIVE_BASE_SUBDIR).join(PENDING_ARCHIVE_FILENAME));
        }
    }

    fn persist_confirmed_native_state(&self, version: &str, sequence: u64, sha256: Option<String>) {
        if let Some(ref data_dir) = self.data_dir {
            let _ = persist_native_state_atomic(data_dir, &NativeStateRecord {
                native_version: version.to_owned(),
                native_sequence: sequence,
                native_artifact_sha256: sha256,
            });
        }
    }

    #[cfg(target_os = "windows")]
    fn apply_windows_detached(
        &self,
        plan: &SwapPlan,
        staged: &StagedPayload,
    ) -> Result<ApplyOutcome, UpdaterError> {
        self.swapper.verifier().verify_bundle(&plan.staged_path, plan.kind)?;
        let relaunch_exe = resolve_windows_relaunch_exe(&plan.target_path, plan.kind)?;
        let record = PendingSwapRecord {
            target_path: plan.target_path.clone(),
            backup_path: plan.backup_path.clone(),
            from_version: plan.from_version.clone(),
            to_version: plan.to_version.clone(),
            target_version: plan.to_version.clone(),
            to_sequence: staged.sequence,
            to_sha256: (!staged.sha256_hex.is_empty()).then(|| staged.sha256_hex.clone()),
            kind: plan.kind,
            phase: SwapPhase::Launching,
            healthy_marker_path: self.swapper.healthy_marker_path(),
            swap_generation: next_swap_generation(),
            boot_attempts: 0,
            max_boot_attempts: DEFAULT_NATIVE_MAX_BOOT_ATTEMPTS,
            created_unix_s: plan.created_unix_s,
        };
        self.swapper.write_pending(&record)?;
        let script = self.swapper.build_windows_detached_swap_script(
            plan,
            std::process::id(),
            &relaunch_exe,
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
            message: Some(
                "detached Windows swap script armed; exit app to complete native upgrade".into(),
            ),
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

        self.stage_pending_archive(staged)?;

        #[cfg(target_os = "windows")]
        if mode == ApplyMode::Immediate && !self.has_custom_launcher {
            return self.apply_windows_detached(&plan, staged);
        }

        if mode == ApplyMode::Immediate {
            let marker = self.swapper.healthy_marker_path();
            let launcher = Arc::clone(&self.launcher);
            let sha = (!staged.sha256_hex.is_empty()).then(|| staged.sha256_hex.clone());
            let outcome = self.swapper.swap_and_verify_with_metadata(
                &plan,
                staged.sequence,
                sha.clone(),
                |target| launcher(target, eff_kind, &marker),
            )?;
            return match outcome {
                SwapReconcileResult::ConfirmedHealthy { version } => {
                    *self
                        .current_version
                        .lock()
                        .unwrap_or_else(|e| e.into_inner()) = version.clone();
                    self.promote_pending_archive();
                    self.persist_confirmed_native_state(&version, staged.sequence, sha);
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
                SwapReconcileResult::Clean | SwapReconcileResult::AwaitingHealth { .. } => {
                    Ok(ApplyOutcome {
                        phase: UpdatePhase::Idle,
                        active_slot: None,
                        message: Some("native swap reconciled".into()),
                    })
                }
            };
        }

        let sha = (!staged.sha256_hex.is_empty()).then(|| staged.sha256_hex.clone());
        let _record = self
            .swapper
            .perform_swap_with_metadata(&plan, staged.sequence, sha)?;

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
        *self
            .current_version
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = rec.to_version.clone();
        self.promote_pending_archive();
        self.persist_confirmed_native_state(&rec.to_version, rec.to_sequence, rec.to_sha256);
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
            SwapReconcileResult::Clean | SwapReconcileResult::AwaitingHealth { .. } => Ok(None),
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
        SwapTargetKind::LinuxInstallDir => {
            let exe = find_linux_entrypoint(target).ok_or_else(|| {
                UpdaterError::NotFound(format!(
                    "no ELF executable found inside swapped Linux install directory `{}`",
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

#[cfg(target_os = "windows")]
fn resolve_windows_relaunch_exe(
    target: &Path,
    kind: SwapTargetKind,
) -> Result<PathBuf, UpdaterError> {
    if kind == SwapTargetKind::SingleBinary {
        return Ok(target.to_path_buf());
    }
    if let Ok(cur) = std::env::current_exe()
        && let Ok(rel) = cur.strip_prefix(target)
    {
        return Ok(target.join(rel));
    }
    find_first_exe(target).ok_or_else(|| {
        UpdaterError::NotFound(format!(
            "no Windows executable entrypoint found inside `{}`",
            target.display()
        ))
    })
}

fn find_first_exe(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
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

fn find_linux_entrypoint(dir: &Path) -> Option<PathBuf> {
    if let Ok(cur) = std::env::current_exe()
        && let Ok(rel) = cur.strip_prefix(dir)
    {
        let candidate = dir.join(rel);
        if verify_linux_executable_file(&candidate).is_ok() {
            return Some(candidate);
        }
    }
    for sub in [dir.to_path_buf(), dir.join("usr/bin"), dir.join("bin")] {
        let Ok(entries) = fs::read_dir(&sub) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            if verify_linux_executable_file(&p).is_ok() {
                return Some(p);
            }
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
