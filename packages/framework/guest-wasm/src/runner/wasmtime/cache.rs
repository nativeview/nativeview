//! Bounded in-memory LRU cache and private-directory `.cwasm` AOT disk cache for compiled
//! [`wasmtime::Module`] artifacts.
//!
//! Security boundary: `.cwasm` precompiled machine-code artifacts are NEVER loaded from network
//! or untrusted paths. They are only written to and deserialized from Companion's own private
//! `cache_dir/cwasm/` directory, keyed by `(wasm_sha256, engine_compat_hash)`, using atomic
//! temp-file + rename writes. Any corrupt or incompatible `.cwasm` file is deleted and cleanly
//! recompiled from the verified `.wasm` bytes.

use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use sha2::{Digest, Sha256};
use wasmtime::{Engine, Module};

use crate::error::GuestLoadError;

const MAX_CACHED_WASMTIME_MODULES: usize = 8;
const MAX_DISK_CWASM_FILES: usize = 16;
const MAX_DISK_CWASM_BYTES: u64 = 128 * 1024 * 1024;

type ModuleCacheKey = [u8; 32];

fn module_cache() -> &'static Mutex<VecDeque<(ModuleCacheKey, Module)>> {
    static CACHE: OnceLock<Mutex<VecDeque<(ModuleCacheKey, Module)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(VecDeque::with_capacity(MAX_CACHED_WASMTIME_MODULES)))
}

#[cfg(test)]
pub(crate) fn clear_module_cache_for_test() {
    module_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
}

/// Returns a compiled [`Module`] from the in-memory LRU cache, private `.cwasm` disk cache, or
/// fresh Cranelift compilation of `wasm_bytes`.
pub(crate) fn compile_or_cached_module(
    engine: &Engine,
    wasm_bytes: &[u8],
    cache_dir: Option<&Path>,
) -> Result<Module, GuestLoadError> {
    let cache = module_cache();
    let sha256: [u8; 32] = Sha256::digest(wasm_bytes).into();
    let key: ModuleCacheKey = sha256;

    {
        let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = guard.iter().position(|(k, _)| *k == key) {
            let (k, module) = guard.remove(pos).expect("valid LRU index");
            let cloned = module.clone();
            guard.push_front((k, module));
            return Ok(cloned);
        }
    }

    let compat_hex = engine_compat_hash_hex(engine);
    let cwasm_path = cache_dir.map(|dir| cwasm_artifact_path_with_compat(dir, &sha256, &compat_hex));

    let module = if let Some(ref path) = cwasm_path {
        if let Some(deserialized) = try_load_cached_cwasm(engine, path) {
            deserialized
        } else {
            let compiled = Module::new(engine, wasm_bytes)
                .map_err(|e| GuestLoadError::Compile(e.to_string()))?;
            store_cached_cwasm(&compiled, path, &compat_hex);
            compiled
        }
    } else {
        Module::new(engine, wasm_bytes).map_err(|e| GuestLoadError::Compile(e.to_string()))?
    };

    {
        let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = guard.iter().position(|(k, _)| *k == key) {
            let (k, existing) = guard.remove(pos).expect("valid LRU index");
            guard.push_front((k, existing));
        } else {
            if guard.len() >= MAX_CACHED_WASMTIME_MODULES {
                guard.pop_back();
            }
            guard.push_front((key, module.clone()));
        }
    }

    Ok(module)
}

/// Computes `<cache_dir>/cwasm/<sha256_hex>-<engine_compat_hash_hex>.cwasm`.
#[cfg(test)]
pub(crate) fn cwasm_artifact_path(
    cache_dir: &Path,
    engine: &Engine,
    wasm_sha256: &[u8; 32],
) -> PathBuf {
    let compat_hex = engine_compat_hash_hex(engine);
    cwasm_artifact_path_with_compat(cache_dir, wasm_sha256, &compat_hex)
}

fn cwasm_artifact_path_with_compat(
    cache_dir: &Path,
    wasm_sha256: &[u8; 32],
    compat_hex: &str,
) -> PathBuf {
    let sha_hex = encode_hex(wasm_sha256);
    cache_dir
        .join("cwasm")
        .join(format!("{sha_hex}-{compat_hex}.cwasm"))
}

