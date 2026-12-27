//! Durable phase-aware desktop bundle swapper, generation-bound crash-rollback journal
//! (`pending.json` / `healthy.marker`), and recoverable confirmation transaction.

mod types;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::error::UpdaterError;
use crate::native::identity::{
    ProcessBootIdentity, cached_reconcile_outcome, compute_staged_config_sha256, is_process_alive,
    matches_replacement_identity, process_boot_identity, record_reconcile_outcome,
};
use crate::native::launch::{
    build_windows_detached_swap_script_impl, build_windows_rollback_script_impl,
    compute_expected_identities, resolve_relaunch_entrypoint_after_swap, resolve_target_executable,
};
#[cfg(target_os = "windows")]
use crate::native::launch::spawn_windows_detached_rollback;
use crate::native::state::{
    DEFAULT_NATIVE_MAX_BOOT_ATTEMPTS, SWAP_LOCK_FILENAME, SwapFileLock,
    active_native_swap_generation, bind_active_native_swap_generation,
    clear_active_native_swap_generation, next_swap_generation_locked, read_pending_record,
    write_pending_record, write_synced,
};

pub use crate::native::verify::{
    MacOsPinnedVerifier, NoopSwapVerifier, OsSwapVerifier, SwapVerifier,
    extract_required_designated_requirement, parse_codesign_designated_requirement,
    parse_codesign_team_id, verify_macos_bundle_pinned,
};
pub use types::{
    PendingSwapRecord, SwapPhase, SwapPlan, SwapReconcileResult, SwapTargetKind,
    UpdatePlatformBridge,
};

const PENDING_FILENAME: &str = "pending.json";
const HEALTHY_MARKER_FILENAME: &str = "healthy.marker";

/// Atomic desktop bundle swapper with durable generation-bound `pending.json` / `healthy.marker`
/// crash rollback and recoverable `Confirming` phase.
pub struct DesktopSwapper {
    state_dir: PathBuf,
    verifier: Box<dyn SwapVerifier>,
}

impl DesktopSwapper {
    /// Creates a [`DesktopSwapper`] storing `pending.json` and `healthy.marker` under `state_dir`.
    #[must_use]
    pub fn new(state_dir: impl Into<PathBuf>, verifier: Box<dyn SwapVerifier>) -> Self {
        Self { state_dir: state_dir.into(), verifier }
    }

    /// Borrows the swap state directory path.
    #[must_use]
    pub fn state_dir(&self) -> &Path { &self.state_dir }

    /// Borrows the configured [`SwapVerifier`].
    #[must_use]
    pub fn verifier(&self) -> &dyn SwapVerifier { &*self.verifier }

    /// Path to `pending.json`.
    #[must_use]
    pub fn pending_path(&self) -> PathBuf { self.state_dir.join(PENDING_FILENAME) }

    /// Path to `healthy.marker`.
    #[must_use]
    pub fn healthy_marker_path(&self) -> PathBuf { self.state_dir.join(HEALTHY_MARKER_FILENAME) }

    /// Path to `swap.lock`.
    #[must_use]
    pub fn lock_path(&self) -> PathBuf { self.state_dir.join(SWAP_LOCK_FILENAME) }

    /// Reads the current `pending.json` journal if present.
    pub fn read_pending(&self) -> Result<Option<PendingSwapRecord>, UpdaterError> {
        let p = self.pending_path();
        if !p.is_file() { return Ok(None); }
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
        self.perform_swap_with_archive(plan, 0, None, None)
    }

    /// Like [`Self::perform_swap`], also recording `to_sequence` and `to_sha256` in `pending.json`.
    pub fn perform_swap_with_metadata(
        &self,
        plan: &SwapPlan,
        to_sequence: u64,
        to_sha256: Option<String>,
    ) -> Result<PendingSwapRecord, UpdaterError> {
        self.perform_swap_with_archive(plan, to_sequence, to_sha256, None)
    }

