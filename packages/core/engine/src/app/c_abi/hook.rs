//! Generic, module-free C-ABI [`FrameTickHook`] adapter ([`CAbiTickHook`]) and reload-safe
//! shared registry ([`SharedTickHooks`]) used by both `nv-runtime` and `HotAppInstance` hosts.

use core::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::table::NvTableView;
use nativeview_abi::{
    slab_ptr, NodeId, NvAnimKeyframe, NvAppHandle, NvBufferSlice, NvCommitView,
    NvCompositorAnimation, NvLayoutRect, NvNodeRow, NvParamOverride, NvPublishOverride,
    NvRuntimeStatus, NvScrollContainer, NvScrollOffset, NvTickHookRegistrar, NvTickHookVtable,
    NvTickHooksApi, NV_COMMIT_FLAG_SUPPRESS_TRANSITIONS, NV_COMMIT_FLAG_TOKENS_CHANGED,
    NV_SETTLED_PARAMS, NV_SETTLED_RECT, NV_SETTLED_TRANSFORM, NV_SETTLED_TYPOGRAPHY,
    NV_SETTLED_VISUAL,
};
use nativeview_store::{ChangeSet, NodeStore, ResourceId, ResourceStore, Transaction};

use super::super::ffi_catch_unwind;
use super::super::raw_tick_hook::{read_tick_hook_vtable, tick_hook_priority, OverrideSink, RawTickHook};
use crate::ext::frame::{
    FrameTickHook, FrameTickRegistry, NodePublishOverride, ScenePublishOverrides, SlotWaker,
    TickDemand, TickHookId,
};

unsafe extern "C" fn commit_resource_payload(
    resource_ctx: *mut c_void,
    resource_id: u32,
    out_kind: *mut u64,
    out_payload: *mut NvBufferSlice,
) -> i32 {
    if resource_ctx.is_null() || out_payload.is_null() {
        return NvRuntimeStatus::InvalidArg.as_i32();
    }
    // SAFETY: `resource_ctx` borrows `&ResourceStore` for the synchronous `on_commit` call.
    let resources = unsafe { &*(resource_ctx.cast::<ResourceStore>()) };
    let id = ResourceId(resource_id);
    let (Some(kind), Some(bytes)) = (resources.kind(id), resources.payload_bytes(id)) else {
        return NvRuntimeStatus::NotFound.as_i32();
    };
    if !out_kind.is_null() {
        // SAFETY: Caller passed a valid out pointer.
        unsafe { out_kind.write(kind.0) };
    }
    // SAFETY: Caller passed a valid out pointer.
    unsafe { out_payload.write(NvBufferSlice::from_slice(bytes)) };
    NvRuntimeStatus::Ok.as_i32()
}

impl OverrideSink for ScenePublishOverrides {
    fn push_override(&mut self, ov: &NvPublishOverride) {
        self.entries.extend(NodePublishOverride::from_abi(ov));
    }

    fn push_resource(&mut self, node: NodeId, field: u32, kind: u64, words: &[u32]) {
        self.push_resource_words(node, field, kind, words);
    }

    fn push_settled(&mut self, node: NodeId, mask: u32) {
        for (bit, settled) in [
            (NV_SETTLED_VISUAL, &mut self.settled_visual),
            (NV_SETTLED_TRANSFORM, &mut self.settled_transform),
            (NV_SETTLED_TYPOGRAPHY, &mut self.settled_typography),
            (NV_SETTLED_RECT, &mut self.settled_rect),
            (NV_SETTLED_PARAMS, &mut self.settled_params),
        ] {
            if (mask & bit) != 0 {
                settled.push(node);
            }
        }
    }

    fn push_param(&mut self, ov: &NvParamOverride) {
        self.push_param_override(*ov);
    }
}

