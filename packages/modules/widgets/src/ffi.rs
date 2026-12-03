//! Stateless Provider & Scoped Batch Scene C ABI (`include/nve_widgets_scene.h`).
//!
//! All 10 `extern "C"` entry points are thread-safe, catch panics before crossing FFI, enforce
//! owner `ThreadId` confinement on `NveWidgetBatch`, and use explicit `WidgetRuntime::install`
//! via `OnceLock` (zero static-init registration).

use core::ffi::{c_char, CStr};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, RwLock};
use std::thread::ThreadId;

use nve_abi::{NveBufferSlice, NveRuntimeStatus, NveSceneView};
use nve_codec::{ByteReader, NveDecode, NveEncode};
use nve_store::ResourceId;

use crate::producer::{WidgetBatchSession, WidgetEntryInput, WidgetError, WidgetFamily, WidgetProducer};
use crate::publisher::WidgetScenePublisher;
use crate::router::{
    DispatchError, HttpActionCompletion, WidgetActionRequest, WidgetActionResult,
    WidgetActionRouter,
};

/// Process-wide installed widget runtime backing the stateless C ABI entry points.
pub struct WidgetRuntime {
    producer: Arc<dyn WidgetProducer>,
    router: Arc<WidgetActionRouter>,
}

static RUNTIME: OnceLock<WidgetRuntime> = OnceLock::new();
static CONTAINER_DIR: RwLock<Option<PathBuf>> = RwLock::new(None);

impl WidgetRuntime {
    /// Creates a runtime from a thread-safe [`WidgetProducer`] and [`WidgetActionRouter`].
    pub fn new(producer: Arc<dyn WidgetProducer>, router: Arc<WidgetActionRouter>) -> Self {
        Self { producer, router }
    }

    /// Installs the global widget runtime once (zero static-init).
    ///
    /// Returns `Err(runtime)` if a runtime was already installed in this process.
    pub fn install(runtime: Self) -> Result<(), Self> {
        RUNTIME.set(runtime)
    }

    /// Returns the installed global runtime, if any.
    #[inline]
    pub fn get() -> Option<&'static Self> {
        RUNTIME.get()
    }

    #[inline]
    pub fn producer(&self) -> &dyn WidgetProducer {
        self.producer.as_ref()
    }

    #[inline]
    pub fn router(&self) -> &WidgetActionRouter {
        self.router.as_ref()
    }

    /// Returns the configured shared container directory for `widget-state.nve` and `outbox/`.
    pub fn container_dir() -> Option<PathBuf> {
        CONTAINER_DIR
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Configures the shared container directory for `widget-state.nve` and `outbox/`.
    pub fn set_container_dir(dir: PathBuf) {
        let mut guard = CONTAINER_DIR.write().unwrap_or_else(|e| e.into_inner());
        *guard = Some(dir);
    }
}

/// Opaque thread-confined render batch exposed as `NveWidgetBatch*` in `include/nve_widgets_scene.h`.
pub struct NveWidgetBatch {
    owner_thread: ThreadId,
    kind: String,
    family: WidgetFamily,
    config: Vec<u8>,
    session: Box<dyn WidgetBatchSession>,
    publisher: WidgetScenePublisher,
}

impl NveWidgetBatch {
    /// Creates a new batch directly from a [`WidgetProducer`] (also used by Rust tests without
    /// touching the global `OnceLock`).
    pub fn begin_with(
        producer: &dyn WidgetProducer,
        kind: &str,
        family: WidgetFamily,
        config: &[u8],
    ) -> Result<Box<Self>, WidgetError> {
        let session = producer.begin_batch(kind, family, config)?;
        Ok(Box::new(Self {
            owner_thread: std::thread::current().id(),
            kind: kind.to_owned(),
            family,
            config: config.to_vec(),
            session,
            publisher: WidgetScenePublisher::new(),
        }))
    }

