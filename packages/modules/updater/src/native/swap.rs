//! Durable phase-aware desktop bundle swapper, crash-rollback journal (`pending.json` /
//! `healthy.marker`), and C [`UpdatePlatformBridge`] vtable for OS store leaves.

use core::ffi::c_void;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use nativeview_codec::json::{JsonLimits, JsonScanner, push_string};

use crate::error::UpdaterError;
use crate::policy::{DEFAULT_HEALTH_WATCHDOG_MS, MAX_STATE_FILE_BYTES};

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
    /// Linux `.AppImage` bundle (atomic rename + `chmod +x`).
    LinuxAppImage,
    /// Legacy alias for Linux `.AppImage` or standalone binary.
    LinuxAppImageOrBinary,
    /// Windows staged directory replaced by a detached PID-wait swapper script.
    WindowsStagedDir,
    /// Standalone single executable binary (ELF / Mach-O / PE).
    SingleBinary,
}

impl SwapTargetKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::MacOsAppBundle => "macos_app",
            Self::LinuxAppImage | Self::LinuxAppImageOrBinary => "linux_appimage",
            Self::WindowsStagedDir => "windows_dir",
            Self::SingleBinary => "single_binary",
        }
    }

    fn parse(raw: &str) -> Result<Self, UpdaterError> {
        match raw {
            "macos_app" => Ok(Self::MacOsAppBundle),
            "linux_appimage" => Ok(Self::LinuxAppImage),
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
    const fn as_str(self) -> &'static str {
        match self {
            Self::Staging => "staging",
            Self::BackingUp => "backing_up",
            Self::Swapping => "swapping",
            Self::Launching => "launching",
            Self::Verifying => "verifying",
            Self::RollingBack => "rolling_back",
        }
    }

    fn parse(raw: &str) -> Result<Self, UpdaterError> {
        match raw {
            "staging" => Ok(Self::Staging),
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
    /// Live installed target path (`.app`, `.AppImage`, or install directory).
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
    /// Platform target layout.
    pub kind: SwapTargetKind,
    /// Durable swap phase reached before the last sync.
    pub phase: SwapPhase,
    /// Path to `healthy.marker` expected from the swapped binary.
    pub healthy_marker_path: PathBuf,
    /// Creation timestamp (Unix seconds).
    pub created_unix_s: u64,
}

/// Outcome of [`DesktopSwapper::reconcile_on_boot`] or [`DesktopSwapper::swap_and_verify`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SwapReconcileResult {
    /// No pending swap was active (or a pre-rename crash recovered cleanly with intact live target).
    Clean,
    /// New version created `healthy.marker` and backup was cleaned up.
    ConfirmedHealthy {
        /// Confirmed healthy semantic version.
        version: String,
    },
    /// New version exited, failed to launch, or crashed before creating `healthy.marker`; backup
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

/// Atomic desktop bundle swapper with durable phase-aware `pending.json` / `healthy.marker`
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

    /// Writes an explicit [`PendingSwapRecord`] journal (useful for durable phase recovery tests).
    pub fn write_pending(&self, record: &PendingSwapRecord) -> Result<(), UpdaterError> {
        fs::create_dir_all(&self.state_dir)?;
        write_pending_record(&self.pending_path(), record)
    }

    /// Verifies `plan.staged_path`, strips quarantine, ensures permissions, writes a phase-aware
    /// `pending.json` journal, and atomically swaps `target_path` <-> `backup_path` / `staged_path`.
    pub fn perform_swap(&self, plan: &SwapPlan) -> Result<PendingSwapRecord, UpdaterError> {
        fs::create_dir_all(&self.state_dir)?;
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

        // Remove any stale unreferenced backup or healthy marker (safe because no pending journal exists).
        remove_path_if_exists(&plan.backup_path)?;
        remove_path_if_exists(&self.healthy_marker_path())?;

        let mut record = PendingSwapRecord {
            target_path: plan.target_path.clone(),
            backup_path: plan.backup_path.clone(),
            from_version: plan.from_version.clone(),
            to_version: plan.to_version.clone(),
            kind: plan.kind,
            phase: SwapPhase::BackingUp,
            healthy_marker_path: self.healthy_marker_path(),
            created_unix_s: plan.created_unix_s,
        };
        write_pending_record(&self.pending_path(), &record)?;

        // Phase 1: move live target -> backup.
        if let Err(err) = fs::rename(&plan.target_path, &plan.backup_path) {
            // Live target was never moved; clean up the pre-rename journal if target is intact.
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
                    // CRITICAL: Keep pending.json intact on disk in RollingBack phase so the next
                    // boot can still recover the backup!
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

    /// Writes `healthy.marker` and promotes the pending swap by removing the backup & pending file.
    pub fn mark_healthy(&self) -> Result<(), UpdaterError> {
        fs::create_dir_all(&self.state_dir)?;
        write_synced(&self.healthy_marker_path(), b"healthy\n")?;
        let _ = self.reconcile_on_boot()?;
        Ok(())
    }

    /// Reconciles `pending.json` and `healthy.marker` on boot or after launch:
    /// - `Staging`/`BackingUp` with intact live target and no backup: pre-rename crash -> cleans
    ///   journal and returns [`SwapReconcileResult::Clean`].
    /// - `Launching`/`Verifying` with `healthy.marker` present: deletes backup + `pending.json`
    ///   and returns [`SwapReconcileResult::ConfirmedHealthy`].
    /// - Otherwise: persists `RollingBack`, atomically restores `backup_path` -> `target_path`,
    ///   and ONLY deletes `pending.json` AFTER restoration succeeds! If restoration fails,
    ///   preserves `pending.json` on disk and returns `Err`.
    pub fn reconcile_on_boot(&self) -> Result<SwapReconcileResult, UpdaterError> {
        let pending_file = self.pending_path();
        if !pending_file.is_file() {
            return Ok(SwapReconcileResult::Clean);
        }
        let mut record = read_pending_record(&pending_file)?;

        if matches!(record.phase, SwapPhase::Launching | SwapPhase::Verifying)
            && record.healthy_marker_path.is_file()
        {
            remove_path_if_exists(&record.backup_path)?;
            remove_path_if_exists(&pending_file)?;
            return Ok(SwapReconcileResult::ConfirmedHealthy {
                version: record.to_version,
            });
        }

        // Crash between journal creation and first rename (`target -> backup` never happened).
        if matches!(record.phase, SwapPhase::Staging | SwapPhase::BackingUp)
            && !record.backup_path.exists()
            && record.target_path.exists()
        {
            remove_path_if_exists(&pending_file)?;
            return Ok(SwapReconcileResult::Clean);
        }

        // Persist RollingBack phase before touching filesystem targets.
        if record.phase != SwapPhase::RollingBack {
            record.phase = SwapPhase::RollingBack;
            write_pending_record(&pending_file, &record)?;
        }

        // Crash rollback: move broken target aside and atomically restore backup.
        if !record.backup_path.exists() {
            // Preserve pending.json on disk so operators/tools can diagnose missing backup.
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
            // Do NOT delete pending.json when restoration fails!
            return Err(UpdaterError::Io(format!(
                "rollback failed restoring backup `{}` to `{}` (pending.json preserved): {err}",
                record.backup_path.display(),
                record.target_path.display()
            )));
        }

        // Restoration succeeded: safe to clean up crashed copy and pending.json.
        let _ = remove_path_if_exists(&crashed_path);
        remove_path_if_exists(&pending_file)?;

        Ok(SwapReconcileResult::RolledBack {
            restored_version: record.from_version,
            failed_version: record.to_version,
        })
    }

    /// Executes a complete detached swap, transitions the journal to `Verifying`, invokes
    /// `launch_and_wait(&target_path)`, and immediately reconciles health or rolls back to backup
    /// if launching returns `Err`, exits non-zero, or finishes without creating `healthy.marker`.
    ///
    /// Never propagates a launch error without first executing backup restoration!
    pub fn swap_and_verify(
        &self,
        plan: &SwapPlan,
        launch_and_wait: impl FnOnce(&Path) -> Result<i32, UpdaterError>,
    ) -> Result<SwapReconcileResult, UpdaterError> {
        let mut record = self.perform_swap(plan)?;
        record.phase = SwapPhase::Verifying;
        write_pending_record(&self.pending_path(), &record)?;

        match launch_and_wait(&plan.target_path) {
            Ok(0) => self.reconcile_on_boot(),
            Ok(_non_zero) => {
                let _ = remove_path_if_exists(&self.healthy_marker_path());
                self.reconcile_on_boot()
            }
            Err(_launch_err) => {
                // Launch itself failed: ensure healthy.marker is absent and roll back immediately.
                let _ = remove_path_if_exists(&self.healthy_marker_path());
                self.reconcile_on_boot()
            }
        }
    }

    /// Builds a detached Windows PowerShell PID-wait swapper script that waits for `wait_pid`
    /// to exit, moves `target_path` to `backup_path`, and wraps BOTH `Move-Item` (staged ->
    /// target) AND `Start-Process` + health-marker watchdog inside a single recovery `try/catch`
    /// so any swap, launch, crash, or watchdog-timeout failure restores the backup and relaunches
    /// the previous version.
    pub fn build_windows_detached_swap_script(
        &self,
        plan: &SwapPlan,
        wait_pid: u32,
        relaunch_exe: &Path,
    ) -> Result<String, UpdaterError> {
        let target = ps_quote(&plan.target_path.to_string_lossy())?;
        let staged = ps_quote(&plan.staged_path.to_string_lossy())?;
        let backup = ps_quote(&plan.backup_path.to_string_lossy())?;
        let relaunch = ps_quote(&relaunch_exe.to_string_lossy())?;
        let marker = ps_quote(&self.healthy_marker_path().to_string_lossy())?;
        let pending = ps_quote(&self.pending_path().to_string_lossy())?;
        let watchdog_ms = DEFAULT_HEALTH_WATCHDOG_MS;
        Ok(format!(
            "$ErrorActionPreference = 'Stop'; \
             Wait-Process -Id {wait_pid} -ErrorAction SilentlyContinue; \
             if (Test-Path -LiteralPath {marker}) {{ Remove-Item -LiteralPath {marker} -Force }}; \
             if (Test-Path -LiteralPath {backup}) {{ Remove-Item -LiteralPath {backup} -Recurse -Force }}; \
             Move-Item -LiteralPath {target} -Destination {backup} -Force; \
             $proc = $null; \
             try {{ \
               Move-Item -LiteralPath {staged} -Destination {target} -Force; \
               $proc = Start-Process -FilePath {relaunch} -PassThru; \
               $deadline = [DateTime]::UtcNow.AddMilliseconds({watchdog_ms}); \
               $healthy = $false; \
               while ([DateTime]::UtcNow -lt $deadline) {{ \
                 if (Test-Path -LiteralPath {marker}) {{ $healthy = $true; break }}; \
                 if ($proc.HasExited) {{ break }}; \
                 Start-Sleep -Milliseconds 100 \
               }}; \
               if ($healthy -or (Test-Path -LiteralPath {marker})) {{ \
                 if (Test-Path -LiteralPath {backup}) {{ Remove-Item -LiteralPath {backup} -Recurse -Force }}; \
                 if (Test-Path -LiteralPath {pending}) {{ Remove-Item -LiteralPath {pending} -Force }}; \
                 exit 0 \
               }}; \
               throw 'updated process failed health verification' \
             }} catch {{ \
               if ($null -ne $proc -and -not $proc.HasExited) {{ Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue; Wait-Process -Id $proc.Id -ErrorAction SilentlyContinue }}; \
               if (Test-Path -LiteralPath {backup}) {{ \
                 if (Test-Path -LiteralPath {target}) {{ Remove-Item -LiteralPath {target} -Recurse -Force }}; \
                 Move-Item -LiteralPath {backup} -Destination {target} -Force; \
                 if ((Test-Path -LiteralPath {target}) -and -not (Test-Path -LiteralPath {backup})) {{ \
                   if (Test-Path -LiteralPath {pending}) {{ Remove-Item -LiteralPath {pending} -Force }} \
                 }}; \
                 Start-Process -FilePath {relaunch} \
               }} \
             }}"
        ))
    }
}

fn ps_quote(s: &str) -> Result<String, UpdaterError> {
    if s.is_empty() || s.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(UpdaterError::InvalidArg(
            "PowerShell swap path cannot be empty or contain control/NUL/CR/LF characters".into(),
        ));
    }
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for ch in s.chars() {
        match ch {
            '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' => {
                out.push(ch);
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out.push('\'');
    Ok(out)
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

fn write_synced(path: &Path, bytes: &[u8]) -> Result<(), UpdaterError> {
    let mut f = File::create(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

fn write_pending_record(path: &Path, rec: &PendingSwapRecord) -> Result<(), UpdaterError> {
    let mut json = String::with_capacity(320);
    json.push('{');
    json.push_str("\"target_path\":");
    push_string(&mut json, &rec.target_path.to_string_lossy());
    json.push_str(",\"backup_path\":");
    push_string(&mut json, &rec.backup_path.to_string_lossy());
    json.push_str(",\"from_version\":");
    push_string(&mut json, &rec.from_version);
    json.push_str(",\"to_version\":");
    push_string(&mut json, &rec.to_version);
    json.push_str(",\"kind\":");
    push_string(&mut json, rec.kind.as_str());
    json.push_str(",\"phase\":");
    push_string(&mut json, rec.phase.as_str());
    json.push_str(",\"healthy_marker_path\":");
    push_string(&mut json, &rec.healthy_marker_path.to_string_lossy());
    let _ = write!(json, ",\"created_unix_s\":{}}}", rec.created_unix_s);

    let tmp = path.with_extension("json.tmp");
    write_synced(&tmp, json.as_bytes())?;
    fs::rename(&tmp, path)?;
    Ok(())
}

fn read_pending_record(path: &Path) -> Result<PendingSwapRecord, UpdaterError> {
    let raw = fs::read(path)?;
    if raw.len() > MAX_STATE_FILE_BYTES as usize {
        return Err(UpdaterError::PayloadTooLarge {
            actual: raw.len() as u64,
            max: u64::from(MAX_STATE_FILE_BYTES),
        });
    }
    let limits = JsonLimits {
        max_depth: 8,
        max_bytes: MAX_STATE_FILE_BYTES as usize,
        max_members: 128,
    };
    let mut s = JsonScanner::from_bytes(&raw, limits)?;
    s.begin_object()?;

    let mut target_path = None;
    let mut backup_path = None;
    let mut from_version = None;
    let mut to_version = None;
    let mut kind = None;
    let mut phase = None;
    let mut healthy_marker_path = None;
    let mut created_unix_s = 0u64;

    while let Some(key) = s.next_key()? {
        match &*key {
            "target_path" => target_path = Some(PathBuf::from(s.parse_str()?.into_owned())),
            "backup_path" => backup_path = Some(PathBuf::from(s.parse_str()?.into_owned())),
            "from_version" => from_version = Some(s.parse_str()?.into_owned()),
            "to_version" => to_version = Some(s.parse_str()?.into_owned()),
            "kind" => kind = Some(SwapTargetKind::parse(&s.parse_str()?)?),
            "phase" => phase = Some(SwapPhase::parse(&s.parse_str()?)?),
            "healthy_marker_path" => {
                healthy_marker_path = Some(PathBuf::from(s.parse_str()?.into_owned()));
            }
            "created_unix_s" => created_unix_s = s.parse_u64()?,
            _ => s.skip_value()?,
        }
    }
    s.finish()?;

    Ok(PendingSwapRecord {
        target_path: target_path
            .ok_or_else(|| UpdaterError::InvalidArg("pending.json missing `target_path`".into()))?,
        backup_path: backup_path
            .ok_or_else(|| UpdaterError::InvalidArg("pending.json missing `backup_path`".into()))?,
        from_version: from_version
            .ok_or_else(|| UpdaterError::InvalidArg("pending.json missing `from_version`".into()))?,
        to_version: to_version
            .ok_or_else(|| UpdaterError::InvalidArg("pending.json missing `to_version`".into()))?,
        kind: kind
            .ok_or_else(|| UpdaterError::InvalidArg("pending.json missing `kind`".into()))?,
        phase: phase.unwrap_or(SwapPhase::Swapping),
        healthy_marker_path: healthy_marker_path.ok_or_else(|| {
            UpdaterError::InvalidArg("pending.json missing `healthy_marker_path`".into())
        })?,
        created_unix_s,
    })
}
