//! Durable phase-aware desktop bundle swapper, generation-bound crash-rollback journal
//! (`pending.json` / `healthy.marker`), and C [`UpdatePlatformBridge`] vtable for OS store leaves.

use core::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};

use crate::crypto::{normalize_hex_lower, sha256_hex_file};
use crate::error::UpdaterError;
use crate::native::launch::{
    build_windows_detached_swap_script_impl, compute_expected_exe_sha256,
};
use crate::native::state::{
    DEFAULT_NATIVE_MAX_BOOT_ATTEMPTS, SwapFileLock, active_native_swap_generation,
    bind_active_native_swap_generation, clear_active_native_swap_generation,
    next_swap_generation_locked, read_pending_record, write_pending_record, write_synced,
};

const PENDING_FILENAME: &str = "pending.json";
const HEALTHY_MARKER_FILENAME: &str = "healthy.marker";

/// C ABI vtable registered by thin OS store leaves (Apple StoreKit, Google Play
/// `AppUpdateManager`, Windows WinRT `StoreContext`/MSIX, Web Service Worker).
#[repr(C)]
pub struct UpdatePlatformBridge {
    /// Opaque host context pointer forwarded to every callback.
    pub ctx: *mut c_void,
    /// Probes the platform store for an update (`0` = none, `1` = available, `< 0` = error).
    pub check_store_update: Option<unsafe extern "C" fn(ctx: *mut c_void) -> i32>,
    /// Presents the platform store update UI sheet (`0` = ok, `< 0` = error).
    pub present_store_sheet: Option<unsafe extern "C" fn(ctx: *mut c_void) -> i32>,
    /// Verifies OS-native code signature (Authenticode / `codesign`) at `path_ptr..path_len`.
    pub verify_os_signature:
        Option<unsafe extern "C" fn(ctx: *mut c_void, path_ptr: *const u8, path_len: usize) -> i32>,
}

/// Platform target bundle layout swapped by [`DesktopSwapper`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwapTargetKind {
    /// macOS `.app` bundle (codesign verify + quarantine strip + same-volume atomic swap).
    MacOsAppBundle,
    /// Linux `.AppImage` single-file bundle (atomic rename + `chmod +x`).
    LinuxAppImage,
    /// Legacy alias for Linux `.AppImage` or standalone binary.
    LinuxAppImageOrBinary,
    /// Linux app-owned multi-file installation directory (binary + `usr/lib/` + config).
    LinuxInstallDir,
    /// Windows app-owned staged directory replaced by a detached PID-wait swapper script.
    WindowsStagedDir,
    /// Standalone single executable binary (ELF / Mach-O / PE).
    SingleBinary,
}

impl SwapTargetKind {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::MacOsAppBundle => "macos_app",
            Self::LinuxAppImage | Self::LinuxAppImageOrBinary => "linux_appimage",
            Self::LinuxInstallDir => "linux_dir",
            Self::WindowsStagedDir => "windows_dir",
            Self::SingleBinary => "single_binary",
        }
    }

    pub(crate) fn parse(raw: &str) -> Result<Self, UpdaterError> {
        match raw {
            "macos_app" => Ok(Self::MacOsAppBundle),
            "linux_appimage" => Ok(Self::LinuxAppImage),
            "linux_dir" => Ok(Self::LinuxInstallDir),
            "windows_dir" => Ok(Self::WindowsStagedDir),
            "single_binary" => Ok(Self::SingleBinary),
            other => Err(UpdaterError::InvalidArg(format!(
                "unknown swap target kind `{other}`"
            ))),
        }
    }
}

/// Durable journal phase persisted inside `pending.json` for crash recovery across every rename
/// and launch boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwapPhase {
    /// Preparing staged bundle prior to moving the live target.
    Staging,
    /// Staged and handed off to a detached swapper (e.g. Windows PowerShell) before any rename.
    Staged,
    /// About to rename live `target_path` to `backup_path`.
    BackingUp,
    /// `target_path` was moved to `backup_path`; promoting `staged_path` to `target_path`.
    Swapping,
    /// Swap completed on disk; about to launch the updated binary.
    Launching,
    /// Updated binary launched; awaiting `healthy.marker`.
    Verifying,
    /// Rollback is actively restoring `backup_path` back to `target_path`.
    RollingBack,
}