    /// Renders one entry on the owning thread and publishes a borrowed `NveSceneView`.
    pub fn render_entry_view(
        &mut self,
        effective_epoch_s: i64,
        state_bytes: &[u8],
    ) -> Result<&NveSceneView, WidgetError> {
        if std::thread::current().id() != self.owner_thread {
            return Err(WidgetError::WrongThread);
        }
        let input = WidgetEntryInput {
            kind: &self.kind,
            family: self.family,
            config: &self.config,
            effective_epoch_s,
            state_bytes,
        };
        let store = self.session.render_entry(&input)?;
        self.publisher.publish(store)
    }

    /// Looks up a live borrowed resource payload from the current frame on the owning thread.
    pub fn resource_payload(&self, resource_id: u32) -> Result<(u64, &[u8]), NveRuntimeStatus> {
        if std::thread::current().id() != self.owner_thread {
            return Err(NveRuntimeStatus::Busy);
        }
        let Some(store) = self.session.current_store() else {
            return Err(NveRuntimeStatus::NotFound);
        };
        let rid = ResourceId(resource_id);
        if rid.is_none() {
            return Err(NveRuntimeStatus::InvalidArg);
        }
        let resources = store.resources();
        let Some(kind) = resources.kind(rid) else {
            return Err(NveRuntimeStatus::NotFound);
        };
        let Some(bytes) = resources.payload_bytes(rid) else {
            return Err(NveRuntimeStatus::NotFound);
        };
        Ok((kind.0, bytes))
    }
}

fn alloc_owned_slice(bytes: Vec<u8>) -> NveBufferSlice {
    if bytes.is_empty() {
        return NveBufferSlice::EMPTY;
    }
    let boxed: Box<[u8]> = bytes.into_boxed_slice();
    let len = boxed.len();
    let ptr = Box::into_raw(boxed) as *const u8;
    NveBufferSlice { ptr, len }
}

unsafe fn read_c_str<'a>(ptr: *const c_char) -> Option<&'a str> {
    if ptr.is_null() {
        return None;
    }
    // SAFETY: caller upholds C string validity for non-null `ptr`.
    unsafe { CStr::from_ptr(ptr) }.to_str().ok()
}

unsafe fn read_bytes<'a>(ptr: *const u8, len: u32) -> Option<&'a [u8]> {
    // SAFETY: caller guarantees `ptr` is valid for `len` bytes when `len > 0`;
    // `NveBufferSlice::try_as_slice` checks null, zero length, and `len <= isize::MAX as usize`.
    unsafe {
        NveBufferSlice {
            ptr,
            len: len as usize,
        }
        .try_as_slice()
    }
}

#[inline]
unsafe fn write_status(out_status: *mut i32, status: NveRuntimeStatus) {
    if !out_status.is_null() {
        // SAFETY: non-null caller-provided out pointer.
        unsafe { *out_status = status as i32 };
    }
}

fn current_container_dir() -> Result<PathBuf, NveRuntimeStatus> {
    WidgetRuntime::container_dir().ok_or(NveRuntimeStatus::Error)
}

/// 1. Configures the shared container directory for `widget-state.nve` and `outbox/`.
///
/// # Safety
/// `container_dir` must be NULL or a valid NUL-terminated UTF-8 C string for the duration of the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_widget_configure_container(container_dir: *const c_char) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `read_c_str` validates null and UTF-8.
        let Some(dir) = (unsafe { read_c_str(container_dir) }) else {
            return NveRuntimeStatus::InvalidArg as i32;
        };
        if dir.is_empty() {
            return NveRuntimeStatus::InvalidArg as i32;
        }
        WidgetRuntime::set_container_dir(PathBuf::from(dir));
        NveRuntimeStatus::Ok as i32
    }))
    .unwrap_or(NveRuntimeStatus::Panic as i32)
}

