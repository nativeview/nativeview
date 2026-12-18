//! Single-entry versioned C ABI (`nv_runtime_get_interface`) exporting [`NvRuntimeApi`].
//!
//! Every entry point runs through a central runtime guard: null-handle rejection, panic containment,
//! and `RuntimeError` → status / thread-local `last_error` mapping live in one place.

mod app_files;
pub mod box_shape;
mod hooks;
mod host;
pub mod linking;
mod module;
pub mod scrollbar;
mod tick_hook;
pub mod wm;

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;
use std::time::Duration;

use nativeview_abi::{
    FocusMove, MemoryPressureLevel, NodeId, NvBufferSlice, NvEventBatch, NvGetInterfaceFn,
    NvMemoryTrimReport, NvRuntimeApi, NvRuntimeConfig, NvRuntimeHandle, NvRuntimeMetrics,
    NvRuntimeStatus, NvRuntimeWakeFn, NvSceneView, NvStrSlice, NvTickOutcome, SurfaceId,
    ValidatedEvents, NV_RUNTIME_ABI_VERSION, NV_RUNTIME_FLAG_HEADLESS,
    NV_RUNTIME_FLAG_OVERLAY_SCROLLBARS, NV_RUNTIME_SCHEMA_HASH,
};
use nativeview_engine::Viewport;
use nativeview_layout::FocusTraverseFlags;
use nativeview_engine::app::catch_unwind_into_slot;

use crate::app::CAbiAppAdapter;
use crate::builder::{RuntimeBuilder, RuntimeError};
use crate::surface::SurfaceRuntime;

/// Maximum time `rt_destroy` waits for concurrent readers before refusing to UAF a leaked lock.
const DESTROY_WAIT_TIMEOUT: Duration = Duration::from_secs(5);

thread_local! {
    static LAST_RUNTIME_ERROR: RefCell<String> = const { RefCell::new(String::new()) };
}

fn set_last_error(msg: impl Into<String>) {
    let s = msg.into();
    let _ = LAST_RUNTIME_ERROR.try_with(|cell| {
        if let Ok(mut slot) = cell.try_borrow_mut() {
            *slot = s;
        }
    });
}

#[inline]
fn runtime_catch_unwind<T>(op: &'static str, fallback: T, f: impl FnOnce() -> T) -> T {
    catch_unwind_into_slot(&LAST_RUNTIME_ERROR, op, fallback, f)
}

/// Host-owned opaque context pointer handed back to host callbacks (wake, text measurement).
struct SendPtr(*mut c_void);

impl SendPtr {
    #[inline]
    fn as_ptr(&self) -> *mut c_void {
        self.0
    }
}

// SAFETY: Host explicitly opts into receiving its `ctx` back from worker threads per ABI.
unsafe impl Send for SendPtr {}
// SAFETY: Host synchronizes access to its own opaque `ctx` pointer.
unsafe impl Sync for SendPtr {}

unsafe fn borrow_runtime<'a>(handle: NvRuntimeHandle) -> Option<&'a SurfaceRuntime> {
    if handle.is_null() {
        return None;
    }
    // SAFETY: Caller passes a live handle allocated by `rt_create` and not yet destroyed.
    Some(unsafe { &*(handle.cast::<SurfaceRuntime>()) })
}

/// Runs `f` against the runtime behind `handle`: null handles are `InvalidArg`, panics are
/// `Panic`, and errors set `last_error` and map to their [`NvRuntimeStatus`].
fn with_runtime(
    op: &'static str,
    handle: NvRuntimeHandle,
    f: impl FnOnce(&SurfaceRuntime) -> Result<(), RuntimeError>,
) -> i32 {
    runtime_catch_unwind(op, NvRuntimeStatus::Panic.as_i32(), || {
        // SAFETY: Caller passes a live `rt_create` handle or null (rejected here).
        let res = match unsafe { borrow_runtime(handle) } {
            Some(rt) => f(rt),
            None => Err(RuntimeError::InvalidArg("null NvRuntimeHandle")),
        };
        match res {
            Ok(()) => NvRuntimeStatus::Ok.as_i32(),
            Err(e) => {
                set_last_error(e.to_string());
                e.status().as_i32()
            }
        }
    })
}

