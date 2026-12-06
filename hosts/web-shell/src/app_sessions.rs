//! Feature-gated [`WebSessionApp`] adapters for Studio Workspace and Kitchen Sink, plus
//! [`WebAppSessionExt`] convenience constructors & host-service binding helpers.

#[cfg(any(feature = "app-studio", feature = "app-kitchen-sink"))]
use std::any::Any;
#[cfg(feature = "web-host-services")]
use std::sync::Arc;

use nativeview_abi::SurfaceId;
#[cfg(any(feature = "app-studio", feature = "app-kitchen-sink"))]
use nativeview_abi::{FrameId, HostServiceId, NvDirectHostEnv, NvHostCallbacks, ValidatedEvents};
#[cfg(feature = "app-studio")]
use nativeview_abi::{EventBatchBuf, TimestampUs, ROOT_NODE_ID};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::{WebBackend, WebTableRegistry};
use nativeview_backend_web_runtime::WebAppSession;
#[cfg(any(feature = "app-studio", feature = "app-kitchen-sink"))]
use nativeview_backend_web_runtime::WebSessionApp;
use nativeview_engine::Viewport;
#[cfg(any(feature = "app-studio", feature = "app-kitchen-sink"))]
use nativeview_engine::{BackendApplyStats, BackendError, NvApp};
#[cfg(all(feature = "web-host-services", not(any(feature = "app-studio", feature = "app-kitchen-sink"))))]
use nativeview_engine::{BackendError, FrameTiming};
#[cfg(all(feature = "web-host-services", any(feature = "app-studio", feature = "app-kitchen-sink")))]
use nativeview_engine::FrameTiming;
#[cfg(feature = "app-kitchen-sink")]
use nativeview_example_kitchen_sink_app::{KitchenSinkModule, KITCHEN_SINK_STATE_VERSION};
#[cfg(any(feature = "app-studio", feature = "app-kitchen-sink"))]
use nativeview_store::NodeStore;
#[cfg(feature = "app-studio")]
use nativeview_studio_workspace_app::{StudioWorkspaceModule, STUDIO_SNAPSHOT_SCHEMA_VERSION};
use nativeview_view::View;

#[cfg(feature = "web-host-services")]
use crate::host_services::{WebHostBridgeOwner, WebHostServices};

#[cfg(feature = "app-studio")]
fn dispatch_studio_viewport_layout(surface_id: SurfaceId, module: &mut StudioWorkspaceModule, vp: Viewport) {
    if vp.width > 0.0 && vp.height > 0.0 {
        let mut ev = EventBatchBuf::with_capacity(1, 0);
        ev.push_layout(surface_id, ROOT_NODE_ID, TimestampUs::ZERO, 0.0, 0.0, vp.width, vp.height);
        let _ = module.dispatch_events(ev.as_validated());
    }
}

