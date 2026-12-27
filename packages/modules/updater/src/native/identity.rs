//! Immutable process-start identity ([`ProcessBootIdentity`]), AppImage mount-verified digest
//! resolution, cross-platform process liveness checks, and per-process idempotent boot
//! reconciliation caching.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::{UPDATER_CONFIG_FILENAME, UPDATER_CONFIG_PATH_ENV, UpdaterRuntimeConfig};
use crate::crypto::{normalize_hex_lower, sha256_hex_file};
use crate::native::swap::{PendingSwapRecord, SwapReconcileResult, SwapTargetKind};

/// Environment variable set when launching a swapped replacement process carrying `swap_generation`.
pub const ENV_SWAP_GENERATION: &str = "NV_UPDATER_SWAP_GENERATION";

/// Environment variable set when launching a swapped replacement process carrying `launcher_pid`.
pub const ENV_REPLACED_FROM_PID: &str = "NV_UPDATER_REPLACED_FROM_PID";

/// Immutable process-start identity captured once per process via [`process_boot_identity`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessBootIdentity {
    /// OS process identifier of the running process.
    pub pid: u32,
    /// Per-process monotonic/entropy boot nonce captured once at startup.
    pub boot_nonce: u64,
    /// Path to `std::env::current_exe()` captured at startup.
    pub current_exe: Option<PathBuf>,
    /// Lowercase SHA-256 hex digest of `current_exe` captured at startup.
    pub current_exe_sha256: Option<String>,
    /// Outer `.AppImage` archive path from `$APPIMAGE` when present.
    pub appimage_path: Option<PathBuf>,
    /// Mounted AppImage directory from `$APPDIR` when present.
    pub appdir_path: Option<PathBuf>,
    /// Verified lowercase SHA-256 hex digest of the outer `$APPIMAGE` file when `current_exe` is
    /// genuinely running inside that AppImage.
    pub running_appimage_sha256: Option<String>,
    /// Lowercase SHA-256 hex digest of the running installation's `nv_updater_config.json`, if found.
    pub config_sha256: Option<String>,
    /// Native semantic version declared in the running installation's config, if found.
    pub native_version: Option<String>,
    /// Native release sequence declared in the running installation's config, if found.
    pub native_sequence: Option<u64>,
    /// Explicit swap generation passed via `NV_UPDATER_SWAP_GENERATION`, if present.
    pub launch_swap_generation: Option<u64>,
    /// Explicit launcher PID passed via `NV_UPDATER_REPLACED_FROM_PID`, if present.
    pub replaced_from_pid: Option<u32>,
}

impl ProcessBootIdentity {
    /// Captures a fresh snapshot of the current OS process's start identity.
    #[must_use]
    pub fn capture_current() -> Self {
        let pid = std::process::id();
        let boot_nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64)
            ^ (u64::from(pid) << 32);
        let current_exe = std::env::current_exe().ok();
        let current_exe_sha256 = current_exe
            .as_deref()
            .filter(|p| p.is_file())
            .and_then(|p| sha256_hex_file(p).ok());
        let appimage_path = std::env::var_os("APPIMAGE")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        let appdir_path = std::env::var_os("APPDIR")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        let running_appimage_sha256 = compute_running_appimage_sha256(
            current_exe.as_deref(),
            appimage_path.as_deref(),
            appdir_path.as_deref(),
        );
        let config_path =
            discover_running_config_path(current_exe.as_deref(), appdir_path.as_deref());
        let config_sha256 = config_path
            .as_deref()
            .filter(|p| p.is_file())
            .and_then(|p| sha256_hex_file(p).ok());
        let parsed_cfg = config_path
            .as_deref()
            .and_then(|p| UpdaterRuntimeConfig::from_file(p).ok());
        let native_version = parsed_cfg.as_ref().map(|c| c.native_version.clone());
        let native_sequence = parsed_cfg.as_ref().map(|c| c.native_sequence);
        let launch_swap_generation = std::env::var(ENV_SWAP_GENERATION)
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok());
        let replaced_from_pid = std::env::var(ENV_REPLACED_FROM_PID)
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok());
        Self {
            pid,
            boot_nonce,
            current_exe,
            current_exe_sha256,
            appimage_path,
            appdir_path,
            running_appimage_sha256,
            config_sha256,
            native_version,
            native_sequence,
            launch_swap_generation,
            replaced_from_pid,
        }
    }

    /// Constructs a deterministic synthetic [`ProcessBootIdentity`] for tests exercising
    /// replacement verification across identical shells, AppImages, and distinct PIDs.
    #[must_use]
    pub fn for_executable(
        pid: u32,
        exe_path: Option<&Path>,
        appimage_path: Option<&Path>,
        appdir_path: Option<&Path>,
        config_path: Option<&Path>,
    ) -> Self {
        let current_exe = exe_path.map(Path::to_path_buf);
        let current_exe_sha256 = exe_path
            .filter(|p| p.is_file())
            .and_then(|p| sha256_hex_file(p).ok());
        let running_appimage_sha256 =
            compute_running_appimage_sha256(exe_path, appimage_path, appdir_path);
        let config_sha256 = config_path
            .filter(|p| p.is_file())
            .and_then(|p| sha256_hex_file(p).ok());
        let parsed_cfg = config_path.and_then(|p| UpdaterRuntimeConfig::from_file(p).ok());
        Self {
            pid,
            boot_nonce: u64::from(pid),
            current_exe,
            current_exe_sha256,
            appimage_path: appimage_path.map(Path::to_path_buf),
            appdir_path: appdir_path.map(Path::to_path_buf),
            running_appimage_sha256,
            config_sha256,
            native_version: parsed_cfg.as_ref().map(|c| c.native_version.clone()),
            native_sequence: parsed_cfg.as_ref().map(|c| c.native_sequence),
            launch_swap_generation: None,
            replaced_from_pid: None,
        }
    }
}