/// Writes `value` through an optional (nullable) caller out pointer.
///
/// # Safety
/// `out` is null or valid for one write of `T`.
#[inline]
unsafe fn write_opt<T>(out: *mut T, value: T) {
    if !out.is_null() {
        // SAFETY: Non-null `out` is valid for writes per the caller contract.
        unsafe { out.write(value) };
    }
}

/// Validates a required out pointer up front, before any work runs (`InvalidArg` with `what`).
#[inline]
fn required<T>(out: *mut T, what: &'static str) -> Result<NonNull<T>, RuntimeError> {
    NonNull::new(out).ok_or(RuntimeError::InvalidArg(what))
}

/// Borrows a host byte slice (`InvalidArg` with `what` when structurally invalid).
///
/// # Safety
/// `slice` is readable for `slice.len` bytes for `'a` when structurally valid.
unsafe fn host_bytes<'a>(slice: NvBufferSlice, what: &'static str) -> Result<&'a [u8], RuntimeError> {
    // SAFETY: Forwarded caller contract.
    unsafe { slice.try_as_slice() }.ok_or(RuntimeError::InvalidArg(what))
}

unsafe extern "C" fn rt_create(config: *const NvRuntimeConfig) -> NvRuntimeHandle {
    runtime_catch_unwind("nv_runtime::create", std::ptr::null_mut(), || {
        let cfg = if config.is_null() {
            NvRuntimeConfig::default()
        } else {
            // SAFETY: Non-null `config` points to a readable `NvRuntimeConfig`.
            unsafe { *config }
        };
        let positive_or = |v: f32, fallback: f32| if v.is_finite() && v > 0.0 { v } else { fallback };
        let rt = RuntimeBuilder::new()
            .surface_id(SurfaceId::from_raw(cfg.surface_id).unwrap_or(SurfaceId::ROOT))
            .headless((cfg.flags & NV_RUNTIME_FLAG_HEADLESS) != 0)
            .overlay_scrollbars((cfg.flags & NV_RUNTIME_FLAG_OVERLAY_SCROLLBARS) != 0)
            .viewport(Viewport {
                width: positive_or(cfg.width, 800.0),
                height: positive_or(cfg.height, 600.0),
                scale_factor: positive_or(cfg.scale_factor, 1.0),
            })
            .build();
        Box::into_raw(Box::new(rt)).cast::<c_void>()
    })
}

unsafe extern "C" fn rt_destroy(handle: NvRuntimeHandle) {
    if handle.is_null() {
        return;
    }
    runtime_catch_unwind("nv_runtime::destroy", (), || {
        // SAFETY: `handle` was allocated by `rt_create` via `Box::into_raw` and is freed once.
        let rt = unsafe { &*(handle.cast::<SurfaceRuntime>()) };
        if let Err(e) = rt.check_owner_thread() {
            set_last_error(e.to_string());
            return;
        }
        // Drain and clear all host callbacks first so workers stop before reader drain.
        rt.core
            .destroyed
            .store(true, std::sync::atomic::Ordering::Release);
        rt.core.wake.clear_sink();
        rt.core.intrinsic_size.clear();
        rt.core.host_router.clear_callbacks();
        let Some(write_guard) = rt.core.lock.write_guard_timeout(DESTROY_WAIT_TIMEOUT) else {
            set_last_error(
                "destroy timed out waiting for active scene_acquire reader; leaking runtime to avoid UAF",
            );
            return;
        };
        rt.core.host_router.shutdown();
        rt.core
            .pair_connected
            .store(false, std::sync::atomic::Ordering::Release);
        // SAFETY: `write_guard` grants exclusive write access on the owner thread with no active readers.
        let res = unsafe { rt.core.take_owner_resources_locked() };
        drop(write_guard);
        rt.core.drop_owner_resources(res);
        // SAFETY: `handle` was allocated by `Box::into_raw` in `rt_create`.
        drop(unsafe { Box::from_raw(handle.cast::<SurfaceRuntime>()) });
    });
}

