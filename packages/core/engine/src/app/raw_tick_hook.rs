//! The one caller of a [`NvTickHookVtable`]: [`RawTickHook`] owns `(vtable, ctx)` and is shared by
//! the host adapter ([`super::c_abi_hook::CAbiTickHook`]) and the WASM guest
//! ([`super::wasm_export`]), which only differ in where published overrides go ([`OverrideSink`]).

use core::ffi::c_void;

use nativeview_abi::{
    NodeId, NvParamOverride, NvPublishOverride, NvTickHookVtable, NvTickHookWakeFn,
    NV_OVERRIDE_RES_MAX_WORDS, NV_PARAM_OVERRIDE_KIND_MAX,
};

use crate::ext::frame::{TickDemand, TickPriority};

/// Receives what a hook publishes during [`RawTickHook::collect_publish_overrides`]. Null nodes,
/// empty masks and out-of-range payloads never reach it.
pub(in crate::app) trait OverrideSink {
    fn push_override(&mut self, ov: &NvPublishOverride);
    fn push_resource(&mut self, node: NodeId, field: u32, kind: u64, words: &[u32]);
    fn push_settled(&mut self, node: NodeId, mask: u32);
    fn push_param(&mut self, ov: &NvParamOverride);
}

unsafe extern "C" fn emit_override<S: OverrideSink>(sink: *mut c_void, ov: *const NvPublishOverride) {
    if sink.is_null() || ov.is_null() || !ov.is_aligned() {
        return;
    }
    // SAFETY: Non-null, aligned `ov` points to a readable `NvPublishOverride`.
    let ov = unsafe { *ov };
    if ov.node_id.is_null() || ov.mask == 0 {
        return;
    }
    // SAFETY: `sink` is the `&mut S` of the synchronous `collect_publish_overrides` call.
    unsafe { &mut *sink.cast::<S>() }.push_override(&ov);
}

unsafe extern "C" fn emit_resource<S: OverrideSink>(
    sink: *mut c_void,
    node: NodeId,
    field: u32,
    kind: u64,
    words: *const u32,
    len: u32,
) {
    if sink.is_null()
        || node.is_null()
        || words.is_null()
        || !words.is_aligned()
        || len == 0
        || len > NV_OVERRIDE_RES_MAX_WORDS
    {
        return;
    }
    // SAFETY: `sink` is the `&mut S` of the synchronous `collect_publish_overrides` call and the
    // hook guarantees `words[..len]` is readable for this one.
    let (sink, words) = unsafe {
        (&mut *sink.cast::<S>(), core::slice::from_raw_parts(words, len as usize))
    };
    sink.push_resource(node, field, kind, words);
}

unsafe extern "C" fn emit_settled<S: OverrideSink>(sink: *mut c_void, node: NodeId, mask: u32) {
    if sink.is_null() || node.is_null() || mask == 0 {
        return;
    }
    // SAFETY: `sink` is the `&mut S` of the synchronous `collect_publish_overrides` call.
    unsafe { &mut *sink.cast::<S>() }.push_settled(node, mask);
}

unsafe extern "C" fn emit_param<S: OverrideSink>(sink: *mut c_void, ov: *const NvParamOverride) {
    if sink.is_null() || ov.is_null() || !ov.is_aligned() {
        return;
    }
    // SAFETY: Non-null, aligned `ov` points to a readable `NvParamOverride`.
    let ov = unsafe { *ov };
    if ov.node_id.is_null() || ov.kind > NV_PARAM_OVERRIDE_KIND_MAX {
        return;
    }
    let clean = ov.sanitized();
    // SAFETY: `sink` is the `&mut S` of the synchronous `collect_param_overrides` call.
    unsafe { &mut *sink.cast::<S>() }.push_param(&clean);
}