unsafe extern "C" fn emit_compositor_animation(
    sink_ctx: *mut c_void,
    anim: *const NvCompositorAnimation,
    keyframes: *const NvAnimKeyframe,
    keyframe_count: u32,
) {
    if sink_ctx.is_null() || anim.is_null() {
        return;
    }
    // SAFETY: `sink_ctx` borrows `&mut ScenePublishOverrides` for `collect_publish_overrides`.
    let out = unsafe { &mut *(sink_ctx.cast::<ScenePublishOverrides>()) };
    // SAFETY: Non-null `anim` points to a readable `NvCompositorAnimation`.
    let raw = unsafe { *anim };
    if raw.node_id.is_null() {
        return;
    }
    let kf_slice = if keyframes.is_null() || keyframe_count == 0 {
        &[][..]
    } else {
        // SAFETY: Caller passes `keyframe_count` readable `NvAnimKeyframe` entries.
        unsafe { core::slice::from_raw_parts(keyframes, keyframe_count as usize) }
    };
    out.push_compositor_animation(raw, kf_slice);
}

/// [`nativeview_abi::NvTickHookWakeFn`] handed to C-ABI hooks: wakes the hook's runtime slot.
unsafe extern "C" fn slot_wake(wake_ctx: *mut c_void) {
    if wake_ctx.is_null() {
        return;
    }
    // SAFETY: `wake_ctx` is the `CAbiTickHook::waker` box, alive until after `destroy` returned.
    unsafe { &*wake_ctx.cast::<SlotWaker>() }.wake();
}

/// Zero-alloc steady-state [`FrameTickHook`] wrapping a caller-supplied [`NvTickHookVtable`].
pub struct CAbiTickHook {
    /// Declared first: `destroy` returns before `waker` drops.
    raw: RawTickHook,
    /// The slot waker handed to `vtable.bind_waker`; boxed so its address stays stable.
    waker: Option<Box<SlotWaker>>,
    /// Reusable `NvTableView` scratch populated and cleared synchronously inside `on_commit`
    /// (capacity stays warm for 0 allocs; never retains borrowed pointers across calls).
    tables: Vec<NvTableView>,
    /// Reusable `dirty_owners` / `detached_owners` scratch for `publish_table_views`.
    dirty_buf: Vec<NodeId>,
}

// SAFETY: `CAbiTickHook` is owned exclusively by its registry, and `tables` is always empty between
// calls.
unsafe impl Send for CAbiTickHook {}

impl CAbiTickHook {
    /// Creates an unarmed wrapper around `(vtable, ctx)`. Call [`Self::arm_ownership`] once
    /// registration cannot fail so `Drop` runs `vtable.destroy(ctx)`.
    ///
    /// # Safety
    /// `vtable` must be valid and its callbacks must remain loaded until this hook is dropped;
    /// `ctx` must be the context `vtable`'s callbacks expect.
    pub unsafe fn new(vtable: NvTickHookVtable, ctx: *mut c_void) -> Self {
        Self {
            // SAFETY: Forwarded caller contract.
            raw: unsafe { RawTickHook::new(vtable, ctx) },
            waker: None,
            tables: Vec::new(),
            dirty_buf: Vec::new(),
        }
    }

    /// Arms `Drop` to invoke `vtable.destroy(ctx)`.
    #[inline]
    pub fn arm_ownership(&mut self) {
        self.raw.arm_ownership();
    }
}

impl FrameTickHook for CAbiTickHook {
    #[inline]
    fn demand(&self) -> TickDemand {
        self.raw.demand()
    }