unsafe extern "C" fn rt_set_wake_callback(
    handle: NvRuntimeHandle,
    cb: Option<NvRuntimeWakeFn>,
    ctx: *mut c_void,
) -> i32 {
    with_runtime("nv_runtime::set_wake_callback", handle, |rt| {
        match cb {
            Some(func) => {
                let send_ctx = SendPtr(ctx);
                rt.set_wake_callback(Arc::new(move || {
                    // SAFETY: Host guarantees `func(ctx)` is valid until `clear_sink`/`destroy`
                    // returns; `WakeBridge` drains in-flight calls under its `RwLock`.
                    unsafe { func(send_ctx.as_ptr()) };
                }));
            }
            None => rt.clear_wake_callback(),
        }
        Ok(())
    })
}

unsafe extern "C" fn rt_set_viewport(
    handle: NvRuntimeHandle,
    width: f32,
    height: f32,
    scale_factor: f32,
) -> i32 {
    with_runtime("nv_runtime::set_viewport", handle, |rt| {
        rt.set_viewport_shared(Viewport {
            width,
            height,
            scale_factor,
        })
        .map(drop)
    })
}

unsafe extern "C" fn rt_attach_app_interface(
    handle: NvRuntimeHandle,
    get_iface: Option<NvGetInterfaceFn>,
) -> i32 {
    with_runtime("nv_runtime::attach_app_interface", handle, |rt| {
        rt.check_not_poisoned()?;
        rt.check_owner_thread()?;
        let Some(f) = get_iface else {
            return rt.detach_app_shared();
        };
        // Construct the adapter BEFORE resetting or replacing live surface state so a failing
        // `nv_get_interface` leaves any existing app and published view intact.
        // SAFETY: Host guarantees `f` is a valid NV `nv_get_interface` symbol.
        let adapter = unsafe { CAbiAppAdapter::from_get_interface(f, rt.core.surface_id) }?;
        rt.attach_app_shared(Box::new(adapter))
    })
}

unsafe extern "C" fn rt_submit_nv02(handle: NvRuntimeHandle, frame: NvBufferSlice) -> i32 {
    with_runtime("nv_runtime::submit_nv02", handle, |rt| {
        // SAFETY: Caller guarantees `frame` is readable for `frame.len` bytes when valid.
        let bytes = unsafe {
            host_bytes(frame, "invalid NvBufferSlice (null pointer with len > 0 or len overflow)")
        }?;
        rt.submit_nv02_shared(bytes)
    })
}

unsafe extern "C" fn rt_tick(handle: NvRuntimeHandle, dt_s: f32, out_changed: *mut u32) -> i32 {
    with_runtime("nv_runtime::tick", handle, |rt| {
        let changed = rt.tick_shared(dt_s)?;
        // SAFETY: `out_changed` is null or a valid caller out slot.
        unsafe { write_opt(out_changed, u32::from(changed)) };
        Ok(())
    })
}

unsafe extern "C" fn rt_tick_ex(
    handle: NvRuntimeHandle,
    dt_s: f32,
    now_ms: u64,
    out_outcome: *mut NvTickOutcome,
) -> i32 {
    with_runtime("nv_runtime::tick_ex", handle, |rt| {
        let outcome = rt.tick_ex_shared(dt_s, now_ms)?;
        let (demand, next_tick_ms) = outcome.demand.to_abi();
        // SAFETY: `out_outcome` is null or a valid caller out slot.
        unsafe {
            write_opt(
                out_outcome,
                NvTickOutcome {
                    changed: u32::from(outcome.changed),
                    demand,
                    next_tick_ms,
                    flags: 0,
                },
            );
        }
        Ok(())
    })
}

unsafe extern "C" fn rt_set_gesture_settings(
    handle: NvRuntimeHandle,
    settings: *const nativeview_abi::runtime::NvGestureSettings,
) -> i32 {
    with_runtime("nv_runtime::set_gesture_settings", handle, |rt| {
        if !settings.is_null() && !settings.is_aligned() {
            return Err(RuntimeError::InvalidArg("misaligned settings"));
        }
        // SAFETY: `settings` is null or an aligned, readable `NvGestureSettings` per the contract.
        let value = (!settings.is_null()).then(|| unsafe { settings.read() });
        rt.set_gesture_settings(value)
    })
}

