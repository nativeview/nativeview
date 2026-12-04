//! Application seam ([`WebSessionApp`]) and generic [`DioxusWebApp`] / [`ReactiveWebApp`]
//! adapters for [`crate::session::WebAppSession`].

use std::any::Any;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use nativeview_abi::{FrameId, HostServiceId, NvDirectHostEnv, NvHostCallbacks, SurfaceId, ValidatedEvents};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::{WebBackend, WebTableRegistry};
use nativeview_dioxus::DioxusSurface;
use nativeview_engine::{BackendApplyStats, BackendError, RuntimeApp, StoreBackend, Viewport};
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_view::{ReactiveSurface, View};

/// Hosted application seam decoupled from specific app crates so `nativeview-backend-web-runtime`
/// remains reusable across any web host or bundle.
pub trait WebSessionApp: 'static {
    /// Registers the hosted app family's shared web table plugins (the same set its SSR server
    /// or prerenderer registers) onto `backend`.
    fn register_web_systems(&self, backend: &mut WebBackend);

    /// Stable persistence slug (e.g. `"studio"`, `"kitchen-sink"`), or `None` if stateless.
    fn app_slug(&self) -> Option<&'static str> {
        None
    }

    /// Snapshot state schema version associated with [`Self::app_slug`].
    fn schema_version(&self) -> u32 {
        1
    }

    /// Applies the initial browser viewport before Frame 0 for apps that consume layout events.
    fn apply_initial_viewport(&mut self, _surface_id: SurfaceId, _viewport: Viewport) {}

    fn commit_to_timed(
        &mut self,
        frame_id: FrameId,
        backend: &mut WebBackend,
    ) -> Result<(u64, BackendApplyStats), BackendError>;

    fn store(&self) -> &NodeStore;

    /// Optional mutable store access enabling per-frame [`nativeview_engine::FrameTickHook`]s.
    fn store_mut(&mut self) -> Option<&mut NodeStore> {
        None
    }

    #[cfg(feature = "dev")]
    fn apply_hot_patch(&mut self, _patch: &nativeview_engine::HotPatchMsg) -> bool {
        false
    }

    fn poll_work(&mut self, waker: &core::task::Waker) -> bool;

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool;

    fn take_unconsumed_key(&mut self) -> bool;

    fn bind_host(&mut self, _callbacks: Option<NvHostCallbacks>) -> bool {
        false
    }

    fn dispatch_host_events(&mut self, _batch: &[u8]) -> bool {
        false
    }

    fn bind_direct_host(&mut self, _env: Option<NvDirectHostEnv>) -> bool {
        false
    }

    fn dispatch_direct_completion(
        &mut self,
        _local_req_id: u64,
        _status: i32,
        _payload: &[u8],
    ) -> bool {
        false
    }

    fn dispatch_direct_event(
        &mut self,
        _service_id: HostServiceId,
        _event_id: u32,
        _flags: u32,
        _payload: &[u8],
    ) -> bool {
        false
    }

    fn snapshot_state(&mut self) -> Option<Vec<u8>> {
        None
    }

    fn try_restore_state(&mut self, _bytes: &[u8]) -> bool {
        false
    }

    /// Builds a fresh canonical instance restored from `state_bytes` for 0ms SSR snapshot capture.
    fn build_canonical_for_state(
        &self,
        _surface_id: SurfaceId,
        _viewport: Viewport,
        _state_bytes: &[u8],
    ) -> Option<Box<dyn WebSessionApp>> {
        None
    }

    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

/// Generic [`WebSessionApp`] hosting any [`DioxusSurface`] with its web plugin registrar.
pub struct DioxusWebApp {
    surface: DioxusSurface,
    register: fn(&mut WebTableRegistry),
}

impl DioxusWebApp {
    pub fn new(surface: DioxusSurface, register: fn(&mut WebTableRegistry)) -> Self {
        Self { surface, register }
    }

    pub fn surface(&self) -> &DioxusSurface {
        &self.surface
    }

    pub fn surface_mut(&mut self) -> &mut DioxusSurface {
        &mut self.surface
    }
}

impl WebSessionApp for DioxusWebApp {
    fn register_web_systems(&self, backend: &mut WebBackend) {
        (self.register)(backend.table_registry_mut());
    }

