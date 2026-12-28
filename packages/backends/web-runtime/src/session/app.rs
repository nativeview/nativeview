//! Application seam ([`WebSessionApp`]) and generic [`ReactiveWebApp`]
//! adapter for [`crate::session::WebAppSession`].

use std::any::Any;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use nativeview_abi::{FrameId, HostServiceId, NvDirectHostEnv, NvHostCallbacks, SurfaceId, ValidatedEvents};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::{WebBackend, WebTableRegistry};
use nativeview_engine::tracker::PointerCaptureRequest;
use nativeview_engine::{BackendApplyStats, BackendError, RuntimeApp, StoreBackend, TickDemand, Viewport};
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

    /// Reconciles and commits one frame to `backend`, returning `(reconcile_us, stats)`.
    fn commit_to_timed(
        &mut self,
        frame_id: FrameId,
        backend: &mut WebBackend,
    ) -> Result<(u64, BackendApplyStats), BackendError>;

    /// Returns a shared reference to the application's [`NodeStore`].
    fn store(&self) -> &NodeStore;

    /// Optional mutable store access enabling per-frame [`nativeview_engine::FrameTickHook`]s.
    fn store_mut(&mut self) -> Option<&mut NodeStore> {
        None
    }

    /// Applies one decoded `nv dev` binary [`nativeview_engine::HotPatchMsg`], returning `true` if state changed.
    #[cfg(feature = "dev")]
    fn apply_hot_patch(&mut self, _patch: &nativeview_engine::HotPatchMsg) -> bool {
        false
    }

    /// Returns where each of `nodes` comes from, with the places of its fields when `fields` is set.
    #[cfg(feature = "dev")]
    fn origins_of(&self, nodes: &[nativeview_abi::NodeId], _fields: bool) -> Vec<nativeview_engine::devtools::NodeOrigin> {
        vec![nativeview_engine::devtools::NodeOrigin::default(); nodes.len()]
    }

    /// Returns the live `Signal -> Memo -> Effect -> Node` reactivity graph and flush timeline.
    #[cfg(feature = "dev")]
    fn reactivity_graph(&self) -> nativeview_engine::devtools::ReactiveGraphWire {
        nativeview_engine::devtools::ReactiveGraphWire::default()
    }

    /// Opens, updates surroundings of, queries, or closes the in-app Component Page overlay.
    #[cfg(feature = "dev")]
    fn component_page(&self, _req: &nativeview_engine::devtools::ComponentPageRequest) -> Result<nativeview_engine::devtools::ComponentPageStatus, String> { Err("component page unavailable".into()) }

    /// Polls ready async tasks/effects with `waker`, returning `true` if UI state changed.
    fn poll_work(&mut self, waker: &core::task::Waker) -> bool;

    /// Dispatches a validated interaction event batch to the app, returning `true` if state changed.
    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool;

    /// Runs the app's own frame-clock work due at `now_ms` (`RuntimeApp::tick`: a surface-local
    /// gesture engine's long-press and double-tap deadlines); `true` when a render must follow.
    /// [`crate::session::WebAppSession`] calls it only on the frame [`Self::tick_demand`] asked for.
    fn tick(&mut self, _now_ms: u64) -> bool {
        false
    }

    /// The frame the app needs next at `now_ms` ([`TickDemand::Idle`]: none).
    fn tick_demand(&self, _now_ms: u64) -> TickDemand {
        TickDemand::Idle
    }

    /// Takes and clears the flag indicating whether the last key event went unconsumed by the app.
    fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome;

    /// Takes and clears whether any listener called `EventCx::prevent_default()` during the last
    /// dispatch.
    fn take_default_prevented(&mut self) -> bool {
        false
    }

    /// Drains the app's W3C pointer capture requests of the last dispatch into `sink`.
    fn drain_pointer_capture_requests(&mut self, _sink: &mut dyn FnMut(PointerCaptureRequest)) {}

    /// Binds or unbinds legacy `NV_IFACE_HOST = 5` C-ABI callbacks onto the app.
    fn bind_host(&mut self, _callbacks: Option<NvHostCallbacks>) -> bool {
        false
    }

    /// Dispatches an encoded `NvHostEventBatch` (`NVHB` v1) buffer to the app.
    fn dispatch_host_events(&mut self, _batch: &[u8]) -> bool {
        false
    }

    /// Updates the ambient [`nativeview_abi::ColorScheme`] (`Light` / `Dark`) reported by the host.
    fn set_color_scheme(&mut self, _scheme: nativeview_abi::ColorScheme) -> bool {
        false
    }

    /// Updates the ambient [`nativeview_abi::DeviceTier`] reported by the host.
    fn set_device_tier(&mut self, _tier: nativeview_abi::DeviceTier) -> bool {
        false
    }

    /// Tells the app that the page is being drawn for paper, or no longer is.
    fn set_printing(&mut self, _printing: bool) -> bool {
        false
    }

    /// Updates the ambient [`nativeview_interop::traits::ReducedMotion`] preference.
    fn set_reduced_motion(&mut self, _reduced: bool) -> bool {
        false
    }

    /// Updates the ambient [`nativeview_interop::traits::HighContrast`] preference.
    fn set_high_contrast(&mut self, _high_contrast: bool) -> bool {
        false
    }

    /// Updates the ambient [`nativeview_abi::BrowserViewportAlignment`] reported by the browser.
    fn set_browser_viewport_alignment(&mut self, _alignment: nativeview_abi::BrowserViewportAlignment) -> bool { false }

    /// Applies host key-value props (`NV_IFACE_COMPONENT::set_props`), returning `true` when
    /// application state changed and requires a re-render.
    fn set_props(&mut self, _props: nativeview_abi::NvPropsRef<'_>) -> bool {
        false
    }
    /// Binds or unbinds Direct-FFI (`NV_IFACE_DIRECT_HOST = 6`) host environment onto the app.
    fn bind_direct_host(&mut self, _env: Option<NvDirectHostEnv>) -> bool {
        false
    }

    /// Delivers an asynchronous Direct-FFI completion payload for `local_req_id`.
    fn dispatch_direct_completion(
        &mut self,
        _local_req_id: u64,
        _status: i32,
        _payload: &[u8],
    ) -> bool {
        false
    }

    /// Delivers a Direct-FFI host push event to the app.
    fn dispatch_direct_event(
        &mut self,
        _service_id: HostServiceId,
        _event_id: u32,
        _flags: u32,
        _payload: &[u8],
    ) -> bool {
        false
    }

    /// Captures the app's binary persistence snapshot payload, if supported.
    fn snapshot_state(&mut self) -> Option<Vec<u8>> {
        None
    }

    /// Captures every live `StateSlab` slot for dev hot-reload state preservation across WASM
    /// rebuilds (defaults to [`Self::snapshot_state`]).
    fn snapshot_all_state(&mut self) -> Option<Vec<u8>> {
        self.snapshot_state()
    }

    /// Attempts to restore persisted binary state, returning `true` on success.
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

    /// Returns a shared `Any` reference for host-side downcasting.
    fn as_any(&self) -> &dyn Any;
    /// Returns a mutable `Any` reference for host-side downcasting.
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