    fn on_commit(&mut self, store: &NodeStore, changes: &ChangeSet) -> TickDemand {
        let Some(f) = self.raw.vtable.on_commit else {
            return self.demand();
        };
        store.publish_table_views(changes, &mut self.tables, &mut self.dirty_buf);
        let rows = store.node_rows();
        let mut flags = 0u32;
        if changes.tokens_changed {
            flags |= NV_COMMIT_FLAG_TOKENS_CHANGED;
        }
        if changes.suppress_transitions {
            flags |= NV_COMMIT_FLAG_SUPPRESS_TRANSITIONS;
        }
        let commit = NvCommitView {
            node_capacity: rows.len() as u32,
            table_count: self.tables.len() as u32,
            created_count: changes.created.len() as u32,
            touched_count: changes.touched.len() as u32,
            removed_count: changes.removed.len() as u32,
            flags,
            rows: slab_ptr(rows).cast::<NvNodeRow>(),
            tables: slab_ptr(&self.tables),
            created: slab_ptr(&changes.created),
            touched: slab_ptr(&changes.touched),
            removed: slab_ptr(&changes.removed),
            resource_ctx: core::ptr::from_ref(store.resources()).cast_mut().cast(),
            resource_payload: Some(commit_resource_payload),
        };
        // SAFETY: `commit` and its borrowed slices/resource_ctx live for the duration of this call.
        let demand = self.raw.call(|ctx, next_ms| unsafe { f(ctx, &raw const commit, next_ms) });
        self.tables.clear();
        demand
    }

    fn on_layout(
        &mut self,
        _store: &NodeStore,
        rects: &[NvLayoutRect],
        box_kinds: &[u8],
        flags: u32,
    ) -> TickDemand {
        let Some(f) = self.raw.vtable.on_layout else {
            return TickDemand::Idle;
        };
        let cap = rects.len().min(box_kinds.len()) as u32;
        // SAFETY: `rects` and `box_kinds` remain valid for `cap` entries during this call.
        self.raw.call(|ctx, next_ms| unsafe {
            f(
                ctx,
                slab_ptr(rects),
                slab_ptr(box_kinds),
                cap,
                flags,
                next_ms,
            )
        })
    }

    fn on_scroll(
        &mut self,
        _store: &NodeStore,
        scroll_offsets: &[NvScrollOffset],
        scroll_containers: &[NvScrollContainer],
    ) -> TickDemand {
        let Some(f) = self.raw.vtable.on_scroll else {
            return TickDemand::Idle;
        };
        // SAFETY: `scroll_offsets` and `scroll_containers` live for this synchronous call.
        self.raw.call(|ctx, next_ms| unsafe {
            f(
                ctx,
                slab_ptr(scroll_offsets),
                scroll_offsets.len() as u32,
                slab_ptr(scroll_containers),
                scroll_containers.len() as u32,
                next_ms,
            )
        })
    }

    #[inline]
    fn tick(&mut self, _tx: &mut Transaction<'_>, dt_s: f32, now_ms: u64) -> TickDemand {
        self.raw.tick(dt_s, now_ms)
    }

    #[inline]
    fn has_publish_overrides(&self) -> bool {
        self.raw.has_publish_overrides()
    }

    #[inline]
    fn take_publish_dirty(&mut self) -> bool {
        self.raw.take_publish_dirty()
    }

    fn collect_publish_overrides(&mut self, out: &mut ScenePublishOverrides) {
        self.raw.collect_publish_overrides(out);
        self.raw.collect_param_overrides(out);
        if let Some(f) = self.raw.vtable.collect_compositor_animations {
            // SAFETY: `out` lives for the synchronous call; the trampoline pushes directly into it.
            unsafe {
                f(self.raw.ctx(), core::ptr::from_mut(out).cast(), emit_compositor_animation);
            }
        }
    }

    fn on_clock(&mut self, now_ms: u64) {
        if let Some(f) = self.raw.vtable.on_clock {
            // SAFETY: `ctx` is live until `Drop`.
            unsafe { f(self.raw.ctx(), now_ms) };
        }
    }

    fn on_scene_reset(&mut self) {
        if let Some(f) = self.raw.vtable.on_scene_reset {
            // SAFETY: `ctx` is live until `Drop`.
            unsafe { f(self.raw.ctx()) };
        }
    }