fn engine_compat_hash_hex(engine: &Engine) -> String {
    struct Sha256Hasher(Sha256);
    impl Hasher for Sha256Hasher {
        fn finish(&self) -> u64 {
            0
        }
        fn write(&mut self, bytes: &[u8]) {
            self.0.update(bytes);
        }
    }

    let mut hasher = Sha256Hasher(Sha256::new());
    engine.precompile_compatibility_hash().hash(&mut hasher);
    let digest: [u8; 32] = hasher.0.finalize().into();
    encode_hex(&digest[..8])
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn open_verified_regular_file(path: &Path) -> Option<File> {
    let parent = path.parent()?;
    let parent_meta = fs::symlink_metadata(parent).ok()?;
    if parent_meta.file_type().is_symlink() || !parent_meta.is_dir() {
        return None;
    }
    let link_meta = fs::symlink_metadata(path).ok()?;
    if link_meta.file_type().is_symlink() || !link_meta.is_file() {
        return None;
    }
    let file = File::open(path).ok()?;
    let open_meta = file.metadata().ok()?;
    if !open_meta.is_file() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if link_meta.dev() != open_meta.dev() || link_meta.ino() != open_meta.ino() {
            return None;
        }
    }
    Some(file)
}

fn try_load_cached_cwasm(engine: &Engine, path: &Path) -> Option<Module> {
    let file = open_verified_regular_file(path)?;
    // SAFETY: `file` is verified to be a non-symlink regular file (same dev/ino on Unix) inside
    // the host-owned private `cache_dir/cwasm/` directory, written atomically with `0o600`
    // permissions by `store_cached_cwasm` from `Module::serialize` for this exact Wasmtime engine
    // configuration (`precompile_compatibility_hash()` in filename + Wasmtime header checks).
    // Never called on untrusted or network-supplied bytes.
    match unsafe { Module::deserialize_open_file(engine, file) } {
        Ok(module) => Some(module),
        Err(_) => {
            let _ = fs::remove_file(path);
            None
        }
    }
}

fn ensure_private_cwasm_dir(parent: &Path) -> bool {
    if fs::create_dir_all(parent).is_err() {
        return false;
    }
    let Ok(meta) = fs::symlink_metadata(parent) else {
        return false;
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
    }
    true
}

fn store_cached_cwasm(module: &Module, final_path: &Path, active_compat_hex: &str) {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

    let Some(parent) = final_path.parent() else {
        return;
    };
    if !ensure_private_cwasm_dir(parent) {
        return;
    }
    let Ok(bytes) = module.serialize() else {
        return;
    };
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let file_name = final_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("module.cwasm");
    let tmp_path = parent.join(format!(".{file_name}.{pid}.{seq}.tmp"));

    let mut open_opts = OpenOptions::new();
    open_opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open_opts.mode(0o600);
    }

    let write_ok = open_opts
        .open(&tmp_path)
        .and_then(|mut f| f.write_all(&bytes))
        .is_ok();
    if write_ok {
        if fs::rename(&tmp_path, final_path).is_err() {
            let _ = fs::remove_file(&tmp_path);
        } else {
            enforce_cwasm_disk_budget(parent, active_compat_hex, final_path);
        }
    } else {
        let _ = fs::remove_file(&tmp_path);
    }
}

fn enforce_cwasm_disk_budget(dir: &Path, active_compat_hex: &str, keep_path: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let active_suffix = format!("-{active_compat_hex}.cwasm");
    let mut kept: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    let mut total_bytes: u64 = 0;

    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.ends_with(".cwasm") {
            continue;
        }
        // Immediately prune stale artifacts from older Wasmtime/Cranelift versions.
        if !name.ends_with(&active_suffix) {
            let _ = fs::remove_file(&path);
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        let len = meta.len();
        let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        total_bytes = total_bytes.saturating_add(len);
        kept.push((mtime, len, path));
    }

    if kept.len() <= MAX_DISK_CWASM_FILES && total_bytes <= MAX_DISK_CWASM_BYTES {
        return;
    }

    // Evict oldest files first (never evict the file we just wrote).
    kept.sort_by_key(|(mtime, _, _)| *mtime);
    let mut count = kept.len();
    for (_, len, path) in kept {
        if count <= MAX_DISK_CWASM_FILES && total_bytes <= MAX_DISK_CWASM_BYTES {
            break;
        }
        if path == keep_path {
            continue;
        }
        if fs::remove_file(&path).is_ok() {
            count = count.saturating_sub(1);
            total_bytes = total_bytes.saturating_sub(len);
        }
    }
}
