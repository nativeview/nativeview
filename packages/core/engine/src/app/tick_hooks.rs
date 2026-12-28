//! App-supplied frame tick hooks across the `cdylib` C ABI (`NV_IFACE_TICK_HOOKS`).
//!
//! An app registers the tick hooks that drive its own state (animation drivers reading the app
//! image's statics, for example) on the surface runtime through [`crate::NvApp::install_tick_hooks`].
//! The runtime may live in another image, so a hook implements [`AppTickHook`] over borrowed C
//! views (`NvCommitView`, layout rects, scroll offsets) and [`TickHookRegistrar::add`] hands it to
//! the runtime as an [`NvTickHookVtable`]. The runtime removes and destroys every hook an app
//! registered before it destroys or hot-swaps that app, while the app image is still loaded.

use core::ffi::c_void;
use core::marker::PhantomData;

use nativeview_abi::{
    NodeId, NvAnimKeyframe, NvCommitView, NvCompositorAnimation, NvEmitCompositorAnimationFn,
    NvEmitParamOverrideFn, NvEmitPublishOverrideFn, NvEmitResourceOverrideFn,
    NvEmitSettledOverrideFn, NvLayoutRect, NvParamOverride, NvRuntimeStatus, NvScrollContainer,
    NvScrollOffset, NvTickHookRegistrar, NvTickHookVtable, NvTickHookWakeFn, NV_SETTLED_PARAMS,
    NV_SETTLED_RECT, NV_SETTLED_TRANSFORM, NV_SETTLED_TYPOGRAPHY, NV_SETTLED_VISUAL,
};

use super::ffi_catch_unwind;
use crate::ext::frame::{NodePublishOverride, ScenePublishOverrides, TickDemand, TickPriority};