/// 2. Computes timeline metadata (`WidgetTimelineMeta`) into an owned buffer.
///
/// # Safety
/// `kind` must be a valid NUL-terminated C string; `cfg` must be valid for `cfg_len` bytes when
/// `cfg_len > 0`; `out_meta` must be a valid writable pointer to an `NveBufferSlice`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_widget_get_timeline(
    kind: *const c_char,
    family: u8,
    cfg: *const u8,
    cfg_len: u32,
    out_meta: *mut NveBufferSlice,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if out_meta.is_null() {
            return NveRuntimeStatus::InvalidArg as i32;
        }
        // SAFETY: validated non-null `out_meta`.
        unsafe { *out_meta = NveBufferSlice::EMPTY };

        let Some(rt) = RUNTIME.get() else {
            return NveRuntimeStatus::Error as i32;
        };
        // SAFETY: `read_c_str` validates null and UTF-8.
        let Some(kind_str) = (unsafe { read_c_str(kind) }) else {
            return NveRuntimeStatus::InvalidArg as i32;
        };
        let Some(family) = WidgetFamily::try_from_word(u32::from(family)) else {
            return NveRuntimeStatus::InvalidArg as i32;
        };
        // SAFETY: `read_bytes` validates null when `cfg_len > 0`.
        let Some(cfg_slice) = (unsafe { read_bytes(cfg, cfg_len) }) else {
            return NveRuntimeStatus::InvalidArg as i32;
        };

        let meta = match rt.producer.get_timeline(kind_str, family, cfg_slice) {
            Ok(m) => m,
            Err(e) => return e.to_runtime_status() as i32,
        };
        let encoded = match meta.encode_to_vec() {
            Ok(b) => b,
            Err(_) => return NveRuntimeStatus::Error as i32,
        };
        // SAFETY: `out_meta` checked non-null above.
        unsafe { *out_meta = alloc_owned_slice(encoded) };
        NveRuntimeStatus::Ok as i32
    }))
    .unwrap_or(NveRuntimeStatus::Panic as i32)
}

/// 3. Dispatches a binary-encoded `WidgetActionRequest`, writing `WidgetActionResult` into `out_result`.
///
/// # Safety
/// `req_ptr` must be valid for `req_len` bytes when `req_len > 0`; `out_result` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_widget_dispatch_action(
    req_ptr: *const u8,
    req_len: u32,
    out_result: *mut NveBufferSlice,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if out_result.is_null() {
            return NveRuntimeStatus::InvalidArg as i32;
        }
        // SAFETY: validated non-null `out_result`.
        unsafe { *out_result = NveBufferSlice::EMPTY };

        let Some(rt) = RUNTIME.get() else {
            return NveRuntimeStatus::Error as i32;
        };
        let container_dir = match current_container_dir() {
            Ok(d) => d,
            Err(status) => return status as i32,
        };
        // SAFETY: validated by `read_bytes`.
        let Some(req_bytes) = (unsafe { read_bytes(req_ptr, req_len) }) else {
            return NveRuntimeStatus::InvalidArg as i32;
        };
        let mut r = ByteReader::new(req_bytes);
        let Ok(req) = WidgetActionRequest::decode(&mut r) else {
            return NveRuntimeStatus::InvalidArg as i32;
        };
        if r.remaining() != 0 {
            return NveRuntimeStatus::InvalidArg as i32;
        }

        let result = match rt.router.dispatch(&container_dir, &req) {
            Ok(res) => res,
            Err(DispatchError::SchemaMismatch { action_id, .. }) => {
                let reload_kind = rt
                    .router
                    .lookup_spec(action_id)
                    .map(|s| s.reload_kind.to_owned());
                WidgetActionResult::SchemaMismatch { reload_kind }
            }
            Err(DispatchError::UnknownAction(_)) => return NveRuntimeStatus::NotFound as i32,
            Err(DispatchError::MissingToggleValue | DispatchError::Codec(_)) => {
                return NveRuntimeStatus::InvalidArg as i32;
            }
            Err(DispatchError::Outbox(_) | DispatchError::DuplicateActionId { .. }) => {
                return NveRuntimeStatus::Io as i32;
            }
        };

        let Ok(encoded) = result.encode_to_vec() else {
            return NveRuntimeStatus::Error as i32;
        };
        // SAFETY: `out_result` checked non-null above.
        unsafe { *out_result = alloc_owned_slice(encoded) };
        NveRuntimeStatus::Ok as i32
    }))
    .unwrap_or(NveRuntimeStatus::Panic as i32)
}

