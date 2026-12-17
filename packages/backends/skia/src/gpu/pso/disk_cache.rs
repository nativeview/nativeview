//! On-disk Skia Ganesh `GrContextOptions::PersistentCache` backed by a compact checksummed
//! binary file keyed by OS version + GPU device name + Skia ABI version.
//!
//! Caches translated backend shader sources (MSL on Metal, SPIR-V/GLSL on Vulkan) across process
//! launches under `~/Library/Caches/nativeview/skia-pso/` (macOS) or `$XDG_CACHE_HOME/nativeview/skia-pso/`.

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, RwLock};

use nativeview_abi::xxh64;
use skia_safe::gpu::ContextOptions;
#[cfg(all(any(feature = "skia-metal", feature = "skia-vulkan"), unix))]
use skia_safe::wrapper::PointerWrapper;
#[cfg(all(any(feature = "skia-metal", feature = "skia-vulkan"), unix))]
use skia_safe::Data;

const MAGIC: &[u8; 4] = b"NVPC";
const FORMAT_VERSION: u32 = 1;
const MAX_ENTRIES: usize = 512;
const MAX_TOTAL_BYTES: usize = 8 * 1024 * 1024;
const CONTEXT_OPTIONS_PERSISTENT_CACHE_OFFSET: usize = 3 * std::mem::size_of::<*const c_void>();
const CONTEXT_OPTIONS_MIN_STAGING_OFFSET: usize = 5 * std::mem::size_of::<*const c_void>();

/// Runtime statistics for the persistent Skia shader cache.
#[cfg(test)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PersistentCacheStats {
    pub(crate) hits: u64,
    pub(crate) misses: u64,
    pub(crate) stores: u64,
    pub(crate) entries: usize,
}

#[cfg(all(any(feature = "skia-metal", feature = "skia-vulkan"), unix))]
unsafe extern "C" {
    fn C_SkData_ref(data: *const c_void);
    fn C_SkData_unref(data: *const c_void);
    fn C_SkData_unique(data: *const c_void) -> bool;
    fn nv_skia_persistent_cache_create(
        ctx: *mut c_void,
        load_fn: unsafe extern "C" fn(*mut c_void, *const c_void) -> *mut c_void,
        store_fn: unsafe extern "C" fn(*mut c_void, *const c_void, *const c_void),
    ) -> *mut c_void;
}

/// Returns `true` when `NV_DISABLE_PSO_CACHE` is set to `"1"` or `"true"`.
pub(crate) fn persistent_cache_disabled() -> bool {
    std::env::var_os("NV_DISABLE_PSO_CACHE")
        .is_some_and(|v| v.eq_ignore_ascii_case("1") || v.eq_ignore_ascii_case("true"))
}

/// Resolves the OS cache directory for Skia PSO shader caches.
pub(crate) fn default_cache_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("NV_SKIA_PSO_CACHE_DIR")
        && !dir.is_empty()
    {
        return Some(PathBuf::from(dir));
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Caches/nativeview/skia-pso"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME")
            && !xdg.is_empty()
        {
            return Some(PathBuf::from(xdg).join("nativeview/skia-pso"));
        }
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache/nativeview/skia-pso"))
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("nativeview\\skia-pso"))
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        None
    }
}

/// Returns an OS version fingerprint without spawning a subprocess.
pub(crate) fn os_version_fingerprint() -> String {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn sysctlbyname(
                name: *const std::ffi::c_char,
                oldp: *mut c_void,
                oldlenp: *mut usize,
                newp: *const c_void,
                newlen: usize,
            ) -> std::ffi::c_int;
        }
        fn read_sysctl(name: &std::ffi::CStr) -> Option<String> {
            let mut buf = [0u8; 128];
            let mut len = buf.len();
            // SAFETY: Valid NUL-terminated sysctl name and writable stack buffer.
            let rc = unsafe {
                sysctlbyname(name.as_ptr(), buf.as_mut_ptr().cast(), &mut len, std::ptr::null(), 0)
            };
            if rc != 0 || len == 0 {
                return None;
            }
            let cstr = std::ffi::CStr::from_bytes_until_nul(&buf[..len.min(buf.len())]).ok()?;
            cstr.to_str().ok().map(str::to_owned)
        }
        let osver = read_sysctl(c"kern.osversion").unwrap_or_default();
        let osrel = read_sysctl(c"kern.osrelease").unwrap_or_default();
        format!("macos-{osver}-{osrel}")
    }
    #[cfg(not(target_os = "macos"))]
    {
        format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
    }
}

