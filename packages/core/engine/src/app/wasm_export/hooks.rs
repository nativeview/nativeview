//! Owned guest-side [`AppTickHook`] container and registrar trampoline for `export_nv_wasm_app!`.

use core::ffi::c_void;
use core::mem::size_of;

use nativeview_abi::{
    NodeId, NvPublishOverride, NvRuntimeStatus, NvTickHookVtable, NvTickHookWakeFn,
};

use crate::ext::frame::TickDemand;

/// Owned guest-side `AppTickHook` registered via [`crate::NvApp::install_tick_hooks`].
pub(super) struct GuestTickHook {
    pub(super) vtable: NvTickHookVtable,
    ctx: *mut c_void,
}

impl GuestTickHook {
    pub(super) fn demand(&self) -> TickDemand {
        let Some(f) = self.vtable.demand else {
            return TickDemand::Idle;
        };
        let mut next_ms = 0u32;
        // SAFETY: `self.ctx` is owned exclusively by `self` until `Drop`.
        let raw = unsafe { f(self.ctx, &mut next_ms) };
        TickDemand::from_abi(raw, next_ms).unwrap_or(TickDemand::Idle)
    }

    pub(super) fn tick(&mut self, dt_s: f32, now_ms: u64) -> TickDemand {
        let Some(f) = self.vtable.tick else {
            return self.demand();
        };
        let mut next_ms = 0u32;
        // SAFETY: `self.ctx` is owned exclusively by `self`.
        let raw = unsafe { f(self.ctx, dt_s, now_ms, &mut next_ms) };
        TickDemand::from_abi(raw, next_ms).unwrap_or(TickDemand::Idle)
    }

    pub(super) fn has_publish_overrides(&self) -> bool {
        let Some(f) = self.vtable.has_publish_overrides else {
            return false;
        };
        // SAFETY: `self.ctx` is owned exclusively by `self`.
        unsafe { f(self.ctx) != 0 }
    }

    pub(super) fn collect_publish_overrides(
        &mut self,
        overrides: &mut Vec<NvPublishOverride>,
        settled: &mut Vec<(NodeId, u32)>,
    ) {
        let Some(f) = self.vtable.collect_publish_overrides else {
            return;
        };
        struct Collector<'a> {
            overrides: &'a mut Vec<NvPublishOverride>,
            settled: &'a mut Vec<(NodeId, u32)>,
        }
        unsafe extern "C" fn emit_override(ctx: *mut c_void, ov: *const NvPublishOverride) {
            if ctx.is_null() || ov.is_null() {
                return;
            }
            // SAFETY: Stack `Collector` lives for the entire synchronous `collect` call.
            let col = unsafe { &mut *ctx.cast::<Collector<'_>>() };
            // SAFETY: Hook guarantees `ov` points to a readable `NvPublishOverride`.
            col.overrides.push(unsafe { *ov });
        }
        unsafe extern "C" fn emit_settled(ctx: *mut c_void, node: NodeId, mask: u32) {
            if ctx.is_null() {
                return;
            }
            // SAFETY: Stack `Collector` lives for the entire synchronous `collect` call.
            let col = unsafe { &mut *ctx.cast::<Collector<'_>>() };
            col.settled.push((node, mask));
        }
        let mut col = Collector { overrides, settled };
        let col_ptr = core::ptr::from_mut(&mut col).cast::<c_void>();
        // SAFETY: `self.ctx` is live and `col_ptr` remains valid for this synchronous call.
        unsafe { f(self.ctx, col_ptr, emit_override, emit_settled) };
    }

    pub(super) fn bind_waker(&mut self, wake: NvTickHookWakeFn, wake_ctx: *mut c_void) {
        if let Some(f) = self.vtable.bind_waker {
            // SAFETY: `self.ctx` is live and `wake_ctx` outlives this hook (dropped after `hooks`).
            unsafe { f(self.ctx, wake, wake_ctx) };
        }
    }
}

impl Drop for GuestTickHook {
    fn drop(&mut self) {
        if let Some(destroy) = self.vtable.destroy {
            // SAFETY: `self.ctx` was transferred to us on registration and is destroyed once.
            unsafe { destroy(self.ctx) };
        }
    }
}

pub(super) unsafe extern "C" fn registrar_add_guest_hook(
    registrar_ctx: *mut c_void,
    hook: *const NvTickHookVtable,
    ctx: *mut c_void,
) -> i32 {
    if registrar_ctx.is_null() || hook.is_null() {
        return NvRuntimeStatus::InvalidArg.as_i32();
    }
    // SAFETY: `hook` is non-null and valid for this synchronous registration call.
    let vtable = unsafe { *hook };
    if (vtable.struct_size as usize) < size_of::<NvTickHookVtable>() {
        return NvRuntimeStatus::InvalidArg.as_i32();
    }
    // SAFETY: `registrar_ctx` points to `Vec<GuestTickHook>` on the caller's stack.
    let hooks = unsafe { &mut *registrar_ctx.cast::<Vec<GuestTickHook>>() };
    hooks.push(GuestTickHook { vtable, ctx });
    NvRuntimeStatus::Ok.as_i32()
}