/// A frame tick hook an app registers on its surface runtime over the C ABI
/// ([`TickHookRegistrar::add`]). Mirrors `FrameTickHook`, reading committed state through
/// borrowed C views instead of the runtime's `NodeStore`.
pub trait AppTickHook: Send + 'static {
    /// Dispatch priority (lower runs earlier).
    const PRIORITY: TickPriority;

    /// Current scheduling demand.
    fn demand(&self) -> TickDemand;

    /// Observes one committed store transaction.
    ///
    /// # Safety
    /// Every non-null pointer inside `commit` is valid for the duration of the call.
    unsafe fn on_commit(&mut self, _commit: &NvCommitView) -> TickDemand {
        self.demand()
    }

    /// Observes post-layout rects and effective box kinds (both indexed by node slot).
    fn on_layout(&mut self, _rects: &[NvLayoutRect], _box_kinds: &[u8], _flags: u32) -> TickDemand {
        TickDemand::Idle
    }

    /// Observes sorted scroll offsets and scroll-container geometry before publication.
    fn on_scroll(&mut self, _offsets: &[NvScrollOffset], _containers: &[NvScrollContainer]) -> TickDemand {
        TickDemand::Idle
    }

    /// Advances the hook by `dt_s` seconds at monotonic `now_ms`.
    fn tick(&mut self, dt_s: f32, now_ms: u64) -> TickDemand;

    /// Applies the OS `prefers-reduced-motion` setting (`true` = reduce).
    fn set_reduced_motion(&mut self, _reduced: bool) -> TickDemand {
        TickDemand::Idle
    }

    /// Applies the host's [`nativeview_abi::NvCompositorAnimCaps`] bitmask (`0` = CPU fallback).
    fn set_compositor_anim_caps(&mut self, _caps: u32) -> TickDemand {
        TickDemand::Idle
    }

    /// Whether a publish must include this hook's overrides or compositor animations.
    fn has_publish_overrides(&self) -> bool {
        false
    }

    /// Takes the "overrides changed since the last publish" flag.
    fn take_publish_dirty(&mut self) -> bool {
        false
    }

    /// Emits the active publish overrides and settled notifications.
    fn collect_publish_overrides(&mut self, _out: &mut PublishOverrideSink<'_>) {}

    /// Emits active compositor-offloaded animation tracks and keyframe slices.
    fn collect_compositor_animations(&mut self, _out: &mut CompositorAnimSink<'_>) {}

    /// Emits active per-node typed parameter overrides (`NvParamOverride`).
    fn collect_param_overrides(&mut self, _out: &mut ParamOverrideSink<'_>) {}

    /// Drops per-node state when the surface resets its scene.
    fn on_scene_reset(&mut self) {}

    /// Receives the runtime's monotonic clock before each commit / layout / scroll / caps
    /// notification (see `FrameTickHook::on_clock`).
    fn on_clock(&mut self, _now_ms: u64) {}

    /// Receives the wake callback of the hook's runtime slot right after registration.
    fn bind_waker(&mut self, _waker: TickHookWaker) {}
}

/// Wake callback of an [`AppTickHook`]'s runtime slot: [`Self::wake`] schedules the hook's next
/// frame from any thread, even when nothing was committed. Valid until the hook is dropped.
#[derive(Debug, Clone, Copy)]
pub struct TickHookWaker {
    wake: NvTickHookWakeFn,
    ctx: *mut c_void,
}

// SAFETY: The `NvTickHookBindWakerFn` contract makes `wake(ctx)` callable from any thread until
// the hook's `destroy` returns.
unsafe impl Send for TickHookWaker {}
// SAFETY: As above; `wake` takes no `&mut` state.
unsafe impl Sync for TickHookWaker {}

impl TickHookWaker {
    /// Schedules the hook's next frame.
    #[inline]
    pub fn wake(&self) {
        // SAFETY: Valid until the hook's `destroy` returns (see the type docs).
        unsafe { (self.wake)(self.ctx) };
    }
}

/// The runtime's publish-override sink handed to [`AppTickHook::collect_publish_overrides`].
pub struct PublishOverrideSink<'a> {
    ctx: *mut c_void,
    emit_override: NvEmitPublishOverrideFn,
    emit_resource: NvEmitResourceOverrideFn,
    emit_settled: NvEmitSettledOverrideFn,
    _borrow: PhantomData<&'a mut ()>,
}

impl PublishOverrideSink<'_> {
    /// Emits one active override.
    #[inline]
    pub fn emit(&mut self, ov: &NodePublishOverride) {
        let raw = ov.to_abi();
        // SAFETY: The runtime's sink is valid for the synchronous collect call.
        unsafe { (self.emit_override)(self.ctx, &raw const raw) };
    }

    /// Emits one resource override (`field` = `NV_OVERRIDE_RES_*`, `words` a `kind` payload).
    #[inline]
    pub fn emit_resource(&mut self, node: NodeId, field: u32, kind: u64, words: &[u32]) {
        // SAFETY: The runtime's sink is valid for the synchronous collect call; `words` outlives it.
        unsafe { (self.emit_resource)(self.ctx, node, field, kind, words.as_ptr(), words.len() as u32) };
    }

    /// Reports `node`'s `NV_SETTLED_*` channels as settled (their overrides end).
    #[inline]
    pub fn settled(&mut self, node: NodeId, mask: u32) {
        // SAFETY: The runtime's sink is valid for the synchronous collect call.
        unsafe { (self.emit_settled)(self.ctx, node, mask) };
    }

    /// Emits and clears every entry and settled list of `overrides` (capacity is kept).
    pub fn drain(&mut self, overrides: &mut ScenePublishOverrides) {
        for ov in overrides.entries.drain(..) {
            self.emit(&ov);
        }
        for i in 0..overrides.resources.len() {
            let rec = overrides.resources[i];
            self.emit_resource(rec.node, rec.field, rec.kind, overrides.resource_payload(&rec));
        }
        overrides.resources.clear();
        overrides.resource_words.clear();
        let lists = [
            (&mut overrides.settled_visual, NV_SETTLED_VISUAL),
            (&mut overrides.settled_transform, NV_SETTLED_TRANSFORM),
            (&mut overrides.settled_typography, NV_SETTLED_TYPOGRAPHY),
            (&mut overrides.settled_rect, NV_SETTLED_RECT),
            (&mut overrides.settled_params, NV_SETTLED_PARAMS),
        ];
        for (list, mask) in lists {
            for node in list.drain(..) {
                self.settled(node, mask);
            }
        }
    }
}

/// The runtime's compositor-animation sink handed to [`AppTickHook::collect_compositor_animations`].
pub struct CompositorAnimSink<'a> {
    ctx: *mut c_void,
    emit_anim: NvEmitCompositorAnimationFn,
    _borrow: PhantomData<&'a mut ()>,
}