#[cfg(any(feature = "app-studio", feature = "app-kitchen-sink"))]
macro_rules! impl_module_web_app {
    (
        $ty:ident, $slug:literal, $ver:expr, $reg:path,
        bind_host = |$s_bh:ident, $cbs:ident| $bh:expr,
        viewport = |$s_vp:ident, $sid_vp:ident, $vp:ident| $vp_body:expr,
        canonical = |$sid_c:ident, $vp_c:ident, $bytes:ident| $canon:expr
    ) => {
        impl WebSessionApp for $ty {
            fn register_web_systems(&self, backend: &mut WebBackend) {
                $reg(backend.table_registry_mut());
                let _ = nativeview_shortcuts_web::install_shortcuts_web(backend);
            }
            fn app_slug(&self) -> Option<&'static str> { Some($slug) }
            fn schema_version(&self) -> u32 { $ver }
            fn apply_initial_viewport(&mut self, $sid_vp: SurfaceId, $vp: Viewport) { let $s_vp = self; $vp_body }
            fn commit_to_timed(&mut self, frame_id: FrameId, backend: &mut WebBackend) -> Result<(u64, BackendApplyStats), BackendError> {
                self.0.commit_to_timed(frame_id, backend)
            }
            fn store(&self) -> &NodeStore { self.0.surface().store() }
            #[cfg(feature = "dev")]
            fn apply_hot_patch(&mut self, patch: &nativeview_engine::HotPatchMsg) -> bool { self.0.apply_hot_patch(patch) }
            fn poll_work(&mut self, waker: &core::task::Waker) -> bool { self.0.poll_work(waker) }
            fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool { self.0.dispatch_events(events) }
            fn take_unconsumed_key(&mut self) -> bool { self.0.surface_mut().take_unconsumed_key() }
            fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(nativeview_engine::tracker::PointerCaptureRequest)) { self.0.surface_mut().drain_pointer_capture_requests(sink) }
            fn bind_host(&mut self, $cbs: Option<NvHostCallbacks>) -> bool { let $s_bh = self; $bh }
            fn dispatch_host_events(&mut self, batch: &[u8]) -> bool { self.0.dispatch_host_events(batch) }
            fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) -> bool { self.0.bind_direct_host_sync(env) }
            fn dispatch_direct_completion(&mut self, id: u64, st: i32, p: &[u8]) -> bool { self.0.dispatch_direct_completion(id, st, p) }
            fn dispatch_direct_event(&mut self, sid: HostServiceId, eid: u32, f: u32, p: &[u8]) -> bool { self.0.dispatch_direct_event(sid, eid, f, p) }
            fn snapshot_state(&mut self) -> Option<Vec<u8>> { Some(self.0.snapshot_state().to_vec()) }
            fn try_restore_state(&mut self, bytes: &[u8]) -> bool { self.0.try_restore_state(bytes) }
            fn build_canonical_for_state(&self, $sid_c: SurfaceId, $vp_c: Viewport, $bytes: &[u8]) -> Option<Box<dyn WebSessionApp>> { $canon }
            fn as_any(&self) -> &dyn Any { self }
            fn as_any_mut(&mut self) -> &mut dyn Any { self }
        }
    };
}

#[cfg(feature = "app-studio")]
struct StudioWebApp(StudioWorkspaceModule);

#[cfg(feature = "app-studio")]
impl_module_web_app!(
    StudioWebApp, "studio", STUDIO_SNAPSHOT_SCHEMA_VERSION, nativeview_studio_workspace_app::register_web_systems,
    bind_host = |this, cbs| this.0.bind_host_sync(cbs),
    viewport = |this, sid, vp| dispatch_studio_viewport_layout(sid, &mut this.0, vp),
    canonical = |sid, vp, bytes| {
        let mut m = StudioWorkspaceModule::with_services(sid, Arc::new(nativeview_studio_workspace_app::StudioHostServices::new()));
        if !m.try_restore_state(bytes) { return None; }
        dispatch_studio_viewport_layout(sid, &mut m, vp);
        Some(Box::new(StudioWebApp(m)))
    }
);

#[cfg(feature = "app-kitchen-sink")]
pub(crate) struct KitchenSinkWebApp(pub(crate) KitchenSinkModule);

#[cfg(feature = "app-kitchen-sink")]
impl_module_web_app!(
    KitchenSinkWebApp, "kitchen-sink", KITCHEN_SINK_STATE_VERSION, nativeview_example_kitchen_sink_app::register_web_systems,
    bind_host = |this, cbs| { this.0.bind_host(cbs); false },
    viewport = |_this, _sid, _vp| {},
    canonical = |sid, _vp, bytes| {
        let mut m = KitchenSinkModule::create(sid);
        m.try_restore_state(bytes).then(|| Box::new(KitchenSinkWebApp(m)) as Box<dyn WebSessionApp>)
    }
);

#[cfg(all(target_arch = "wasm32", any(feature = "app-studio", feature = "app-kitchen-sink")))]
pub(crate) fn schema_version_for_slug(slug: &str) -> Option<u32> {
    match slug {
        #[cfg(feature = "app-studio")]
        "studio" => Some(STUDIO_SNAPSHOT_SCHEMA_VERSION),
        #[cfg(feature = "app-kitchen-sink")]
        "kitchen-sink" => Some(KITCHEN_SINK_STATE_VERSION),
        _ => None,
    }
}