/// Validates and copies a caller's [`NvTickHookVtable`] (`struct_size`, required `tick`).
///
/// # Safety
/// `hook` must be null or point to at least a readable leading `u32` `struct_size`, and if that
/// equals `size_of::<NvTickHookVtable>()`, to a readable [`NvTickHookVtable`].
pub unsafe fn read_tick_hook_vtable(
    hook: *const NvTickHookVtable,
) -> Result<NvTickHookVtable, &'static str> {
    if hook.is_null() || !hook.is_aligned() {
        return Err("null or misaligned NvTickHookVtable");
    }
    // SAFETY: Non-null, aligned `hook` points to at least its leading `u32` `struct_size` field.
    let struct_size = unsafe { hook.cast::<u32>().read() } as usize;
    if struct_size != core::mem::size_of::<NvTickHookVtable>() {
        return Err("NvTickHookVtable::struct_size mismatch");
    }
    // SAFETY: Verified `struct_size == size_of::<NvTickHookVtable>()` and alignment above.
    let vtable = unsafe { hook.read() };
    if vtable.tick.is_none() {
        return Err("NvTickHookVtable::tick callback is required");
    }
    Ok(vtable)
}

/// Converts a validated [`NvTickHookVtable::priority`] into a [`TickPriority`].
#[inline]
pub fn tick_hook_priority(vtable: &NvTickHookVtable) -> TickPriority {
    TickPriority(vtable.priority.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16)
}

/// Owned `(vtable, ctx)` pair of one C-ABI tick hook.
pub(in crate::app) struct RawTickHook {
    pub(in crate::app) vtable: NvTickHookVtable,
    ctx: *mut c_void,
    /// While `false`, `Drop` leaves `ctx` to the caller, so a failed or panicking registration
    /// never frees it twice.
    owns_ctx: bool,
}

// SAFETY: Ownership of `ctx` transfers to the registry holding this hook; every callback runs under
// that registry's exclusive access until `destroy`.
unsafe impl Send for RawTickHook {}

impl RawTickHook {
    /// Wraps `(vtable, ctx)` without owning `ctx` yet; see [`Self::arm_ownership`].
    ///
    /// # Safety
    /// `vtable` must be valid and its callbacks must remain loaded until this hook is dropped;
    /// `ctx` must be the context `vtable`'s callbacks expect.
    pub(in crate::app) unsafe fn new(vtable: NvTickHookVtable, ctx: *mut c_void) -> Self {
        Self { vtable, ctx, owns_ctx: false }
    }

    /// Makes `Drop` run `vtable.destroy(ctx)`. Call once registration cannot fail.
    #[inline]
    pub(in crate::app) fn arm_ownership(&mut self) {
        self.owns_ctx = true;
    }

    /// Runs `call` with the hook context and a `next_tick_ms` out pointer, and decodes the demand
    /// it returns.
    #[inline]
    pub(in crate::app) fn call(&self, call: impl FnOnce(*mut c_void, *mut u32) -> u32) -> TickDemand {
        let mut next_ms = 0u32;
        let raw = call(self.ctx, &raw mut next_ms);
        TickDemand::from_abi(raw, next_ms).unwrap_or(TickDemand::Idle)
    }

    /// The hook context, for callbacks that report no demand.
    #[inline]
    pub(in crate::app) fn ctx(&self) -> *mut c_void {
        self.ctx
    }

    #[inline]
    pub(in crate::app) fn demand(&self) -> TickDemand {
        self.vtable.demand.map_or(TickDemand::Idle, |f| {
            // SAFETY: `ctx` is live until `Drop`.
            self.call(|ctx, next_ms| unsafe { f(ctx, next_ms) })
        })
    }

    #[inline]
    pub(in crate::app) fn tick(&mut self, dt_s: f32, now_ms: u64) -> TickDemand {
        self.vtable.tick.map_or(TickDemand::Idle, |f| {
            // SAFETY: `ctx` is live until `Drop`.
            self.call(|ctx, next_ms| unsafe { f(ctx, dt_s, now_ms, next_ms) })
        })
    }

    #[inline]
    pub(in crate::app) fn has_publish_overrides(&self) -> bool {
        // SAFETY: `ctx` is live until `Drop`.
        self.vtable.has_publish_overrides.is_some_and(|f| unsafe { f(self.ctx) != 0 })
    }

    #[inline]
    pub(in crate::app) fn take_publish_dirty(&mut self) -> bool {
        // SAFETY: `ctx` is live until `Drop`.
        self.vtable.take_publish_dirty.is_some_and(|f| unsafe { f(self.ctx) != 0 })
    }