impl CompositorAnimSink<'_> {
    /// Emits one compositor-offloaded animation track and its keyframe stops.
    #[inline]
    pub fn emit(&mut self, anim: &NvCompositorAnimation, keyframes: &[NvAnimKeyframe]) {
        let kf_ptr = if keyframes.is_empty() {
            core::ptr::null()
        } else {
            keyframes.as_ptr()
        };
        // SAFETY: The runtime's sink is valid for the synchronous collect call.
        unsafe { (self.emit_anim)(self.ctx, &raw const *anim, kf_ptr, keyframes.len() as u32) };
    }
}

/// The runtime's parameter-override sink handed to [`AppTickHook::collect_param_overrides`].
pub struct ParamOverrideSink<'a> {
    ctx: *mut c_void,
    emit_param: NvEmitParamOverrideFn,
    _borrow: PhantomData<&'a mut ScenePublishOverrides>,
}

unsafe extern "C" fn emit_param_into_overrides(ctx: *mut c_void, ov: *const NvParamOverride) {
    if ctx.is_null() || ov.is_null() {
        return;
    }
    // SAFETY: `from_overrides` guarantees `ctx` points to a live `ScenePublishOverrides` for `'a`.
    let out = unsafe { &mut *ctx.cast::<ScenePublishOverrides>() };
    // SAFETY: `ParamOverrideSink::push` passes a valid stack reference to `NvParamOverride`.
    out.push_param_override(unsafe { *ov });
}

impl<'a> ParamOverrideSink<'a> {
    /// Creates a [`ParamOverrideSink`] writing directly into `out`.
    #[inline]
    pub fn from_overrides(out: &'a mut ScenePublishOverrides) -> Self {
        Self {
            ctx: core::ptr::from_mut(out).cast(),
            emit_param: emit_param_into_overrides,
            _borrow: PhantomData,
        }
    }

    /// Emits one active [`NvParamOverride`].
    #[inline]
    pub fn push(&mut self, ov: NvParamOverride) {
        // SAFETY: The runtime's sink is valid for the synchronous collect call.
        unsafe { (self.emit_param)(self.ctx, &raw const ov) };
    }
}

/// Registers an app's [`AppTickHook`]s on the surface runtime ([`crate::NvApp::install_tick_hooks`]).
pub struct TickHookRegistrar<'a> {
    raw: &'a NvTickHookRegistrar,
}

impl<'a> TickHookRegistrar<'a> {
    /// Wraps the runtime's registrar.
    ///
    /// # Safety
    /// `raw` must be the registrar the runtime passed to `NvTickHooksApi::install` (or an
    /// equivalent honoring the `NvTickHookAddFn` contract), used only during that call.
    #[inline]
    pub const unsafe fn from_raw(raw: &'a NvTickHookRegistrar) -> Self {
        Self { raw }
    }

    /// Registers `hook`; the runtime drives it until it removes the app.
    pub fn add<H: AppTickHook>(&mut self, hook: Box<H>) -> Result<(), NvRuntimeStatus> {
        let vtable = tick_hook_vtable::<H>();
        let ctx = Box::into_raw(hook).cast::<c_void>();
        // SAFETY: `from_raw` guarantees the registrar contract; `vtable` matches `ctx`'s type.
        let rc = unsafe { (self.raw.add)(self.raw.ctx, &raw const vtable, ctx) };
        let status = NvRuntimeStatus::from_i32(rc);
        if status == NvRuntimeStatus::Ok {
            return Ok(());
        }
        // SAFETY: A rejected registration leaves `ctx` (from `Box::into_raw` above) with us.
        drop(unsafe { Box::from_raw(ctx.cast::<H>()) });
        Err(status)
    }
}

/// The [`NvTickHookVtable`] driving an `H` boxed behind `ctx`.
pub const fn tick_hook_vtable<H: AppTickHook>() -> NvTickHookVtable {
    NvTickHookVtable {
        struct_size: size_of::<NvTickHookVtable>() as u32,
        priority: H::PRIORITY.0 as i32,
        demand: Some(hook_demand::<H>),
        on_commit: Some(hook_on_commit::<H>),
        tick: Some(hook_tick::<H>),
        set_reduced_motion: Some(hook_set_reduced_motion::<H>),
        has_publish_overrides: Some(hook_has_publish_overrides::<H>),
        take_publish_dirty: Some(hook_take_publish_dirty::<H>),
        collect_publish_overrides: Some(hook_collect::<H>),
        on_scene_reset: Some(hook_on_scene_reset::<H>),
        destroy: Some(hook_destroy::<H>),
        on_layout: Some(hook_on_layout::<H>),
        on_scroll: Some(hook_on_scroll::<H>),
        bind_waker: Some(hook_bind_waker::<H>),
        set_compositor_anim_caps: Some(hook_set_compositor_anim_caps::<H>),
        collect_compositor_animations: Some(hook_collect_compositor_anims::<H>),
        on_clock: Some(hook_on_clock::<H>),
        collect_param_overrides: Some(hook_collect_param_overrides::<H>),
    }
}