impl SwapPhase {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Staging => "staging",
            Self::Staged => "staged",
            Self::BackingUp => "backing_up",
            Self::Swapping => "swapping",
            Self::Launching => "launching",
            Self::Verifying => "verifying",
            Self::RollingBack => "rolling_back",
        }
    }

    pub(crate) fn parse(raw: &str) -> Result<Self, UpdaterError> {
        match raw {
            "staging" => Ok(Self::Staging),
            "staged" => Ok(Self::Staged),
            "backing_up" => Ok(Self::BackingUp),
            "swapping" => Ok(Self::Swapping),
            "launching" => Ok(Self::Launching),
            "verifying" => Ok(Self::Verifying),
            "rolling_back" => Ok(Self::RollingBack),
            other => Err(UpdaterError::InvalidArg(format!(
                "unknown swap phase `{other}`"
            ))),
        }
    }
}

/// Parameters for one atomic desktop bundle swap.
#[derive(Debug, Clone)]
pub struct SwapPlan {
    /// Live installed target path (`.app`, `.AppImage`, or app-owned install directory).
    pub target_path: PathBuf,
    /// Verified newly staged replacement path on the same filesystem volume.
    pub staged_path: PathBuf,
    /// Backup location used for instant atomic rollback (sibling on same volume).
    pub backup_path: PathBuf,
    /// Previous installed semantic version.
    pub from_version: String,
    /// New target semantic version.
    pub to_version: String,
    /// Platform swap target layout.
    pub kind: SwapTargetKind,
    /// Creation timestamp (Unix seconds).
    pub created_unix_s: u64,
}

/// Persisted crash-rollback record stored at `<state_dir>/pending.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingSwapRecord {
    /// Live target path.
    pub target_path: PathBuf,
    /// Backup path holding the previous healthy bundle.
    pub backup_path: PathBuf,
    /// Previous healthy version.
    pub from_version: String,
    /// Pending newly swapped version.
    pub to_version: String,
    /// Target semantic version expected from the newly booted replacement.
    pub target_version: String,
    /// Monotonic release sequence of the pending native target (persisted on confirmation).
    pub to_sequence: u64,
    /// Optional SHA-256 hex digest of the pending native target artifact.
    pub to_sha256: Option<String>,
    /// Optional SHA-256 hex digest of the replacement executable inside the staged bundle/dir/file
    /// used to verify that `reconcile_on_boot` is actually running in the replacement process.
    pub expected_exe_sha256: Option<String>,
    /// Platform target layout.
    pub kind: SwapTargetKind,
    /// Durable swap phase reached before the last sync.
    pub phase: SwapPhase,
    /// Path to `healthy.marker` expected from the swapped binary.
    pub healthy_marker_path: PathBuf,
    /// Monotonic generation uniquely identifying this swap attempt for process-bound confirmation.
    pub swap_generation: u64,
    /// Number of replacement boot attempts started so far without confirming health.
    pub boot_attempts: u32,
    /// Maximum boot attempts permitted before automatic backup restoration (default `2`).
    pub max_boot_attempts: u32,
    /// Creation timestamp (Unix seconds).
    pub created_unix_s: u64,
}

/// Outcome of [`DesktopSwapper::reconcile_on_boot`] or [`DesktopSwapper::swap_and_verify`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SwapReconcileResult {
    /// No pending swap was active (or a pre-rename crash recovered cleanly with intact live target).
    Clean,
    /// A pending swap exists, but the calling process's executable SHA-256 does NOT match
    /// `pending.expected_exe_sha256` (e.g. old v1 process still running); `boot_attempts` was not
    /// incremented and this process is NOT bound or permitted to confirm health.
    NotReplacementProcess,
    /// Replacement booted within `max_boot_attempts` and is now bound to `generation`, awaiting
    /// explicit `confirm_health` from THIS process (backup intentionally preserved).
    AwaitingHealth {
        /// Reconciled `swap_generation` bound to the current process.
        generation: u64,
    },
    /// New version created `healthy.marker` and backup was cleaned up.
    ConfirmedHealthy {
        /// Confirmed healthy semantic version.
        version: String,
    },
    /// New version exceeded `max_boot_attempts`, failed launch, or crashed mid-rename; backup
    /// was restored.
    RolledBack {
        /// Version restored from backup.
        restored_version: String,
        /// Failed pending version that was rolled back.
        failed_version: String,
    },
}

