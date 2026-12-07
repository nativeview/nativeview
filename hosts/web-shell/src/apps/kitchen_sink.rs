//! Optional Kitchen Sink demo app plugin (`feature = "app-kitchen-sink"`).

use nativeview_abi::SurfaceId;
use nativeview_backend_web::WebBackend;
use nativeview_backend_web_runtime::{WebAppSession, WebSessionApp};
use nativeview_engine::{NvApp, Viewport};
use nativeview_example_kitchen_sink_app::{KitchenSinkModule, KITCHEN_SINK_STATE_VERSION};

use crate::apps::{dispatch_viewport_layout, impl_module_web_app};
use crate::registry::WebAppDescriptor;

pub(crate) struct KitchenSinkWebApp(pub(crate) KitchenSinkModule);

impl_module_web_app!(
    KitchenSinkWebApp, "kitchen-sink", KITCHEN_SINK_STATE_VERSION, nativeview_example_kitchen_sink_app::register_web_systems,
    bind_host = |this, cbs| { this.0.bind_host(cbs); false },
    viewport = |this, sid, vp| dispatch_viewport_layout(sid, &mut this.0, vp),
    canonical = |sid, vp, bytes| {
        let mut m = KitchenSinkModule::create(sid);
        if !m.try_restore_state(bytes) { return None; }
        dispatch_viewport_layout(sid, &mut m, vp);
        Some(Box::new(KitchenSinkWebApp(m)) as Box<dyn WebSessionApp>)
    }
);

pub fn new_session_with_state(sid: SurfaceId, backend: WebBackend, vp: Viewport, state: Option<&[u8]>) -> (WebAppSession, bool) {
    let mut m = KitchenSinkModule::create(sid);
    let restored = state.is_some_and(|b| m.try_restore_state(b));
    dispatch_viewport_layout(sid, &mut m, vp);
    (WebAppSession::with_app(sid, Box::new(KitchenSinkWebApp(m)), backend, vp), restored)
}

/// Optional Kitchen Sink demo extension methods on [`WebAppSession`] (`feature = "app-kitchen-sink"`).
pub trait KitchenSinkWebAppSessionExt: Sized {
    fn new_kitchen_sink(sid: SurfaceId, b: WebBackend, vp: Viewport) -> Self;
    fn new_kitchen_sink_with_state(sid: SurfaceId, b: WebBackend, vp: Viewport, s: Option<&[u8]>) -> (Self, bool);
    #[cfg(target_arch = "wasm32")]
    fn update_kitchen_sink_state(&mut self, f: impl FnOnce(&mut nativeview_example_kitchen_sink_app::KitchenSinkState) -> bool) -> Result<bool, nativeview_engine::BackendError>;
    #[cfg(test)]
    fn kitchen_sink_host_services(&self) -> Option<&nativeview_host_services::FfiHostServices>;
}

impl KitchenSinkWebAppSessionExt for WebAppSession {
    fn new_kitchen_sink(sid: SurfaceId, b: WebBackend, vp: Viewport) -> Self { new_session_with_state(sid, b, vp, None).0 }
    fn new_kitchen_sink_with_state(sid: SurfaceId, b: WebBackend, vp: Viewport, s: Option<&[u8]>) -> (Self, bool) { new_session_with_state(sid, b, vp, s) }
    #[cfg(target_arch = "wasm32")]
    fn update_kitchen_sink_state(&mut self, f: impl FnOnce(&mut nativeview_example_kitchen_sink_app::KitchenSinkState) -> bool) -> Result<bool, nativeview_engine::BackendError> {
        let Some(ks) = self.app_mut().as_any_mut().downcast_mut::<KitchenSinkWebApp>() else { return Ok(false); };
        if !ks.0.update_state(f) { return Ok(false); }
        self.render_and_submit()?; Ok(true)
    }
    #[cfg(test)]
    #[expect(clippy::disallowed_methods, reason = "test-only downcast to inspect KitchenSink FfiHostServices")]
    fn kitchen_sink_host_services(&self) -> Option<&nativeview_host_services::FfiHostServices> {
        self.app().as_any().downcast_ref::<KitchenSinkWebApp>().map(|ks| ks.0.host_services())
    }
}