/// Extension constructors and host-service wiring on [`WebAppSession`].
pub trait WebAppSessionExt {
    fn new_reactive_app(sid: SurfaceId, app: ReactiveRuntimeApp, reg: fn(&mut WebTableRegistry), backend: WebBackend, vp: Viewport) -> Self;
    fn new_reactive_view<V: View + 'static>(sid: SurfaceId, root: impl FnOnce() -> V + 'static, reg: fn(&mut WebTableRegistry), backend: WebBackend, vp: Viewport) -> Self;
    #[cfg(feature = "app-studio")]
    fn new_studio_workspace(surface_id: SurfaceId, backend: WebBackend, viewport: Viewport) -> Self;
    #[cfg(feature = "app-studio")]
    fn new_studio_workspace_with_state(surface_id: SurfaceId, backend: WebBackend, viewport: Viewport, state_bytes: Option<&[u8]>) -> (Self, bool) where Self: Sized;
    #[cfg(feature = "app-kitchen-sink")]
    fn new_kitchen_sink(surface_id: SurfaceId, backend: WebBackend, viewport: Viewport) -> Self;
    #[cfg(feature = "app-kitchen-sink")]
    fn new_kitchen_sink_with_state(surface_id: SurfaceId, backend: WebBackend, viewport: Viewport, state_bytes: Option<&[u8]>) -> (Self, bool) where Self: Sized;
    #[cfg(feature = "web-host-services")]
    fn bind_web_host_services(&mut self, services: Arc<WebHostServices>) -> bool;
    #[cfg(feature = "web-host-services")]
    fn drain_direct_host_events(&mut self, services: &WebHostServices) -> Result<Option<FrameTiming>, BackendError>;
    #[cfg(all(target_arch = "wasm32", feature = "app-kitchen-sink"))]
    fn update_kitchen_sink_state(&mut self, f: impl FnOnce(&mut nativeview_example_kitchen_sink_app::KitchenSinkState) -> bool) -> Result<bool, BackendError>;
    #[cfg(all(test, feature = "app-kitchen-sink"))]
    fn kitchen_sink_host_services(&self) -> Option<&nativeview_host_services::FfiHostServices>;
}