/// Computes the deterministic cache file path for `(cache_dir, backend, device_name)`.
pub(crate) fn cache_file_path(cache_dir: &Path, backend: &str, device_name: &str) -> PathBuf {
    let os_fp = os_version_fingerprint();
    let key_input = format!(
        "nv-skia-pso-v{FORMAT_VERSION}|{backend}|{os_fp}|{device_name}|skia-opts-{}",
        std::mem::size_of::<ContextOptions>()
    );
    let hash = xxh64(key_input.as_bytes(), 0x5053_4F43_4143_4845);
    cache_dir.join(format!("{backend}-{hash:016x}.bin"))
}

struct StoreInner {
    entries: HashMap<Vec<u8>, Vec<u8>>,
    total_bytes: usize,
}

/// Thread-safe in-memory + atomic on-disk key/value store for Skia `PersistentCache` blobs.
pub(crate) struct DiskShaderCache {
    path: PathBuf,
    inner: RwLock<StoreInner>,
    dirty: AtomicBool,
    flush_lock: Mutex<()>,
    hits: AtomicU64,
    misses: AtomicU64,
    stores: AtomicU64,
}

impl DiskShaderCache {
    pub(crate) fn open(path: PathBuf) -> Self {
        let mut entries = HashMap::new();
        let mut total_bytes = 0usize;
        if let Ok(raw) = std::fs::read(&path) {
            decode_cache_file(&raw, &mut entries, &mut total_bytes);
        }
        Self {
            path,
            inner: RwLock::new(StoreInner { entries, total_bytes }),
            dirty: AtomicBool::new(false),
            flush_lock: Mutex::new(()),
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
            stores: AtomicU64::new(0),
        }
    }

    pub(crate) fn load_bytes(&self, key: &[u8]) -> Option<Vec<u8>> {
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        match guard.entries.get(key) {
            Some(v) => {
                self.hits.fetch_add(1, Ordering::Relaxed);
                Some(v.clone())
            }
            None => {
                self.misses.fetch_add(1, Ordering::Relaxed);
                None
            }
        }
    }

    pub(crate) fn store_bytes(&self, key: &[u8], val: &[u8]) {
        if key.is_empty() || val.is_empty() || key.len() + val.len() > MAX_TOTAL_BYTES / 4 {
            return;
        }
        let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
        let delta = key.len() + val.len();
        if let Some(prev) = guard.entries.get(key) {
            if prev.as_slice() == val {
                return;
            }
            guard.total_bytes = guard.total_bytes.saturating_sub(prev.len());
            guard.entries.insert(key.to_vec(), val.to_vec());
            guard.total_bytes = guard.total_bytes.saturating_add(val.len());
        } else {
            if guard.entries.len() >= MAX_ENTRIES || guard.total_bytes + delta > MAX_TOTAL_BYTES {
                return;
            }
            guard.entries.insert(key.to_vec(), val.to_vec());
            guard.total_bytes = guard.total_bytes.saturating_add(delta);
        }
        self.stores.fetch_add(1, Ordering::Relaxed);
        self.dirty.store(true, Ordering::Release);
    }

    #[inline]
    pub(crate) fn is_dirty(&self) -> bool {
        self.dirty.load(Ordering::Acquire)
    }