    /// Like [`Self::perform_swap_with_metadata`], also recording `archive_path` for `Confirming`
    /// replay and capturing launcher PID + replacement executable/AppImage/config identities.
    pub fn perform_swap_with_archive(
        &self,
        plan: &SwapPlan,
        to_sequence: u64,
        to_sha256: Option<String>,
        archive_path: Option<PathBuf>,
    ) -> Result<PendingSwapRecord, UpdaterError> {
        fs::create_dir_all(&self.state_dir)?;
        let _lock = SwapFileLock::acquire(&self.state_dir)?;
        self.verifier.verify_bundle(&plan.staged_path, plan.kind)?;
        self.verifier.strip_quarantine(&plan.staged_path, plan.kind)?;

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

        let (expected_exe_sha256, expected_appimage_sha256) =
            compute_expected_identities(&plan.staged_path, plan.kind)?;
        let expected_config_sha256 = compute_staged_config_sha256(&plan.staged_path, plan.kind);
        let old_entrypoint = resolve_target_executable(&plan.target_path, plan.kind);
        let new_entrypoint =
            resolve_relaunch_entrypoint_after_swap(&plan.staged_path, &plan.target_path, plan.kind);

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
            expected_appimage_sha256,
            expected_config_sha256,
            launcher_pid: Some(std::process::id()),
            helper_pid: None,
            old_entrypoint,
            new_entrypoint,
            archive_path,
            kind: plan.kind,
            phase: SwapPhase::BackingUp,
            healthy_marker_path: self.healthy_marker_path(),
            swap_generation: next_swap_generation_locked(&self.state_dir)?,
            boot_attempts: 0,
            max_boot_attempts: DEFAULT_NATIVE_MAX_BOOT_ATTEMPTS,
            created_unix_s: plan.created_unix_s,
        };
        write_pending_record(&self.pending_path(), &record)?;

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
    pub fn confirm_health(&self) -> Result<PendingSwapRecord, UpdaterError> {
        self.confirm_health_with_commit(|_| Ok(()))
    }

    /// Recoverable confirmation transaction (`P1.1`): transitions `pending.json` to
    /// [`SwapPhase::Confirming`], writes `healthy.marker`, executes `on_commit(&record)`
    /// (archive promotion + `native_state.json` persistence), and ONLY deletes backup and
    /// `pending.json` AFTER `on_commit` returns `Ok(())`.
    pub fn confirm_health_with_commit(
        &self,
        on_commit: impl FnOnce(&PendingSwapRecord) -> Result<(), UpdaterError>,
    ) -> Result<PendingSwapRecord, UpdaterError> {
        let _lock = SwapFileLock::acquire(&self.state_dir)?;
        let Some(mut record) = self.read_pending()? else {
            return Err(UpdaterError::Unsupported(
                "no pending desktop native swap to confirm healthy".into(),
            ));
        };
        if record.phase != SwapPhase::Confirming {
            let bound_gen = active_native_swap_generation(&self.state_dir);
            if bound_gen != Some(record.swap_generation) {
                return Err(UpdaterError::StateError(format!(
                    "cannot confirm native swap generation {}: current process did not reconcile as the booted replacement (bound={bound_gen:?})",
                    record.swap_generation
                )));
            }
            record.phase = SwapPhase::Confirming;
            write_pending_record(&self.pending_path(), &record)?;
        }
        fs::create_dir_all(&self.state_dir)?;
        write_synced(&record.healthy_marker_path, b"healthy\n")?;
        on_commit(&record)?;
        remove_path_if_exists(&record.backup_path)?;
        remove_path_if_exists(&self.pending_path())?;
        clear_active_native_swap_generation(&self.state_dir);
        Ok(record)
    }

    /// Alias for [`Self::confirm_health`].
    pub fn mark_healthy(&self) -> Result<(), UpdaterError> {
        let _ = self.confirm_health()?;
        Ok(())
    }

    /// Reconciles `pending.json` and `healthy.marker` on process startup using the immutable
    /// process-start [`process_boot_identity`].
    pub fn reconcile_on_boot(&self) -> Result<SwapReconcileResult, UpdaterError> {
        self.reconcile_on_boot_with_commit(process_boot_identity(), |_| Ok(()))
    }

