//! Generic, module-free C-ABI [`FrameTickHook`] adapter (`CAbiTickHook`) and `NvRuntimeApi`
//! entry points (`set_reduced_motion`, `add_tick_hook`, `remove_tick_hook`), plus the
//! `NvTickHookRegistrar` through which an attached app registers its own tick hooks.

use core::ffi::c_void;

use nativeview_abi::table::NvTableView;
use nativeview_abi::{
    slab_ptr, ColorRgba, NodeId, NvAnimKeyframe, NvBufferSlice, NvCommitView,
    NvCompositorAnimation, NvLayoutRect, NvNodeRow, NvPublishOverride, NvRuntimeHandle,
    NvRuntimeStatus, NvScrollContainer, NvScrollOffset, NvTickHookRegistrar, NvTickHookVtable,
    NvTickOutcome, NV_OVERRIDE_ALL_MASK, NV_OVERRIDE_CLIP_RECT, NV_OVERRIDE_RECT,
    NV_SETTLED_RECT, NV_SETTLED_TRANSFORM, NV_SETTLED_TYPOGRAPHY, NV_SETTLED_VISUAL,
};
use nativeview_engine::{
    FrameTickHook, NodePublishOverride, ScenePublishOverrides, SlotWaker, TickDemand, TickHookId,
    TickPriority,
};
use nativeview_store::{ChangeSet, NodeStore, ResourceId, ResourceStore, Transaction};
use nativeview_tables::transform::Transform2D;

use super::{with_runtime, write_opt, SendPtr};
use crate::builder::RuntimeError;
use crate::state::RuntimeInner;
use crate::surface::SurfaceRuntime;

#[inline]
fn demand_from_abi(raw: u32, next_ms: u32) -> TickDemand {
    TickDemand::from_outcome(NvTickOutcome {
        changed: 0,
        demand: raw,
        next_tick_ms: next_ms,
        flags: 0,
    })
    .unwrap_or(TickDemand::Idle)
}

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
    // SAFETY: Caller passes valid out pointers.
    unsafe {
        write_opt(out_kind, kind.0);
        out_payload.write(NvBufferSlice::from_slice(bytes));
    }
    NvRuntimeStatus::Ok.as_i32()
}

unsafe extern "C" fn emit_publish_override(sink_ctx: *mut c_void, ov: *const NvPublishOverride) {
    if sink_ctx.is_null() || ov.is_null() {
        return;
    }
    // SAFETY: `sink_ctx` borrows `&mut ScenePublishOverrides` for `collect_publish_overrides`.
    let out = unsafe { &mut *(sink_ctx.cast::<ScenePublishOverrides>()) };
    // SAFETY: Non-null `ov` points to a readable `NvPublishOverride`.
    let raw = unsafe { *ov };
    let mut mask = raw.mask & NV_OVERRIDE_ALL_MASK;
    let rect_valid = (mask & NV_OVERRIDE_RECT) != 0
        && raw.rect_x.is_finite()
        && raw.rect_y.is_finite()
        && raw.rect_width.is_finite()
        && raw.rect_height.is_finite();
    if (mask & NV_OVERRIDE_RECT) != 0 && !rect_valid {
        mask &= !NV_OVERRIDE_RECT;
    }
    let clip_valid = raw.clip_x.is_finite()
        && raw.clip_y.is_finite()
        && raw.clip_width.is_finite()
        && raw.clip_height.is_finite()
        && raw.clip_radius.is_finite();
    if !clip_valid {
        mask &= !NV_OVERRIDE_CLIP_RECT;
    }
    let clip_on = (mask & NV_OVERRIDE_CLIP_RECT) != 0;
    if raw.node_id.is_null() || mask == 0 {
        return;
    }
    out.entries.push(NodePublishOverride {
        node: raw.node_id,
        mask,
        background: ColorRgba::from_u32(raw.background),
        border_color: ColorRgba::from_u32(raw.border_color),
        border_radius: raw.border_radius,
        opacity: raw.opacity,
        text_color: ColorRgba::from_u32(raw.text_color),
        transform: Transform2D {
            translate_x: raw.translate_x,
            translate_y: raw.translate_y,
            scale_x: raw.scale_x,
            scale_y: raw.scale_y,
            rotate_deg: raw.rotate_deg,
            origin_x: raw.origin_x,
            origin_y: raw.origin_y,
        },
        rect: NvLayoutRect {
            x: if rect_valid { raw.rect_x } else { 0.0 },
            y: if rect_valid { raw.rect_y } else { 0.0 },
            width: if rect_valid { raw.rect_width.max(0.0) } else { 0.0 },
            height: if rect_valid { raw.rect_height.max(0.0) } else { 0.0 },
        },
        clip_rect: NvLayoutRect {
            x: if clip_on { raw.clip_x } else { 0.0 },
            y: if clip_on { raw.clip_y } else { 0.0 },
            width: if clip_on { raw.clip_width.max(0.0) } else { 0.0 },
            height: if clip_on { raw.clip_height.max(0.0) } else { 0.0 },
        },
        clip_radius: if clip_on { raw.clip_radius.max(0.0) } else { 0.0 },
    });
}