/// Runs `f` on the hook behind `ctx`, encoding its demand (idle on NULL `ctx` or panic).
#[inline]
fn with_hook<H: AppTickHook>(
    name: &'static str,
    ctx: *mut c_void,
    out_next_ms: *mut u32,
    f: impl FnOnce(&mut H) -> TickDemand,
) -> u32 {
    let demand = if ctx.is_null() {
        TickDemand::Idle
    } else {
        // SAFETY: The runtime calls every slot synchronously with the `ctx` it owns exclusively.
        ffi_catch_unwind(name, TickDemand::Idle, || f(unsafe { &mut *ctx.cast::<H>() }))
    };
    let (raw, ms) = demand.to_abi();
    if !out_next_ms.is_null() {
        // SAFETY: The runtime passes a writable out slot.
        unsafe { out_next_ms.write(ms) };
    }
    raw
}

/// Runs `f` on the hook behind `ctx` for a slot without demand (`fallback` on NULL or panic).
#[inline]
fn with_hook_raw<H: AppTickHook, T>(name: &'static str, ctx: *mut c_void, fallback: T, f: impl FnOnce(&mut H) -> T) -> T {
    if ctx.is_null() {
        return fallback;
    }
    // SAFETY: As in `with_hook`.
    ffi_catch_unwind(name, fallback, || f(unsafe { &mut *ctx.cast::<H>() }))
}

/// `(ptr, len)` as a slice (empty when NULL or `len == 0`).
///
/// # Safety
/// A non-null `ptr` is readable for `len` elements for `'a`.
#[inline]
unsafe fn borrowed<'a, T>(ptr: *const T, len: u32) -> &'a [T] {
    if ptr.is_null() || len == 0 {
        return &[];
    }
    // SAFETY: Caller guarantees `ptr` is readable for `len` elements.
    unsafe { core::slice::from_raw_parts(ptr, len as usize) }
}

unsafe extern "C" fn hook_demand<H: AppTickHook>(ctx: *mut c_void, out_next_ms: *mut u32) -> u32 {
    with_hook::<H>("NvTickHookVtable::demand", ctx, out_next_ms, |h| h.demand())
}

unsafe extern "C" fn hook_on_commit<H: AppTickHook>(
    ctx: *mut c_void,
    commit: *const NvCommitView,
    out_next_ms: *mut u32,
) -> u32 {
    with_hook::<H>("NvTickHookVtable::on_commit", ctx, out_next_ms, |h| {
        if commit.is_null() {
            return h.demand();
        }
        // SAFETY: The runtime passes a valid `NvCommitView` whose slabs live for this call.
        unsafe { h.on_commit(&*commit) }
    })
}

unsafe extern "C" fn hook_on_layout<H: AppTickHook>(
    ctx: *mut c_void,
    rects: *const NvLayoutRect,
    box_kinds: *const u8,
    node_capacity: u32,
    flags: u32,
    out_next_ms: *mut u32,
) -> u32 {
    with_hook::<H>("NvTickHookVtable::on_layout", ctx, out_next_ms, |h| {
        // SAFETY: The runtime passes `node_capacity` readable entries in both slabs.
        let (rects, kinds) = unsafe { (borrowed(rects, node_capacity), borrowed(box_kinds, node_capacity)) };
        h.on_layout(rects, kinds, flags)
    })
}

unsafe extern "C" fn hook_on_scroll<H: AppTickHook>(
    ctx: *mut c_void,
    offsets: *const NvScrollOffset,
    offset_count: u32,
    containers: *const NvScrollContainer,
    container_count: u32,
    out_next_ms: *mut u32,
) -> u32 {
    with_hook::<H>("NvTickHookVtable::on_scroll", ctx, out_next_ms, |h| {
        // SAFETY: The runtime passes readable slices of the given lengths for this call.
        let (offsets, containers) = unsafe { (borrowed(offsets, offset_count), borrowed(containers, container_count)) };
        h.on_scroll(offsets, containers)
    })
}

