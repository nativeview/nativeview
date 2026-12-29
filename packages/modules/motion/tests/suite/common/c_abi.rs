//! Shared C-ABI `NvRuntimeApi` test harness driving [`nativeview_engine::AppTickHook`]s
//! (via `nv_runtime`'s [`nativeview_engine::CAbiTickHook`] + `FrameTickRegistry` pipeline).

#![allow(dead_code)]

use core::ffi::c_void;

use nativeview_abi::{
    NvBufferSlice, NvRuntimeApi, NvRuntimeConfig, NvRuntimeHandle, NvRuntimeStatus, NvSceneView,
    NvTickHookVtable, NvTickOutcome, NV_RUNTIME_ABI_VERSION,
};
use nativeview_engine::AppTickHook;
use nativeview_motion::DeclarativeMotionTickHook;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore, ResourceId, ValidatedWords};
use nativeview_tables::filter::{FilterList, FilterListRes};
use nativeview_tables::shape::{BoxShape, BoxShapeRes};

/// Returns an [`NvTickHookVtable`] with `struct_size` initialized and all callbacks set to `None`.
pub const fn empty_tick_hook_vtable(priority: i32) -> NvTickHookVtable {
    NvTickHookVtable {
        struct_size: core::mem::size_of::<NvTickHookVtable>() as u32,
        priority,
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
        bind_waker: None,
        set_compositor_anim_caps: None,
        collect_compositor_animations: None,
        on_clock: None,
        collect_param_overrides: None,
    }
}

/// RAII wrapper around a live `nv_runtime` C-ABI surface handle (`NvRuntimeApi`).
pub struct CAbiRuntime {
    api: &'static NvRuntimeApi,
    handle: NvRuntimeHandle,
}

impl CAbiRuntime {
    /// Creates a C-ABI runtime with the default 800×600 viewport.
    pub fn new() -> Self {
        Self::with_viewport(800.0, 600.0)
    }

    /// Creates a C-ABI runtime with an explicit logical viewport size.
    pub fn with_viewport(width: f32, height: f32) -> Self {
        let ptr = nv_runtime::nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
        assert!(!ptr.is_null(), "nv_runtime_get_interface returned null");
        // SAFETY: `nv_runtime_get_interface` returns a valid `'static` table.
        let api = unsafe { &*ptr };
        let cfg = NvRuntimeConfig {
            surface_id: 1,
            width,
            height,
            scale_factor: 1.0,
            flags: 0,
            _reserved: 0,
        };
        // SAFETY: `cfg` is initialized and `api.create` is a valid C-ABI entry point.
        let handle = unsafe { (api.create)(&raw const cfg) };
        assert!(!handle.is_null(), "create returned null");
        Self { api, handle }
    }

    /// Registers `hook` through its [`AppTickHook`] vtable via `NvRuntimeApi::add_tick_hook`
    /// (which wraps it in `nativeview_engine::CAbiTickHook` inside `FrameTickRegistry`).
    pub fn install_hook<H: AppTickHook>(&self, hook: H) -> u64 {
        let vtable = nativeview_engine::app::tick_hooks::tick_hook_vtable::<H>();
        let ctx = Box::into_raw(Box::new(hook)).cast();
        // SAFETY: `vtable` matches `ctx`; the runtime owns `ctx` on success.
        let (rc, hook_id) = unsafe { self.add_raw_tick_hook(&raw const vtable, ctx) };
        if rc != NvRuntimeStatus::Ok.as_i32() {
            // SAFETY: Rejected registration leaves `ctx` owned by the caller.
            drop(unsafe { Box::from_raw(ctx.cast::<H>()) });
        }
        assert_eq!(rc, NvRuntimeStatus::Ok.as_i32(), "add_tick_hook failed: {rc}");
        assert_ne!(hook_id, 0);
        hook_id
    }

    /// Registers a fresh [`DeclarativeMotionTickHook`] through its `AppTickHook` vtable.
    pub fn install_motion(&self) -> u64 {
        self.install_hook(DeclarativeMotionTickHook::new())
    }

    /// Invokes `NvRuntimeApi::add_tick_hook` directly, returning `(status, hook_id)`.
    ///
    /// # Safety
    /// Caller upholds `NvRuntimeApi::add_tick_hook`'s contract for `vtable` and `ctx`.
    pub unsafe fn add_raw_tick_hook(
        &self,
        vtable: *const NvTickHookVtable,
        ctx: *mut c_void,
    ) -> (i32, u64) {
        let mut hook_id = 0u64;
        // SAFETY: Forwarded caller contract; `self.handle` is live and `hook_id` is writable.
        let rc = unsafe { (self.api.add_tick_hook)(self.handle, vtable, ctx, &raw mut hook_id) };
        (rc, hook_id)
    }

    pub fn remove_hook(&self, hook_id: u64) -> i32 {
        // SAFETY: `self.handle` is a live runtime handle.
        unsafe { (self.api.remove_tick_hook)(self.handle, hook_id) }
    }

    pub fn set_reduced_motion(&self, reduced: bool) {
        // SAFETY: `self.handle` is a live runtime handle.
        let rc = unsafe { (self.api.set_reduced_motion)(self.handle, u32::from(reduced)) };
        assert_eq!(rc, NvRuntimeStatus::Ok.as_i32(), "set_reduced_motion failed: {rc}");
    }