    fn commit_to_timed(
        &mut self,
        frame_id: FrameId,
        backend: &mut WebBackend,
    ) -> Result<(u64, BackendApplyStats), BackendError> {
        self.surface.commit_to_timed(frame_id, backend)
    }

    fn store(&self) -> &NodeStore {
        self.surface.store()
    }

    fn store_mut(&mut self) -> Option<&mut NodeStore> {
        Some(self.surface.store_mut())
    }

    #[cfg(feature = "dev")]
    fn apply_hot_patch(&mut self, patch: &nativeview_engine::HotPatchMsg) -> bool {
        self.surface.apply_hot_patch(patch)
    }

    fn poll_work(&mut self, waker: &core::task::Waker) -> bool {
        self.surface.poll_work(waker)
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        self.surface.dispatch_events(events)
    }

    fn take_unconsumed_key(&mut self) -> bool {
        self.surface.take_unconsumed_key()
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        self.surface.dispatch_window_inset_events(batch).0
    }

    fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) -> bool {
        self.surface.bind_direct_host(env)
    }

    fn dispatch_direct_completion(
        &mut self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
    ) -> bool {
        self.surface
            .dispatch_direct_completion(local_req_id, status, payload)
    }

    fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        self.surface
            .dispatch_direct_event(service_id, event_id, flags, payload)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

type CanonicalReactiveFactory = Arc<dyn Fn(SurfaceId) -> ReactiveRuntimeApp>;

/// Generic [`WebSessionApp`] hosting any [`ReactiveRuntimeApp`] / [`ReactiveSurface`] with its
/// web plugin registrar. Derefs to [`ReactiveRuntimeApp`] for `surface`, `host_props`,
/// `direct_host`, `direct_events`, `wait_for_work`, `render_frame`, and `set_props_binary`.
pub struct ReactiveWebApp {
    app: ReactiveRuntimeApp,
    register: fn(&mut WebTableRegistry),
    on_register_backend: Option<fn(&mut WebBackend)>,
    pending_initial_viewport: Option<(SurfaceId, Viewport)>,
    app_slug: Option<&'static str>,
    schema_version: u32,
    canonical_factory: Option<CanonicalReactiveFactory>,
}

impl ReactiveWebApp {
    pub fn new(app: ReactiveRuntimeApp, register: fn(&mut WebTableRegistry)) -> Self {
        Self { app, register, on_register_backend: None, pending_initial_viewport: None, app_slug: None, schema_version: 1, canonical_factory: None }
    }
    pub fn from_surface(surface: ReactiveSurface, register: fn(&mut WebTableRegistry)) -> Self { Self::new(ReactiveRuntimeApp::new(surface), register) }
    pub fn from_view<V: View + 'static>(sid: SurfaceId, root: impl FnOnce() -> V + 'static, register: fn(&mut WebTableRegistry)) -> Self {
        Self::new(ReactiveRuntimeApp::from_view(sid, root), register)
    }
    /// Installs a backend-level setup hook invoked on every `register_web_systems` call.
    pub fn with_backend_setup(mut self, setup: fn(&mut WebBackend)) -> Self { self.on_register_backend = Some(setup); self }
    /// Configures snapshot persistence metadata and an optional canonical Frame-0 builder.
    pub fn with_persistence(mut self, slug: &'static str, schema_version: u32, canonical: impl Fn(SurfaceId) -> ReactiveRuntimeApp + 'static) -> Self {
        self.app_slug = Some(slug);
        self.schema_version = schema_version;
        self.canonical_factory = Some(Arc::new(canonical));
        self
    }
    #[inline] pub fn app(&self) -> &ReactiveRuntimeApp { &self.app }
    #[inline] pub fn app_mut(&mut self) -> &mut ReactiveRuntimeApp { &mut self.app }
}