    fn bind_waker(&mut self, waker: SlotWaker) {
        if self.raw.vtable.bind_waker.is_none() {
            return;
        }
        let previous = self.waker.replace(Box::new(waker));
        let wake_ctx = self
            .waker
            .as_deref()
            .map_or(core::ptr::null_mut(), |w| core::ptr::from_ref(w).cast_mut().cast());
        // SAFETY: `wake_ctx` (boxed, stable address) stays valid until after
        // `destroy` returns or the next `bind_waker` returns.
        unsafe { self.raw.bind_waker(slot_wake, wake_ctx) };
        drop(previous);
    }

    fn set_reduced_motion(&mut self, reduced: bool) -> TickDemand {
        let Some(f) = self.raw.vtable.set_reduced_motion else {
            return TickDemand::Idle;
        };
        // SAFETY: `ctx` is live until `Drop`.
        self.raw.call(|ctx, next_ms| unsafe { f(ctx, u32::from(reduced), next_ms) })
    }

    fn set_compositor_anim_caps(&mut self, caps: u32) -> TickDemand {
        let Some(f) = self.raw.vtable.set_compositor_anim_caps else {
            return TickDemand::Idle;
        };
        // SAFETY: `ctx` is live until `Drop`.
        self.raw.call(|ctx, next_ms| unsafe { f(ctx, caps, next_ms) })
    }
}

struct SharedTickHooksInner {
    registry: Mutex<FrameTickRegistry>,
    has_hooks: AtomicBool,
    on_wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

/// Reload-safe, thread-safe [`FrameTickRegistry`] handle shared between a loaded `cdylib` app
/// (`HotAppInstance`) and a compositor backend hook (`AppTickHooksCompositorHook`).
///
/// `HotAppInstance` installs its `NV_IFACE_TICK_HOOKS` into this handle and synchronously
/// removes and destroys every hook it installed BEFORE calling `surface.destroy` or unloading
/// the `cdylib`, regardless of when the compositor backend drops.
#[derive(Clone)]
pub struct SharedTickHooks {
    inner: Arc<SharedTickHooksInner>,
}

impl Default for SharedTickHooks {
    fn default() -> Self {
        Self::new()
    }
}

impl SharedTickHooks {
    /// Creates an empty handle without a host wake callback.
    pub fn new() -> Self {
        Self {
            inner: Arc::new(SharedTickHooksInner {
                registry: Mutex::new(FrameTickRegistry::new()),
                has_hooks: AtomicBool::new(false),
                on_wake: None,
            }),
        }
    }

    /// Creates an empty handle whose hook [`SlotWaker`]s invoke `on_wake`.
    pub fn with_on_wake(on_wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            inner: Arc::new(SharedTickHooksInner {
                registry: Mutex::new(FrameTickRegistry::with_on_wake(Arc::clone(&on_wake))),
                has_hooks: AtomicBool::new(false),
                on_wake: Some(on_wake),
            }),
        }
    }

    /// Returns `true` when at least one hook is currently registered (O(1) lock-free check).
    #[inline]
    pub fn has_hooks(&self) -> bool {
        self.inner.has_hooks.load(Ordering::Acquire)
    }

    /// Runs `f` with exclusive mutable access to the underlying [`FrameTickRegistry`].
    #[inline]
    pub fn with_registry<R>(&self, f: impl FnOnce(&mut FrameTickRegistry) -> R) -> R {
        let mut reg = self
            .inner
            .registry
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let res = f(&mut reg);
        self.inner.has_hooks.store(!reg.is_empty(), Ordering::Release);
        res
    }

    /// Returns `true` if any registered hook is due at `now_ms` (lock-free `false` when empty).
    #[inline]
    pub fn has_due(&self, now_ms: u64) -> bool {
        if !self.has_hooks() {
            return false;
        }
        self.with_registry(|reg| reg.has_due(now_ms))
    }

