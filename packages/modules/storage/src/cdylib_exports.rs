//! Loadable per-module `cdylib` and `wasm32` Direct-FFI exports for `nativeview-storage`.
//!
//! Built via `cargo xtask module build storage` (sets `NV_BUILD_RUST_MODULE=1` + `--features cdylib`).
//! On native targets, links dynamically against the shared `libnv_runtime` and auto-registers the
//! storage service on `libnv_runtime`'s router at library load time via
//! [`nativeview_abi::export_rust_module_runtime!`].

use nativeview_abi::{BatchError, NvModStatus};

use crate::direct::DirectStorageEngine;
use crate::spec::StorageHybrid;

#[cfg(not(target_arch = "wasm32"))]
mod native_config {
    use std::path::PathBuf;
    use std::sync::Mutex;

    use crate::direct::DirectStorageEngine;

    // `None` = read `NV_STORAGE_DATA_DIR`; `Some(None)` = forced in-memory; `Some(Some(p))` = dir.
    static DATA_DIR_OVERRIDE: Mutex<Option<Option<PathBuf>>> = Mutex::new(None);

    pub(super) fn set_override(dir: Option<PathBuf>) {
        let mut slot = DATA_DIR_OVERRIDE.lock().unwrap_or_else(|e| e.into_inner());
        *slot = Some(dir);
    }

    fn resolve_exclude_from_backup() -> bool {
        if let Ok(raw) = std::env::var("NV_STORAGE_EXCLUDE_FROM_BACKUP") {
            let t = raw.trim();
            return t == "1" || t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("yes");
        }
        crate::backup::apple_info_plist_exclude_from_backup()
    }

    pub(super) fn create_engine() -> DirectStorageEngine {
        let override_dir = DATA_DIR_OVERRIDE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let exclude = resolve_exclude_from_backup();
        match override_dir {
            Some(Some(dir)) => DirectStorageEngine::with_root_dir(dir).with_exclude_from_backup(exclude),
            Some(None) => DirectStorageEngine::in_memory(),
            None => match std::env::var_os("NV_STORAGE_DATA_DIR") {
                Some(dir) if !dir.is_empty() => {
                    DirectStorageEngine::with_root_dir(dir).with_exclude_from_backup(exclude)
                }
                _ => DirectStorageEngine::in_memory(),
            },
        }
    }
}

/// Storage service exported via `export_storage_direct!` on native and `wasm32` targets.
pub struct DirectStorageService(DirectStorageEngine);

impl Default for DirectStorageService {
    fn default() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let engine = native_config::create_engine();
        #[cfg(target_arch = "wasm32")]
        let engine = DirectStorageEngine::in_memory();
        Self(engine)
    }
}

impl StorageHybrid for DirectStorageService {
    fn get(&mut self, namespace: &str, key: &[u8]) -> Result<Option<Vec<u8>>, NvModStatus> {
        self.0.get(namespace, key)
    }

    fn put(&mut self, namespace: &str, key: &[u8], value: &[u8]) -> Result<(), NvModStatus> {
        self.0.put(namespace, key, value)
    }

    fn delete(&mut self, namespace: &str, key: &[u8]) -> Result<bool, NvModStatus> {
        self.0.delete(namespace, key)
    }

    fn execute_batch(
        &mut self,
        cmds: &[u8],
        on_replies: &mut dyn FnMut(&[u8]),
    ) -> Result<(), BatchError<NvModStatus>> {
        self.0.execute_batch(cmds, on_replies)
    }
}

export_storage_direct!(DirectStorageService);

#[cfg(target_arch = "wasm32")]
nativeview_abi::export_wasm_direct_alloc!();

#[cfg(not(target_arch = "wasm32"))]
mod native_runtime {
    use std::path::PathBuf;

    use nativeview_abi::{NvModStatus, RustServiceHandle};

    use super::native_config;
    use crate::runtime_service::storage_runtime_service;

    fn build_runtime_handle() -> RustServiceHandle {
        storage_runtime_service(native_config::create_engine())
    }

    nativeview_abi::export_rust_module_runtime!(
        register = nv_mod_storage_register_runtime,
        unregister = nv_mod_storage_unregister_runtime,
        reregister = nv_mod_storage_reregister_runtime,
        factory = build_runtime_handle,
    );

    /// Sets the on-disk WAL root directory (or switches to in-memory when `len == 0`) and
    /// immediately re-registers a fresh [`DirectStorageEngine`] on `libnv_runtime`, draining any
    /// in-flight leases first.
    ///
    /// # Safety
    /// When `len > 0`, `ptr` must point to valid UTF-8 bytes of length `len`.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn nv_mod_storage_set_data_dir(ptr: *const u8, len: usize) -> i32 {
        let dir = if len == 0 {
            None
        } else {
            if ptr.is_null() {
                return NvModStatus::InvalidArg.as_i32();
            }
            // SAFETY: Caller guarantees `ptr..len` is valid for the duration of this call.
            let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
            let Ok(s) = core::str::from_utf8(bytes) else {
                return NvModStatus::InvalidArg.as_i32();
            };
            Some(PathBuf::from(s))
        };
        native_config::set_override(dir);
        nv_mod_storage_reregister_runtime()
    }
}