    pub(in crate::app) fn collect_publish_overrides<S: OverrideSink>(&mut self, sink: &mut S) {
        if let Some(f) = self.vtable.collect_publish_overrides {
            // SAFETY: `ctx` is live and `sink` outlives this synchronous call; the trampolines are
            // instantiated for its type.
            unsafe {
                f(
                    self.ctx,
                    core::ptr::from_mut(sink).cast(),
                    emit_override::<S>,
                    emit_resource::<S>,
                    emit_settled::<S>,
                );
            }
        }
    }

    pub(in crate::app) fn collect_param_overrides<S: OverrideSink>(&mut self, sink: &mut S) {
        if let Some(f) = self.vtable.collect_param_overrides {
            // SAFETY: `ctx` is live and `sink` outlives this synchronous call; the trampoline is
            // instantiated for its type.
            unsafe {
                f(self.ctx, core::ptr::from_mut(sink).cast(), emit_param::<S>);
            }
        }
    }

    /// # Safety
    /// `wake_ctx` must stay valid for `wake` until `destroy` or the next `bind_waker` returned.
    pub(in crate::app) unsafe fn bind_waker(&mut self, wake: NvTickHookWakeFn, wake_ctx: *mut c_void) {
        if let Some(f) = self.vtable.bind_waker {
            // SAFETY: `ctx` is live until `Drop`; the caller upholds the `wake_ctx` contract.
            unsafe { f(self.ctx, wake, wake_ctx) };
        }
    }
}

