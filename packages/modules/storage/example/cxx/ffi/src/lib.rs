//! Direct-FFI `cdylib` exposing `nv_mod_storage_*` (native + `wasm32`) and runtime-router
//! registration hooks for `packages/modules/storage`.

#[cfg(not(target_arch = "wasm32"))]
use core::ffi::c_void;

use nativeview_abi::{BatchError, NvModStatus};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_abi::{InterfaceId, NvDirectWireBridgeFn};
use nativeview_storage::{DirectStorageEngine, StorageHybrid};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_storage::{
    StorageRuntimeServiceHandle, NV_MOD_STORAGE_SCHEMA_HASH, NV_MOD_STORAGE_SERVICE_ID,
};

/// Storage instance exported via `export_storage_direct!`.
///
/// On native targets, reads `NV_STORAGE_DATA_DIR` at creation time to back namespaces with on-disk
/// crash-safe WAL files, falling back to an in-memory store when unset or empty. On `wasm32`, uses
/// the crash-safe in-memory WAL engine.
pub struct ShowcaseStorage(DirectStorageEngine);

impl Default for ShowcaseStorage {
    fn default() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let engine = match std::env::var_os("NV_STORAGE_DATA_DIR") {
            Some(dir) if !dir.is_empty() => DirectStorageEngine::with_root_dir(dir),
            _ => DirectStorageEngine::in_memory(),
        };
        #[cfg(target_arch = "wasm32")]
        let engine = DirectStorageEngine::in_memory();
        Self(engine)
    }
}

impl StorageHybrid for ShowcaseStorage {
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

nativeview_storage::export_storage_direct!(ShowcaseStorage);

#[cfg(target_arch = "wasm32")]
nativeview_abi::export_wasm_direct_alloc!();

#[cfg(not(target_arch = "wasm32"))]
type RegisterHostOpsFn = unsafe extern "C" fn(InterfaceId, u64, *const c_void, usize) -> i32;
#[cfg(not(target_arch = "wasm32"))]
type UnregisterHostOpsFn = unsafe extern "C" fn(InterfaceId, u64, *const c_void) -> u32;
#[cfg(not(target_arch = "wasm32"))]
type RegisterWireBridgeFn = unsafe extern "C" fn(InterfaceId, u64, NvDirectWireBridgeFn) -> i32;

/// Creates a Rust [`DirectStorageEngine`] (on-disk WAL when `data_dir` is non-empty, else
/// in-memory) and registers it into an external `libnv_runtime` instance via its exported
/// `nv_runtime_register_host_ops` and `nv_runtime_register_wire_bridge` symbols.
///
/// Returns an opaque handle that must be released with [`nv_storage_runtime_service_unregister`],
/// or null on error.
///
/// # Safety
/// `reg_ops` and `reg_bridge` must be valid function pointers from `libnv_runtime`. When
/// `data_dir_len > 0`, `data_dir_ptr` must point to valid UTF-8 bytes of length `data_dir_len`.
#[cfg(not(target_arch = "wasm32"))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_storage_runtime_service_register(
    reg_ops: RegisterHostOpsFn,
    reg_bridge: RegisterWireBridgeFn,
    data_dir_ptr: *const u8,
    data_dir_len: usize,
) -> *mut c_void {
    let engine = if data_dir_len > 0 && !data_dir_ptr.is_null() {
        // SAFETY: Caller guarantees `data_dir_ptr..data_dir_len` is valid for this call.
        let bytes = unsafe { core::slice::from_raw_parts(data_dir_ptr, data_dir_len) };
        let Ok(dir) = core::str::from_utf8(bytes) else {
            return core::ptr::null_mut();
        };
        DirectStorageEngine::with_root_dir(dir)
    } else {
        DirectStorageEngine::in_memory()
    };
    let handle = Box::new(StorageRuntimeServiceHandle::new(engine));
    let iface = InterfaceId(NV_MOD_STORAGE_SERVICE_ID.0);
    // SAFETY: `handle` remains pinned until `nv_storage_runtime_service_unregister` drains leases.
    let reg_rc = unsafe {
        reg_ops(
            iface,
            NV_MOD_STORAGE_SCHEMA_HASH,
            handle.ops_ptr(),
            StorageRuntimeServiceHandle::ops_size(),
        )
    };
    if reg_rc != NvModStatus::Ok.as_i32() {
        return core::ptr::null_mut();
    }
    // SAFETY: `wire_bridge()` is a static function pointer valid for the lifetime of this library.
    let bridge_rc = unsafe {
        reg_bridge(
            iface,
            NV_MOD_STORAGE_SCHEMA_HASH,
            StorageRuntimeServiceHandle::wire_bridge(),
        )
    };
    if bridge_rc != NvModStatus::Ok.as_i32() {
        return core::ptr::null_mut();
    }
    Box::into_raw(handle).cast::<c_void>()
}