/// 4. Completes an OS-native HTTP request returned by `WidgetActionResult::PerformHttp`.
///
/// # Safety
/// `resp_ptr` must be valid for `resp_len` bytes when `resp_len > 0`; `out_result` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_widget_complete_http_action(
    resp_ptr: *const u8,
    resp_len: u32,
    out_result: *mut NveBufferSlice,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if out_result.is_null() {
            return NveRuntimeStatus::InvalidArg as i32;
        }
        // SAFETY: validated non-null `out_result`.
        unsafe { *out_result = NveBufferSlice::EMPTY };

        let Some(rt) = RUNTIME.get() else {
            return NveRuntimeStatus::Error as i32;
        };
        let container_dir = match current_container_dir() {
            Ok(d) => d,
            Err(status) => return status as i32,
        };
        // SAFETY: validated by `read_bytes`.
        let Some(resp_bytes) = (unsafe { read_bytes(resp_ptr, resp_len) }) else {
            return NveRuntimeStatus::InvalidArg as i32;
        };
        let mut r = ByteReader::new(resp_bytes);
        let Ok(completion) = HttpActionCompletion::decode(&mut r) else {
            return NveRuntimeStatus::InvalidArg as i32;
        };
        if r.remaining() != 0 {
            return NveRuntimeStatus::InvalidArg as i32;
        }

        let result = match rt
            .router
            .complete_http_action(&container_dir, &completion, 0)
        {
            Ok(res) => res,
            Err(_) => return NveRuntimeStatus::Io as i32,
        };
        let Ok(encoded) = result.encode_to_vec() else {
            return NveRuntimeStatus::Error as i32;
        };
        // SAFETY: `out_result` checked non-null above.
        unsafe { *out_result = alloc_owned_slice(encoded) };
        NveRuntimeStatus::Ok as i32
    }))
    .unwrap_or(NveRuntimeStatus::Panic as i32)
}

/// 5. Lists v1 configuration picker options (`Vec<WidgetConfigOption>`) into an owned buffer.
///
/// # Safety
/// `kind` must be a valid NUL-terminated C string; `query` must be NULL or a valid C string;
/// `out_options` must be a valid writable pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_widget_list_config_options(
    kind: *const c_char,
    query: *const c_char,
    out_options: *mut NveBufferSlice,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if out_options.is_null() {
            return NveRuntimeStatus::InvalidArg as i32;
        }
        // SAFETY: validated non-null `out_options`.
        unsafe { *out_options = NveBufferSlice::EMPTY };

        let Some(rt) = RUNTIME.get() else {
            return NveRuntimeStatus::Error as i32;
        };
        // SAFETY: validated by `read_c_str`.
        let Some(kind_str) = (unsafe { read_c_str(kind) }) else {
            return NveRuntimeStatus::InvalidArg as i32;
        };
        let query_str = if query.is_null() {
            ""
        } else {
            // SAFETY: non-null `query` checked above.
            let Some(q) = (unsafe { read_c_str(query) }) else {
                return NveRuntimeStatus::InvalidArg as i32;
            };
            q
        };

        let options = match rt.producer.list_config_options(kind_str, query_str) {
            Ok(o) => o,
            Err(e) => return e.to_runtime_status() as i32,
        };
        let Ok(encoded) = options.encode_to_vec() else {
            return NveRuntimeStatus::Error as i32;
        };
        // SAFETY: `out_options` checked non-null above.
        unsafe { *out_options = alloc_owned_slice(encoded) };
        NveRuntimeStatus::Ok as i32
    }))
    .unwrap_or(NveRuntimeStatus::Panic as i32)
}

