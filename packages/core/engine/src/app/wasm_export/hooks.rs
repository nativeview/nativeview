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

    pub(super) fn take_publish_dirty(&mut self) -> bool {
        let Some(f) = self.vtable.take_publish_dirty else {
            return false;
        };
        // SAFETY: `self.ctx` is owned exclusively by `self`.
        unsafe { f(self.ctx) != 0 }
    }

    pub(super) fn collect_publish_overrides(
        &mut self,
        overrides: &mut Vec<NvPublishOverride>,
        settled: &mut Vec<(NodeId, u32)>,
        resources: &mut Vec<nativeview_abi::ResourceOverrideRecord>,
        resource_words: &mut Vec<u32>,
    ) {
        let Some(f) = self.vtable.collect_publish_overrides else {
            return;
        };
        struct Collector<'a> {
            overrides: &'a mut Vec<NvPublishOverride>,
            settled: &'a mut Vec<(NodeId, u32)>,
            resources: &'a mut Vec<nativeview_abi::ResourceOverrideRecord>,
            resource_words: &'a mut Vec<u32>,
        }
        unsafe extern "C" fn emit_resource(ctx: *mut c_void, node: NodeId, field: u32, kind: u64, words: *const u32, len: u32) {
            if ctx.is_null() || words.is_null() || len == 0 || len > nativeview_abi::NV_OVERRIDE_RES_MAX_WORDS {
                return;
            }
            // SAFETY: Stack `Collector` lives for the entire synchronous `collect` call.
            let col = unsafe { &mut *ctx.cast::<Collector<'_>>() };
            let start = col.resource_words.len() as u32;
            // SAFETY: The hook guarantees `words[..len]` is readable for the call.
            col.resource_words.extend_from_slice(unsafe { core::slice::from_raw_parts(words, len as usize) });
            col.resources.push(nativeview_abi::ResourceOverrideRecord { node, field, kind, start, len });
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
        let mut col = Collector { overrides, settled, resources, resource_words };
        let col_ptr = core::ptr::from_mut(&mut col).cast::<c_void>();
        // SAFETY: `self.ctx` is live and `col_ptr` remains valid for this synchronous call.
        unsafe { f(self.ctx, col_ptr, emit_override, emit_resource, emit_settled) };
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
    if registrar_ctx.is_null()
        || !registrar_ctx.cast::<Vec<GuestTickHook>>().is_aligned()
        || hook.is_null()
        || !hook.is_aligned()
    {
        return NvRuntimeStatus::InvalidArg.as_i32();
    }
    // SAFETY: `hook` is non-null and aligned for `NvTickHookVtable` (alignment >= `align_of::<u32>()`),
    // and caller guarantees the leading `u32` `struct_size` prefix is readable before dereferencing.
    let struct_size = unsafe { *hook.cast::<u32>() };
    if (struct_size as usize) < size_of::<NvTickHookVtable>() {
        return NvRuntimeStatus::InvalidArg.as_i32();
    }
    // SAFETY: Prefix confirmed `struct_size >= size_of::<NvTickHookVtable>()` and `hook` is aligned.
    let vtable = unsafe { *hook };
    // SAFETY: `registrar_ctx` points to an aligned `Vec<GuestTickHook>` on the caller's stack.
    let hooks = unsafe { &mut *registrar_ctx.cast::<Vec<GuestTickHook>>() };
    hooks.push(GuestTickHook { vtable, ctx });
    NvRuntimeStatus::Ok.as_i32()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registrar_rejects_null_misaligned_and_undersized_vtable_before_deref() {
        let mut hooks: Vec<GuestTickHook> = Vec::new();
        let reg_ctx = core::ptr::from_mut(&mut hooks).cast::<c_void>();

        // SAFETY: `reg_ctx` points to `hooks`; null `hook` is rejected without dereferencing.
        let rc_null = unsafe {
            registrar_add_guest_hook(reg_ctx, core::ptr::null(), core::ptr::null_mut())
        };
        assert_eq!(rc_null, NvRuntimeStatus::InvalidArg.as_i32());

        // Misaligned pointer rejected without reading.
        let buf = [0u8; size_of::<NvTickHookVtable>() + 8];
        let unaligned = buf.as_ptr().wrapping_add(1).cast::<NvTickHookVtable>();
        assert!(!unaligned.is_aligned());
        // SAFETY: `reg_ctx` points to `hooks`; unaligned `hook` is rejected before dereferencing.
        let rc_unaligned = unsafe { registrar_add_guest_hook(reg_ctx, unaligned, core::ptr::null_mut()) };
        assert_eq!(rc_unaligned, NvRuntimeStatus::InvalidArg.as_i32());

        // Aligned small allocation containing ONLY a 4-byte `struct_size` smaller than
        // `size_of::<NvTickHookVtable>()` must be rejected before reading past byte 4.
        #[repr(align(16))]
        struct TinyPrefix(u32);
        let tiny = TinyPrefix(4);
        assert_eq!(tiny.0, 4);
        let tiny_ptr = core::ptr::from_ref(&tiny).cast::<NvTickHookVtable>();
        assert!(tiny_ptr.is_aligned());
        // SAFETY: `tiny_ptr` is aligned and readable for the leading `u32` `struct_size` prefix.
        let rc_small = unsafe { registrar_add_guest_hook(reg_ctx, tiny_ptr, core::ptr::null_mut()) };
        assert_eq!(rc_small, NvRuntimeStatus::InvalidArg.as_i32());
        assert!(hooks.is_empty());
    }
}
