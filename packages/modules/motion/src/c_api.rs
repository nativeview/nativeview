//! C-ABI entry points exporting [`DeclarativeMotionTickHook`] as a module-free
//! [`NvTickHookVtable`] plugin for native host shells (`macos-shell`, `gtk-shell`, `qt-shell`,
//! `windows-shell`, `android-shell`, `swiftui`, `flutter`).

use core::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};

use nativeview_abi::{
    NvCommitView, NvDirectEventSink, NvEmitPublishOverrideFn, NvEmitSettledOverrideFn, NvLayoutRect, NvRuntimeApi,
    NvRuntimeHandle, NvRuntimeStatus, NvScrollContainer, NvScrollOffset, NvTickHookVtable,
    NV_RUNTIME_ABI_VERSION, NV_TICK_DEMAND_IDLE,
};
use nativeview_engine::{FrameTickHook, TickDemand, TickPriority};

use crate::declarative::DeclarativeMotionTickHook;
use crate::spring::MotionPreference;

#[inline]
fn encode_demand(demand: TickDemand, out_next_ms: *mut u32) -> u32 {
    let (raw, ms) = demand.to_abi();
    if !out_next_ms.is_null() {
        // SAFETY: Non-null caller out-pointer.
        unsafe { out_next_ms.write(ms) };
    }
    raw
}

#[inline]
fn write_idle_ms(out_next_ms: *mut u32) -> u32 {
    if !out_next_ms.is_null() {
        // SAFETY: Non-null caller out-pointer.
        unsafe { out_next_ms.write(0) };
    }
    NV_TICK_DEMAND_IDLE
}

unsafe extern "C" fn hook_demand(ctx: *mut c_void, out_next_ms: *mut u32) -> u32 {
    catch_unwind(AssertUnwindSafe(|| {
        if ctx.is_null() {
            return encode_demand(TickDemand::Idle, out_next_ms);
        }
        // SAFETY: `ctx` is a live `DeclarativeMotionTickHook` created by `nv_motion_declarative_hook_create`,
        // called synchronously under the runtime's exclusive hook ownership.
        let hook = unsafe { &*(ctx.cast::<DeclarativeMotionTickHook>()) };
        encode_demand(hook.demand(), out_next_ms)
    }))
    .unwrap_or_else(|_| write_idle_ms(out_next_ms))
}

unsafe extern "C" fn hook_on_commit(
    ctx: *mut c_void,
    commit: *const NvCommitView,
    out_next_ms: *mut u32,
) -> u32 {
    catch_unwind(AssertUnwindSafe(|| {
        if ctx.is_null() || commit.is_null() {
            return encode_demand(TickDemand::Idle, out_next_ms);
        }
        // SAFETY: `ctx` is uniquely owned by the runtime for this callback and `commit` points to a
        // valid synchronous `NvCommitView` whose borrowed slabs live for the duration of `on_commit`.
        let hook = unsafe { &mut *(ctx.cast::<DeclarativeMotionTickHook>()) };
        // SAFETY: Checked non-null; the runtime passes a valid `NvCommitView` reference for this call.
        let view = unsafe { &*commit };
        // SAFETY: All non-null pointers inside `view` are valid for the duration of `on_commit`.
        let demand = unsafe { hook.on_commit_view(view) };
        encode_demand(demand, out_next_ms)
    }))
    .unwrap_or_else(|_| write_idle_ms(out_next_ms))
}

unsafe extern "C" fn hook_on_layout(
    ctx: *mut c_void,
    rects: *const NvLayoutRect,
    box_kinds: *const u8,
    node_capacity: u32,
    flags: u32,
    out_next_ms: *mut u32,
) -> u32 {
    catch_unwind(AssertUnwindSafe(|| {
        if ctx.is_null() {
            return encode_demand(TickDemand::Idle, out_next_ms);
        }
        // SAFETY: `ctx` is uniquely owned by the runtime for this synchronous `on_layout` callback.
        let hook = unsafe { &mut *(ctx.cast::<DeclarativeMotionTickHook>()) };
        // SAFETY: Runtime guarantees `rects` and `box_kinds` cover `node_capacity` entries for this call.
        let demand = unsafe { hook.on_layout_view(rects, box_kinds, node_capacity, flags) };
        encode_demand(demand, out_next_ms)
    }))
    .unwrap_or_else(|_| write_idle_ms(out_next_ms))
}

unsafe extern "C" fn hook_on_scroll(
    ctx: *mut c_void,
    scroll_offsets: *const NvScrollOffset,
    scroll_count: u32,
    containers: *const NvScrollContainer,
    container_count: u32,
    out_next_ms: *mut u32,
) -> u32 {
    catch_unwind(AssertUnwindSafe(|| {
        if ctx.is_null() {
            return encode_demand(TickDemand::Idle, out_next_ms);
        }
        // SAFETY: `ctx` is uniquely owned by the runtime for this synchronous `on_scroll` callback.
        let hook = unsafe { &mut *(ctx.cast::<DeclarativeMotionTickHook>()) };
        // SAFETY: Runtime guarantees both slices remain valid for this synchronous call.
        let demand = unsafe {
            hook.on_scroll_view(scroll_offsets, scroll_count, containers, container_count)
        };
        encode_demand(demand, out_next_ms)
    }))
    .unwrap_or_else(|_| write_idle_ms(out_next_ms))
}