/// 6. Releases an owned buffer returned by the stateless provider C ABI functions.
///
/// # Safety
/// `buf` must be `{ NULL, 0 }` or an owned buffer returned by this crate's provider functions,
/// freed at most once. NEVER pass a borrowed slice from `nve_widget_batch_resource_payload`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_widget_free_buffer(buf: NveBufferSlice) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if buf.ptr.is_null() || buf.len == 0 {
            return;
        }
        let slice_ptr = core::ptr::slice_from_raw_parts_mut(buf.ptr.cast_mut(), buf.len);
        // SAFETY: `buf` was allocated by `alloc_owned_slice` via `Box<[u8]>::into_raw`.
        drop(unsafe { Box::from_raw(slice_ptr) });
    }));
}

/// 7. Begins a scoped, thread-confined render batch.
///
/// # Safety
/// `kind` must be a valid NUL-terminated C string; `cfg` must be valid for `cfg_len` bytes when
/// `cfg_len > 0`; `out_status` must be NULL or a valid writable pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_widget_batch_begin(
    kind: *const c_char,
    family: u8,
    cfg: *const u8,
    cfg_len: u32,
    out_status: *mut i32,
) -> *mut NveWidgetBatch {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(rt) = RUNTIME.get() else {
            // SAFETY: null-checked inside `write_status`.
            unsafe { write_status(out_status, NveRuntimeStatus::Error) };
            return core::ptr::null_mut();
        };
        // SAFETY: `read_c_str` validates null and UTF-8.
        let Some(kind_str) = (unsafe { read_c_str(kind) }) else {
            // SAFETY: null-checked inside `write_status`.
            unsafe { write_status(out_status, NveRuntimeStatus::InvalidArg) };
            return core::ptr::null_mut();
        };
        let Some(family) = WidgetFamily::try_from_word(u32::from(family)) else {
            // SAFETY: null-checked inside `write_status`.
            unsafe { write_status(out_status, NveRuntimeStatus::InvalidArg) };
            return core::ptr::null_mut();
        };
        // SAFETY: `read_bytes` validates null when `cfg_len > 0`.
        let Some(cfg_slice) = (unsafe { read_bytes(cfg, cfg_len) }) else {
            // SAFETY: null-checked inside `write_status`.
            unsafe { write_status(out_status, NveRuntimeStatus::InvalidArg) };
            return core::ptr::null_mut();
        };

        match NveWidgetBatch::begin_with(rt.producer.as_ref(), kind_str, family, cfg_slice) {
            Ok(batch) => {
                // SAFETY: null-checked inside `write_status`.
                unsafe { write_status(out_status, NveRuntimeStatus::Ok) };
                Box::into_raw(batch)
            }
            Err(e) => {
                // SAFETY: null-checked inside `write_status`.
                unsafe { write_status(out_status, e.to_runtime_status()) };
                core::ptr::null_mut()
            }
        }
    }))
    .unwrap_or_else(|_| {
        // SAFETY: null-checked inside `write_status`.
        unsafe { write_status(out_status, NveRuntimeStatus::Panic) };
        core::ptr::null_mut()
    })
}

/// 8. Renders one timeline entry inside `batch` and returns a borrowed `*const NveSceneView`.
///
/// # Safety
/// `batch` must be NULL or a live pointer returned by `nve_widget_batch_begin` on the current
/// thread; `state_ptr` must be valid for `state_len` bytes when `state_len > 0`; `out_status`
/// must be NULL or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_widget_batch_render(
    batch: *mut NveWidgetBatch,
    effective_epoch_s: i64,
    state_ptr: *const u8,
    state_len: u32,
    out_status: *mut i32,
) -> *const NveSceneView {
    catch_unwind(AssertUnwindSafe(|| {
        if batch.is_null() {
            // SAFETY: null-checked inside `write_status`.
            unsafe { write_status(out_status, NveRuntimeStatus::InvalidArg) };
            return core::ptr::null();
        }
        // SAFETY: `batch` is a valid non-null handle created by `nve_widget_batch_begin`; read
        // immutable `owner_thread` via raw pointer BEFORE forming any `&mut NveWidgetBatch`.
        let owner = unsafe { core::ptr::addr_of!((*batch).owner_thread).read() };
        if owner != std::thread::current().id() {
            // SAFETY: null-checked inside `write_status`.
            unsafe { write_status(out_status, NveRuntimeStatus::Busy) };
            return core::ptr::null();
        }
        // SAFETY: `read_bytes` validates null and `isize::MAX` when `state_len > 0`.
        let Some(state_slice) = (unsafe { read_bytes(state_ptr, state_len) }) else {
            // SAFETY: null-checked inside `write_status`.
            unsafe { write_status(out_status, NveRuntimeStatus::InvalidArg) };
            return core::ptr::null();
        };
        // SAFETY: non-null `batch` verified to be on its owning thread above.
        let batch_ref = unsafe { &mut *batch };
        match batch_ref.render_entry_view(effective_epoch_s, state_slice) {
            Ok(view) => {
                // SAFETY: null-checked inside `write_status`.
                unsafe { write_status(out_status, NveRuntimeStatus::Ok) };
                view as *const NveSceneView
            }
            Err(e) => {
                // SAFETY: null-checked inside `write_status`.
                unsafe { write_status(out_status, e.to_runtime_status()) };
                core::ptr::null()
            }
        }
    }))
    .unwrap_or_else(|_| {
        // SAFETY: null-checked inside `write_status`.
        unsafe { write_status(out_status, NveRuntimeStatus::Panic) };
        core::ptr::null()
    })
}