impl Deref for ReactiveWebApp { type Target = ReactiveRuntimeApp; #[inline] fn deref(&self) -> &Self::Target { &self.app } }
impl DerefMut for ReactiveWebApp { #[inline] fn deref_mut(&mut self) -> &mut Self::Target { &mut self.app } }

impl WebSessionApp for ReactiveWebApp {
    fn register_web_systems(&self, backend: &mut WebBackend) {
        (self.register)(backend.table_registry_mut());
        if let Some(setup) = self.on_register_backend { setup(backend); }
    }
    fn app_slug(&self) -> Option<&'static str> { self.app_slug }
    fn schema_version(&self) -> u32 { self.schema_version }
    fn apply_initial_viewport(&mut self, sid: SurfaceId, vp: Viewport) {
        let Some(batch) = crate::session::viewport_layout_batch(sid, vp) else { return; };
        if self.app.surface().is_mounted() { let _ = self.app.dispatch_events(batch.as_validated()); } else { self.pending_initial_viewport = Some((sid, vp)); }
    }
    fn commit_to_timed(&mut self, frame_id: FrameId, backend: &mut WebBackend) -> Result<(u64, BackendApplyStats), BackendError> {
        let Some((sid, vp)) = self.pending_initial_viewport.take() else { return self.app.commit_to_timed(frame_id, backend); };
        let Some(batch) = crate::session::viewport_layout_batch(sid, vp) else { return self.app.commit_to_timed(frame_id, backend); };
        #[cfg(not(target_arch = "wasm32"))] let t_rec = std::time::Instant::now();
        let _ = self.app.surface_mut().reconcile_frame(frame_id);
        let stats = if self.app.dispatch_events(batch.as_validated()) {
            let mut merged = ChangeSet::default();
            merged.copy_from(self.app.surface().last_changes());
            let _ = self.app.surface_mut().reconcile_frame(frame_id);
            merged.merge_from(self.app.surface().last_changes());
            backend.commit(self.app.surface().store(), &merged)?
        } else {
            backend.commit(self.app.surface().store(), self.app.surface().last_changes())?
        };
        #[cfg(not(target_arch = "wasm32"))] let us = t_rec.elapsed().as_micros() as u64;
        #[cfg(target_arch = "wasm32")] let us = 0u64;
        Ok((us, stats))
    }
    fn store(&self) -> &NodeStore { self.app.surface().store() }
    fn store_mut(&mut self) -> Option<&mut NodeStore> { Some(self.app.surface_mut().store_mut()) }
    #[cfg(feature = "dev")] fn apply_hot_patch(&mut self, patch: &nativeview_engine::HotPatchMsg) -> bool { self.app.apply_hot_patch(patch).unwrap_or(false) }
    fn poll_work(&mut self, waker: &core::task::Waker) -> bool { self.app.poll_work(waker) }
    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool { self.app.dispatch_events(events) }
    fn take_unconsumed_key(&mut self) -> bool { self.app.surface_mut().take_unconsumed_key() }
    fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) -> bool { self.app.bind_host(callbacks); false }
    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool { self.app.dispatch_host_events(batch) }
    fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) -> bool { self.app.bind_direct_host_sync(env) }
    fn dispatch_direct_completion(&mut self, id: u64, st: i32, p: &[u8]) -> bool { self.app.dispatch_direct_completion(id, st, p) }
    fn dispatch_direct_event(&mut self, sid: HostServiceId, eid: u32, f: u32, p: &[u8]) -> bool { self.app.dispatch_direct_event(sid, eid, f, p) }
    fn snapshot_state(&mut self) -> Option<Vec<u8>> { let b = self.app.snapshot_persisted_state(); (!b.is_empty()).then(|| b.to_vec()) }
    fn try_restore_state(&mut self, bytes: &[u8]) -> bool { !bytes.is_empty() && self.app.restore_state_checked(bytes).is_ok() }
    fn build_canonical_for_state(&self, sid: SurfaceId, vp: Viewport, bytes: &[u8]) -> Option<Box<dyn WebSessionApp>> {
        if bytes.is_empty() { return None; }
        let mut app = (self.canonical_factory.as_ref()?)(sid);
        app.restore_state_checked(bytes).ok()?;
        let mut web_app = Self { app, register: self.register, on_register_backend: self.on_register_backend, pending_initial_viewport: None, app_slug: self.app_slug, schema_version: self.schema_version, canonical_factory: self.canonical_factory.clone() };
        web_app.apply_initial_viewport(sid, vp);
        Some(Box::new(web_app))
    }
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
}