unsafe extern "C" fn rt_notify_memory_pressure(
    handle: NvRuntimeHandle,
    level: u8,
    out_report: *mut NvMemoryTrimReport,
) -> i32 {
    with_runtime("nv_runtime::notify_memory_pressure", handle, |rt| {
        if !out_report.is_null() && !out_report.is_aligned() {
            return Err(RuntimeError::InvalidArg("misaligned out_report"));
        }
        let Some(parsed) = MemoryPressureLevel::try_from_u8(level) else {
            return Err(RuntimeError::InvalidArg(
                "invalid memory pressure level (expected 1=Moderate, 2=Background, 3=Critical)",
            ));
        };
        let report = rt.notify_memory_pressure(parsed)?;
        // SAFETY: `out_report` is null or an aligned, valid caller out slot.
        unsafe { write_opt(out_report, report.to_abi()) };
        Ok(())
    })
}

unsafe extern "C" fn rt_dispatch_events(
    handle: NvRuntimeHandle,
    batch: NvEventBatch,
    out_changed: *mut u32,
) -> i32 {
    with_runtime("nv_runtime::dispatch_events", handle, |rt| {
        // SAFETY: Caller guarantees `batch` points to valid `NvEvent`s and bytes for the call.
        let events = unsafe { ValidatedEvents::try_from_raw(batch) }.map_err(|_| {
            RuntimeError::InvalidArg("invalid NvEventBatch (null pointer, bad span or UTF-8)")
        })?;
        let changed = rt.dispatch_events_shared(events)?;
        // SAFETY: `out_changed` is null or a valid caller out slot.
        unsafe { write_opt(out_changed, u32::from(changed)) };
        Ok(())
    })
}

unsafe extern "C" fn rt_dispatch_events_ex(
    handle: NvRuntimeHandle,
    batch: NvEventBatch,
    out_changed: *mut u32,
    out_disposition: *mut u32,
) -> i32 {
    with_runtime("nv_runtime::dispatch_events_ex", handle, |rt| {
        // SAFETY: Caller guarantees `batch` points to valid `NvEvent`s and bytes for the call.
        let events = unsafe { ValidatedEvents::try_from_raw(batch) }.map_err(|_| {
            RuntimeError::InvalidArg("invalid NvEventBatch (null pointer, bad span or UTF-8)")
        })?;
        let outcome = rt.dispatch_events_with_outcome_shared(events)?;
        // SAFETY: Both out pointers are null or valid caller out slots.
        unsafe {
            write_opt(out_changed, u32::from(outcome.any_changed()));
            write_opt(out_disposition, crate::input::disposition_to_abi(outcome.disposition) | outcome.pointer.bits());
        }
        Ok(())
    })
}

unsafe extern "C" fn rt_hit_test(
    handle: NvRuntimeHandle,
    x: f32,
    y: f32,
    out_node_id: *mut NodeId,
) -> i32 {
    with_runtime("nv_runtime::hit_test", handle, |rt| {
        let out = required(out_node_id, "null out_node_id")?;
        let hit = rt.hit_test(x, y)?;
        // SAFETY: `out` is a non-null caller out slot.
        unsafe { out.write(hit.unwrap_or(NodeId::NULL)) };
        Ok(())
    })
}

unsafe extern "C" fn rt_hit_test_painted(
    handle: NvRuntimeHandle,
    x: f32,
    y: f32,
    out_node_id: *mut NodeId,
) -> i32 {
    with_runtime("nv_runtime::hit_test_painted", handle, |rt| {
        let out = required(out_node_id, "null out_node_id")?;
        let hit = rt.hit_test_painted(x, y)?;
        // SAFETY: `out` is a non-null caller out slot.
        unsafe { out.write(hit.unwrap_or(NodeId::NULL)) };
        Ok(())
    })
}