    /// Reconciles `pending.json` for an explicit executable path (synthesizing a fresh non-launcher
    /// [`ProcessBootIdentity`] with `pid = 0` so unit tests stay deterministic).
    pub fn reconcile_on_boot_for_exe(
        &self,
        running_exe_path: Option<&Path>,
    ) -> Result<SwapReconcileResult, UpdaterError> {
        let id = ProcessBootIdentity::for_executable(0, running_exe_path, None, None, None);
        self.reconcile_on_boot_with_commit(&id, |_| Ok(()))
    }

    /// Reconciles `pending.json` with an explicit [`ProcessBootIdentity`].
    pub fn reconcile_on_boot_with_identity(
        &self,
        identity: &ProcessBootIdentity,
    ) -> Result<SwapReconcileResult, UpdaterError> {
        self.reconcile_on_boot_with_commit(identity, |_| Ok(()))
    }

    /// Full idempotent startup reconciliation under `swap.lock` with replayable `Confirming`
    /// commit callback (`on_confirm` runs BEFORE backup & `pending.json` are deleted).
    pub fn reconcile_on_boot_with_commit(
        &self,
        identity: &ProcessBootIdentity,
        on_confirm: impl FnOnce(&PendingSwapRecord) -> Result<(), UpdaterError>,
    ) -> Result<SwapReconcileResult, UpdaterError> {
        let _lock = SwapFileLock::acquire(&self.state_dir)?;
        let pending_file = self.pending_path();
        if !pending_file.is_file() {
            clear_active_native_swap_generation(&self.state_dir);
            return Ok(SwapReconcileResult::Clean);
        }
        let mut record = read_pending_record(&pending_file)?;

        if record.phase == SwapPhase::Confirming
            || (matches!(record.phase, SwapPhase::Launching | SwapPhase::Verifying)
                && record.healthy_marker_path.is_file())
        {
            if record.phase != SwapPhase::Confirming {
                record.phase = SwapPhase::Confirming;
                write_pending_record(&pending_file, &record)?;
            }
            on_confirm(&record)?;
            remove_path_if_exists(&record.backup_path)?;
            remove_path_if_exists(&pending_file)?;
            clear_active_native_swap_generation(&self.state_dir);
            return Ok(SwapReconcileResult::ConfirmedHealthy {
                version: record.to_version,
            });
        }

        if identity.pid == std::process::id()
            && let Some(cached) = cached_reconcile_outcome(&self.state_dir, record.swap_generation)
        {
            return Ok(cached);
        }

        if matches!(record.phase, SwapPhase::HandedOff | SwapPhase::Staged)
            && record.helper_pid.is_some_and(is_process_alive)
        {
            return Ok(SwapReconcileResult::NotReplacementProcess);
        }

        // ALWAYS check replacement process identity BEFORE boot_attempts >= max_boot_attempts
        // so an old launcher process or non-replacement process NEVER rolls back a swapped v2!
        if matches!(record.phase, SwapPhase::Launching | SwapPhase::Verifying) {
            if !matches_replacement_identity(&record, identity) {
                return Ok(SwapReconcileResult::NotReplacementProcess);
            }
            if record.boot_attempts < record.max_boot_attempts {
                record.boot_attempts = record.boot_attempts.saturating_add(1);
                record.phase = SwapPhase::Verifying;
                write_pending_record(&pending_file, &record)?;
                bind_active_native_swap_generation(&self.state_dir, record.swap_generation);
                let outcome = SwapReconcileResult::AwaitingHealth {
                    generation: record.swap_generation,
                };
                if identity.pid == std::process::id() {
                    record_reconcile_outcome(&self.state_dir, record.swap_generation, outcome.clone());
                }
                return Ok(outcome);
            }
        }

        if matches!(
            record.phase,
            SwapPhase::Staging
                | SwapPhase::Staged
                | SwapPhase::HandedOff
                | SwapPhase::BackingUp
                | SwapPhase::RollingBack
        ) && !record.backup_path.exists()
            && record.target_path.exists()
        {
            remove_path_if_exists(&record.healthy_marker_path)?;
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
        if record.target_path.exists()
            && let Err(err) = fs::rename(&record.target_path, &crashed_path)
        {
            #[cfg(windows)]
            {
                let is_locked = err.kind() == std::io::ErrorKind::PermissionDenied
                    || matches!(err.raw_os_error(), Some(5) | Some(32));
                if is_locked && record.backup_path.exists() {
                    let old_exe = record.old_entrypoint.clone().or_else(|| {
                        resolve_relaunch_entrypoint_after_swap(
                            &record.backup_path,
                            &record.target_path,
                            record.kind,
                        )
                    });
                    let no_relaunch =
                        std::env::var("NV_UPDATER_NO_RELAUNCH").is_ok_and(|v| v == "1");
                    let _ = spawn_windows_detached_rollback(
                        &self.state_dir,
                        &record.target_path,
                        &record.backup_path,
                        std::process::id(),
                        old_exe.as_deref(),
                        record.swap_generation,
                        pending_file,
                        &self.lock_path(),
                        no_relaunch,
                    )?;
                    return Ok(SwapReconcileResult::RollbackDeferred {
                        restored_version: record.from_version,
                        failed_version: record.to_version,
                    });
                }
            }
            return Err(UpdaterError::Io(format!(
                "rollback failed moving broken target `{}` aside (pending.json preserved): {err}",
                record.target_path.display()
            )));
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

    /// Immediate swap + launch + watchdog verification, rolling back automatically on failure.
    pub fn swap_and_verify(
        &self,
        plan: &SwapPlan,
        launch_and_wait: impl FnOnce(&Path) -> Result<i32, UpdaterError>,
    ) -> Result<SwapReconcileResult, UpdaterError> {
        self.swap_and_verify_with_commit(plan, 0, None, None, launch_and_wait, |_| Ok(()))
    }

    /// Like [`Self::swap_and_verify`], also persisting `to_sequence` and `to_sha256` in the journal.
    pub fn swap_and_verify_with_metadata(
        &self,
        plan: &SwapPlan,
        to_sequence: u64,
        to_sha256: Option<String>,
        launch_and_wait: impl FnOnce(&Path) -> Result<i32, UpdaterError>,
    ) -> Result<SwapReconcileResult, UpdaterError> {
        self.swap_and_verify_with_commit(plan, to_sequence, to_sha256, None, launch_and_wait, |_| {
            Ok(())
        })
    }

    /// Immediate swap + launch + recoverable `Confirming` commit before deleting backup/journal.
    pub fn swap_and_verify_with_commit(
        &self,
        plan: &SwapPlan,
        to_sequence: u64,
        to_sha256: Option<String>,
        archive_path: Option<PathBuf>,
        launch_and_wait: impl FnOnce(&Path) -> Result<i32, UpdaterError>,
        on_commit: impl FnOnce(&PendingSwapRecord) -> Result<(), UpdaterError>,
    ) -> Result<SwapReconcileResult, UpdaterError> {
        self.swap_and_verify_with_generation_and_commit(
            plan,
            to_sequence,
            to_sha256,
            archive_path,
            |target, _gen| launch_and_wait(target),
            on_commit,
        )
    }

    /// Immediate swap + generation-propagating launch + race-free confirmation: waits briefly for
    /// the replacement child (primary committer) to retire `pending.json` before falling back to
    /// parent-side `Confirming` under `SwapFileLock`.
    pub fn swap_and_verify_with_generation_and_commit(
        &self,
        plan: &SwapPlan,
        to_sequence: u64,
        to_sha256: Option<String>,
        archive_path: Option<PathBuf>,
        launch_and_wait: impl FnOnce(&Path, u64) -> Result<i32, UpdaterError>,
        on_commit: impl FnOnce(&PendingSwapRecord) -> Result<(), UpdaterError>,
    ) -> Result<SwapReconcileResult, UpdaterError> {
        let mut record =
            self.perform_swap_with_archive(plan, to_sequence, to_sha256, archive_path)?;
        let pending_file = self.pending_path();
        {
            let _lock = SwapFileLock::acquire(&self.state_dir)?;
            record.phase = SwapPhase::Verifying;
            write_pending_record(&pending_file, &record)?;
        }

        let launch_ok = matches!(
            launch_and_wait(&plan.target_path, record.swap_generation),
            Ok(0)
        );
        if launch_ok && record.healthy_marker_path.is_file() {
            let grace = Instant::now() + Duration::from_millis(500);
            while pending_file.is_file() && Instant::now() < grace {
                std::thread::sleep(Duration::from_millis(10));
            }
            let _lock = SwapFileLock::acquire(&self.state_dir)?;
            if !pending_file.is_file() {
                clear_active_native_swap_generation(&self.state_dir);
                return Ok(SwapReconcileResult::ConfirmedHealthy {
                    version: record.to_version,
                });
            }
            let mut latest = read_pending_record(&pending_file)?;
            if latest.swap_generation != record.swap_generation {
                return Ok(SwapReconcileResult::ConfirmedHealthy {
                    version: record.to_version,
                });
            }
            latest.phase = SwapPhase::Confirming;
            write_pending_record(&pending_file, &latest)?;
            on_commit(&latest)?;
            remove_path_if_exists(&latest.backup_path)?;
            remove_path_if_exists(&pending_file)?;
            clear_active_native_swap_generation(&self.state_dir);
            return Ok(SwapReconcileResult::ConfirmedHealthy {
                version: latest.to_version,
            });
        }

        let _lock = SwapFileLock::acquire(&self.state_dir)?;
        let _ = remove_path_if_exists(&self.healthy_marker_path());
        let latest = read_pending_record(&pending_file).unwrap_or(record);
        self.restore_backup_from_record(&pending_file, latest)
    }

    /// Builds a detached Windows PowerShell PID-wait rollback script for `OnNextRestart` recovery.
    pub fn build_windows_detached_rollback_script(
        &self,
        target_path: &Path,
        backup_path: &Path,
        wait_pid: u32,
        old_entrypoint: Option<&Path>,
        expected_generation: u64,
        no_relaunch: bool,
    ) -> Result<String, UpdaterError> {
        build_windows_rollback_script_impl(
            target_path,
            backup_path,
            wait_pid,
            old_entrypoint,
            expected_generation,
            &self.pending_path(),
            &self.lock_path(),
            no_relaunch,
        )
    }

    /// Builds a detached Windows PowerShell PID-wait swapper script with BOM-less UTF-8 journal
    /// I/O, `swap.lock` locking, phase/generation validation, and `old`/`new` entrypoints.
    pub fn build_windows_detached_swap_script(
        &self,
        plan: &SwapPlan,
        wait_pid: u32,
        relaunch_exe: &Path,
    ) -> Result<String, UpdaterError> {
        self.build_windows_detached_swap_script_for_handoff(
            plan, wait_pid, relaunch_exe, relaunch_exe, 0, false,
        )
    }

    /// Like [`Self::build_windows_detached_swap_script`], optionally passing `-NoRelaunch`.
    pub fn build_windows_detached_swap_script_with_mode(
        &self,
        plan: &SwapPlan,
        wait_pid: u32,
        relaunch_exe: &Path,
        no_relaunch: bool,
    ) -> Result<String, UpdaterError> {
        self.build_windows_detached_swap_script_for_handoff(
            plan, wait_pid, relaunch_exe, relaunch_exe, 0, no_relaunch,
        )
    }

    /// Full detached Windows swapper script generator with distinct `old_entrypoint` (rollback)
    /// and `new_entrypoint` (promotion) plus strict `expected_generation` validation.
    pub fn build_windows_detached_swap_script_for_handoff(
        &self,
        plan: &SwapPlan,
        wait_pid: u32,
        old_entrypoint: &Path,
        new_entrypoint: &Path,
        expected_generation: u64,
        no_relaunch: bool,
    ) -> Result<String, UpdaterError> {
        build_windows_detached_swap_script_impl(
            plan,
            wait_pid,
            old_entrypoint,
            new_entrypoint,
            expected_generation,
            &self.healthy_marker_path(),
            &self.pending_path(),
            &self.lock_path(),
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