pub use crate::native::verify::{
    MacOsPinnedVerifier, NoopSwapVerifier, OsSwapVerifier, SwapVerifier,
    extract_required_designated_requirement, parse_codesign_designated_requirement,
    parse_codesign_team_id, verify_macos_bundle_pinned,
};

/// Atomic desktop bundle swapper with durable generation-bound `pending.json` / `healthy.marker`
/// crash rollback.
pub struct DesktopSwapper {
    state_dir: PathBuf,
    verifier: Box<dyn SwapVerifier>,
}

impl DesktopSwapper {
    /// Creates a [`DesktopSwapper`] storing `pending.json` and `healthy.marker` under `state_dir`.
    #[must_use]
    pub fn new(state_dir: impl Into<PathBuf>, verifier: Box<dyn SwapVerifier>) -> Self {
        Self {
            state_dir: state_dir.into(),
            verifier,
        }
    }

    /// Borrows the swap state directory path.
    #[must_use]
    pub fn state_dir(&self) -> &Path {
        &self.state_dir
    }

    /// Borrows the configured [`SwapVerifier`].
    #[must_use]
    pub fn verifier(&self) -> &dyn SwapVerifier {
        &*self.verifier
    }

    /// Path to `pending.json`.
    #[must_use]
    pub fn pending_path(&self) -> PathBuf {
        self.state_dir.join(PENDING_FILENAME)
    }

    /// Path to `healthy.marker`.
    #[must_use]
    pub fn healthy_marker_path(&self) -> PathBuf {
        self.state_dir.join(HEALTHY_MARKER_FILENAME)
    }

    /// Reads the current `pending.json` journal if present.
    pub fn read_pending(&self) -> Result<Option<PendingSwapRecord>, UpdaterError> {
        let p = self.pending_path();
        if !p.is_file() {
            return Ok(None);
        }
        read_pending_record(&p).map(Some)
    }

    /// Writes an explicit [`PendingSwapRecord`] journal.
    pub fn write_pending(&self, record: &PendingSwapRecord) -> Result<(), UpdaterError> {
        fs::create_dir_all(&self.state_dir)?;
        write_pending_record(&self.pending_path(), record)
    }

    /// Verifies `plan.staged_path`, strips quarantine, ensures permissions, writes a generation-bound
    /// `pending.json` journal, and atomically swaps `target_path` <-> `backup_path` / `staged_path`.
    pub fn perform_swap(&self, plan: &SwapPlan) -> Result<PendingSwapRecord, UpdaterError> {
        self.perform_swap_with_metadata(plan, 0, None)
    }