unsafe extern "C" fn emit_settled_override(
    sink_ctx: *mut c_void,
    node_id: NodeId,
    settled_mask: u32,
) {
    if sink_ctx.is_null() || node_id.is_null() || settled_mask == 0 {
        return;
    }
    // SAFETY: `sink_ctx` borrows `&mut ScenePublishOverrides` for `collect_publish_overrides`.
    let out = unsafe { &mut *(sink_ctx.cast::<ScenePublishOverrides>()) };
    if (settled_mask & NV_SETTLED_VISUAL) != 0 {
        out.settled_visual.push(node_id);
    }
    if (settled_mask & NV_SETTLED_TRANSFORM) != 0 {
        out.settled_transform.push(node_id);
    }
    if (settled_mask & NV_SETTLED_TYPOGRAPHY) != 0 {
        out.settled_typography.push(node_id);
    }
    if (settled_mask & NV_SETTLED_RECT) != 0 {
        out.settled_rect.push(node_id);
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
struct CAbiTickHook {
    vtable: NvTickHookVtable,
    ctx: SendPtr,
    /// Armed immediately before `push_with_priority`; while `false`, `Drop` leaves `ctx` to the
    /// caller so failed/panicking `add_tick_hook` calls never double-free `ctx`.
    owns_ctx: bool,
    /// The slot waker handed to `vtable.bind_waker`; boxed so its address stays stable, and
    /// dropped only after `destroy` returned (fields drop after `Drop::drop`).
    waker: Option<Box<SlotWaker>>,
    /// Reusable `NvTableView` scratch populated and cleared synchronously inside `on_commit`
    /// (capacity stays warm for 0 allocs; never retains borrowed pointers across calls).
    tables: Vec<NvTableView>,
    /// Reusable `dirty_owners` / `detached_owners` scratch for `publish_table_views`.
    dirty_buf: Vec<NodeId>,
}

// SAFETY: `CAbiTickHook` is owned exclusively behind `SurfaceRuntime`'s mutex; `ctx` ownership
// transfers to the runtime under the C-ABI contract, and `tables` is always empty between calls.
unsafe impl Send for CAbiTickHook {}

impl Drop for CAbiTickHook {
    fn drop(&mut self) {
        if self.owns_ctx
            && let Some(destroy) = self.vtable.destroy
        {
            // SAFETY: Hook ownership transferred to `SurfaceRuntime` on `add_tick_hook` success.
            unsafe { destroy(self.ctx.as_ptr()) };
        }
    }
}

impl FrameTickHook for CAbiTickHook {
    #[inline]
    fn demand(&self) -> TickDemand {
        let Some(f) = self.vtable.demand else {
            return TickDemand::Idle;
        };
        let mut next_ms = 0u32;
        // SAFETY: `ctx` is live until `Drop`.
        let raw = unsafe { f(self.ctx.as_ptr(), &raw mut next_ms) };
        demand_from_abi(raw, next_ms)
    }

    fn on_commit(&mut self, store: &NodeStore, changes: &ChangeSet) -> TickDemand {
        let Some(f) = self.vtable.on_commit else {
            return self.demand();
        };
        store.publish_table_views(changes, &mut self.tables, &mut self.dirty_buf);
        let rows = store.node_rows();
        let commit = NvCommitView {
            node_capacity: rows.len() as u32,
            table_count: self.tables.len() as u32,
            created_count: changes.created.len() as u32,
            touched_count: changes.touched.len() as u32,
            removed_count: changes.removed.len() as u32,
            _reserved: 0,
            rows: slab_ptr(rows).cast::<NvNodeRow>(),
            tables: slab_ptr(&self.tables),
            created: slab_ptr(&changes.created),
            touched: slab_ptr(&changes.touched),
            removed: slab_ptr(&changes.removed),
            resource_ctx: core::ptr::from_ref(store.resources()).cast_mut().cast(),
            resource_payload: Some(commit_resource_payload),
        };
        let mut next_ms = 0u32;
        // SAFETY: `commit` and its borrowed slices/resource_ctx live for the duration of this call.
        let raw = unsafe { f(self.ctx.as_ptr(), &raw const commit, &raw mut next_ms) };
        self.tables.clear();
        demand_from_abi(raw, next_ms)
    }

    fn on_layout(
        &mut self,
        _store: &NodeStore,
        rects: &[NvLayoutRect],
        box_kinds: &[u8],
        flags: u32,
    ) -> TickDemand {
        let Some(f) = self.vtable.on_layout else {
            return TickDemand::Idle;
        };
        let cap = rects.len().min(box_kinds.len()) as u32;
        let mut next_ms = 0u32;
        // SAFETY: `rects` and `box_kinds` remain valid for `cap` entries during this synchronous call.
        let raw = unsafe {
            f(
                self.ctx.as_ptr(),
                slab_ptr(rects),
                slab_ptr(box_kinds),
                cap,
                flags,
                &raw mut next_ms,
            )
        };
        demand_from_abi(raw, next_ms)
    }

    fn on_scroll(
        &mut self,
        _store: &NodeStore,
        scroll_offsets: &[NvScrollOffset],
        scroll_containers: &[NvScrollContainer],
    ) -> TickDemand {
        let Some(f) = self.vtable.on_scroll else {
            return TickDemand::Idle;
        };
        let mut next_ms = 0u32;
        // SAFETY: `scroll_offsets` and `scroll_containers` live for this synchronous call.
        let raw = unsafe {
            f(
                self.ctx.as_ptr(),
                slab_ptr(scroll_offsets),
                scroll_offsets.len() as u32,
                slab_ptr(scroll_containers),
                scroll_containers.len() as u32,
                &raw mut next_ms,
            )
        };
        demand_from_abi(raw, next_ms)
    }

    fn tick(&mut self, _tx: &mut Transaction<'_>, dt_s: f32, now_ms: u64) -> TickDemand {
        let Some(f) = self.vtable.tick else {
            return TickDemand::Idle;
        };
        let mut next_ms = 0u32;
        // SAFETY: `ctx` is live until `Drop`.
        let raw = unsafe { f(self.ctx.as_ptr(), dt_s, now_ms, &raw mut next_ms) };
        demand_from_abi(raw, next_ms)
    }

    #[inline]
    fn has_publish_overrides(&self) -> bool {
        let Some(f) = self.vtable.has_publish_overrides else {
            return false;
        };
        // SAFETY: `ctx` is live until `Drop`.
        unsafe { f(self.ctx.as_ptr()) != 0 }
    }

    #[inline]
    fn take_publish_dirty(&mut self) -> bool {
        let Some(f) = self.vtable.take_publish_dirty else {
            return false;
        };
        // SAFETY: `ctx` is live until `Drop`.
        unsafe { f(self.ctx.as_ptr()) != 0 }
    }

    fn collect_publish_overrides(&mut self, out: &mut ScenePublishOverrides) {
        if let Some(f) = self.vtable.collect_publish_overrides {
            // SAFETY: `out` lives for the synchronous call; both trampolines push directly into `out`.
            unsafe {
                f(
                    self.ctx.as_ptr(),
                    core::ptr::from_mut(out).cast(),
                    emit_publish_override,
                    emit_settled_override,
                );
            }
        }
        if let Some(f) = self.vtable.collect_compositor_animations {
            // SAFETY: `out` lives for the synchronous call; trampoline pushes directly into `out`.
            unsafe {
                f(
                    self.ctx.as_ptr(),
                    core::ptr::from_mut(out).cast(),
                    emit_compositor_animation,
                );
            }
        }
    }

    fn on_scene_reset(&mut self) {
        if let Some(f) = self.vtable.on_scene_reset {
            // SAFETY: `ctx` is live until `Drop`.
            unsafe { f(self.ctx.as_ptr()) };
        }
    }

    fn bind_waker(&mut self, waker: SlotWaker) {
        let Some(f) = self.vtable.bind_waker else {
            return;
        };
        // The previous `wake_ctx` stays valid until `bind_waker` returns, so the hook can swap
        // it under its own lock while a concurrent wake still uses the old one.
        let previous = self.waker.replace(Box::new(waker));
        let wake_ctx = self.waker.as_deref().map_or(core::ptr::null_mut(), |w| core::ptr::from_ref(w).cast_mut().cast());
        // SAFETY: `ctx` is live; `wake_ctx` (boxed, stable address) stays valid until after
        // `destroy` returns or the next `bind_waker` returns.
        unsafe { f(self.ctx.as_ptr(), slot_wake, wake_ctx) };
        drop(previous);
    }

    fn set_reduced_motion(&mut self, reduced: bool) -> TickDemand {
        let Some(f) = self.vtable.set_reduced_motion else {
            return TickDemand::Idle;
        };
        let mut next_ms = 0u32;
        // SAFETY: `ctx` is live until `Drop`.
        let raw = unsafe { f(self.ctx.as_ptr(), u32::from(reduced), &raw mut next_ms) };
        demand_from_abi(raw, next_ms)
    }

    fn set_compositor_anim_caps(&mut self, caps: u32) -> TickDemand {
        let Some(f) = self.vtable.set_compositor_anim_caps else {
            return TickDemand::Idle;
        };
        let mut next_ms = 0u32;
        // SAFETY: `ctx` is live until `Drop`.
        let raw = unsafe { f(self.ctx.as_ptr(), caps, &raw mut next_ms) };
        demand_from_abi(raw, next_ms)
    }
}

pub(super) unsafe extern "C" fn rt_set_reduced_motion(
    handle: NvRuntimeHandle,
    reduced: u32,
) -> i32 {
    with_runtime("nv_runtime::set_reduced_motion", handle, |rt| {
        rt.set_reduced_motion_shared(reduced != 0)
    })
}

pub(super) unsafe extern "C" fn rt_set_compositor_anim_caps(
    handle: NvRuntimeHandle,
    caps: u32,
) -> i32 {
    with_runtime("nv_runtime::set_compositor_anim_caps", handle, |rt| {
        rt.set_compositor_anim_caps_shared(caps)
    })
}

/// Validates and copies a caller's [`NvTickHookVtable`] (`struct_size`, required `tick`).
///
/// # Safety
/// `hook` is null or points to at least a readable leading `u32` `struct_size`.
unsafe fn read_vtable(hook: *const NvTickHookVtable) -> Result<NvTickHookVtable, RuntimeError> {
    if hook.is_null() || !hook.is_aligned() {
        return Err(RuntimeError::InvalidArg("null or misaligned NvTickHookVtable"));
    }
    // Read `struct_size` first so shorter vtables never trigger an out-of-bounds read.
    // SAFETY: Non-null, aligned `hook` points to at least its leading `u32` `struct_size` field.
    let struct_size = unsafe { hook.cast::<u32>().read() } as usize;
    if struct_size != core::mem::size_of::<NvTickHookVtable>() {
        return Err(RuntimeError::InvalidArg("NvTickHookVtable::struct_size mismatch"));
    }
    // SAFETY: Verified `struct_size == size_of::<NvTickHookVtable>()` and alignment above.
    let vtable = unsafe { hook.read() };
    if vtable.tick.is_none() {
        return Err(RuntimeError::InvalidArg("NvTickHookVtable::tick callback is required"));
    }
    Ok(vtable)
}

/// Registers the C-ABI hook `(hook, ctx)` under the held write lock; `ctx` transfers to the
/// runtime only on `Ok`. Returns the hook id and whether the host must be woken.
///
/// # Safety
/// `hook` follows [`read_vtable`]'s contract and `ctx` is the context its callbacks expect.
unsafe fn push_c_abi_hook_locked(
    inner: &mut RuntimeInner,
    hook: *const NvTickHookVtable,
    ctx: *mut c_void,
) -> Result<(TickHookId, bool), RuntimeError> {
    // SAFETY: Forwarded caller contract.
    let vtable = unsafe { read_vtable(hook) }?;
    let priority = TickPriority(vtable.priority.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16);
    let build = || {
        Box::new(CAbiTickHook {
            vtable,
            ctx: SendPtr(ctx),
            owns_ctx: false,
            waker: None,
            tables: Vec::new(),
            dirty_buf: Vec::new(),
        })
    };
    let (id, _slot, wake) =
        SurfaceRuntime::push_scoped_locked(inner, priority, build, |h| h.owns_ctx = true);
    Ok((id, wake))
}

pub(super) unsafe extern "C" fn rt_add_tick_hook(
    handle: NvRuntimeHandle,
    hook: *const NvTickHookVtable,
    ctx: *mut c_void,
    out_hook_id: *mut u64,
) -> i32 {
    with_runtime("nv_runtime::add_tick_hook", handle, |rt| {
        // SAFETY: The `add_tick_hook` ABI contract covers `hook` and `ctx`.
        let (id, wake) = rt.with_write(|inner| unsafe { push_c_abi_hook_locked(inner, hook, ctx) })?;
        if wake {
            rt.core.wake.trigger();
        }
        // SAFETY: `out_hook_id` is null or a valid caller out slot.
        unsafe { write_opt(out_hook_id, id.raw()) };
        Ok(())
    })
}

/// The runtime state an app's [`NvTickHookRegistrar`] registers into.
struct AppHookInstaller<'a> {
    inner: &'a mut RuntimeInner,
    wake: bool,
}

unsafe extern "C" fn registrar_add(registrar_ctx: *mut c_void, hook: *const NvTickHookVtable, ctx: *mut c_void) -> i32 {
    if registrar_ctx.is_null() {
        return NvRuntimeStatus::InvalidArg.as_i32();
    }
    super::runtime_catch_unwind("NvTickHookRegistrar::add", NvRuntimeStatus::Panic.as_i32(), || {
        // SAFETY: `install_app_tick_hooks` passes its live installer for the synchronous install.
        let installer = unsafe { &mut *registrar_ctx.cast::<AppHookInstaller<'_>>() };
        // SAFETY: The `NvTickHookAddFn` contract covers `hook` and `ctx`.
        match unsafe { push_c_abi_hook_locked(installer.inner, hook, ctx) } {
            Ok((id, wake)) => {
                installer.inner.app_tick_hooks.push(id);
                installer.wake |= wake;
                NvRuntimeStatus::Ok.as_i32()
            }
            Err(e) => e.status().as_i32(),
        }
    })
}

impl RuntimeInner {
    /// Registers the attached app's own tick hooks ([`crate::app::RuntimeApp::install_tick_hooks`])
    /// right after it is attached, before its first commit; returns whether the host must be
    /// woken. [`Self::take_app`] removes them again before the app is dropped.
    ///
    /// The app is taken out of `self` only while its `install_tick_hooks` runs (the registrar
    /// borrows `self` mutably) and is put back even when that call unwinds, so hooks it
    /// registered before panicking stay recorded in `app_tick_hooks` and are destroyed before
    /// the app, never after it.
    pub(crate) fn install_app_tick_hooks(&mut self) -> bool {
        debug_assert!(self.app_tick_hooks.is_empty(), "previous app's tick hooks still registered");
        let Some(mut app) = self.app.take() else {
            return false;
        };
        let mut installer = AppHookInstaller { inner: self, wake: false };
        let registrar = NvTickHookRegistrar { ctx: (&raw mut installer).cast(), add: registrar_add };
        let installed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            app.install_tick_hooks(&registrar);
        }));
        let wake = installer.wake;
        self.app = Some(app);
        if let Err(payload) = installed {
            std::panic::resume_unwind(payload);
        }
        wake
    }
}

pub(super) unsafe extern "C" fn rt_remove_tick_hook(
    handle: NvRuntimeHandle,
    hook_id: u64,
) -> i32 {
    with_runtime("nv_runtime::remove_tick_hook", handle, |rt| {
        if hook_id == 0 {
            return Err(RuntimeError::InvalidArg("hook_id must be non-zero"));
        }
        if rt.remove_tick_hook_shared(TickHookId::from_raw(hook_id))? {
            Ok(())
        } else {
            Err(RuntimeError::NotFound("tick hook id not found"))
        }
    })
}
