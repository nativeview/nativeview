//! Guest side of the tick hooks for `export_nv_wasm_app!`: the registrar trampoline and the buffers
//! that published overrides are encoded from.

use core::ffi::c_void;

use nativeview_abi::{
    NodeId, NvParamOverride, NvPublishOverride, NvRuntimeStatus, NvTickHookVtable,
    ResourceOverrideRecord, ResourceOverrideSlice,
};

use crate::app::raw_tick_hook::{read_tick_hook_vtable, OverrideSink, RawTickHook};

/// Raw published overrides of one frame, reused so a steady-state frame allocates nothing.
#[derive(Default)]
pub(super) struct GuestOverrides {
    pub(super) overrides: Vec<NvPublishOverride>,
    pub(super) settled: Vec<(NodeId, u32)>,
    pub(super) params: Vec<NvParamOverride>,
    resources: Vec<ResourceOverrideRecord>,
    resource_words: Vec<u32>,
}

impl GuestOverrides {
    pub(super) fn clear(&mut self) {
        self.overrides.clear();
        self.settled.clear();
        self.params.clear();
        self.resources.clear();
        self.resource_words.clear();
    }

    pub(super) fn is_empty(&self) -> bool {
        self.overrides.is_empty()
            && self.settled.is_empty()
            && self.params.is_empty()
            && self.resources.is_empty()
    }

    pub(super) fn resources(&self) -> ResourceOverrideSlice<'_> {
        ResourceOverrideSlice { records: &self.resources, words: &self.resource_words }
    }
}

impl OverrideSink for GuestOverrides {
    fn push_override(&mut self, ov: &NvPublishOverride) {
        self.overrides.push(*ov);
    }

    fn push_resource(&mut self, node: NodeId, field: u32, kind: u64, words: &[u32]) {
        let start = self.resource_words.len() as u32;
        self.resource_words.extend_from_slice(words);
        self.resources.push(ResourceOverrideRecord { node, field, kind, start, len: words.len() as u32 });
    }

    fn push_settled(&mut self, node: NodeId, mask: u32) {
        self.settled.push((node, mask));
    }

    fn push_param(&mut self, ov: &NvParamOverride) {
        self.params.push(*ov);
    }
}

pub(super) unsafe extern "C" fn registrar_add_guest_hook(
    registrar_ctx: *mut c_void,
    hook: *const NvTickHookVtable,
    ctx: *mut c_void,
) -> i32 {
    let hooks = registrar_ctx.cast::<Vec<RawTickHook>>();
    if hooks.is_null() || !hooks.is_aligned() {
        return NvRuntimeStatus::InvalidArg.as_i32();
    }
    // SAFETY: Caller upholds the `NvTickHookAddFn` contract for `hook`.
    let Ok(vtable) = (unsafe { read_tick_hook_vtable(hook) }) else {
        return NvRuntimeStatus::InvalidArg.as_i32();
    };
    // SAFETY: `registrar_ctx` points to an aligned `Vec` on the caller's stack, and the registering
    // app keeps `vtable`'s callbacks and `ctx` valid until the hook is destroyed.
    let (hooks, hook) = unsafe { (&mut *hooks, RawTickHook::new(vtable, ctx)) };
    hooks.push(hook);
    // Armed only now: a failed push leaves `ctx` to the caller.
    if let Some(hook) = hooks.last_mut() {
        hook.arm_ownership();
    }
    NvRuntimeStatus::Ok.as_i32()
}

#[cfg(test)]
mod tests {
    use core::cell::Cell;
    use core::mem::size_of;

    use super::*;

    #[test]
    fn registrar_rejects_null_misaligned_and_undersized_vtable_before_deref() {
        let mut hooks: Vec<RawTickHook> = Vec::new();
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

    #[test]
    fn registrar_accepts_an_exact_vtable_with_tick_and_then_owns_its_context() {
        let valid = crate::app::raw_tick_hook::tests::vtable();
        let mut larger = valid;
        larger.struct_size += 8;
        let without_tick = NvTickHookVtable { tick: None, ..valid };
        let (destroyed, mut hooks) = (Cell::new(0u32), Vec::<RawTickHook>::new());
        let ctx = core::ptr::from_ref(&destroyed).cast_mut().cast::<c_void>();
        let mut add = |vtable: &NvTickHookVtable| {
            // SAFETY: `hooks`, `vtable` and `ctx` are live for the call, and `ctx` outlives `hooks`.
            unsafe { registrar_add_guest_hook((&raw mut hooks).cast(), vtable, ctx) }
        };
        assert_eq!(add(&larger), NvRuntimeStatus::InvalidArg.as_i32());
        assert_eq!(add(&without_tick), NvRuntimeStatus::InvalidArg.as_i32());
        assert_eq!(add(&valid), NvRuntimeStatus::Ok.as_i32());
        assert_eq!(hooks.len(), 1);
        assert_eq!(destroyed.get(), 0, "a rejected hook keeps its context");
        drop(hooks);
        assert_eq!(destroyed.get(), 1);
    }
}