/// 9. Returns a **borrowed** flat resource payload from the current frame of `batch`.
///
/// The returned `NveBufferSlice` MUST NOT be passed to `nve_widget_free_buffer`; it stays valid
/// only until the next `nve_widget_batch_render` or `nve_widget_batch_end`.
///
/// # Safety
/// `batch` must be NULL or a live pointer created by `nve_widget_batch_begin` on the current
/// thread; `out_kind` and `out_payload` must be valid writable pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_widget_batch_resource_payload(
    batch: *const NveWidgetBatch,
    resource_id: u32,
    out_kind: *mut u64,
    out_payload: *mut NveBufferSlice,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if batch.is_null() || out_kind.is_null() || out_payload.is_null() {
            return NveRuntimeStatus::InvalidArg as i32;
        }
        // SAFETY: validated non-null output pointers.
        unsafe {
            *out_kind = 0;
            *out_payload = NveBufferSlice::EMPTY;
        }
        // SAFETY: `batch` is a valid non-null handle created by `nve_widget_batch_begin`; read
        // immutable `owner_thread` via raw pointer BEFORE forming any `&NveWidgetBatch`.
        let owner = unsafe { core::ptr::addr_of!((*batch).owner_thread).read() };
        if owner != std::thread::current().id() {
            return NveRuntimeStatus::Busy as i32;
        }
        // SAFETY: non-null `batch` verified to be on its owning thread above.
        let batch_ref = unsafe { &*batch };
        match batch_ref.resource_payload(resource_id) {
            Ok((kind, bytes)) => {
                // SAFETY: `out_kind` and `out_payload` checked non-null above.
                unsafe {
                    *out_kind = kind;
                    *out_payload = NveBufferSlice::from_slice(bytes);
                }
                NveRuntimeStatus::Ok as i32
            }
            Err(status) => status as i32,
        }
    }))
    .unwrap_or(NveRuntimeStatus::Panic as i32)
}

/// 10. Destroys a render batch on its owning thread. Safe no-op on NULL.
///
/// # Safety
/// `batch` must be NULL or a live pointer returned by `nve_widget_batch_begin` on the current
/// thread and must not be used again after this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_widget_batch_end(batch: *mut NveWidgetBatch) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if batch.is_null() {
            return;
        }
        // SAFETY: `batch` was allocated by `nve_widget_batch_begin` via `Box::into_raw`; read
        // immutable `owner_thread` via raw pointer before forming any reference or freeing.
        let owner = unsafe { core::ptr::addr_of!((*batch).owner_thread).read() };
        assert_eq!(
            std::thread::current().id(),
            owner,
            "nve_widget_batch_end must be called on the thread that called nve_widget_batch_begin"
        );
        // SAFETY: ownership verified on owner thread.
        drop(unsafe { Box::from_raw(batch) });
    }));
}