unsafe extern "C" fn rt_focus_traverse(
    handle: NvRuntimeHandle,
    current_focused: NodeId,
    direction: u8,
    flags: u32,
    out_target: *mut NodeId,
    out_flags: *mut u32,
) -> i32 {
    with_runtime("nv_runtime::focus_traverse", handle, |rt| {
        let out_target_ptr = required(out_target, "null out_target")?;
        let Some(dir) = FocusMove::try_from_u8(direction) else {
            return Err(RuntimeError::InvalidArg("invalid focus_traverse direction"));
        };
        let Some(parsed_flags) = FocusTraverseFlags::from_bits(flags) else {
            return Err(RuntimeError::InvalidArg("invalid focus_traverse flags"));
        };
        let current = (!current_focused.is_null()).then_some(current_focused);
        let outcome = rt.traverse_focus_shared(current, dir, parsed_flags)?;
        // SAFETY: `out_target_ptr` is validated non-null; `out_flags` may be null.
        unsafe {
            out_target_ptr.write(outcome.target.unwrap_or(NodeId::NULL));
            write_opt(out_flags, outcome.out_flags().bits());
        }
        Ok(())
    })
}

unsafe extern "C" fn rt_scroll_by(
    handle: NvRuntimeHandle,
    node_id: NodeId,
    dx: f32,
    dy: f32,
    out_x: *mut f32,
    out_y: *mut f32,
) -> i32 {
    with_runtime("nv_runtime::scroll_by", handle, |rt| {
        let node_id = NodeId::from_raw(node_id.raw())
            .ok_or(RuntimeError::InvalidArg("scroll target node id is null"))?;
        let (x, y) = rt.scroll_by_shared(node_id, dx, dy)?;
        // SAFETY: Both out pointers are null or valid caller out slots.
        unsafe {
            write_opt(out_x, x);
            write_opt(out_y, y);
        }
        Ok(())
    })
}

unsafe extern "C" fn rt_scene_acquire(
    handle: NvRuntimeHandle,
    out_view: *mut NvSceneView,
) -> i32 {
    with_runtime("nv_runtime::scene_acquire", handle, |rt| {
        if out_view.is_null() {
            return Err(RuntimeError::InvalidArg("null out_view"));
        }
        let guard = rt.acquire_scene()?;
        let view = *guard.view();
        // The reader lock now belongs to the host until its matching `scene_release`.
        std::mem::forget(guard);
        // SAFETY: `out_view` checked non-null above.
        unsafe { out_view.write(view) };
        Ok(())
    })
}

unsafe extern "C" fn rt_scene_release(handle: NvRuntimeHandle) -> i32 {
    with_runtime("nv_runtime::scene_release", handle, |rt| {
        if rt.release_scene_read() {
            Ok(())
        } else {
            Err(RuntimeError::InvalidArg(
                "scene_release called without matching scene_acquire",
            ))
        }
    })
}

unsafe extern "C" fn rt_get_metrics(
    handle: NvRuntimeHandle,
    out_metrics: *mut NvRuntimeMetrics,
) -> i32 {
    with_runtime("nv_runtime::get_metrics", handle, |rt| {
        let out = required(out_metrics, "null out_metrics")?;
        let m = rt.metrics()?;
        // SAFETY: `out` is a non-null caller out slot.
        unsafe { out.write(m) };
        Ok(())
    })
}

unsafe extern "C" fn rt_pair_connect(
    handle: NvRuntimeHandle,
    uri: NvStrSlice,
    token: NvStrSlice,
) -> i32 {
    with_runtime("nv_runtime::pair_connect", handle, |rt| {
        // SAFETY: Caller guarantees both slices are readable for `len` bytes when `len > 0`
        // (`NvStrSlice::as_str` validates UTF-8).
        let uri = unsafe { uri.as_str() }
            .map_err(|_| RuntimeError::InvalidArg("invalid NvStrSlice for pairing URI"))?;
        // SAFETY: As above.
        let token = unsafe { token.as_str() }
            .map_err(|_| RuntimeError::InvalidArg("invalid NvStrSlice for pairing token"))?;
        rt.pair_connect_shared(uri, token)
    })
}

unsafe extern "C" fn rt_pair_disconnect(handle: NvRuntimeHandle) -> i32 {
    with_runtime("nv_runtime::pair_disconnect", handle, SurfaceRuntime::pair_disconnect_shared)
}