#[cfg(target_arch = "wasm32")]
mod tv_ext {
    use std::cell::RefCell;
    use std::rc::{Rc, Weak};
    use nativeview_backend_web::WebBackend;
    use nativeview_backend_web_runtime::{SnapshotTrigger, WebAppSession};
    use nativeview_example_kitchen_sink_app::tv_web::{KitchenSinkTvHandle, KitchenSinkTvHost};
    use wasm_bindgen::JsValue;
    use super::KitchenSinkWebAppSessionExt;
    use crate::registry::WebTvExtension;

    struct SessionTvHost { session: Weak<RefCell<WebAppSession>>, trigger: Option<SnapshotTrigger> }
    impl KitchenSinkTvHost for SessionTvHost {
        fn try_with_backend(&self, f: &mut dyn FnMut(&mut WebBackend)) -> bool {
            let Some(s) = self.session.upgrade() else { return false };
            let Ok(mut g) = s.try_borrow_mut() else { return false };
            f(g.backend_mut()); true
        }
        fn mutate_state(&self, f: &mut dyn FnMut(&mut nativeview_example_kitchen_sink_app::KitchenSinkState) -> bool) -> bool {
            let Some(s) = self.session.upgrade() else { return false };
            let Ok(mut g) = s.try_borrow_mut() else { return false };
            match g.update_kitchen_sink_state(f) {
                Ok(true) => { if let Some(t) = self.trigger.as_ref() { t.schedule_debounced(); } true }
                Ok(false) => false,
                Err(e) => { web_sys::console::error_1(&JsValue::from_str(&format!("[NV Web TV] {e}"))); false }
            }
        }
    }

    struct KitchenSinkTvExt(KitchenSinkTvHandle);
    impl WebTvExtension for KitchenSinkTvExt {
        fn set_enabled(&self, e: bool) -> bool { self.0.set_enabled(e) }
        fn is_enabled(&self) -> bool { self.0.is_enabled() }
        fn platform_name(&self) -> String { self.0.platform_name() }
        fn last_action(&self) -> String { self.0.last_action() }
        fn action_log(&self) -> String { self.0.action_log() }
        fn clear_action_log(&self) { self.0.clear_action_log(); }
        fn controller_released(&self) -> bool { self.0.controller_released() }
        fn teardown(&self) { self.0.teardown(); }
    }

    pub(super) fn attach(w: &web_sys::Window, c: &web_sys::Element, s: &Rc<RefCell<WebAppSession>>, t: Option<SnapshotTrigger>) -> Box<dyn WebTvExtension> {
        Box::new(KitchenSinkTvExt(KitchenSinkTvHandle::attach(w, c, Rc::new(SessionTvHost { session: Rc::downgrade(s), trigger: t }))))
    }
}

pub fn descriptor() -> WebAppDescriptor {
    WebAppDescriptor {
        slug: "kitchen-sink", app_name: "KitchenSinkApp", label: "Kitchen Sink",
        title: "Kitchen Sink · Native View Engine Web WASM",
        brand_title: "Native View Engine · Kitchen Sink Gallery (Web WASM)",
        schema_version: KITCHEN_SINK_STATE_VERSION, supports_tv_mode: true,
        build_session_with_state: new_session_with_state,
        #[cfg(target_arch = "wasm32")] attach_tv: Some(tv_ext::attach),
    }
}

#[cfg(target_arch = "wasm32")]
crate::apps::export_wasm_app_aliases!(
    "kitchen-sink", start_kitchen_sink_app, start_kitchen_sink_app_on_surface,
    hydrate_kitchen_sink_app, hydrate_kitchen_sink_app_on_surface, render_kitchen_sink_ssr_bundle
);