unsafe extern "C" fn hook_tick<H: AppTickHook>(ctx: *mut c_void, dt_s: f32, now_ms: u64, out_next_ms: *mut u32) -> u32 {
    with_hook::<H>("NvTickHookVtable::tick", ctx, out_next_ms, |h| h.tick(dt_s, now_ms))
}

unsafe extern "C" fn hook_set_reduced_motion<H: AppTickHook>(
    ctx: *mut c_void,
    reduced: u32,
    out_next_ms: *mut u32,
) -> u32 {
    with_hook::<H>("NvTickHookVtable::set_reduced_motion", ctx, out_next_ms, |h| h.set_reduced_motion(reduced != 0))
}

unsafe extern "C" fn hook_set_compositor_anim_caps<H: AppTickHook>(
    ctx: *mut c_void,
    caps: u32,
    out_next_ms: *mut u32,
) -> u32 {
    with_hook::<H>("NvTickHookVtable::set_compositor_anim_caps", ctx, out_next_ms, |h| h.set_compositor_anim_caps(caps))
}

unsafe extern "C" fn hook_collect_compositor_anims<H: AppTickHook>(
    ctx: *mut c_void,
    sink_ctx: *mut c_void,
    emit_anim: NvEmitCompositorAnimationFn,
) {
    with_hook_raw::<H, _>("NvTickHookVtable::collect_compositor_animations", ctx, (), |h| {
        let mut sink = CompositorAnimSink { ctx: sink_ctx, emit_anim, _borrow: PhantomData };
        h.collect_compositor_animations(&mut sink);
    });
}

unsafe extern "C" fn hook_collect_param_overrides<H: AppTickHook>(
    ctx: *mut c_void,
    sink_ctx: *mut c_void,
    emit_param: NvEmitParamOverrideFn,
) {
    with_hook_raw::<H, _>("NvTickHookVtable::collect_param_overrides", ctx, (), |h| {
        let mut sink = ParamOverrideSink { ctx: sink_ctx, emit_param, _borrow: PhantomData };
        h.collect_param_overrides(&mut sink);
    });
}

unsafe extern "C" fn hook_has_publish_overrides<H: AppTickHook>(ctx: *mut c_void) -> u32 {
    with_hook_raw::<H, _>("NvTickHookVtable::has_publish_overrides", ctx, 0, |h| u32::from(h.has_publish_overrides()))
}

unsafe extern "C" fn hook_take_publish_dirty<H: AppTickHook>(ctx: *mut c_void) -> u32 {
    with_hook_raw::<H, _>("NvTickHookVtable::take_publish_dirty", ctx, 0, |h| u32::from(h.take_publish_dirty()))
}

unsafe extern "C" fn hook_collect<H: AppTickHook>(
    ctx: *mut c_void,
    sink_ctx: *mut c_void,
    emit_override: NvEmitPublishOverrideFn,
    emit_resource: NvEmitResourceOverrideFn,
    emit_settled: NvEmitSettledOverrideFn,
) {
    with_hook_raw::<H, _>("NvTickHookVtable::collect_publish_overrides", ctx, (), |h| {
        let mut sink = PublishOverrideSink { ctx: sink_ctx, emit_override, emit_resource, emit_settled, _borrow: PhantomData };
        h.collect_publish_overrides(&mut sink);
    });
}

unsafe extern "C" fn hook_on_clock<H: AppTickHook>(ctx: *mut c_void, now_ms: u64) {
    with_hook_raw::<H, _>("NvTickHookVtable::on_clock", ctx, (), |h| h.on_clock(now_ms));
}

unsafe extern "C" fn hook_on_scene_reset<H: AppTickHook>(ctx: *mut c_void) {
    with_hook_raw::<H, _>("NvTickHookVtable::on_scene_reset", ctx, (), H::on_scene_reset);
}

unsafe extern "C" fn hook_bind_waker<H: AppTickHook>(ctx: *mut c_void, wake: NvTickHookWakeFn, wake_ctx: *mut c_void) {
    with_hook_raw::<H, _>("NvTickHookVtable::bind_waker", ctx, (), |h| h.bind_waker(TickHookWaker { wake, ctx: wake_ctx }));
}

unsafe extern "C" fn hook_destroy<H: AppTickHook>(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    ffi_catch_unwind("NvTickHookVtable::destroy", (), || {
        // SAFETY: `ctx` came from `Box::into_raw` in `TickHookRegistrar::add`; the runtime destroys it once.
        drop(unsafe { Box::from_raw(ctx.cast::<H>()) });
    });
}