type CanonicalReactiveFactory = Arc<dyn Fn(SurfaceId) -> ReactiveRuntimeApp>;
type BackendSetupCallback = Arc<dyn Fn(&mut WebBackend)>;

/// Generic [`WebSessionApp`] hosting any [`ReactiveRuntimeApp`] / [`ReactiveSurface`] with its
/// web plugin registrar. Derefs to [`ReactiveRuntimeApp`] for `surface`, `host_props`,
/// `direct_host`, `direct_events`, `wait_for_work`, `render_frame`, and `set_props_binary`.
pub struct ReactiveWebApp {
    app: ReactiveRuntimeApp,
    register: fn(&mut WebTableRegistry),
    on_register_backend: Option<BackendSetupCallback>,
    pending_initial_viewport: Option<(SurfaceId, Viewport)>,
    app_slug: Option<&'static str>,
    schema_version: u32,
    canonical_factory: Option<CanonicalReactiveFactory>,
}

impl ReactiveWebApp {
    /// Wraps an existing [`ReactiveRuntimeApp`] with its [`WebTableRegistry`] plugin registrar.
    pub fn new(app: ReactiveRuntimeApp, register: fn(&mut WebTableRegistry)) -> Self {
        Self { app, register, on_register_backend: None, pending_initial_viewport: None, app_slug: None, schema_version: 1, canonical_factory: None }
    }
    /// Wraps a [`ReactiveSurface`] in a default [`ReactiveRuntimeApp`] with its plugin registrar.
    pub fn from_surface(surface: ReactiveSurface, register: fn(&mut WebTableRegistry)) -> Self { Self::new(ReactiveRuntimeApp::new(surface), register) }
    /// Constructs a [`ReactiveWebApp`] directly from a root [`View`] factory closure.
    pub fn from_view<V: View + 'static>(sid: SurfaceId, root: impl FnOnce() -> V + 'static, register: fn(&mut WebTableRegistry)) -> Self {
        Self::new(ReactiveRuntimeApp::from_view(sid, root), register)
    }
    /// Installs a backend-level setup hook invoked on every `register_web_systems` call.
    pub fn with_backend_setup(mut self, setup: impl Fn(&mut WebBackend) + 'static) -> Self { self.on_register_backend = Some(Arc::new(setup)); self }
    /// Configures snapshot persistence metadata and an optional canonical Frame-0 builder.
    pub fn with_persistence(mut self, slug: &'static str, schema_version: u32, canonical: impl Fn(SurfaceId) -> ReactiveRuntimeApp + 'static) -> Self {
        self.app_slug = Some(slug);
        self.schema_version = schema_version;
        self.canonical_factory = Some(Arc::new(canonical));
        self
    }
    /// Returns a shared reference to the wrapped [`ReactiveRuntimeApp`].
    #[inline] pub fn app(&self) -> &ReactiveRuntimeApp { &self.app }
    /// Returns a mutable reference to the wrapped [`ReactiveRuntimeApp`].
    #[inline] pub fn app_mut(&mut self) -> &mut ReactiveRuntimeApp { &mut self.app }
}