unsafe extern "C" fn rt_pair_is_connected(handle: NvRuntimeHandle) -> u32 {
    runtime_catch_unwind("nv_runtime::pair_is_connected", 0, || {
        // SAFETY: `handle` is a live `rt_create` handle or null.
        unsafe { borrow_runtime(handle) }.map_or(0, |rt| u32::from(rt.pair_is_connected()))
    })
}

unsafe extern "C" fn rt_last_error(out_buf: *mut u8, cap: usize) -> usize {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        LAST_RUNTIME_ERROR
            .try_with(|cell| {
                let Ok(s) = cell.try_borrow() else {
                    return 0;
                };
                let bytes = s.as_bytes();
                if !out_buf.is_null() && cap > 0 {
                    let mut n = bytes.len().min(cap.saturating_sub(1));
                    while n > 0 && !s.is_char_boundary(n) {
                        n -= 1;
                    }
                    // SAFETY: `out_buf` is valid for `cap` bytes; `n < cap` and on a UTF-8 boundary.
                    unsafe {
                        std::ptr::copy_nonoverlapping(bytes.as_ptr(), out_buf, n);
                        *out_buf.add(n) = 0;
                    }
                }
                bytes.len()
            })
            .unwrap_or(0)
    }))
    .unwrap_or(0)
}

static RUNTIME_API: NvRuntimeApi = NvRuntimeApi {
    abi_version: NV_RUNTIME_ABI_VERSION,
    struct_size: core::mem::size_of::<NvRuntimeApi>() as u32,
    schema_hash: NV_RUNTIME_SCHEMA_HASH,
    create: rt_create,
    destroy: rt_destroy,
    set_wake_callback: rt_set_wake_callback,
    set_viewport: rt_set_viewport,
    set_paragraph_measurer: hooks::rt_set_paragraph_measurer,
    attach_app_interface: rt_attach_app_interface,
    load_app_module: app_files::rt_load_app_module,
    set_props: hooks::rt_set_props,
    drain_emitted_events: hooks::rt_drain_emitted_events,
    snapshot_state: hooks::rt_snapshot_state,
    restore_state: hooks::rt_restore_state,
    save_state_file: app_files::rt_save_state_file,
    restore_state_file: app_files::rt_restore_state_file,
    clear_state_file: app_files::rt_clear_state_file,
    apply_hot_patch: hooks::rt_apply_hot_patch,
    submit_nv02: rt_submit_nv02,
    tick: rt_tick,
    dispatch_events: rt_dispatch_events,
    hit_test: rt_hit_test,
    scroll_by: rt_scroll_by,
    scene_acquire: rt_scene_acquire,
    scene_release: rt_scene_release,
    resource_payload: hooks::rt_resource_payload,
    get_metrics: rt_get_metrics,
    pair_connect: rt_pair_connect,
    pair_disconnect: rt_pair_disconnect,
    pair_is_connected: rt_pair_is_connected,
    last_error: rt_last_error,
    measure_surface: host::rt_measure_surface,
    set_intrinsic_size_invalidated_callback: host::rt_set_intrinsic_size_invalidated_callback,
    save_frame0_file: app_files::rt_save_frame0_file,
    boot_frame0_file: app_files::rt_boot_frame0_file,
    boot_frame0_bytes: app_files::rt_boot_frame0_bytes,
    set_host_callbacks: host::rt_set_host_callbacks,
    complete_host_request: host::rt_complete_host_request,
    push_host_event: host::rt_push_host_event,
    publish_host_channel: host::rt_publish_host_channel,
    register_host_ops: crate::direct::nv_runtime_register_host_ops,
    unregister_host_ops: crate::direct::nv_runtime_unregister_host_ops,
    get_host_ops: crate::direct::nv_runtime_get_host_ops,
    direct_async_done: crate::direct::nv_runtime_direct_async_done,
    direct_event_emit: crate::direct::nv_runtime_direct_event_emit,
    direct_surface_token: host::rt_direct_surface_token,
    hit_test_painted: rt_hit_test_painted,
    module_load: module::rt_module_load,
    module_from_interface: module::rt_module_from_interface,
    module_destroy: module::rt_module_destroy,
    attach_module: module::rt_attach_module,
    module_reload: module::rt_module_reload,
    load_app_module_symbol: app_files::rt_load_app_module_symbol,
    focus_traverse: rt_focus_traverse,
    dispatch_events_ex: rt_dispatch_events_ex,
    tick_ex: rt_tick_ex,
    notify_memory_pressure: rt_notify_memory_pressure,
    set_gesture_settings: rt_set_gesture_settings,
    set_reduced_motion: tick_hook::rt_set_reduced_motion,
    add_tick_hook: tick_hook::rt_add_tick_hook,
    remove_tick_hook: tick_hook::rt_remove_tick_hook,
    set_leaf_measurer: hooks::rt_set_leaf_measurer,
    set_compositor_anim_caps: tick_hook::rt_set_compositor_anim_caps,
    invoke_host_service: host::rt_invoke_host_service,
    cancel_host_request: host::rt_cancel_host_request,
    set_host_event_callback: host::rt_set_host_event_callback,
};

