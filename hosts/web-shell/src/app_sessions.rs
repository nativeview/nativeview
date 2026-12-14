//! App-agnostic [`WebAppSessionExt`] constructors & host-service binding helpers.

#[cfg(feature = "host-hybrid-web")]
use std::sync::Arc;

use nativeview_abi::SurfaceId;
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::{WebBackend, WebTableRegistry};
use nativeview_backend_web_runtime::WebAppSession;
#[cfg(feature = "host-hybrid-web")]
use nativeview_engine::{BackendError, FrameTiming};
use nativeview_engine::Viewport;
use nativeview_view::View;

#[cfg(feature = "host-hybrid-web")]
use crate::host_services::{WebHostBridgeOwner, WebHostServices};

/// App-agnostic extension constructors and host-service wiring on [`WebAppSession`].
pub trait WebAppSessionExt {
    fn new_reactive_app(sid: SurfaceId, app: ReactiveRuntimeApp, reg: fn(&mut WebTableRegistry), backend: WebBackend, vp: Viewport) -> Self;
    fn new_reactive_view<V: View + 'static>(sid: SurfaceId, root: impl FnOnce() -> V + 'static, reg: fn(&mut WebTableRegistry), backend: WebBackend, vp: Viewport) -> Self;
    fn new_registered_app(slug: &str, surface_id: SurfaceId, backend: WebBackend, viewport: Viewport) -> Option<Self> where Self: Sized;
    fn new_registered_app_with_state(slug: &str, surface_id: SurfaceId, backend: WebBackend, viewport: Viewport, state_bytes: Option<&[u8]>) -> Option<(Self, bool)> where Self: Sized;
    #[cfg(feature = "host-hybrid-web")]
    fn bind_web_host_services(&mut self, services: Arc<WebHostServices>) -> bool;
    #[cfg(feature = "host-hybrid-web")]
    fn drain_direct_host_events(&mut self, services: &WebHostServices) -> Result<Option<FrameTiming>, BackendError>;
}

impl WebAppSessionExt for WebAppSession {
    fn new_reactive_app(sid: SurfaceId, app: ReactiveRuntimeApp, reg: fn(&mut WebTableRegistry), backend: WebBackend, vp: Viewport) -> Self {
        let wrapped = nativeview_backend_web_runtime::ReactiveWebApp::new(app, reg)
            .with_backend_setup(crate::install_input_systems);
        Self::with_app(sid, Box::new(wrapped), backend, vp)
    }
    fn new_reactive_view<V: View + 'static>(sid: SurfaceId, root: impl FnOnce() -> V + 'static, reg: fn(&mut WebTableRegistry), backend: WebBackend, vp: Viewport) -> Self {
        Self::new_reactive_app(sid, ReactiveRuntimeApp::from_view(sid, root), reg, backend, vp)
    }
    fn new_registered_app(slug: &str, surface_id: SurfaceId, backend: WebBackend, viewport: Viewport) -> Option<Self> {
        crate::registry::find_app(slug).map(|d| d.build_session(surface_id, backend, viewport))
    }
    fn new_registered_app_with_state(slug: &str, surface_id: SurfaceId, backend: WebBackend, viewport: Viewport, state_bytes: Option<&[u8]>) -> Option<(Self, bool)> {
        crate::registry::find_app(slug).map(|d| (d.build_session_with_state)(surface_id, backend, viewport, state_bytes))
    }
    #[cfg(feature = "host-hybrid-web")]
    fn bind_web_host_services(&mut self, services: Arc<WebHostServices>) -> bool {
        let bridge = services.into_bridge();
        let (callbacks, direct_env) = (bridge.callbacks(), services.direct_env());
        self.bind_owned_host_bridge(callbacks, direct_env, Box::new(WebHostBridgeOwner::new(services, bridge)))
    }
    #[cfg(feature = "host-hybrid-web")]
    fn drain_direct_host_events(&mut self, services: &WebHostServices) -> Result<Option<FrameTiming>, BackendError> {
        let (mut completions, mut events) = (Vec::new(), Vec::new());
        if services.drain_direct_into(&mut completions, &mut events) == 0 { return Ok(None); }
        self.dispatch_direct_items(&completions, &events)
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
            session.backend_mut().run_key_down(&slash, || Some(nativeview_abi::KeyOutcome::Consumed)).prevents_default(),
            "shortcuts_web must re-install inside register_web_systems across replace_backend_with_viewport"
        );
    }

    #[cfg(feature = "ssr")]
    #[test]
    fn reactive_view_gestures_web_writes_touch_action_across_replace_backend() {
        use nativeview_gestures::{NodeGestures, PinchConfig};
        let vp = Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 };
        let mut session = WebAppSession::new_reactive_view(
            SurfaceId::ROOT,
            || {
                let pinch = NodeGestures::new().gesture(PinchConfig::new()).compile().unwrap();
                Node::new().with(table_fn(move |tx, n| pinch.write(tx, n)))
            },
            |_| {},
            WebBackend::new(),
            vp,
        );
        session.replace_backend_with_viewport(WebBackend::new(), vp);
        session.render_initial().expect("initial render after replace_backend");
        let html = session.render_html();
        assert!(html.contains("touch-action:none"), "gestures_web must re-install: {html}");
    }
}