unsafe extern "C" fn hook_tick(
    ctx: *mut c_void,
    dt_s: f32,
    _now_ms: u64,
    out_next_ms: *mut u32,
) -> u32 {
    catch_unwind(AssertUnwindSafe(|| {
        if ctx.is_null() {
            return encode_demand(TickDemand::Idle, out_next_ms);
        }
        // SAFETY: `ctx` is uniquely owned by the runtime for this synchronous `tick` callback.
        let hook = unsafe { &mut *(ctx.cast::<DeclarativeMotionTickHook>()) };
        encode_demand(hook.tick_detached(dt_s), out_next_ms)
    }))
    .unwrap_or_else(|_| write_idle_ms(out_next_ms))
}

unsafe extern "C" fn hook_set_reduced_motion(
    ctx: *mut c_void,
    reduced: u32,
    out_next_ms: *mut u32,
) -> u32 {
    catch_unwind(AssertUnwindSafe(|| {
        if ctx.is_null() {
            return encode_demand(TickDemand::Idle, out_next_ms);
        }
        // SAFETY: `ctx` is uniquely owned by the runtime for this synchronous `set_reduced_motion` call.
        let hook = unsafe { &mut *(ctx.cast::<DeclarativeMotionTickHook>()) };
        encode_demand(hook.set_reduced_motion(reduced != 0), out_next_ms)
    }))
    .unwrap_or_else(|_| write_idle_ms(out_next_ms))
}

unsafe extern "C" fn hook_has_publish_overrides(ctx: *mut c_void) -> u32 {
    catch_unwind(AssertUnwindSafe(|| {
        if ctx.is_null() {
            return 0;
        }
        // SAFETY: `ctx` is a live `DeclarativeMotionTickHook` created by `nv_motion_declarative_hook_create`,
        // called synchronously under the runtime's exclusive hook ownership.
        let hook = unsafe { &*(ctx.cast::<DeclarativeMotionTickHook>()) };
        u32::from(hook.has_publish_overrides())
    }))
    .unwrap_or(0)
}

unsafe extern "C" fn hook_take_publish_dirty(ctx: *mut c_void) -> u32 {
    catch_unwind(AssertUnwindSafe(|| {
        if ctx.is_null() {
            return 0;
        }
        // SAFETY: `ctx` is uniquely owned by the runtime for this synchronous `take_publish_dirty` call.
        let hook = unsafe { &mut *(ctx.cast::<DeclarativeMotionTickHook>()) };
        u32::from(hook.take_publish_dirty())
    }))
    .unwrap_or(0)
}

unsafe extern "C" fn hook_collect_publish_overrides(
    ctx: *mut c_void,
    sink_ctx: *mut c_void,
    emit_override: NvEmitPublishOverrideFn,
    emit_settled: NvEmitSettledOverrideFn,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if ctx.is_null() {
            return;
        }
        // SAFETY: `ctx` is uniquely owned by the runtime for this synchronous collect callback.
        let hook = unsafe { &mut *(ctx.cast::<DeclarativeMotionTickHook>()) };
        // SAFETY: Runtime passes valid synchronous sink callbacks paired with `sink_ctx`.
        unsafe { hook.collect_publish_overrides_c(sink_ctx, emit_override, emit_settled) };
    }));
}

unsafe extern "C" fn hook_on_scene_reset(ctx: *mut c_void) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if ctx.is_null() {
            return;
        }
        // SAFETY: `ctx` is uniquely owned by the runtime for this synchronous `on_scene_reset` call.
        let hook = unsafe { &mut *(ctx.cast::<DeclarativeMotionTickHook>()) };
        hook.on_scene_reset();
    }));
}

unsafe extern "C" fn hook_destroy(ctx: *mut c_void) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if ctx.is_null() {
            return;
        }
        // SAFETY: `ctx` was allocated by `nv_motion_declarative_hook_create` via `Box::into_raw`.
        unsafe { drop(Box::from_raw(ctx.cast::<DeclarativeMotionTickHook>())) };
    }));
}