/// Unregisters a handle previously created by [`nv_storage_runtime_service_register`] from
/// `libnv_runtime` (waiting for in-flight leases to drain) and drops the Rust storage engine.
///
/// # Safety
/// `unreg_ops` must be `libnv_runtime`'s `nv_runtime_unregister_host_ops`, and `handle` must come
/// from [`nv_storage_runtime_service_register`] (called at most once per handle).
#[cfg(not(target_arch = "wasm32"))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_storage_runtime_service_unregister(
    unreg_ops: UnregisterHostOpsFn,
    handle: *mut c_void,
) {
    if handle.is_null() {
        return;
    }
    // SAFETY: `handle` came from `Box::into_raw` in `nv_storage_runtime_service_register`.
    let boxed = unsafe { Box::from_raw(handle.cast::<StorageRuntimeServiceHandle>()) };
    let iface = InterfaceId(NV_MOD_STORAGE_SERVICE_ID.0);
    // SAFETY: Drains all active host ops leases in `libnv_runtime` before `boxed` drops.
    let _ = unsafe { unreg_ops(iface, NV_MOD_STORAGE_SCHEMA_HASH, boxed.ops_ptr()) };
    drop(boxed);
}

/// JNI entry point registering a Rust [`DirectStorageEngine`] into `libnv_runtime` (from
/// `NativeRuntime.registerHostOpsPtr()` / `registerWireBridgePtr()`). Reads `NV_STORAGE_DATA_DIR`
/// for on-disk WAL backing, or uses in-memory storage when unset.
///
/// # Safety
/// `reg_ops_ptr` and `reg_bridge_ptr` must be valid function pointers from `NativeRuntime`.
#[cfg(not(target_arch = "wasm32"))]
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_nativeview_storage_StorageRuntimeBridge_nativeRegister(
    _env: *mut c_void,
    _cls: *mut c_void,
    reg_ops_ptr: i64,
    reg_bridge_ptr: i64,
) -> i64 {
    if reg_ops_ptr == 0 || reg_bridge_ptr == 0 {
        return 0;
    }
    // SAFETY: Caller passes validated function pointers from `NativeRuntime`.
    let reg_ops: RegisterHostOpsFn = unsafe { core::mem::transmute(reg_ops_ptr as usize) };
    // SAFETY: Caller passes validated function pointers from `NativeRuntime`.
    let reg_bridge: RegisterWireBridgeFn = unsafe { core::mem::transmute(reg_bridge_ptr as usize) };
    let dir = std::env::var("NV_STORAGE_DATA_DIR").unwrap_or_default();
    let dir_bytes = dir.as_bytes();
    // SAFETY: Delegates to `nv_storage_runtime_service_register` with valid UTF-8 slice.
    let handle = unsafe {
        nv_storage_runtime_service_register(
            reg_ops,
            reg_bridge,
            if dir_bytes.is_empty() {
                core::ptr::null()
            } else {
                dir_bytes.as_ptr()
            },
            dir_bytes.len(),
        )
    };
    handle as usize as i64
}

/// JNI entry point unregistering a handle returned by
/// [`Java_io_github_nativeview_storage_StorageRuntimeBridge_nativeRegister`].
///
/// # Safety
/// `unreg_ops_ptr` and `handle` must be valid pointers from `NativeRuntime` and `nativeRegister`.
#[cfg(not(target_arch = "wasm32"))]
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_nativeview_storage_StorageRuntimeBridge_nativeUnregister(
    _env: *mut c_void,
    _cls: *mut c_void,
    unreg_ops_ptr: i64,
    handle: i64,
) {
    if unreg_ops_ptr == 0 || handle == 0 {
        return;
    }
    // SAFETY: Caller passes validated function pointer from `NativeRuntime.unregisterHostOpsPtr()`.
    let unreg_ops: UnregisterHostOpsFn = unsafe { core::mem::transmute(unreg_ops_ptr as usize) };
    // SAFETY: `handle` came from `nativeRegister` and is unregistered once.
    unsafe { nv_storage_runtime_service_unregister(unreg_ops, handle as usize as *mut c_void) };
}