/// Returns the immutable process-start [`ProcessBootIdentity`] captured once for this process.
#[must_use]
pub fn process_boot_identity() -> &'static ProcessBootIdentity {
    static BOOT_ID: OnceLock<ProcessBootIdentity> = OnceLock::new();
    BOOT_ID.get_or_init(ProcessBootIdentity::capture_current)
}

/// Computes the outer `.AppImage` SHA-256 digest when `appimage_path` is an existing regular file
/// and `current_exe` is verified to be running from that mounted AppImage:
/// - When `appdir_path` is provided: verifies canonical `current_exe` resides inside canonical
///   `appdir_path` (matching real `AppRun` execution of `usr/bin/<bin>` inside `$APPDIR`).
/// - When `appdir_path` is absent: verifies canonical `current_exe` equals canonical
///   `appimage_path` (direct execution).
#[must_use]
pub fn compute_running_appimage_sha256(
    current_exe: Option<&Path>,
    appimage_path: Option<&Path>,
    appdir_path: Option<&Path>,
) -> Option<String> {
    let ai = appimage_path?;
    if !ai.is_file() {
        return None;
    }
    if let Some(appdir) = appdir_path {
        let exe = current_exe?;
        let canon_dir = fs::canonicalize(appdir).ok()?;
        let canon_exe = fs::canonicalize(exe).ok()?;
        if !canon_exe.starts_with(&canon_dir) {
            return None;
        }
        return sha256_hex_file(ai).ok();
    }
    if let Some(exe) = current_exe {
        let canon_ai = fs::canonicalize(ai).unwrap_or_else(|_| ai.to_path_buf());
        let canon_exe = fs::canonicalize(exe).unwrap_or_else(|_| exe.to_path_buf());
        if canon_exe != canon_ai {
            return None;
        }
    }
    sha256_hex_file(ai).ok()
}

/// Computes the SHA-256 hex digest of `nv_updater_config.json` inside `staged_path`, if present.
#[must_use]
pub fn compute_staged_config_sha256(staged_path: &Path, kind: SwapTargetKind) -> Option<String> {
    let candidate = match kind {
        SwapTargetKind::MacOsAppBundle => staged_path
            .join("Contents")
            .join("Resources")
            .join(UPDATER_CONFIG_FILENAME),
        SwapTargetKind::LinuxInstallDir | SwapTargetKind::WindowsStagedDir => {
            staged_path.join(UPDATER_CONFIG_FILENAME)
        }
        SwapTargetKind::LinuxAppImage
        | SwapTargetKind::LinuxAppImageOrBinary
        | SwapTargetKind::SingleBinary => return None,
    };
    candidate.is_file().then(|| sha256_hex_file(&candidate).ok()).flatten()
}

/// Evaluates whether `identity` represents a valid replacement process for `record`.
#[must_use]
pub fn matches_replacement_identity(
    record: &PendingSwapRecord,
    identity: &ProcessBootIdentity,
) -> bool {
    // 1. The old launcher process NEVER binds or confirms its own pending swap, even when shell
    //    executable bytes are identical across releases.
    if record.launcher_pid.is_some_and(|lpid| lpid != 0 && lpid == identity.pid) {
        return false;
    }
    // 2. If a launch swap generation token was explicitly supplied in env, it must match.
    if let Some(env_gen) = identity.launch_swap_generation
        && env_gen != record.swap_generation
    {
        return false;
    }
    // 3. Verify AppImage vs installed executable binary digest.
    if matches!(
        record.kind,
        SwapTargetKind::LinuxAppImage | SwapTargetKind::LinuxAppImageOrBinary
    ) {
        if let Some(expected_ai) = record
            .expected_appimage_sha256
            .as_deref()
            .or(record.expected_exe_sha256.as_deref())
        {
            if let Some(ref ai_path) = identity.appimage_path
                && record.target_path.exists()
            {
                let canon_ai = fs::canonicalize(ai_path).unwrap_or_else(|_| ai_path.clone());
                let canon_target =
                    fs::canonicalize(&record.target_path).unwrap_or_else(|_| record.target_path.clone());
                if canon_ai != canon_target {
                    return false;
                }
            }
            let actual = identity
                .running_appimage_sha256
                .as_deref()
                .or(identity.current_exe_sha256.as_deref());
            let expected_norm = normalize_hex_lower(expected_ai);
            if actual != Some(expected_norm.as_str()) {
                return false;
            }
        }
    } else if let Some(ref expected_exe) = record.expected_exe_sha256 {
        let expected_norm = normalize_hex_lower(expected_exe);
        if identity.current_exe_sha256.as_deref() != Some(expected_norm.as_str()) {
            return false;
        }
    }
    // 4. Bind identical-shell releases to config digest + version/sequence when available.
    if let Some(ref expected_cfg) = record.expected_config_sha256
        && let Some(ref actual_cfg) = identity.config_sha256
        && normalize_hex_lower(expected_cfg) != normalize_hex_lower(actual_cfg)
    {
        return false;
    }
    if let Some(ref running_ver) = identity.native_version
        && !running_ver.is_empty()
        && running_ver != &record.to_version
    {
        return false;
    }
    if record.to_sequence > 0
        && let Some(running_seq) = identity.native_sequence
        && running_seq > 0
        && running_seq != record.to_sequence
    {
        return false;
    }
    true
}

