//! C-ABI entry points exporting [`DeclarativeMotionTickHook`] as a module-free
//! [`NvTickHookVtable`] plugin for native host shells (`macos-shell`, `gtk-shell`, `qt-shell`,
//! `windows-shell`, `android-shell`, `swiftui`, `flutter`).

use core::ffi::c_void;

use nativeview_abi::{
    NvCommitView, NvEmitPublishOverrideFn, NvEmitSettledOverrideFn, NvRuntimeApi, NvRuntimeHandle,
    NvRuntimeStatus, NvTickHookVtable, NV_TICK_DEMAND_IDLE,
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

unsafe extern "C" fn hook_demand(ctx: *mut c_void, out_next_ms: *mut u32) -> u32 {
    if ctx.is_null() {
        return encode_demand(TickDemand::Idle, out_next_ms);
    }
    let hook = unsafe { &*(ctx.cast::<DeclarativeMotionTickHook>()) };
    encode_demand(hook.demand(), out_next_ms)
}

unsafe extern "C" fn hook_on_commit(
    ctx: *mut c_void,
    commit: *const NvCommitView,
    out_next_ms: *mut u32,
) -> u32 {
    if ctx.is_null() || commit.is_null() {
        return encode_demand(TickDemand::Idle, out_next_ms);
    }
    let hook = unsafe { &mut *(ctx.cast::<DeclarativeMotionTickHook>()) };
    let view = unsafe { &*commit };
    let demand = unsafe { hook.on_commit_view(view) };
    encode_demand(demand, out_next_ms)
}

unsafe extern "C" fn hook_tick(
    ctx: *mut c_void,
    dt_s: f32,
    _now_ms: u64,
    out_next_ms: *mut u32,
) -> u32 {
    if ctx.is_null() {
        return encode_demand(TickDemand::Idle, out_next_ms);
    }
    let hook = unsafe { &mut *(ctx.cast::<DeclarativeMotionTickHook>()) };
    encode_demand(hook.tick_detached(dt_s), out_next_ms)
}

unsafe extern "C" fn hook_set_reduced_motion(
    ctx: *mut c_void,
    reduced: u32,
    out_next_ms: *mut u32,
) -> u32 {
    if ctx.is_null() {
        return encode_demand(TickDemand::Idle, out_next_ms);
    }
    let hook = unsafe { &mut *(ctx.cast::<DeclarativeMotionTickHook>()) };
    encode_demand(hook.set_reduced_motion(reduced != 0), out_next_ms)
}

unsafe extern "C" fn hook_has_publish_overrides(ctx: *mut c_void) -> u32 {
    if ctx.is_null() {
        return 0;
    }
    let hook = unsafe { &*(ctx.cast::<DeclarativeMotionTickHook>()) };
    u32::from(hook.has_publish_overrides())
}

unsafe extern "C" fn hook_take_publish_dirty(ctx: *mut c_void) -> u32 {
    if ctx.is_null() {
        return 0;
    }
    let hook = unsafe { &mut *(ctx.cast::<DeclarativeMotionTickHook>()) };
    u32::from(hook.take_publish_dirty())
}

unsafe extern "C" fn hook_collect_publish_overrides(
    ctx: *mut c_void,
    sink_ctx: *mut c_void,
    emit_override: NvEmitPublishOverrideFn,
    emit_settled: NvEmitSettledOverrideFn,
) {
    if ctx.is_null() {
        return;
    }
    let hook = unsafe { &mut *(ctx.cast::<DeclarativeMotionTickHook>()) };
    unsafe { hook.collect_publish_overrides_c(sink_ctx, emit_override, emit_settled) };
}

unsafe extern "C" fn hook_on_scene_reset(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    let hook = unsafe { &mut *(ctx.cast::<DeclarativeMotionTickHook>()) };
    hook.on_scene_reset();
}

unsafe extern "C" fn hook_destroy(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `ctx` was allocated by `nv_motion_declarative_hook_create` via `Box::into_raw`.
    unsafe { drop(Box::from_raw(ctx.cast::<DeclarativeMotionTickHook>())) };
}

/// Returns the static [`NvTickHookVtable`] driving [`DeclarativeMotionTickHook`].
#[unsafe(no_mangle)]
pub extern "C" fn nv_motion_declarative_hook_vtable() -> NvTickHookVtable {
    let _ = NV_TICK_DEMAND_IDLE;
    NvTickHookVtable {
        struct_size: core::mem::size_of::<NvTickHookVtable>() as u32,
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
    }
}

/// Allocates a [`DeclarativeMotionTickHook`] context pointer owned by `NvRuntimeApi::add_tick_hook`
/// (destroyed automatically via [`NvTickHookVtable::destroy`] on hook removal or surface teardown).
#[unsafe(no_mangle)]
pub extern "C" fn nv_motion_declarative_hook_create(reduced_motion: u32) -> *mut c_void {
    let pref = MotionPreference::from_reduced_motion(reduced_motion != 0);
    Box::into_raw(Box::new(DeclarativeMotionTickHook::with_preference(pref))).cast()
}

/// Installs a fresh [`DeclarativeMotionTickHook`] onto a live `NvRuntimeHandle` via `api->add_tick_hook`.
///
/// Frees the allocated hook automatically if `add_tick_hook` fails.
///
/// # Safety
/// `api` must be a valid [`NvRuntimeApi`] returned by `nv_runtime_get_interface`, `handle` must be
/// a valid runtime handle, and `out_hook_id` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_motion_install_declarative_hook(
    api: *const NvRuntimeApi,
    handle: NvRuntimeHandle,
    out_hook_id: *mut u64,
) -> i32 {
    if api.is_null() {
        return NvRuntimeStatus::InvalidArg.as_i32();
    }
    let add_hook = unsafe { (*api).add_tick_hook };
    let vtable = nv_motion_declarative_hook_vtable();
    let ctx = nv_motion_declarative_hook_create(0);
    let rc = unsafe { add_hook(handle, &raw const vtable, ctx, out_hook_id) };
    if rc != NvRuntimeStatus::Ok.as_i32() {
        unsafe { hook_destroy(ctx) };
    }
    rc
}
