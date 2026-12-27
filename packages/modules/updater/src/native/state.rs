//! Persistent native update state (`native_state.json`), `pending.json` JSON codec,
//! process-bound `ACTIVE_NATIVE_SWAP_GENERATION` registry, native archive metadata helpers,
//! and app-owned install-root validation.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use nativeview_codec::json::{JsonLimits, JsonScanner, JsonValueKind, push_string};

use crate::error::UpdaterError;
use crate::native::identity::{clear_all_reconcile_outcomes, clear_reconcile_outcomes_for_dir};
pub use crate::native::install_root::{
    INSTALL_ROOT_MARKER_FILENAME, INSTALL_ROOT_SCHEMA_VERSION, INSTALL_ROOT_TARGET_LINUX_DIR,
    INSTALL_ROOT_TARGET_WINDOWS_DIR, InstallRootDescriptor, InstallRootTargetKind,
    is_shared_or_system_dir, is_verified_app_owned_install_root, load_install_root_descriptor,
    resolve_install_root_entrypoint, validate_app_owned_install_root,
};
use crate::native::swap::{PendingSwapRecord, SwapPhase, SwapTargetKind};
use crate::policy::MAX_STATE_FILE_BYTES;

/// Default maximum boot attempts allowed for a newly swapped native binary before automatic
/// rollback restores the backup.
pub const DEFAULT_NATIVE_MAX_BOOT_ATTEMPTS: u32 = 2;

/// Filename of the independent confirmed native release identity record (`<data_dir>/native_state.json`).
pub const NATIVE_STATE_FILENAME: &str = "native_state.json";

/// Subdirectory holding the preserved release archive used as the `.nvdelta` base.
pub const NATIVE_BASE_SUBDIR: &str = "native_base";

/// Preserved confirmed release archive path inside [`NATIVE_BASE_SUBDIR`].
pub const INSTALLED_ARCHIVE_FILENAME: &str = "installed.archive";

/// Pending release archive path inside [`NATIVE_BASE_SUBDIR`] awaiting native health confirmation.
pub const PENDING_ARCHIVE_FILENAME: &str = "pending.archive";

/// Cross-process swap lock filename inside `<data_dir>/swap/`.
pub const SWAP_LOCK_FILENAME: &str = "swap.lock";
const SWAP_GEN_FILENAME: &str = "swap_gen.txt";

/// Cross-process advisory lock on `<state_dir>/swap.lock` serializing swap journal updates,
/// monotonic `swap_gen.txt` increments, boot reconciliation, and health confirmation.
pub struct SwapFileLock {
    file: File,
}

impl SwapFileLock {
    /// Acquires an exclusive cross-process lock on `<state_dir>/swap.lock`.
    pub fn acquire(state_dir: &Path) -> Result<Self, UpdaterError> {
        Ok(Self {
            file: crate::open_exclusive_dir_lock(state_dir, SWAP_LOCK_FILENAME)?,
        })
    }
}

impl Drop for SwapFileLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

/// Allocates and durably persists the next strictly positive monotonic swap generation inside
/// `<state_dir>/swap_gen.txt` while acquiring `<state_dir>/swap.lock`.
pub fn next_swap_generation(state_dir: &Path) -> Result<u64, UpdaterError> {
    let _lock = SwapFileLock::acquire(state_dir)?;
    next_swap_generation_locked(state_dir)
}