impl Drop for RawTickHook {
    fn drop(&mut self) {
        if self.owns_ctx
            && let Some(destroy) = self.vtable.destroy
        {
            // SAFETY: `ctx` was transferred to this hook and is destroyed once.
            unsafe { destroy(self.ctx) };
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use core::cell::Cell;

    use super::*;

    #[derive(Default)]
    struct Recorder {
        overrides: Vec<NodeId>,
        resources: Vec<(NodeId, u32, u64, Vec<u32>)>,
        settled: Vec<(NodeId, u32)>,
        params: Vec<NvParamOverride>,
    }

    impl OverrideSink for Recorder {
        fn push_override(&mut self, ov: &NvPublishOverride) {
            self.overrides.push(ov.node_id);
        }

        fn push_resource(&mut self, node: NodeId, field: u32, kind: u64, words: &[u32]) {
            self.resources.push((node, field, kind, words.to_vec()));
        }

        fn push_settled(&mut self, node: NodeId, mask: u32) {
            self.settled.push((node, mask));
        }

        fn push_param(&mut self, ov: &NvParamOverride) {
            self.params.push(*ov);
        }
    }

    unsafe extern "C" fn tick(_ctx: *mut c_void, _dt_s: f32, _now_ms: u64, out_next_ms: *mut u32) -> u32 {
        // SAFETY: `RawTickHook::call` passes a live out pointer.
        unsafe { out_next_ms.write(25) };
        TickDemand::AfterMs(25).to_abi().0
    }

    unsafe extern "C" fn unknown_demand(_ctx: *mut c_void, _out_next_ms: *mut u32) -> u32 {
        u32::MAX
    }

    unsafe extern "C" fn count_destroy(ctx: *mut c_void) {
        // SAFETY: Every test passes its `Cell<u32>` as `ctx`.
        let destroyed = unsafe { &*ctx.cast::<Cell<u32>>() };
        destroyed.set(destroyed.get() + 1);
    }

    /// Ticks after 25 ms and counts its `destroy` calls in a `Cell<u32>` context.
    pub(in crate::app) fn vtable() -> NvTickHookVtable {
        NvTickHookVtable {
            struct_size: core::mem::size_of::<NvTickHookVtable>() as u32,
            priority: 0,
            demand: None,
            on_commit: None,
            tick: Some(tick),
            set_reduced_motion: None,
            has_publish_overrides: None,
            take_publish_dirty: None,
            collect_publish_overrides: None,
            on_scene_reset: None,
            destroy: Some(count_destroy),
            on_layout: None,
            on_scroll: None,
            bind_waker: None,
            set_compositor_anim_caps: None,
            collect_compositor_animations: None,
            on_clock: None,
            collect_param_overrides: None,
        }
    }

    #[test]
    fn only_an_armed_hook_destroys_its_context_and_only_once() {
        let destroyed = Cell::new(0u32);
        let ctx = core::ptr::from_ref(&destroyed).cast_mut().cast::<c_void>();
        // SAFETY: `ctx` outlives both hooks and is what `count_destroy` expects.
        drop(unsafe { RawTickHook::new(vtable(), ctx) });
        assert_eq!(destroyed.get(), 0, "an unregistered hook leaves its context to the caller");
        // SAFETY: As above.
        let mut hook = unsafe { RawTickHook::new(vtable(), ctx) };
        hook.arm_ownership();
        drop(hook);
        assert_eq!(destroyed.get(), 1);
    }

    #[test]
    fn missing_callbacks_and_unknown_demands_are_idle() {
        // SAFETY: No callback of this vtable reads the null context.
        let mut hook = unsafe { RawTickHook::new(vtable(), core::ptr::null_mut()) };
        assert_eq!(hook.demand(), TickDemand::Idle);
        assert!(!hook.has_publish_overrides());
        assert!(!hook.take_publish_dirty());
        assert_eq!(hook.tick(0.016, 16), TickDemand::AfterMs(25));
        hook.vtable.demand = Some(unknown_demand);
        assert_eq!(hook.demand(), TickDemand::Idle);
    }

    #[test]
    fn a_vtable_without_tick_or_of_another_size_is_rejected() {
        let mut table = vtable();
        // SAFETY: Every pointer below is a live `NvTickHookVtable`.
        assert!(unsafe { read_tick_hook_vtable(&raw const table) }.is_ok());
        table.tick = None;
        // SAFETY: As above.
        assert!(unsafe { read_tick_hook_vtable(&raw const table) }.is_err());
        table = vtable();
        table.struct_size += 8;
        // SAFETY: As above.
        assert!(unsafe { read_tick_hook_vtable(&raw const table) }.is_err());
    }

    #[test]
    fn a_sink_never_sees_null_nodes_empty_masks_or_bad_payloads() {
        let mut sink = Recorder::default();
        let ptr = core::ptr::from_mut(&mut sink).cast::<c_void>();
        let (node, words) = (NodeId::from_raw_or_null(7), [1u32, 2]);
        let too_long = NV_OVERRIDE_RES_MAX_WORDS + 1;
        let ov = |node_id, mask| NvPublishOverride { node_id, mask, ..NvPublishOverride::default() };
        let (valid, no_node, no_mask) = (ov(node, 1), ov(NodeId::NULL, 1), ov(node, 0));
        // SAFETY: `ptr` is a live `Recorder`; rejected calls never read `words`, and the accepted one
        // passes its real length.
        unsafe {
            emit_override::<Recorder>(ptr, core::ptr::null());
            emit_override::<Recorder>(core::ptr::null_mut(), &raw const valid);
            for ov in [&valid, &no_node, &no_mask] {
                emit_override::<Recorder>(ptr, ov);
            }
            emit_resource::<Recorder>(core::ptr::null_mut(), node, 1, 2, words.as_ptr(), 2);
            emit_settled::<Recorder>(core::ptr::null_mut(), node, 3);
            emit_resource::<Recorder>(ptr, NodeId::NULL, 1, 2, words.as_ptr(), 2);
            emit_resource::<Recorder>(ptr, node, 1, 2, core::ptr::null(), 2);
            emit_resource::<Recorder>(ptr, node, 1, 2, words.as_ptr(), 0);
            emit_resource::<Recorder>(ptr, node, 1, 2, words.as_ptr(), too_long);
            emit_resource::<Recorder>(ptr, node, 1, 2, words.as_ptr(), 2);
            emit_settled::<Recorder>(ptr, NodeId::NULL, 1);
            emit_settled::<Recorder>(ptr, node, 0);
            emit_settled::<Recorder>(ptr, node, 3);
        }
        assert_eq!(sink.overrides, [node]);
        assert_eq!(sink.resources, [(node, 1, 2, words.to_vec())]);
        assert_eq!(sink.settled, [(node, 3)]);
    }
}