    /// Hands finite tracks to the host compositor (`NV_COMP_ANIM_CAP_*`), as the Apple hosts do.
    pub fn set_compositor_anim_caps(&self, caps: u32) {
        // SAFETY: `self.handle` is a live runtime handle.
        let rc = unsafe { (self.api.set_compositor_anim_caps)(self.handle, caps) };
        assert_eq!(rc, NvRuntimeStatus::Ok.as_i32(), "set_compositor_anim_caps failed: {rc}");
    }

    pub fn submit_delta(
        &self,
        store: &NodeStore,
        changes: &ChangeSet,
        enc: &mut WireEncoder,
        buf: &mut Vec<u8>,
    ) {
        buf.clear();
        enc.encode(store, changes, buf);
        self.submit_packet(buf);
    }

    /// Sends the same encoded commit to a second runtime without advancing
    /// the encoder's per-session table declarations twice.
    pub fn submit_packet(&self, buf: &[u8]) {
        // SAFETY: `self.handle` is live and `buf` lives for the synchronous `submit_nv02` call.
        let rc = unsafe { (self.api.submit_nv02)(self.handle, NvBufferSlice::from_slice(buf)) };
        assert_eq!(rc, NvRuntimeStatus::Ok.as_i32(), "submit_nv02 failed: {rc}");
    }

    pub fn scroll_by(&self, node: NodeId, dx: f32, dy: f32) -> (f32, f32) {
        let mut ox = 0.0f32;
        let mut oy = 0.0f32;
        // SAFETY: `self.handle` is live and out pointers are valid.
        let rc = unsafe { (self.api.scroll_by)(self.handle, node, dx, dy, &raw mut ox, &raw mut oy) };
        assert_eq!(rc, NvRuntimeStatus::Ok.as_i32(), "scroll_by failed: {rc}");
        (ox, oy)
    }

    pub fn tick_ex(&self, dt_s: f32, now_ms: u64) -> NvTickOutcome {
        let mut out = NvTickOutcome::default();
        // SAFETY: `self.handle` is live and `out` is a writable stack out-parameter.
        let rc = unsafe { (self.api.tick_ex)(self.handle, dt_s, now_ms, &raw mut out) };
        assert_eq!(rc, NvRuntimeStatus::Ok.as_i32(), "tick_ex failed: {rc}");
        out
    }

    fn with_resource_payload<R>(
        &self,
        id: ResourceId,
        expected_kind: u64,
        f: impl FnOnce(&[u8]) -> Option<R>,
    ) -> Option<R> {
        let mut kind = 0u64;
        let mut payload = NvBufferSlice::EMPTY;
        // SAFETY: `self.handle` is live, a scene is acquired by the caller, out pointers are valid.
        let rc = unsafe { (self.api.resource_payload)(self.handle, id.0, &raw mut kind, &raw mut payload) };
        if rc != NvRuntimeStatus::Ok.as_i32() || kind != expected_kind {
            return None;
        }
        // SAFETY: the runtime keeps the payload readable until `scene_release`.
        let bytes = unsafe { payload.try_as_slice()? };
        f(bytes)
    }

    /// The `nv.res.box_shape` behind published resource `id` (call inside [`Self::with_scene`]).
    pub fn resource_shape(&self, id: ResourceId) -> Option<BoxShape> {
        self.with_resource_payload(id, BoxShapeRes::KIND.0, |bytes| {
            ValidatedWords::<BoxShapeRes>::with_le_bytes(bytes, 64, |vw| BoxShapeRes::view(vw).to_owned())
        })
    }

    /// The `nv.res.filter_list` behind published resource `id` (call inside [`Self::with_scene`]).
    pub fn resource_filter(&self, id: ResourceId) -> Option<FilterList> {
        self.with_resource_payload(id, FilterListRes::KIND.0, |bytes| {
            ValidatedWords::<FilterListRes>::with_le_bytes(bytes, FilterListRes::MAX_WORDS, |vw| {
                FilterListRes::view(vw).functions()
            })
        })
    }

    pub fn with_scene<R>(&self, f: impl FnOnce(&NvSceneView) -> R) -> R {
        struct ReleaseGuard<'a>(&'a CAbiRuntime);
        impl Drop for ReleaseGuard<'_> {
            fn drop(&mut self) {
                // SAFETY: Balances the matching `scene_acquire` on `self.0.handle`.
                let rc_rel = unsafe { (self.0.api.scene_release)(self.0.handle) };
                if !std::thread::panicking() {
                    assert_eq!(rc_rel, NvRuntimeStatus::Ok.as_i32(), "scene_release failed: {rc_rel}");
                }
            }
        }
        let mut view = NvSceneView::default();
        // SAFETY: `self.handle` is live and `view` is a writable stack out-parameter.
        let rc = unsafe { (self.api.scene_acquire)(self.handle, &raw mut view) };
        assert_eq!(rc, NvRuntimeStatus::Ok.as_i32(), "scene_acquire failed: {rc}");
        let _guard = ReleaseGuard(self);
        f(&view)
    }
}

impl Drop for CAbiRuntime {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: `self.handle` was created by `api.create` and is destroyed once on Drop.
            unsafe { (self.api.destroy)(self.handle) };
        }
    }
}