/// Allocates and durably persists the next swap generation inside `<state_dir>/swap_gen.txt`.
///
/// Distinguishes `io::ErrorKind::NotFound` (initial `0`) from any read or parse failure and
/// uses `checked_add(1)` so corrupt or overflowing counter files fail closed.
///
/// Caller must hold [`SwapFileLock`] for `state_dir`.
pub(crate) fn next_swap_generation_locked(state_dir: &Path) -> Result<u64, UpdaterError> {
    fs::create_dir_all(state_dir)?;
    let path = state_dir.join(SWAP_GEN_FILENAME);
    let prev = match fs::read_to_string(&path) {
        Ok(raw) => raw.trim().parse::<u64>().map_err(|e| {
            UpdaterError::InvalidConfig(format!(
                "corrupt `{SWAP_GEN_FILENAME}` at `{}`: {e}",
                path.display()
            ))
        })?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
        Err(e) => {
            return Err(UpdaterError::Io(format!(
                "failed reading `{SWAP_GEN_FILENAME}` at `{}`: {e}",
                path.display()
            )));
        }
    };
    let next = prev.checked_add(1).ok_or_else(|| {
        UpdaterError::StateError(format!("`{SWAP_GEN_FILENAME}` counter overflowed u64::MAX"))
    })?;
    let tmp = state_dir.join(format!("{SWAP_GEN_FILENAME}.tmp"));
    write_synced(&tmp, format!("{next}\n").as_bytes())?;
    fs::rename(&tmp, &path)?;
    Ok(next)
}

fn active_native_swap_registry() -> &'static Mutex<HashMap<PathBuf, u64>> {
    static REG: OnceLock<Mutex<HashMap<PathBuf, u64>>> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(HashMap::new()))
}

fn canonical_state_key(state_dir: &Path) -> PathBuf {
    fs::canonicalize(state_dir).unwrap_or_else(|_| state_dir.to_path_buf())
}

/// Binds this process's active native swap generation for `state_dir` during startup reconciliation.
pub fn bind_active_native_swap_generation(state_dir: &Path, generation: u64) {
    let key = canonical_state_key(state_dir);
    active_native_swap_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, generation);
}

/// Returns this process's reconciled native swap generation for `state_dir`, if any.
#[must_use]
pub fn active_native_swap_generation(state_dir: &Path) -> Option<u64> {
    let key = canonical_state_key(state_dir);
    active_native_swap_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
        .copied()
}

/// Clears this process's active native swap generation binding and cached reconcile outcomes for `state_dir`.
pub fn clear_active_native_swap_generation(state_dir: &Path) {
    let key = canonical_state_key(state_dir);
    active_native_swap_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&key);
    clear_reconcile_outcomes_for_dir(state_dir);
}

/// Clears all process-bound native swap generations and cached reconcile outcomes (intended for tests).
pub fn clear_all_active_native_swap_generations() {
    active_native_swap_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    clear_all_reconcile_outcomes();
    #[cfg(feature = "ota")]
    crate::ota::boot_tx::clear_native_boot_recovery_cache();
}

/// Confirmed native release identity persisted independently of OTA slots at
/// `<data_dir>/native_state.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeStateRecord {
    /// Confirmed installed native semantic version.
    pub native_version: String,
    /// Confirmed installed native monotonic release sequence.
    pub native_sequence: u64,
    /// Optional SHA-256 hex digest of the installed native release archive/artifact.
    pub native_artifact_sha256: Option<String>,
}

/// Loads `<data_dir>/native_state.json` if present.
pub fn load_native_state(data_dir: &Path) -> Result<Option<NativeStateRecord>, UpdaterError> {
    let path = data_dir.join(NATIVE_STATE_FILENAME);
    if !path.is_file() {
        return Ok(None);
    }
    let raw = fs::read(&path)?;
    let raw = raw.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&raw);
    if raw.len() > MAX_STATE_FILE_BYTES as usize {
        return Err(UpdaterError::PayloadTooLarge {
            actual: raw.len() as u64,
            max: u64::from(MAX_STATE_FILE_BYTES),
        });
    }
    let limits = JsonLimits {
        max_depth: 6,
        max_bytes: MAX_STATE_FILE_BYTES as usize,
        max_members: 64,
    };
    let mut s = JsonScanner::from_bytes(raw, limits)?;
    s.begin_object()?;
    let mut native_version = None;
    let mut native_sequence = 0u64;
    let mut native_artifact_sha256 = None;
    while let Some(key) = s.next_key()? {
        match &*key {
            "native_version" => native_version = Some(s.parse_str()?.into_owned()),
            "native_sequence" => native_sequence = s.parse_u64()?,
            "native_artifact_sha256" => {
                if s.peek_kind()? == JsonValueKind::Null {
                    s.parse_null()?;
                } else {
                    native_artifact_sha256 = Some(s.parse_str()?.into_owned());
                }
            }
            _ => s.skip_value()?,
        }
    }
    s.finish()?;
    let Some(native_version) = native_version else {
        return Err(UpdaterError::InvalidArg(
            "native_state.json missing `native_version`".into(),
        ));
    };
    Ok(Some(NativeStateRecord {
        native_version,
        native_sequence,
        native_artifact_sha256,
    }))
}