    /// Atomically writes all cached entries to disk if modified since last flush.
    pub(crate) fn flush(&self) -> std::io::Result<()> {
        if !self.dirty.swap(false, Ordering::AcqRel) {
            return Ok(());
        }
        let _flush_guard = self.flush_lock.lock().unwrap_or_else(|e| e.into_inner());
        let encoded = {
            let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
            encode_cache_file(&guard.entries)
        };
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = self.path.with_extension(format!("tmp.{}", std::process::id()));
        if let Err(err) = std::fs::write(&tmp, &encoded) {
            self.dirty.store(true, Ordering::Release);
            return Err(err);
        }
        if let Err(err) = std::fs::rename(&tmp, &self.path) {
            let _ = std::fs::remove_file(&tmp);
            self.dirty.store(true, Ordering::Release);
            return Err(err);
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn stats(&self) -> PersistentCacheStats {
        let entries = self.inner.read().unwrap_or_else(|e| e.into_inner()).entries.len();
        PersistentCacheStats {
            hits: self.hits.load(Ordering::Relaxed),
            misses: self.misses.load(Ordering::Relaxed),
            stores: self.stores.load(Ordering::Relaxed),
            entries,
        }
    }
}

fn encode_cache_file(entries: &HashMap<Vec<u8>, Vec<u8>>) -> Vec<u8> {
    let mut payload = Vec::new();
    for (k, v) in entries {
        payload.extend_from_slice(&(k.len() as u32).to_le_bytes());
        payload.extend_from_slice(&(v.len() as u32).to_le_bytes());
        payload.extend_from_slice(k);
        payload.extend_from_slice(v);
    }
    let checksum = xxh64(&payload, 0x4E56_5043);
    let mut out = Vec::with_capacity(20 + payload.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    out.extend_from_slice(&checksum.to_le_bytes());
    out.extend_from_slice(&payload);
    out
}

fn decode_cache_file(
    raw: &[u8],
    out: &mut HashMap<Vec<u8>, Vec<u8>>,
    total_bytes: &mut usize,
) -> bool {
    if raw.len() < 20 || &raw[0..4] != MAGIC {
        return false;
    }
    let version = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
    if version != FORMAT_VERSION {
        return false;
    }
    let count = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]) as usize;
    if count > MAX_ENTRIES {
        return false;
    }
    let expected_hash = u64::from_le_bytes([
        raw[12], raw[13], raw[14], raw[15], raw[16], raw[17], raw[18], raw[19],
    ]);
    let payload = &raw[20..];
    if xxh64(payload, 0x4E56_5043) != expected_hash {
        return false;
    }
    let mut cursor = 0usize;
    for _ in 0..count {
        if cursor + 8 > payload.len() {
            out.clear();
            *total_bytes = 0;
            return false;
        }
        let klen = u32::from_le_bytes([
            payload[cursor],
            payload[cursor + 1],
            payload[cursor + 2],
            payload[cursor + 3],
        ]) as usize;
        let vlen = u32::from_le_bytes([
            payload[cursor + 4],
            payload[cursor + 5],
            payload[cursor + 6],
            payload[cursor + 7],
        ]) as usize;
        cursor += 8;
        if cursor.saturating_add(klen).saturating_add(vlen) > payload.len() {
            out.clear();
            *total_bytes = 0;
            return false;
        }
        let delta = klen.saturating_add(vlen);
        if *total_bytes + delta > MAX_TOTAL_BYTES {
            break;
        }
        let key = payload[cursor..cursor + klen].to_vec();
        cursor += klen;
        let val = payload[cursor..cursor + vlen].to_vec();
        cursor += vlen;
        *total_bytes += delta;
        out.insert(key, val);
    }
    true
}

#[cfg(all(any(feature = "skia-metal", feature = "skia-vulkan"), unix))]
mod native_bridge {
    use super::*;

    /// Borrows a live `const SkData*` as a ref-counted [`Data`] handle via `skia-safe`'s
    /// bindgen-backed [`PointerWrapper`] (zero hardcoded `SkData` field offsets).
    ///
    /// Acquires one extra ref via `C_SkData_ref` before wrapping so dropping the returned
    /// [`Data`] decrements only our temporary ref and leaves Skia's own reference intact.
    ///
    /// # Safety
    /// `sk_data` must be null or a valid, live `const SkData*` for the duration of the call.
    unsafe fn borrow_sk_data(sk_data: *const c_void) -> Option<Data> {
        if sk_data.is_null() {
            return None;
        }
        // SAFETY: `sk_data` is a live `const SkData*`; incrementing its refcount transfers one
        // balanced reference into `Data`, whose `Drop` calls `C_SkData_unref`.
        unsafe {
            C_SkData_ref(sk_data);
            Data::wrap(sk_data.cast_mut().cast())
        }
    }

