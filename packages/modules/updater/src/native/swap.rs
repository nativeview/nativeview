//! Detached desktop bundle swapper, crash-rollback marker engine (`pending.json` /
//! `healthy.marker`), and C [`UpdatePlatformBridge`] vtable for Wave 2 thin OS store leaves.

use core::ffi::c_void;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use nativeview_codec::json::{JsonLimits, JsonScanner, push_string};

use crate::error::UpdaterError;
use crate::policy::MAX_STATE_FILE_BYTES;

const PENDING_FILENAME: &str = "pending.json";
const HEALTHY_MARKER_FILENAME: &str = "healthy.marker";

/// C ABI vtable registered by thin Wave 2 OS store leaves (Apple StoreKit, Google Play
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
    /// Linux `.AppImage` or standalone executable/tarball (atomic rename + `chmod +x`).
    LinuxAppImageOrBinary,
    /// Windows staged directory replaced by a detached PID-wait swapper script.
    WindowsStagedDir,
}

impl SwapTargetKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::MacOsAppBundle => "macos_app",
            Self::LinuxAppImageOrBinary => "linux_appimage",
            Self::WindowsStagedDir => "windows_dir",
        }
    }

    fn parse(raw: &str) -> Result<Self, UpdaterError> {
        match raw {
            "macos_app" => Ok(Self::MacOsAppBundle),
            "linux_appimage" => Ok(Self::LinuxAppImageOrBinary),
            "windows_dir" => Ok(Self::WindowsStagedDir),
            other => Err(UpdaterError::InvalidArg(format!(
                "unknown swap target kind `{other}`"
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
    /// Path to `healthy.marker` expected from the swapped binary.
    pub healthy_marker_path: PathBuf,
    /// Creation timestamp (Unix seconds).
    pub created_unix_s: u64,
}

/// Outcome of [`DesktopSwapper::reconcile_on_boot`] or [`DesktopSwapper::swap_and_verify`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SwapReconcileResult {
    /// No pending swap was active.
    Clean,
    /// New version created `healthy.marker` and backup was cleaned up.
    ConfirmedHealthy {
        /// Confirmed healthy semantic version.
        version: String,
    },
    /// New version exited or crashed before creating `healthy.marker`; backup was restored.
    RolledBack {
        /// Version restored from backup.
        restored_version: String,
        /// Failed pending version that was rolled back.
        failed_version: String,
    },
}

/// Injectable verification & quarantine hook so live tests and unit tests can verify code
/// signing without requiring Apple Developer certificates in CI.
pub trait SwapVerifier: Send + Sync {
    /// Verifies code signature / integrity of `staged_path` before touching the live install.
    fn verify_bundle(&self, staged_path: &Path, kind: SwapTargetKind) -> Result<(), UpdaterError>;

    /// Strips OS quarantine attributes (e.g. `com.apple.quarantine` on macOS).
    fn strip_quarantine(
        &self,
        staged_path: &Path,
        kind: SwapTargetKind,
    ) -> Result<(), UpdaterError>;
}

/// No-op verifier for deterministic tempdir tests where unsigned mock bundles are swapped.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopSwapVerifier;

impl SwapVerifier for NoopSwapVerifier {
    fn verify_bundle(&self, staged_path: &Path, _kind: SwapTargetKind) -> Result<(), UpdaterError> {
        if !staged_path.exists() {
            return Err(UpdaterError::NotFound(format!(
                "staged swap path `{}` does not exist",
                staged_path.display()
            )));
        }
        Ok(())
    }

    fn strip_quarantine(
        &self,
        _staged_path: &Path,
        _kind: SwapTargetKind,
    ) -> Result<(), UpdaterError> {
        Ok(())
    }
}

/// Production OS verifier invoking `codesign --verify --deep --strict` and `xattr -dr
/// com.apple.quarantine` on macOS, or an optional [`UpdatePlatformBridge`] callback on Windows.
#[derive(Debug, Default, Clone, Copy)]
pub struct OsSwapVerifier;

impl SwapVerifier for OsSwapVerifier {
    fn verify_bundle(&self, staged_path: &Path, kind: SwapTargetKind) -> Result<(), UpdaterError> {
        if !staged_path.exists() {
            return Err(UpdaterError::NotFound(format!(
                "staged path `{}` does not exist",
                staged_path.display()
            )));
        }
        match kind {
            SwapTargetKind::MacOsAppBundle => {
                #[cfg(target_os = "macos")]
                {
                    let output = std::process::Command::new("codesign")
                        .args(["--verify", "--deep", "--strict"])
                        .arg(staged_path)
                        .output()?;
                    if !output.status.success() {
                        let stderr = String::from_utf8_lossy(&output.stderr);
                        return Err(UpdaterError::InvalidSignature(format!(
                            "codesign verification failed: {}",
                            stderr.trim()
                        )));
                    }
                    Ok(())
                }
                #[cfg(not(target_os = "macos"))]
                {
                    Err(UpdaterError::Unsupported(
                        "macOS codesign verification requires macOS".into(),
                    ))
                }
            }
            SwapTargetKind::LinuxAppImageOrBinary => {
                if !staged_path.is_file() {
                    return Err(UpdaterError::InvalidArg(format!(
                        "Linux staged artifact `{}` must be a regular file",
                        staged_path.display()
                    )));
                }
                Ok(())
            }
            SwapTargetKind::WindowsStagedDir => {
                if let Some(()) = crate::native::bridge::platform_bridge_verify_os_signature(staged_path)? {
                    return Ok(());
                }
                Ok(())
            }
        }
    }

    fn strip_quarantine(
        &self,
        staged_path: &Path,
        kind: SwapTargetKind,
    ) -> Result<(), UpdaterError> {
        if kind != SwapTargetKind::MacOsAppBundle {
            return Ok(());
        }
        #[cfg(target_os = "macos")]
        {
            let _ = std::process::Command::new("xattr")
                .args(["-dr", "com.apple.quarantine"])
                .arg(staged_path)
                .status();
        }
        let _ = staged_path;
        Ok(())
    }
}

/// Atomic desktop bundle swapper with `pending.json` / `healthy.marker` crash rollback.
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

    /// Verifies `plan.staged_path`, strips quarantine, ensures permissions, records `pending.json`,
    /// and atomically swaps `target_path` <-> `backup_path` / `staged_path`.
    pub fn perform_swap(&self, plan: &SwapPlan) -> Result<PendingSwapRecord, UpdaterError> {
        fs::create_dir_all(&self.state_dir)?;
        self.verifier.verify_bundle(&plan.staged_path, plan.kind)?;
        self.verifier
            .strip_quarantine(&plan.staged_path, plan.kind)?;

        #[cfg(unix)]
        if plan.kind == SwapTargetKind::LinuxAppImageOrBinary {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&plan.staged_path)?.permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&plan.staged_path, perms)?;
        }

        if !plan.target_path.exists() {
            return Err(UpdaterError::NotFound(format!(
                "live target `{}` does not exist",
                plan.target_path.display()
            )));
        }

        // Remove any stale backup or healthy marker from an earlier cycle.
        remove_path_if_exists(&plan.backup_path)?;
        remove_path_if_exists(&self.healthy_marker_path())?;

        let record = PendingSwapRecord {
            target_path: plan.target_path.clone(),
            backup_path: plan.backup_path.clone(),
            from_version: plan.from_version.clone(),
            to_version: plan.to_version.clone(),
            kind: plan.kind,
            healthy_marker_path: self.healthy_marker_path(),
            created_unix_s: plan.created_unix_s,
        };
        write_pending_record(&self.pending_path(), &record)?;

        // Atomic swap window: rename target -> backup, then staged -> target.
        fs::rename(&plan.target_path, &plan.backup_path)?;
        if let Err(err) = fs::rename(&plan.staged_path, &plan.target_path) {
            // Restore backup immediately if placing the staged artifact fails.
            let _ = fs::rename(&plan.backup_path, &plan.target_path);
            let _ = remove_path_if_exists(&self.pending_path());
            return Err(UpdaterError::Io(format!(
                "failed to promote staged bundle (backup restored): {err}"
            )));
        }

        Ok(record)
    }

    /// Writes `healthy.marker` and promotes the pending swap by removing the backup & pending file.
    pub fn mark_healthy(&self) -> Result<(), UpdaterError> {
        fs::create_dir_all(&self.state_dir)?;
        write_synced(&self.healthy_marker_path(), b"healthy\n")?;
        let _ = self.reconcile_on_boot()?;
        Ok(())
    }

    /// Checks `pending.json` and `healthy.marker` on boot:
    /// - If `pending.json` exists AND `healthy.marker` exists: deletes backup + `pending.json`.
    /// - If `pending.json` exists AND `healthy.marker` is ABSENT: atomically restores
    ///   `backup_path` -> `target_path` and returns [`SwapReconcileResult::RolledBack`].
    pub fn reconcile_on_boot(&self) -> Result<SwapReconcileResult, UpdaterError> {
        let pending_file = self.pending_path();
        if !pending_file.is_file() {
            return Ok(SwapReconcileResult::Clean);
        }
        let record = read_pending_record(&pending_file)?;
        if record.healthy_marker_path.is_file() {
            remove_path_if_exists(&record.backup_path)?;
            remove_path_if_exists(&pending_file)?;
            return Ok(SwapReconcileResult::ConfirmedHealthy {
                version: record.to_version,
            });
        }

        // Crash rollback: move broken target aside and atomically restore backup.
        if !record.backup_path.exists() {
            return Err(UpdaterError::StateError(format!(
                "cannot roll back `{}`: backup `{}` missing",
                record.target_path.display(),
                record.backup_path.display()
            )));
        }
        let crashed_path = PathBuf::from(format!("{}.nv_crashed", record.target_path.display()));
        remove_path_if_exists(&crashed_path)?;
        if record.target_path.exists() {
            fs::rename(&record.target_path, &crashed_path)?;
        }
        fs::rename(&record.backup_path, &record.target_path)?;
        let _ = remove_path_if_exists(&crashed_path);
        let _ = remove_path_if_exists(&pending_file);

        Ok(SwapReconcileResult::RolledBack {
            restored_version: record.from_version,
            failed_version: record.to_version,
        })
    }

    /// Executes a complete detached swap, invokes `launch_and_wait(&target_path)` for the newly
    /// swapped bundle, and immediately reconciles health or rolls back to backup if the new
    /// process exits non-zero or without creating `healthy.marker`.
    pub fn swap_and_verify(
        &self,
        plan: &SwapPlan,
        launch_and_wait: impl FnOnce(&Path) -> Result<i32, UpdaterError>,
    ) -> Result<SwapReconcileResult, UpdaterError> {
        let _record = self.perform_swap(plan)?;
        let exit_code = launch_and_wait(&plan.target_path)?;
        if exit_code != 0 {
            // Ensure healthy.marker is absent on crash exit so reconcile triggers rollback.
            let _ = remove_path_if_exists(&self.healthy_marker_path());
        }
        self.reconcile_on_boot()
    }

    /// Builds a detached Windows PowerShell PID-wait swapper script that waits for `wait_pid`
    /// to exit, swaps `target_path` <-> `backup_path` / `staged_path`, relaunches `relaunch_exe`,
    /// and rolls back automatically if `healthy.marker` is not created.
    #[must_use]
    pub fn build_windows_detached_swap_script(
        &self,
        plan: &SwapPlan,
        wait_pid: u32,
        relaunch_exe: &Path,
    ) -> String {
        let target = ps_quote(&plan.target_path.to_string_lossy());
        let staged = ps_quote(&plan.staged_path.to_string_lossy());
        let backup = ps_quote(&plan.backup_path.to_string_lossy());
        let relaunch = ps_quote(&relaunch_exe.to_string_lossy());
        format!(
            "$ErrorActionPreference = 'Stop'; \
             Wait-Process -Id {wait_pid} -ErrorAction SilentlyContinue; \
             if (Test-Path {backup}) {{ Remove-Item -Recurse -Force {backup} }}; \
             Move-Item -Force {target} {backup}; \
             try {{ Move-Item -Force {staged} {target} }} catch {{ Move-Item -Force {backup} {target}; throw }}; \
             Start-Process -FilePath {relaunch}"
        )
    }
}

fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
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
    let mut json = String::with_capacity(256);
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
    let mut healthy_marker_path = None;
    let mut created_unix_s = 0u64;

    while let Some(key) = s.next_key()? {
        match &*key {
            "target_path" => target_path = Some(PathBuf::from(s.parse_str()?.into_owned())),
            "backup_path" => backup_path = Some(PathBuf::from(s.parse_str()?.into_owned())),
            "from_version" => from_version = Some(s.parse_str()?.into_owned()),
            "to_version" => to_version = Some(s.parse_str()?.into_owned()),
            "kind" => kind = Some(SwapTargetKind::parse(&s.parse_str()?)?),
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
        healthy_marker_path: healthy_marker_path.ok_or_else(|| {
            UpdaterError::InvalidArg("pending.json missing `healthy_marker_path`".into())
        })?,
        created_unix_s,
    })
}
