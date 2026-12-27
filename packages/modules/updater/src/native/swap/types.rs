//! Core desktop swap journal types (`UpdatePlatformBridge`, `SwapTargetKind`, `SwapPhase`,
//! `SwapPlan`, `PendingSwapRecord`, `SwapReconcileResult`).

use core::ffi::c_void;
use std::path::PathBuf;

use crate::error::UpdaterError;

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

/// Platform target bundle layout swapped by [`DesktopSwapper`](super::DesktopSwapper).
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

/// Durable journal phase persisted inside `pending.json` for crash recovery across every rename,
/// detached handoff, launch, and confirmation boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwapPhase {
    /// Preparing staged bundle prior to moving the live target.
    Staging,
    /// Staged prior to detached swapper launch.
    Staged,
    /// Handed off to a live detached swapper helper (`helper_pid` waiting for `launcher_pid`).
    HandedOff,
    /// About to rename live `target_path` to `backup_path`.
    BackingUp,
    /// `target_path` was moved to `backup_path`; promoting `staged_path` to `target_path`.
    Swapping,
    /// Swap completed on disk; about to launch the updated binary.
    Launching,
    /// Updated binary launched; awaiting `healthy.marker`.
    Verifying,
    /// Health verified; durably promoting `pending.archive` and persisting `native_state.json`
    /// before retiring backup and `pending.json` (replayable on crash).
    Confirming,
    /// Rollback is actively restoring `backup_path` back to `target_path`.
    RollingBack,
}

impl SwapPhase {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Staging => "staging",
            Self::Staged => "staged",
            Self::HandedOff => "handed_off",
            Self::BackingUp => "backing_up",
            Self::Swapping => "swapping",
            Self::Launching => "launching",
            Self::Verifying => "verifying",
            Self::Confirming => "confirming",
            Self::RollingBack => "rolling_back",
        }
    }

    pub(crate) fn parse(raw: &str) -> Result<Self, UpdaterError> {
        match raw {
            "staging" => Ok(Self::Staging),
            "staged" => Ok(Self::Staged),
            "handed_off" => Ok(Self::HandedOff),
            "backing_up" => Ok(Self::BackingUp),
            "swapping" => Ok(Self::Swapping),
            "launching" => Ok(Self::Launching),
            "verifying" => Ok(Self::Verifying),
            "confirming" => Ok(Self::Confirming),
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
    /// Optional SHA-256 hex digest of the pending native target archive/artifact.
    pub to_sha256: Option<String>,
    /// Optional SHA-256 hex digest of the installed executable entrypoint inside `staged_path`.
    pub expected_exe_sha256: Option<String>,
    /// Optional SHA-256 hex digest of the outer `.AppImage` file for `LinuxAppImage` targets.
    pub expected_appimage_sha256: Option<String>,
    /// Optional SHA-256 hex digest of the replacement release's `nv_updater_config.json`.
    pub expected_config_sha256: Option<String>,
    /// PID of the process that initiated the swap (refused from confirming its own swap).
    pub launcher_pid: Option<u32>,
    /// PID of an active detached swap helper process (e.g. Windows PowerShell) during `HandedOff`.
    pub helper_pid: Option<u32>,
    /// Original executable entrypoint launched if detached rollback restores the backup.
    pub old_entrypoint: Option<PathBuf>,
    /// Replacement executable entrypoint launched after detached promotion succeeds.
    pub new_entrypoint: Option<PathBuf>,
    /// Optional staged release archive path preserved for confirmation replay.
    pub archive_path: Option<PathBuf>,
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

/// Outcome of [`DesktopSwapper::reconcile_on_boot`](super::DesktopSwapper::reconcile_on_boot) or
/// [`DesktopSwapper::swap_and_verify`](super::DesktopSwapper::swap_and_verify).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SwapReconcileResult {
    /// No pending swap was active (or a pre-rename crash recovered cleanly with intact live target).
    Clean,
    /// A pending swap exists, but the calling process is not the booted replacement (e.g. old
    /// `launcher_pid`, active detached helper, or digest/release mismatch).
    NotReplacementProcess,
    /// Replacement booted within `max_boot_attempts` and is now bound to `generation`, awaiting
    /// explicit `confirm_health` from THIS process (backup intentionally preserved).
    AwaitingHealth {
        /// Reconciled `swap_generation` bound to the current process.
        generation: u64,
    },
    /// New version confirmed healthy and backup + journal were retired.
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
    /// On Windows, the broken replacement executable is locked on disk by this process; a
    /// detached PID-wait rollback script has been spawned to restore `backup_path` to
    /// `target_path` and relaunch the previous executable once this process exits.
    RollbackDeferred {
        /// Version that will be restored from backup once this process exits.
        restored_version: String,
        /// Failed pending version being rolled back.
        failed_version: String,
    },
}