    pub(super) fn verify_skia_abi() -> bool {
        static OK: OnceLock<bool> = OnceLock::new();
        *OK.get_or_init(|| {
            if std::mem::offset_of!(ContextOptions, minimum_staging_buffer_size)
                != CONTEXT_OPTIONS_MIN_STAGING_OFFSET
            {
                return false;
            }
            #[cfg(target_pointer_width = "64")]
            if std::mem::size_of::<ContextOptions>() != 144 {
                return false;
            }
            let default_opts = ContextOptions::new();
            // SAFETY: `CONTEXT_OPTIONS_PERSISTENT_CACHE_OFFSET` sits two pointer slots before
            // `minimum_staging_buffer_size` (verified above) in `#[repr(C)]` `ContextOptions`.
            let initial_slot = unsafe {
                *std::ptr::from_ref(&default_opts)
                    .cast::<u8>()
                    .add(CONTEXT_OPTIONS_PERSISTENT_CACHE_OFFSET)
                    .cast::<*mut c_void>()
            };
            if !initial_slot.is_null() {
                return false;
            }

            const PROBE: &[u8] = b"NV_SKIA_ABI_PROBE";
            let raw = PointerWrapper::unwrap(Data::new_copy(PROBE)).cast::<c_void>();
            if raw.is_null() {
                return false;
            }
            // SAFETY: `raw` is a newly created refcount-1 `SkData*` owned by this probe.
            // `borrow_sk_data` increments the refcount (so `C_SkData_unique` becomes false),
            // reads bytes via bindgen-backed `Data::as_bytes()`, and drops its handle (restoring
            // `C_SkData_unique` to true) before `C_SkData_unref` frees the original reference.
            unsafe {
                if !C_SkData_unique(raw) {
                    C_SkData_unref(raw);
                    return false;
                }
                let (matched, shared_while_borrowed) = match borrow_sk_data(raw) {
                    Some(borrowed) => {
                        let shared = !C_SkData_unique(raw);
                        let eq = borrowed.as_bytes() == PROBE;
                        drop(borrowed);
                        (eq, shared)
                    }
                    None => (false, false),
                };
                let unique_after_drop = C_SkData_unique(raw);
                C_SkData_unref(raw);
                matched && shared_while_borrowed && unique_after_drop
            }
        })
    }

    unsafe extern "C" fn cb_load(ctx: *mut c_void, key: *const c_void) -> *mut c_void {
        if ctx.is_null() || key.is_null() {
            return std::ptr::null_mut();
        }
        std::panic::catch_unwind(|| {
            // SAFETY: `ctx` is a leaked `'static` `DiskShaderCache` pointer; `key` is a live `SkData*`.
            let (cache, key_data) = unsafe { (&*ctx.cast::<DiskShaderCache>(), borrow_sk_data(key)) };
            let Some(key_data) = key_data else {
                return std::ptr::null_mut();
            };
            let Some(val) = cache.load_bytes(key_data.as_bytes()) else {
                return std::ptr::null_mut();
            };
            // Transfers a refcount-1 `SkData*` owned by caller's `NvSkDataSp` (`sk_sp<SkData>`).
            PointerWrapper::unwrap(Data::new_copy(&val)).cast::<c_void>()
        })
        .unwrap_or(std::ptr::null_mut())
    }

    unsafe extern "C" fn cb_store(ctx: *mut c_void, key: *const c_void, data: *const c_void) {
        if ctx.is_null() || key.is_null() || data.is_null() {
            return;
        }
        let _ = std::panic::catch_unwind(|| {
            // SAFETY: `ctx` is a leaked `'static` `DiskShaderCache`; `key`/`data` are live `SkData*`.
            let (cache, key_data, val_data) = unsafe {
                (&*ctx.cast::<DiskShaderCache>(), borrow_sk_data(key), borrow_sk_data(data))
            };
            let (Some(key_data), Some(val_data)) = (key_data, val_data) else {
                return;
            };
            cache.store_bytes(key_data.as_bytes(), val_data.as_bytes());
        });
    }

    struct AttachedHandle {
        cache: &'static DiskShaderCache,
        cpp_ptr: usize,
    }

    static REGISTRY: OnceLock<Mutex<HashMap<PathBuf, AttachedHandle>>> = OnceLock::new();

    pub(super) fn get_or_open_native(path: PathBuf) -> Option<(&'static DiskShaderCache, *mut c_void)> {
        if !verify_skia_abi() {
            return None;
        }
        let reg = REGISTRY.get_or_init(|| Mutex::new(HashMap::new()));
        let mut guard = reg.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(h) = guard.get(&path) {
            return Some((h.cache, h.cpp_ptr as *mut c_void));
        }
        let cache: &'static DiskShaderCache = Box::leak(Box::new(DiskShaderCache::open(path.clone())));
        // SAFETY: `cache` is `'static` and lives until process exit (outliving all DirectContexts).
        let cpp_ptr = unsafe {
            nv_skia_persistent_cache_create(
                std::ptr::from_ref(cache) as *mut c_void,
                cb_load,
                cb_store,
            )
        };
        if cpp_ptr.is_null() {
            return None;
        }
        guard.insert(path, AttachedHandle { cache, cpp_ptr: cpp_ptr as usize });
        Some((cache, cpp_ptr))
    }

