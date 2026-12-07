//! Generic [`WebAppSessionExt`] constructors & host-service binding helpers.

#[cfg(feature = "web-host-services")]
use std::sync::Arc;

use nativeview_abi::SurfaceId;
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::{WebBackend, WebTableRegistry};
use nativeview_backend_web_runtime::WebAppSession;
#[cfg(any(feature = "web-host-services", all(target_arch = "wasm32", feature = "app-kitchen-sink")))]
use nativeview_engine::BackendError;
#[cfg(feature = "web-host-services")]
use nativeview_engine::FrameTiming;
use nativeview_engine::Viewport;
use nativeview_view::View;

#[cfg(feature = "web-host-services")]
use crate::host_services::{WebHostBridgeOwner, WebHostServices};

/// Extension constructors and host-service wiring on [`WebAppSession`].
pub trait WebAppSessionExt {
    fn new_reactive_app(sid: SurfaceId, app: ReactiveRuntimeApp, reg: fn(&mut WebTableRegistry), backend: WebBackend, vp: Viewport) -> Self;
    fn new_reactive_view<V: View + 'static>(sid: SurfaceId, root: impl FnOnce() -> V + 'static, reg: fn(&mut WebTableRegistry), backend: WebBackend, vp: Viewport) -> Self;
    fn new_registered_app(slug: &str, surface_id: SurfaceId, backend: WebBackend, viewport: Viewport) -> Option<Self> where Self: Sized;
    fn new_registered_app_with_state(slug: &str, surface_id: SurfaceId, backend: WebBackend, viewport: Viewport, state_bytes: Option<&[u8]>) -> Option<(Self, bool)> where Self: Sized;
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
    fn new_registered_app(slug: &str, surface_id: SurfaceId, backend: WebBackend, viewport: Viewport) -> Option<Self> {
        crate::registry::find_app(slug).map(|d| (d.build_session)(surface_id, backend, viewport))
    }
    fn new_registered_app_with_state(slug: &str, surface_id: SurfaceId, backend: WebBackend, viewport: Viewport, state_bytes: Option<&[u8]>) -> Option<(Self, bool)> {
        crate::registry::find_app(slug).map(|d| (d.build_session_with_state)(surface_id, backend, viewport, state_bytes))
    }
    #[cfg(feature = "app-studio")]
    fn new_studio_workspace(surface_id: SurfaceId, backend: WebBackend, viewport: Viewport) -> Self {
        crate::apps::studio::new_session(surface_id, backend, viewport)
    }
    #[cfg(feature = "app-studio")]
    fn new_studio_workspace_with_state(surface_id: SurfaceId, backend: WebBackend, viewport: Viewport, state_bytes: Option<&[u8]>) -> (Self, bool) {
        crate::apps::studio::new_session_with_state(surface_id, backend, viewport, state_bytes)
    }
    #[cfg(feature = "app-kitchen-sink")]
    fn new_kitchen_sink(surface_id: SurfaceId, backend: WebBackend, viewport: Viewport) -> Self {
        crate::apps::kitchen_sink::new_session(surface_id, backend, viewport)
    }
    #[cfg(feature = "app-kitchen-sink")]
    fn new_kitchen_sink_with_state(surface_id: SurfaceId, backend: WebBackend, viewport: Viewport, state_bytes: Option<&[u8]>) -> (Self, bool) {
        crate::apps::kitchen_sink::new_session_with_state(surface_id, backend, viewport, state_bytes)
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
        let Some(ks) = self.app_mut().as_any_mut().downcast_mut::<crate::apps::kitchen_sink::KitchenSinkWebApp>() else { return Ok(false); };
        if !ks.0.update_state(f) { return Ok(false); }
        self.render_and_submit()?;
        Ok(true)
    }
    #[cfg(all(test, feature = "app-kitchen-sink"))]
    #[expect(clippy::disallowed_methods, reason = "test-only downcast to inspect KitchenSink FfiHostServices")]
    fn kitchen_sink_host_services(&self) -> Option<&nativeview_host_services::FfiHostServices> {
        self.app().as_any().downcast_ref::<crate::apps::kitchen_sink::KitchenSinkWebApp>().map(|ks| ks.0.host_services())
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
        session.replace_backend_with_viewport(WebBackend::new(), vp);
        session.render_initial().expect("initial render after replace_backend");

        let slash = WebKeyDown::new("/", "Slash", 191);
        assert!(
            session.backend_mut().run_key_down(&slash, || Some(false)).prevents_default(),
            "shortcuts_web must re-install inside register_web_systems across replace_backend_with_viewport"
        );
    }
}