    /// Like [`Self::perform_swap`], also recording `to_sequence` and `to_sha256` in `pending.json`
    /// so confirmed health can durably advance `<data_dir>/native_state.json`.
    pub fn perform_swap_with_metadata(
        &self,
        plan: &SwapPlan,
        to_sequence: u64,
        to_sha256: Option<String>,
    ) -> Result<PendingSwapRecord, UpdaterError> {
        fs::create_dir_all(&self.state_dir)?;
        let _lock = SwapFileLock::acquire(&self.state_dir)?;
        self.verifier.verify_bundle(&plan.staged_path, plan.kind)?;
        self.verifier
            .strip_quarantine(&plan.staged_path, plan.kind)?;

        #[cfg(unix)]
        if matches!(
            plan.kind,
            SwapTargetKind::LinuxAppImage
                | SwapTargetKind::LinuxAppImageOrBinary
                | SwapTargetKind::SingleBinary
        ) {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&plan.staged_path)?.permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&plan.staged_path, perms)?;
        }

        if self.pending_path().is_file() {
            return Err(UpdaterError::StateError(format!(
                "unresolved pending swap journal exists at `{}`; reconcile or mark healthy before starting a new swap",
                self.pending_path().display()
            )));
        }

        if !plan.target_path.exists() {
            return Err(UpdaterError::NotFound(format!(
                "live target `{}` does not exist",
                plan.target_path.display()
            )));
        }

        let expected_exe_sha256 = compute_expected_exe_sha256(&plan.staged_path, plan.kind)?;

        // Remove any stale unreferenced backup or healthy marker (safe because no pending journal exists).
        remove_path_if_exists(&plan.backup_path)?;
        remove_path_if_exists(&self.healthy_marker_path())?;
        clear_active_native_swap_generation(&self.state_dir);

        let mut record = PendingSwapRecord {
            target_path: plan.target_path.clone(),
            backup_path: plan.backup_path.clone(),
            from_version: plan.from_version.clone(),
            to_version: plan.to_version.clone(),
            target_version: plan.to_version.clone(),
            to_sequence,
            to_sha256,
            expected_exe_sha256,
            kind: plan.kind,
            phase: SwapPhase::BackingUp,
            healthy_marker_path: self.healthy_marker_path(),
            swap_generation: next_swap_generation_locked(&self.state_dir)?,
            boot_attempts: 0,
            max_boot_attempts: DEFAULT_NATIVE_MAX_BOOT_ATTEMPTS,
            created_unix_s: plan.created_unix_s,
        };
        write_pending_record(&self.pending_path(), &record)?;

        // Phase 1: move live target -> backup.
        if let Err(err) = fs::rename(&plan.target_path, &plan.backup_path) {
            if plan.target_path.exists() && !plan.backup_path.exists() {
                let _ = remove_path_if_exists(&self.pending_path());
            }
            return Err(UpdaterError::Io(format!(
                "failed to move live target `{}` to backup `{}`: {err}",
                plan.target_path.display(),
                plan.backup_path.display()
            )));
        }

        record.phase = SwapPhase::Swapping;
        write_pending_record(&self.pending_path(), &record)?;

        // Phase 2: promote staged -> live target.
        if let Err(err) = fs::rename(&plan.staged_path, &plan.target_path) {
            record.phase = SwapPhase::RollingBack;
            let _ = write_pending_record(&self.pending_path(), &record);

            match fs::rename(&plan.backup_path, &plan.target_path) {
                Ok(()) => {
                    remove_path_if_exists(&self.pending_path())?;
                    return Err(UpdaterError::Io(format!(
                        "failed to promote staged bundle (backup restored): {err}"
                    )));
                }
                Err(restore_err) => {
                    return Err(UpdaterError::Io(format!(
                        "failed to promote staged bundle ({err}) AND backup restore failed ({restore_err}); pending.json preserved for recovery"
                    )));
                }
            }
        }

        record.phase = SwapPhase::Launching;
        write_pending_record(&self.pending_path(), &record)?;
        Ok(record)
    }

    /// Confirms the pending native swap healthy ONLY if this process reconciled as the booted
    /// replacement matching `record.swap_generation`.
    ///
    /// Prevents the old v1 process from confirming an unbooted v2 replacement.
    pub fn confirm_health(&self) -> Result<PendingSwapRecord, UpdaterError> {
        let _lock = SwapFileLock::acquire(&self.state_dir)?;
        let Some(record) = self.read_pending()? else {
            return Err(UpdaterError::Unsupported(
                "no pending desktop native swap to confirm healthy".into(),
            ));
        };
        let bound_gen = active_native_swap_generation(&self.state_dir);
        if bound_gen != Some(record.swap_generation) {
            return Err(UpdaterError::StateError(format!(
                "cannot confirm native swap generation {}: current process did not reconcile as the booted replacement (bound={bound_gen:?})",
                record.swap_generation
            )));
        }
        fs::create_dir_all(&self.state_dir)?;
        write_synced(&record.healthy_marker_path, b"healthy\n")?;
        remove_path_if_exists(&record.backup_path)?;
        remove_path_if_exists(&self.pending_path())?;
        clear_active_native_swap_generation(&self.state_dir);
        Ok(record)
    }

    /// Alias for [`Self::confirm_health`] (requires process-bound `swap_generation`).
    pub fn mark_healthy(&self) -> Result<(), UpdaterError> {
        let _ = self.confirm_health()?;
        Ok(())
    }

    /// Reconciles `pending.json` and `healthy.marker` on process startup using
    /// `std::env::current_exe()`.
    pub fn reconcile_on_boot(&self) -> Result<SwapReconcileResult, UpdaterError> {
        let cur = std::env::current_exe().ok();
        self.reconcile_on_boot_for_exe(cur.as_deref())
    }

    /// Reconciles `pending.json` and `healthy.marker` under `swap.lock` for `running_exe_path`:
    /// - `Staging`/`Staged`/`BackingUp` with intact live target and no backup: pre-rename crash ->
    ///   cleans journal and returns [`SwapReconcileResult::Clean`].
    /// - `Launching`/`Verifying` with `healthy.marker` present: deletes backup + `pending.json`
    ///   and returns [`SwapReconcileResult::ConfirmedHealthy`].
    /// - `Launching`/`Verifying` WITHOUT `healthy.marker` and `boot_attempts < max_boot_attempts`:
    ///   - When `pending.expected_exe_sha256` is present, verifies `running_exe_path`'s SHA-256
    ///     matches BEFORE incrementing `boot_attempts` or binding `ACTIVE_NATIVE_SWAP_GENERATION`;
    ///     returns [`SwapReconcileResult::NotReplacementProcess`] on mismatch!
    ///   - On match, increments `boot_attempts` durably in `pending.json`, binds
    ///     `ACTIVE_NATIVE_SWAP_GENERATION` for THIS process to `swap_generation`, and returns
    ///     [`SwapReconcileResult::AwaitingHealth`] WITHOUT restoring backup!
    /// - Otherwise (`boot_attempts >= max_boot_attempts`, interrupted mid-rename `BackingUp`/`Swapping`,
    ///   or `RollingBack`): atomically restores `backup_path` -> `target_path` and ONLY deletes
    ///   `pending.json` AFTER restoration succeeds!
    pub fn reconcile_on_boot_for_exe(
        &self,
        running_exe_path: Option<&Path>,
    ) -> Result<SwapReconcileResult, UpdaterError> {
        let _lock = SwapFileLock::acquire(&self.state_dir)?;
        let pending_file = self.pending_path();
        if !pending_file.is_file() {
            clear_active_native_swap_generation(&self.state_dir);
            return Ok(SwapReconcileResult::Clean);
        }
        let mut record = read_pending_record(&pending_file)?;

        if matches!(record.phase, SwapPhase::Launching | SwapPhase::Verifying) {
            if record.healthy_marker_path.is_file() {
                remove_path_if_exists(&record.backup_path)?;
                remove_path_if_exists(&pending_file)?;
                clear_active_native_swap_generation(&self.state_dir);
                return Ok(SwapReconcileResult::ConfirmedHealthy {
                    version: record.to_version,
                });
            }
            if record.boot_attempts < record.max_boot_attempts {
                if let Some(ref expected_sha) = record.expected_exe_sha256 {
                    let actual_sha = running_exe_path
                        .filter(|p| p.is_file())
                        .and_then(|p| sha256_hex_file(p).ok());
                    let expected_norm = normalize_hex_lower(expected_sha);
                    if actual_sha.as_deref() != Some(expected_norm.as_str()) {
                        clear_active_native_swap_generation(&self.state_dir);
                        return Ok(SwapReconcileResult::NotReplacementProcess);
                    }
                }
                record.boot_attempts = record.boot_attempts.saturating_add(1);
                record.phase = SwapPhase::Verifying;
                write_pending_record(&pending_file, &record)?;
                bind_active_native_swap_generation(&self.state_dir, record.swap_generation);
                return Ok(SwapReconcileResult::AwaitingHealth {
                    generation: record.swap_generation,
                });
            }
        }

        // Crash between journal creation and first rename (`target -> backup` never happened).
        if matches!(
            record.phase,
            SwapPhase::Staging | SwapPhase::Staged | SwapPhase::BackingUp
        ) && !record.backup_path.exists()
            && record.target_path.exists()
        {
            remove_path_if_exists(&pending_file)?;
            clear_active_native_swap_generation(&self.state_dir);
            return Ok(SwapReconcileResult::Clean);
        }

        self.restore_backup_from_record(&pending_file, record)
    }

    fn restore_backup_from_record(
        &self,
        pending_file: &Path,
        mut record: PendingSwapRecord,
    ) -> Result<SwapReconcileResult, UpdaterError> {
        clear_active_native_swap_generation(&self.state_dir);

        if record.phase != SwapPhase::RollingBack {
            record.phase = SwapPhase::RollingBack;
            write_pending_record(pending_file, &record)?;
        }

        if !record.backup_path.exists() {
            return Err(UpdaterError::StateError(format!(
                "cannot roll back `{}`: backup `{}` missing (pending.json preserved)",
                record.target_path.display(),
                record.backup_path.display()
            )));
        }

        let crashed_path = PathBuf::from(format!("{}.nv_crashed", record.target_path.display()));
        remove_path_if_exists(&crashed_path)?;
        if record.target_path.exists() {
            fs::rename(&record.target_path, &crashed_path).map_err(|err| {
                UpdaterError::Io(format!(
                    "rollback failed moving broken target `{}` aside (pending.json preserved): {err}",
                    record.target_path.display()
                ))
            })?;
        }
        if let Err(err) = fs::rename(&record.backup_path, &record.target_path) {
            return Err(UpdaterError::Io(format!(
                "rollback failed restoring backup `{}` to `{}` (pending.json preserved): {err}",
                record.backup_path.display(),
                record.target_path.display()
            )));
        }

        let _ = remove_path_if_exists(&crashed_path);
        remove_path_if_exists(pending_file)?;

        Ok(SwapReconcileResult::RolledBack {
            restored_version: record.from_version,
            failed_version: record.to_version,
        })
    }

    /// Executes a complete immediate swap, transitions the journal to `Verifying`, invokes
    /// `launch_and_wait(&target_path)`, and immediately confirms healthy OR restores backup
    /// if launching returns `Err`, exits non-zero, or finishes without creating `healthy.marker`.
    ///
    /// Never propagates a launch error without first executing backup restoration!
    pub fn swap_and_verify(
        &self,
        plan: &SwapPlan,
        launch_and_wait: impl FnOnce(&Path) -> Result<i32, UpdaterError>,
    ) -> Result<SwapReconcileResult, UpdaterError> {
        self.swap_and_verify_with_metadata(plan, 0, None, launch_and_wait)
    }

    /// Like [`Self::swap_and_verify`], also persisting `to_sequence` and `to_sha256` in the journal.
    pub fn swap_and_verify_with_metadata(
        &self,
        plan: &SwapPlan,
        to_sequence: u64,
        to_sha256: Option<String>,
        launch_and_wait: impl FnOnce(&Path) -> Result<i32, UpdaterError>,
    ) -> Result<SwapReconcileResult, UpdaterError> {
        let mut record = self.perform_swap_with_metadata(plan, to_sequence, to_sha256)?;
        record.phase = SwapPhase::Verifying;
        write_pending_record(&self.pending_path(), &record)?;

        let launch_ok = matches!(launch_and_wait(&plan.target_path), Ok(0));
        let pending_file = self.pending_path();
        if launch_ok && record.healthy_marker_path.is_file() {
            remove_path_if_exists(&record.backup_path)?;
            remove_path_if_exists(&pending_file)?;
            clear_active_native_swap_generation(&self.state_dir);
            return Ok(SwapReconcileResult::ConfirmedHealthy {
                version: record.to_version,
            });
        }

        let _ = remove_path_if_exists(&self.healthy_marker_path());
        // Re-read journal in case the launched child mutated boot_attempts before failing.
        let latest = read_pending_record(&pending_file).unwrap_or(record);
        self.restore_backup_from_record(&pending_file, latest)
    }

    /// Builds a detached Windows PowerShell PID-wait swapper script that waits for `wait_pid`
    /// to exit, updates `pending.json` phases (`backing_up`, `swapping`, `launching`,
    /// `rolling_back`) as each rename executes, and relaunches + watchdogs `relaunch_exe`.
    pub fn build_windows_detached_swap_script(
        &self,
        plan: &SwapPlan,
        wait_pid: u32,
        relaunch_exe: &Path,
    ) -> Result<String, UpdaterError> {
        self.build_windows_detached_swap_script_with_mode(plan, wait_pid, relaunch_exe, false)
    }

    /// Like [`Self::build_windows_detached_swap_script`], optionally passing `-NoRelaunch`
    /// (`no_relaunch == true`) for `ApplyMode::OnNextRestart`.
    pub fn build_windows_detached_swap_script_with_mode(
        &self,
        plan: &SwapPlan,
        wait_pid: u32,
        relaunch_exe: &Path,
        no_relaunch: bool,
    ) -> Result<String, UpdaterError> {
        build_windows_detached_swap_script_impl(
            plan,
            wait_pid,
            relaunch_exe,
            &self.healthy_marker_path(),
            &self.pending_path(),
            no_relaunch,
        )
    }
}

fn remove_path_if_exists(path: &Path) -> Result<(), UpdaterError> {
    if !path.exists() {
        return Ok(());
    }
    if path.is_dir() {
        fs::remove_dir_all(path)?;
    } else {
        fs::remove_file(path)?;
    }
    Ok(())
}