/// Returns `true` when OS process `pid` is currently alive.
#[must_use]
pub fn is_process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        unsafe extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        let Ok(raw_pid) = i32::try_from(pid) else {
            return false;
        };
        // SAFETY: `kill(pid, 0)` performs a pure existence check without delivering a signal.
        let rc = unsafe { kill(raw_pid, 0) };
        if rc == 0 {
            return true;
        }
        // EPERM (1 on macOS/Linux) means the process exists even though we cannot signal it.
        std::io::Error::last_os_error().raw_os_error() == Some(1)
    }
    #[cfg(windows)]
    {
        use core::ffi::c_void;
        const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
        const STILL_ACTIVE: u32 = 259;
        unsafe extern "system" {
            fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
            fn GetExitCodeProcess(handle: *mut c_void, exit_code: *mut u32) -> i32;
            fn CloseHandle(handle: *mut c_void) -> i32;
        }
        // SAFETY: Standard Win32 query handle opened and closed within this scope.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return false;
        }
        let mut code: u32 = 0;
        // SAFETY: `handle` is non-null and `code` is a valid writable `u32`.
        let ok = unsafe { GetExitCodeProcess(handle, &mut code) } != 0;
        // SAFETY: `handle` is a valid Win32 handle returned by `OpenProcess`.
        unsafe {
            let _ = CloseHandle(handle);
        }
        ok && code == STILL_ACTIVE
    }
    #[cfg(not(any(unix, windows)))]
    {
        false
    }
}

fn discover_running_config_path(
    current_exe: Option<&Path>,
    appdir_path: Option<&Path>,
) -> Option<PathBuf> {
    if let Ok(env_path) = std::env::var(UPDATER_CONFIG_PATH_ENV) {
        let trimmed = env_path.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    if let Some(appdir) = appdir_path {
        let candidate = appdir.join(UPDATER_CONFIG_FILENAME);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let exe = current_exe?;
    if let Some(parent) = exe.parent() {
        let candidate = parent.join(UPDATER_CONFIG_FILENAME);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    crate::native::origin::find_macos_bundle_contents(exe)
        .map(|c| c.join("Resources").join(UPDATER_CONFIG_FILENAME))
        .filter(|p| p.is_file())
}

fn reconcile_outcome_cache() -> &'static Mutex<HashMap<(PathBuf, u64), SwapReconcileResult>> {
    static CACHE: OnceLock<Mutex<HashMap<(PathBuf, u64), SwapReconcileResult>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn canonical_key(state_dir: &Path) -> PathBuf {
    fs::canonicalize(state_dir).unwrap_or_else(|_| state_dir.to_path_buf())
}

/// Returns a cached idempotent boot reconciliation outcome for `(state_dir, generation)` in this
/// process, if already reconciled.
#[must_use]
pub fn cached_reconcile_outcome(state_dir: &Path, generation: u64) -> Option<SwapReconcileResult> {
    reconcile_outcome_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&(canonical_key(state_dir), generation))
        .cloned()
}

/// Records an idempotent boot reconciliation outcome for `(state_dir, generation)` in this process.
pub fn record_reconcile_outcome(
    state_dir: &Path,
    generation: u64,
    outcome: SwapReconcileResult,
) {
    reconcile_outcome_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert((canonical_key(state_dir), generation), outcome);
}

/// Clears cached boot reconciliation outcomes for `state_dir`.
pub fn clear_reconcile_outcomes_for_dir(state_dir: &Path) {
    let key = canonical_key(state_dir);
    reconcile_outcome_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|(dir, _), _| dir != &key);
}

/// Clears all cached boot reconciliation outcomes in this process (intended for tests).
pub fn clear_all_reconcile_outcomes() {
    reconcile_outcome_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
}