/// Returns the static [`NvTickHookVtable`] driving [`DeclarativeMotionTickHook`].
#[unsafe(no_mangle)]
pub extern "C" fn nv_motion_declarative_hook_vtable() -> NvTickHookVtable {
    catch_unwind(AssertUnwindSafe(|| NvTickHookVtable {
        struct_size: size_of::<NvTickHookVtable>() as u32,
        priority: i32::from(TickPriority::MOTION.0),
        demand: Some(hook_demand),
        on_commit: Some(hook_on_commit),
        tick: Some(hook_tick),
        set_reduced_motion: Some(hook_set_reduced_motion),
        has_publish_overrides: Some(hook_has_publish_overrides),
        take_publish_dirty: Some(hook_take_publish_dirty),
        collect_publish_overrides: Some(hook_collect_publish_overrides),
        on_scene_reset: Some(hook_on_scene_reset),
        destroy: Some(hook_destroy),
        on_layout: Some(hook_on_layout),
        on_scroll: Some(hook_on_scroll),
    }))
    .unwrap_or(NvTickHookVtable {
        struct_size: size_of::<NvTickHookVtable>() as u32,
        priority: 0,
        demand: None,
        on_commit: None,
        tick: None,
        set_reduced_motion: None,
        has_publish_overrides: None,
        take_publish_dirty: None,
        collect_publish_overrides: None,
        on_scene_reset: None,
        destroy: None,
        on_layout: None,
        on_scroll: None,
    })
}

/// Allocates a [`DeclarativeMotionTickHook`] context pointer owned by `NvRuntimeApi::add_tick_hook`
/// (destroyed automatically via [`NvTickHookVtable::destroy`] on hook removal or surface teardown).
#[unsafe(no_mangle)]
pub extern "C" fn nv_motion_declarative_hook_create(reduced_motion: u32) -> *mut c_void {
    catch_unwind(AssertUnwindSafe(|| {
        let pref = MotionPreference::from_reduced_motion(reduced_motion != 0);
        Box::into_raw(Box::new(DeclarativeMotionTickHook::with_preference(pref))).cast()
    }))
    .unwrap_or(core::ptr::null_mut())
}

/// Installs a fresh [`DeclarativeMotionTickHook`] onto a live `NvRuntimeHandle` via `api->add_tick_hook`.
///
/// Validates `api` alignment, `abi_version`, and `struct_size` before reading `api->add_tick_hook`,
/// and frees the allocated hook automatically whenever `add_tick_hook` returns non-`NV_RUNTIME_OK`.
/// Settled presence exits are reported through `api->direct_event_emit`
/// ([`crate::EXIT_SETTLED_SERVICE`]), which reaches `Presence` in the app's image.
///
/// # Safety
/// `api` must be null or point to at least the 8-byte `(abi_version, struct_size)` header of a
/// valid [`NvRuntimeApi`], `handle` must be a valid runtime handle, and `out_hook_id` must be null
/// or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_motion_install_declarative_hook(
    api: *const NvRuntimeApi,
    handle: NvRuntimeHandle,
    out_hook_id: *mut u64,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if api.is_null() || !api.is_aligned() || handle.is_null() {
            return NvRuntimeStatus::InvalidArg.as_i32();
        }
        // Read only the 8-byte `(abi_version, struct_size)` header first so pre-v18 vtables never
        // trigger an out-of-bounds read at `add_tick_hook`.
        let header = api.cast::<u32>();
        // SAFETY: Caller guarantees `api` points to at least the 8-byte `(abi_version, struct_size)` header.
        let abi_version = unsafe { header.read() };
        // SAFETY: Second `u32` of the 8-byte `(abi_version, struct_size)` header.
        let struct_size = unsafe { header.add(1).read() } as usize;
        if abi_version < NV_RUNTIME_ABI_VERSION || struct_size < NvRuntimeApi::MIN_ADD_TICK_HOOK_SIZE {
            return NvRuntimeStatus::Unsupported.as_i32();
        }
        // SAFETY: `struct_size >= NvRuntimeApi::MIN_ADD_TICK_HOOK_SIZE` proves `add_tick_hook` lies in bounds.
        let add_hook = unsafe { (*api).add_tick_hook };
        let emit_end = core::mem::offset_of!(NvRuntimeApi, direct_event_emit) + size_of::<usize>();
        // SAFETY: `struct_size` covers `direct_event_emit`.
        let emit = (struct_size >= emit_end).then(|| unsafe { (*api).direct_event_emit });
        let vtable = nv_motion_declarative_hook_vtable();
        let ctx = nv_motion_declarative_hook_create(0);
        if ctx.is_null() {
            return NvRuntimeStatus::Panic.as_i32();
        }
        if let Some(emit) = emit {
            // SAFETY: `ctx` is the hook just created above and not yet shared.
            let hook = unsafe { &mut *ctx.cast::<DeclarativeMotionTickHook>() };
            // Settled presence exits travel through the runtime's process-wide Direct-FFI event
            // hub: `Presence` lives in the app image, whose exit registry is not this image's.
            hook.report_exits_to(NvDirectEventSink { sink_ctx: core::ptr::null_mut(), emit_fn: Some(emit) });
        }
        // SAFETY: `handle`, `vtable`, `ctx`, and optional `out_hook_id` satisfy `add_tick_hook`'s ABI contract.
        let rc = unsafe { add_hook(handle, &raw const vtable, ctx, out_hook_id) };
        if rc != NvRuntimeStatus::Ok.as_i32() {
            // SAFETY: `add_tick_hook` rejected registration, so ownership of `ctx` remains local.
            unsafe { hook_destroy(ctx) };
        }
        rc
    }))
    .unwrap_or(NvRuntimeStatus::Panic.as_i32())
}