/// Direct C ABI export for host-side service invocation through `RuntimeHostRouter` (or registered
/// Direct-FFI wire bridges).
///
/// # Safety
/// Arguments must satisfy the `NvRuntimeApi::invoke_host_service` C ABI contract.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn nv_runtime_invoke_host_service(
    handle: NvRuntimeHandle,
    owner_tag: u64,
    service_id: nativeview_abi::HostServiceId,
    method_id: u32,
    request: NvBufferSlice,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
    out_request_id: *mut nativeview_abi::HostRequestId,
    on_complete: Option<nativeview_abi::NvHostInvokeCompleteFn>,
    complete_ctx: *mut c_void,
) -> i32 {
    // SAFETY: Forwarded caller contract.
    unsafe {
        host::rt_invoke_host_service(
            handle,
            owner_tag,
            service_id,
            method_id,
            request,
            out_buf,
            out_cap,
            out_len,
            out_request_id,
            on_complete,
            complete_ctx,
        )
    }
}

/// Direct C ABI export for cancelling host-side service requests (`owner_tag` isolated).
///
/// # Safety
/// `handle` is null or a live handle returned by `rt_create` that has not been destroyed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_runtime_cancel_host_request(
    handle: NvRuntimeHandle,
    owner_tag: u64,
    request_id: nativeview_abi::HostRequestId,
) -> u32 {
    // SAFETY: Forwarded caller contract.
    unsafe { host::rt_cancel_host_request(handle, owner_tag, request_id) }
}

/// Direct C ABI export for installing or clearing a host-side event observer callback.
///
/// # Safety
/// `handle` is null or a live `rt_create` handle; `cb(ctx, ...)` must stay valid until cleared.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_runtime_set_host_event_callback(
    handle: NvRuntimeHandle,
    cb: Option<nativeview_abi::NvHostEventCallbackFn>,
    ctx: *mut c_void,
) -> i32 {
    // SAFETY: Forwarded caller contract.
    unsafe { host::rt_set_host_event_callback(handle, cb, ctx) }
}

/// Direct C ABI export for advertising host compositor animation offload capabilities
/// (`NvCompositorAnimCaps` bitmask, default `0`).
///
/// # Safety
/// `handle` is null or a live handle returned by `rt_create` that has not been destroyed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_runtime_set_compositor_anim_caps(
    handle: NvRuntimeHandle,
    caps: u32,
) -> i32 {
    // SAFETY: forwards this export's own contract unchanged: `handle` is a live `rt_create`
    // handle or null, which `with_runtime` rejects.
    unsafe { tick_hook::rt_set_compositor_anim_caps(handle, caps) }
}

/// Single exported C ABI entry point for `libnv_runtime`.
///
/// Returns `NULL` when `abi_version != NV_RUNTIME_ABI_VERSION`.
#[unsafe(no_mangle)]
pub extern "C" fn nv_runtime_get_interface(abi_version: u32) -> *const NvRuntimeApi {
    if abi_version == NV_RUNTIME_ABI_VERSION {
        &RUNTIME_API
    } else {
        std::ptr::null()
    }
}