    /// Returns the aggregate [`TickDemand`] of all registered hooks at `now_ms` (lock-free `Idle`
    /// when empty).
    #[inline]
    pub fn next_demand(&self, now_ms: u64) -> TickDemand {
        if !self.has_hooks() {
            return TickDemand::Idle;
        }
        self.with_registry(|reg| reg.next_demand(now_ms))
    }

    /// Invokes `api.install(handle, registrar)` and records every installed [`TickHookId`] in
    /// `out_ids`. Returns `true` when at least one installed hook requested an immediate wake.
    ///
    /// # Safety
    /// `api` and `handle` must be a live `NV_IFACE_TICK_HOOKS` table and app handle from a loaded
    /// image that remains loaded until every ID pushed into `out_ids` is removed via
    /// [`Self::remove_ids`].
    pub unsafe fn install_from_api(
        &self,
        api: NvTickHooksApi,
        handle: NvAppHandle,
        out_ids: &mut Vec<TickHookId>,
    ) -> bool {
        struct Installer<'a> {
            reg: &'a mut FrameTickRegistry,
            ids: &'a mut Vec<TickHookId>,
            wake: bool,
        }

        unsafe extern "C" fn registrar_add(
            registrar_ctx: *mut c_void,
            hook: *const NvTickHookVtable,
            ctx: *mut c_void,
        ) -> i32 {
            if registrar_ctx.is_null() {
                return NvRuntimeStatus::InvalidArg.as_i32();
            }
            ffi_catch_unwind(
                "SharedTickHooks::registrar_add",
                NvRuntimeStatus::Panic.as_i32(),
                || {
                    // SAFETY: `install_from_api` keeps `Installer` alive for the synchronous call.
                    let installer = unsafe { &mut *registrar_ctx.cast::<Installer<'_>>() };
                    // SAFETY: Caller upholds `NvTickHookAddFn` contract for `hook` and `ctx`.
                    let vtable = match unsafe { read_tick_hook_vtable(hook) } {
                        Ok(v) => v,
                        Err(_) => return NvRuntimeStatus::InvalidArg.as_i32(),
                    };
                    let priority = tick_hook_priority(&vtable);
                    // SAFETY: Caller guarantees `vtable` & `ctx` remain valid until `remove_ids`.
                    let mut wrapped = Box::new(unsafe { CAbiTickHook::new(vtable, ctx) });
                    wrapped.arm_ownership();
                    let (id, _slot, demand) = installer.reg.push_with_priority(priority, wrapped);
                    installer.ids.push(id);
                    if demand != TickDemand::Idle {
                        installer.wake = true;
                    }
                    NvRuntimeStatus::Ok.as_i32()
                },
            )
        }

        let wake = {
            let mut reg = self
                .inner
                .registry
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let mut installer = Installer {
                reg: &mut reg,
                ids: out_ids,
                wake: false,
            };
            let registrar = NvTickHookRegistrar {
                ctx: (&raw mut installer).cast(),
                add: registrar_add,
            };
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                // SAFETY: `handle` is live and `registrar` lives for the synchronous call.
                unsafe { (api.install)(handle, &raw const registrar) };
            }));
            let wake = installer.wake;
            self.inner.has_hooks.store(!reg.is_empty(), Ordering::Release);
            drop(reg);
            if let Err(payload) = res {
                std::panic::resume_unwind(payload);
            }
            wake
        };
        if wake && let Some(on_wake) = &self.inner.on_wake {
            on_wake();
        }
        wake
    }

    /// Removes and destroys every hook ID in `ids` (draining `ids`).
    pub fn remove_ids(&self, ids: &mut Vec<TickHookId>) {
        if ids.is_empty() {
            return;
        }
        let mut reg = self
            .inner
            .registry
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        for id in ids.drain(..) {
            let _ = reg.remove(id);
        }
        self.inner.has_hooks.store(!reg.is_empty(), Ordering::Release);
    }
}