    /// Attaches `cpp_ptr` to `opts.persistent_cache` (verified private slot in `ContextOptions`).
    pub(super) fn attach_to_options(opts: &mut ContextOptions, cpp_ptr: *mut c_void) {
        // SAFETY: `ContextOptions` is `#[repr(C)]`, and `verify_skia_abi()` verified that
        // `minimum_staging_buffer_size` sits at `5 * ptr_size` and the slot at `3 * ptr_size`
        // starts null, matching `skia-bindings` `GrContextOptions::fPersistentCache`.
        unsafe {
            let slot = std::ptr::from_mut(opts)
                .cast::<u8>()
                .add(CONTEXT_OPTIONS_PERSISTENT_CACHE_OFFSET)
                .cast::<*mut c_void>();
            *slot = cpp_ptr;
        }
    }

    pub(super) fn flush_all_native() {
        let Some(reg) = REGISTRY.get() else {
            return;
        };
        let has_dirty = reg
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .any(|h| h.cache.is_dirty());
        if !has_dirty {
            return;
        }
        static FLUSH_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
        if FLUSH_IN_FLIGHT
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        // Offload up to 8 MiB encode + atomic write + rename to a background thread so
        // swapchain teardown never stalls the UI thread.
        if std::thread::Builder::new()
            .name("nv-skia-pso-flush".into())
            .spawn(move || {
                loop {
                    let dirty_caches: Vec<&'static DiskShaderCache> = reg
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .values()
                        .map(|h| h.cache)
                        .filter(|c| c.is_dirty())
                        .collect();
                    if dirty_caches.is_empty() {
                        FLUSH_IN_FLIGHT.store(false, Ordering::Release);
                        let still_dirty = reg
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .values()
                            .any(|h| h.cache.is_dirty());
                        if !still_dirty
                            || FLUSH_IN_FLIGHT
                                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                                .is_err()
                        {
                            break;
                        }
                        continue;
                    }
                    let mut any_err = false;
                    for c in dirty_caches {
                        if c.flush().is_err() {
                            any_err = true;
                        }
                    }
                    if any_err {
                        FLUSH_IN_FLIGHT.store(false, Ordering::Release);
                        break;
                    }
                }
            })
            .is_err()
        {
            FLUSH_IN_FLIGHT.store(false, Ordering::Release);
        }
    }

    #[cfg(test)]
    pub(super) fn stats_for_path(path: &Path) -> Option<PersistentCacheStats> {
        let reg = REGISTRY.get()?;
        reg.lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(path)
            .map(|h| h.cache.stats())
    }
}

/// Attaches the process-wide on-disk `PersistentCache` for `(backend, device_name)` onto `opts`.
pub(crate) fn attach_persistent_cache(
    opts: &mut ContextOptions,
    backend: &str,
    device_name: &str,
) {
    if persistent_cache_disabled() {
        return;
    }
    #[cfg(all(any(feature = "skia-metal", feature = "skia-vulkan"), unix))]
    if let Some(dir) = default_cache_dir() {
        let path = cache_file_path(&dir, backend, device_name);
        if let Some((_, cpp_ptr)) = native_bridge::get_or_open_native(path) {
            native_bridge::attach_to_options(opts, cpp_ptr);
        }
    }
    #[cfg(not(all(any(feature = "skia-metal", feature = "skia-vulkan"), unix)))]
    {
        let _ = (opts, backend, device_name);
    }
}

/// Flushes any dirty on-disk shader caches atomically to disk.
pub(crate) fn flush_persistent_cache() {
    #[cfg(all(any(feature = "skia-metal", feature = "skia-vulkan"), unix))]
    native_bridge::flush_all_native();
}

#[cfg(all(test, any(feature = "skia-metal", feature = "skia-vulkan"), unix))]
pub(crate) fn attach_persistent_cache_at_path(
    opts: &mut ContextOptions,
    path: PathBuf,
) -> Option<&'static DiskShaderCache> {
    let (cache, cpp_ptr) = native_bridge::get_or_open_native(path)?;
    native_bridge::attach_to_options(opts, cpp_ptr);
    Some(cache)
}

#[cfg(all(test, any(feature = "skia-metal", feature = "skia-vulkan"), unix))]
pub(crate) fn verify_skia_abi() -> bool {
    native_bridge::verify_skia_abi()
}

#[cfg(all(test, any(feature = "skia-metal", feature = "skia-vulkan"), unix))]
pub(crate) fn persistent_cache_stats_for_path(path: &Path) -> Option<PersistentCacheStats> {
    native_bridge::stats_for_path(path)
}