impl WebAppSessionExt for WebAppSession {
    fn new_reactive_app(sid: SurfaceId, app: ReactiveRuntimeApp, reg: fn(&mut WebTableRegistry), backend: WebBackend, vp: Viewport) -> Self {
        let wrapped = nativeview_backend_web_runtime::ReactiveWebApp::new(app, reg)
            .with_backend_setup(|b| { let _ = nativeview_shortcuts_web::install_shortcuts_web(b); });
        Self::with_app(sid, Box::new(wrapped), backend, vp)
    }
    fn new_reactive_view<V: View + 'static>(sid: SurfaceId, root: impl FnOnce() -> V + 'static, reg: fn(&mut WebTableRegistry), backend: WebBackend, vp: Viewport) -> Self {
        Self::new_reactive_app(sid, ReactiveRuntimeApp::from_view(sid, root), reg, backend, vp)
    }
    #[cfg(feature = "app-studio")]
    fn new_studio_workspace(surface_id: SurfaceId, backend: WebBackend, viewport: Viewport) -> Self {
        Self::new_studio_workspace_with_state(surface_id, backend, viewport, None).0
    }
    #[cfg(feature = "app-studio")]
    fn new_studio_workspace_with_state(surface_id: SurfaceId, backend: WebBackend, viewport: Viewport, state_bytes: Option<&[u8]>) -> (Self, bool) {
        let mut module = StudioWorkspaceModule::with_services(surface_id, Arc::new(nativeview_studio_workspace_app::StudioHostServices::new()));
        let restored = state_bytes.is_some_and(|bytes| module.try_restore_state(bytes));
        dispatch_studio_viewport_layout(surface_id, &mut module, viewport);
        (Self::with_app(surface_id, Box::new(StudioWebApp(module)), backend, viewport), restored)
    }
    #[cfg(feature = "app-kitchen-sink")]
    fn new_kitchen_sink(surface_id: SurfaceId, backend: WebBackend, viewport: Viewport) -> Self {
        Self::new_kitchen_sink_with_state(surface_id, backend, viewport, None).0
    }
    #[cfg(feature = "app-kitchen-sink")]
    fn new_kitchen_sink_with_state(surface_id: SurfaceId, backend: WebBackend, viewport: Viewport, state_bytes: Option<&[u8]>) -> (Self, bool) {
        let mut module = KitchenSinkModule::create(surface_id);
        let restored = state_bytes.is_some_and(|bytes| module.try_restore_state(bytes));
        (Self::with_app(surface_id, Box::new(KitchenSinkWebApp(module)), backend, viewport), restored)
    }
    #[cfg(feature = "web-host-services")]
    fn bind_web_host_services(&mut self, services: Arc<WebHostServices>) -> bool {
        let bridge = services.into_bridge();
        let (callbacks, direct_env) = (bridge.callbacks(), services.direct_env());
        self.bind_owned_host_bridge(callbacks, direct_env, Box::new(WebHostBridgeOwner::new(services, bridge)))
    }
    #[cfg(feature = "web-host-services")]
    fn drain_direct_host_events(&mut self, services: &WebHostServices) -> Result<Option<FrameTiming>, BackendError> {
        let (mut completions, mut events) = (Vec::new(), Vec::new());
        if services.drain_direct_into(&mut completions, &mut events) == 0 { return Ok(None); }
        self.dispatch_direct_items(&completions, &events)
    }
    #[cfg(all(target_arch = "wasm32", feature = "app-kitchen-sink"))]
    fn update_kitchen_sink_state(&mut self, f: impl FnOnce(&mut nativeview_example_kitchen_sink_app::KitchenSinkState) -> bool) -> Result<bool, BackendError> {
        let Some(ks) = self.app_mut().as_any_mut().downcast_mut::<KitchenSinkWebApp>() else { return Ok(false); };
        if !ks.0.update_state(f) { return Ok(false); }
        self.render_and_submit()?;
        Ok(true)
    }
    #[cfg(all(test, feature = "app-kitchen-sink"))]
    #[expect(clippy::disallowed_methods, reason = "test-only downcast to inspect KitchenSink FfiHostServices")]
    fn kitchen_sink_host_services(&self) -> Option<&nativeview_host_services::FfiHostServices> {
        self.app().as_any().downcast_ref::<KitchenSinkWebApp>().map(|ks| ks.0.host_services())
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod reactive_shortcut_tests {
    use nativeview_abi::SurfaceId;
    use nativeview_backend_web::{WebBackend, WebKeyDown};
    use nativeview_backend_web_runtime::WebAppSession;
    use nativeview_engine::Viewport;
    use nativeview_shortcuts::{ModFlags, ShortcutBindings, ShortcutSpec, Shortcuts};
    use nativeview_view::{table_fn, Node};

    use super::WebAppSessionExt;

    #[test]
    fn reactive_view_shortcuts_web_survives_replace_backend_with_viewport() {
        let vp = Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 };
        let mut session = WebAppSession::new_reactive_view(
            SurfaceId::ROOT,
            || {
                let rule = ShortcutSpec::logical_char(ModFlags::EMPTY, '/').pack();
                Node::new().with(table_fn(move |tx, n| {
                    tx.edit::<Shortcuts>(n).bindings(Some(&ShortcutBindings::new(vec![rule])));
                }))
            },
            |_| {},
            WebBackend::new(),
            vp,
        );
        // Simulate browser boot replacing the pre-frame backend before Frame 0.
        session.replace_backend_with_viewport(WebBackend::new(), vp);
        session.render_initial().expect("initial render after replace_backend");

        let slash = WebKeyDown::new("/", "Slash", 191);
        assert!(
            session.backend_mut().run_key_down(&slash, || Some(false)).prevents_default(),
            "shortcuts_web must re-install inside register_web_systems across replace_backend_with_viewport"
        );
    }
}