/// Atomically persists `<data_dir>/native_state.json` (`tmp` + `sync_all` + `rename`).
pub fn persist_native_state_atomic(
    data_dir: &Path,
    record: &NativeStateRecord,
) -> Result<(), UpdaterError> {
    fs::create_dir_all(data_dir)?;
    let mut json = String::with_capacity(192);
    json.push_str("{\"native_version\":");
    push_string(&mut json, &record.native_version);
    let _ = write!(json, ",\"native_sequence\":{}", record.native_sequence);
    if let Some(ref sha) = record.native_artifact_sha256 {
        json.push_str(",\"native_artifact_sha256\":");
        push_string(&mut json, sha);
    }
    json.push('}');
    let path = data_dir.join(NATIVE_STATE_FILENAME);
    let tmp = data_dir.join(format!("{NATIVE_STATE_FILENAME}.tmp"));
    write_synced(&tmp, json.as_bytes())?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

/// Encodes `archive_path` inside `StagedPayload::metadata_json` without changing the public struct.
#[must_use]
pub fn encode_native_archive_metadata(archive_path: &Path) -> String {
    let mut out = String::with_capacity(128);
    out.push_str("{\"archive_path\":");
    push_string(&mut out, &archive_path.to_string_lossy());
    out.push('}');
    out
}

/// Extracts `archive_path` from `StagedPayload::metadata_json`, if present.
#[must_use]
pub fn extract_native_archive_path(metadata_json: Option<&str>) -> Option<PathBuf> {
    let raw = metadata_json?;
    let limits = JsonLimits {
        max_depth: 4,
        max_bytes: 8192,
        max_members: 32,
    };
    let mut s = JsonScanner::from_bytes(raw.as_bytes(), limits).ok()?;
    s.begin_object().ok()?;
    while let Ok(Some(key)) = s.next_key() {
        if &*key == "archive_path" {
            return s.parse_str().ok().map(|v| PathBuf::from(v.into_owned()));
        }
        let _ = s.skip_value();
    }
    None
}

pub(crate) fn write_synced(path: &Path, bytes: &[u8]) -> Result<(), UpdaterError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut f = File::create(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

fn push_opt_str_field(json: &mut String, key: &str, val: Option<&str>) {
    if let Some(v) = val {
        let _ = write!(json, ",\"{key}\":");
        push_string(json, v);
    }
}

fn push_opt_path_field(json: &mut String, key: &str, val: Option<&Path>) {
    if let Some(p) = val {
        let _ = write!(json, ",\"{key}\":");
        push_string(json, &p.to_string_lossy());
    }
}

pub(crate) fn write_pending_record(
    path: &Path,
    rec: &PendingSwapRecord,
) -> Result<(), UpdaterError> {
    let mut json = String::with_capacity(640);
    json.push('{');
    json.push_str("\"target_path\":");
    push_string(&mut json, &rec.target_path.to_string_lossy());
    json.push_str(",\"backup_path\":");
    push_string(&mut json, &rec.backup_path.to_string_lossy());
    json.push_str(",\"from_version\":");
    push_string(&mut json, &rec.from_version);
    json.push_str(",\"to_version\":");
    push_string(&mut json, &rec.to_version);
    json.push_str(",\"target_version\":");
    push_string(&mut json, &rec.target_version);
    let _ = write!(json, ",\"to_sequence\":{}", rec.to_sequence);
    push_opt_str_field(&mut json, "to_sha256", rec.to_sha256.as_deref());
    push_opt_str_field(&mut json, "expected_exe_sha256", rec.expected_exe_sha256.as_deref());
    push_opt_str_field(
        &mut json,
        "expected_appimage_sha256",
        rec.expected_appimage_sha256.as_deref(),
    );
    push_opt_str_field(
        &mut json,
        "expected_config_sha256",
        rec.expected_config_sha256.as_deref(),
    );
    if let Some(lpid) = rec.launcher_pid {
        let _ = write!(json, ",\"launcher_pid\":{lpid}");
    }
    if let Some(hpid) = rec.helper_pid {
        let _ = write!(json, ",\"helper_pid\":{hpid}");
    }
    push_opt_path_field(&mut json, "old_entrypoint", rec.old_entrypoint.as_deref());
    push_opt_path_field(&mut json, "new_entrypoint", rec.new_entrypoint.as_deref());
    push_opt_path_field(&mut json, "archive_path", rec.archive_path.as_deref());
    json.push_str(",\"kind\":");
    push_string(&mut json, rec.kind.as_str());
    json.push_str(",\"phase\":");
    push_string(&mut json, rec.phase.as_str());
    json.push_str(",\"healthy_marker_path\":");
    push_string(&mut json, &rec.healthy_marker_path.to_string_lossy());
    let _ = write!(
        json,
        ",\"swap_generation\":{},\"boot_attempts\":{},\"max_boot_attempts\":{},\"created_unix_s\":{}}}",
        rec.swap_generation, rec.boot_attempts, rec.max_boot_attempts, rec.created_unix_s
    );

    let tmp = path.with_extension("json.tmp");
    write_synced(&tmp, json.as_bytes())?;
    fs::rename(&tmp, path)?;
    Ok(())
}

fn parse_opt_json_str(s: &mut JsonScanner<'_>) -> Result<Option<String>, UpdaterError> {
    if s.peek_kind()? == JsonValueKind::Null {
        s.parse_null()?;
        Ok(None)
    } else {
        Ok(Some(s.parse_str()?.into_owned()))
    }
}

fn parse_opt_json_u32(s: &mut JsonScanner<'_>, field: &str) -> Result<Option<u32>, UpdaterError> {
    if s.peek_kind()? == JsonValueKind::Null {
        s.parse_null()?;
        Ok(None)
    } else {
        let v = u32::try_from(s.parse_u64()?)
            .map_err(|_| UpdaterError::InvalidArg(format!("{field} overflows u32")))?;
        Ok(Some(v))
    }
}

pub(crate) fn read_pending_record(path: &Path) -> Result<PendingSwapRecord, UpdaterError> {
    let raw_bytes = fs::read(path)?;
    // Tolerate a leading UTF-8 BOM if written externally, while writers strictly emit BOM-less UTF-8.
    let raw = raw_bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&raw_bytes);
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
    let mut s = JsonScanner::from_bytes(raw, limits)?;
    s.begin_object()?;

    let mut target_path = None;
    let mut backup_path = None;
    let mut from_version = None;
    let mut to_version = None;
    let mut target_version = None;
    let mut to_sequence = 0u64;
    let mut to_sha256 = None;
    let mut expected_exe_sha256 = None;
    let mut expected_appimage_sha256 = None;
    let mut expected_config_sha256 = None;
    let mut launcher_pid = None;
    let mut helper_pid = None;
    let mut old_entrypoint = None;
    let mut new_entrypoint = None;
    let mut archive_path = None;
    let mut kind = None;
    let mut phase = None;
    let mut healthy_marker_path = None;
    let mut swap_generation = 1u64;
    let mut boot_attempts = 0u32;
    let mut max_boot_attempts = DEFAULT_NATIVE_MAX_BOOT_ATTEMPTS;
    let mut created_unix_s = 0u64;

    while let Some(key) = s.next_key()? {
        match &*key {
            "target_path" => target_path = Some(PathBuf::from(s.parse_str()?.into_owned())),
            "backup_path" => backup_path = Some(PathBuf::from(s.parse_str()?.into_owned())),
            "from_version" => from_version = Some(s.parse_str()?.into_owned()),
            "to_version" => to_version = Some(s.parse_str()?.into_owned()),
            "target_version" => target_version = Some(s.parse_str()?.into_owned()),
            "to_sequence" => to_sequence = s.parse_u64()?,
            "to_sha256" => to_sha256 = parse_opt_json_str(&mut s)?,
            "expected_exe_sha256" => expected_exe_sha256 = parse_opt_json_str(&mut s)?,
            "expected_appimage_sha256" => expected_appimage_sha256 = parse_opt_json_str(&mut s)?,
            "expected_config_sha256" => expected_config_sha256 = parse_opt_json_str(&mut s)?,
            "launcher_pid" => launcher_pid = parse_opt_json_u32(&mut s, "launcher_pid")?,
            "helper_pid" => helper_pid = parse_opt_json_u32(&mut s, "helper_pid")?,
            "old_entrypoint" => old_entrypoint = parse_opt_json_str(&mut s)?.map(PathBuf::from),
            "new_entrypoint" => new_entrypoint = parse_opt_json_str(&mut s)?.map(PathBuf::from),
            "archive_path" => archive_path = parse_opt_json_str(&mut s)?.map(PathBuf::from),
            "kind" => kind = Some(SwapTargetKind::parse(&s.parse_str()?)?),
            "phase" => phase = Some(SwapPhase::parse(&s.parse_str()?)?),
            "healthy_marker_path" => {
                healthy_marker_path = Some(PathBuf::from(s.parse_str()?.into_owned()));
            }
            "swap_generation" => swap_generation = s.parse_u64()?,
            "boot_attempts" => {
                boot_attempts = u32::try_from(s.parse_u64()?)
                    .map_err(|_| UpdaterError::InvalidArg("boot_attempts overflows u32".into()))?;
            }
            "max_boot_attempts" => {
                max_boot_attempts = u32::try_from(s.parse_u64()?).map_err(|_| {
                    UpdaterError::InvalidArg("max_boot_attempts overflows u32".into())
                })?;
            }
            "created_unix_s" => created_unix_s = s.parse_u64()?,
            _ => s.skip_value()?,
        }
    }
    s.finish()?;

    let to_ver = to_version
        .or_else(|| target_version.clone())
        .ok_or_else(|| UpdaterError::InvalidArg("pending.json missing `to_version`".into()))?;
    let target_ver = target_version.unwrap_or_else(|| to_ver.clone());

    Ok(PendingSwapRecord {
        target_path: target_path
            .ok_or_else(|| UpdaterError::InvalidArg("pending.json missing `target_path`".into()))?,
        backup_path: backup_path
            .ok_or_else(|| UpdaterError::InvalidArg("pending.json missing `backup_path`".into()))?,
        from_version: from_version
            .ok_or_else(|| UpdaterError::InvalidArg("pending.json missing `from_version`".into()))?,
        to_version: to_ver,
        target_version: target_ver,
        to_sequence,
        to_sha256,
        expected_exe_sha256,
        expected_appimage_sha256,
        expected_config_sha256,
        launcher_pid,
        helper_pid,
        old_entrypoint,
        new_entrypoint,
        archive_path,
        kind: kind
            .ok_or_else(|| UpdaterError::InvalidArg("pending.json missing `kind`".into()))?,
        phase: phase.unwrap_or(SwapPhase::Swapping),
        healthy_marker_path: healthy_marker_path.ok_or_else(|| {
            UpdaterError::InvalidArg("pending.json missing `healthy_marker_path`".into())
        })?,
        swap_generation,
        boot_attempts,
        max_boot_attempts,
        created_unix_s,
    })
}