impl Deref for ReactiveWebApp { type Target = ReactiveRuntimeApp; #[inline] fn deref(&self) -> &Self::Target { &self.app } }
impl DerefMut for ReactiveWebApp { #[inline] fn deref_mut(&mut self) -> &mut Self::Target { &mut self.app } }

impl WebSessionApp for ReactiveWebApp {
    fn register_web_systems(&self, backend: &mut WebBackend) {
        (self.register)(backend.table_registry_mut());
        if let Some(setup) = self.on_register_backend.as_ref() { setup(backend); }
    }
    fn app_slug(&self) -> Option<&'static str> { self.app_slug }
    fn schema_version(&self) -> u32 { self.schema_version }
    fn apply_initial_viewport(&mut self, sid: SurfaceId, vp: Viewport) {
        let Some(batch) = crate::session::viewport_layout_batch(sid, vp) else { return; };
        let _ = self.app.dispatch_events(batch.as_validated());
        if !self.app.surface().is_mounted() { self.pending_initial_viewport = Some((sid, vp)); }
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
            self.app.surface_mut().flush_pending_extensions(backend);
            backend.commit(self.app.surface().store(), &merged)?
        } else {
            self.app.surface_mut().flush_pending_extensions(backend);
            backend.commit(self.app.surface().store(), self.app.surface().last_changes())?
        };
        #[cfg(not(target_arch = "wasm32"))] let us = t_rec.elapsed().as_micros() as u64;
        #[cfg(target_arch = "wasm32")] let us = 0u64;
        Ok((us, stats))
    }
    fn store(&self) -> &NodeStore { self.app.surface().store() }
    fn store_mut(&mut self) -> Option<&mut NodeStore> { Some(self.app.surface_mut().store_mut()) }
    #[cfg(feature = "dev")] fn apply_hot_patch(&mut self, patch: &nativeview_engine::HotPatchMsg) -> bool { self.app.apply_hot_patch(patch).unwrap_or(false) }
    #[cfg(feature = "dev")] fn origins_of(&self, nodes: &[nativeview_abi::NodeId], fields: bool) -> Vec<nativeview_engine::devtools::NodeOrigin> {
        self.app.surface().origins_of(nodes, fields)
    }
    #[cfg(feature = "dev")] fn reactivity_graph(&self) -> nativeview_engine::devtools::ReactiveGraphWire {
        self.app.surface().reactivity_graph_wire()
    }
    #[cfg(feature = "dev")] fn component_page(&self, req: &nativeview_engine::devtools::ComponentPageRequest) -> Result<nativeview_engine::devtools::ComponentPageStatus, String> { self.app.surface().component_page(req) }
    fn poll_work(&mut self, waker: &core::task::Waker) -> bool { self.app.poll_work(waker) }
    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool { self.app.dispatch_events(events) }
    fn tick(&mut self, now_ms: u64) -> bool { self.app.tick(now_ms) }
    fn tick_demand(&self, now_ms: u64) -> TickDemand { self.app.tick_demand(now_ms) }
    fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome { self.app.surface_mut().take_key_outcome() }
    fn take_default_prevented(&mut self) -> bool { self.app.surface_mut().take_default_prevented() }
    fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(PointerCaptureRequest)) { self.app.surface_mut().drain_pointer_capture_requests(sink) }
    fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) -> bool { self.app.bind_host(callbacks); false }
    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool { self.app.dispatch_host_events(batch) }
    fn set_color_scheme(&mut self, scheme: nativeview_abi::ColorScheme) -> bool { self.app.set_color_scheme(scheme) }
    fn set_device_tier(&mut self, tier: nativeview_abi::DeviceTier) -> bool { self.app.set_device_tier(tier) }
    fn set_printing(&mut self, printing: bool) -> bool { self.app.set_printing(printing) }
    fn set_reduced_motion(&mut self, reduced: bool) -> bool { self.app.set_reduced_motion(reduced) }
    fn set_high_contrast(&mut self, high_contrast: bool) -> bool { self.app.set_high_contrast(high_contrast) }
    fn set_browser_viewport_alignment(&mut self, alignment: nativeview_abi::BrowserViewportAlignment) -> bool {
        self.app.surface().run_in_runtime(|| self.app.traits().set_browser_viewport_alignment(alignment))
    }
    fn set_props(&mut self, props: nativeview_abi::NvPropsRef<'_>) -> bool { self.app.set_props(props).unwrap_or(false) }
    fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) -> bool { self.app.bind_direct_host_sync(env) }
    fn dispatch_direct_completion(&mut self, id: u64, st: i32, p: &[u8]) -> bool { self.app.dispatch_direct_completion(id, st, p) }
    fn dispatch_direct_event(&mut self, sid: HostServiceId, eid: u32, f: u32, p: &[u8]) -> bool { self.app.dispatch_direct_event(sid, eid, f, p) }
    fn snapshot_state(&mut self) -> Option<Vec<u8>> { let b = self.app.snapshot_persisted_state(); (!b.is_empty()).then(|| b.to_vec()) }
    fn snapshot_all_state(&mut self) -> Option<Vec<u8>> { let b = self.app.snapshot_all_state(); (!b.is_empty()).then(|| b.to_vec()) }
    fn try_restore_state(&mut self, bytes: &[u8]) -> bool { !bytes.is_empty() && self.app.restore_state_checked(bytes).is_ok() }
    fn build_canonical_for_state(&self, sid: SurfaceId, _vp: Viewport, bytes: &[u8]) -> Option<Box<dyn WebSessionApp>> {
        if bytes.is_empty() { return None; }
        let mut app = (self.canonical_factory.as_ref()?)(sid);
        app.restore_state_checked(bytes).ok()?;
        Some(Box::new(Self { app, register: self.register, on_register_backend: self.on_register_backend.clone(), pending_initial_viewport: None, app_slug: self.app_slug, schema_version: self.schema_version, canonical_factory: self.canonical_factory.clone() }))
    }
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
}
