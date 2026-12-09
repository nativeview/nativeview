//! Optional workspace demo app plugins registered into [`crate::registry`].

#[cfg(all(target_arch = "wasm32", feature = "app-issues"))]
pub mod issues;
#[cfg(feature = "app-kitchen-sink")]
pub mod kitchen_sink;
#[cfg(feature = "app-studio")]
pub mod studio;

use crate::registry::WebAppDescriptor;

#[cfg(any(feature = "app-studio", feature = "app-kitchen-sink"))]
pub(crate) fn dispatch_viewport_layout<A: nativeview_engine::NvApp>(
    surface_id: nativeview_abi::SurfaceId,
    app: &mut A,
    vp: nativeview_engine::Viewport,
) {
    if vp.width.is_finite() && vp.height.is_finite() && vp.width > 0.0 && vp.height > 0.0 {
        let mut ev = nativeview_abi::EventBatchBuf::with_capacity(1, 0);
        ev.push_layout(nativeview_abi::LayoutEventInput { surface: surface_id, node: nativeview_abi::ROOT_NODE_ID, timestamp: nativeview_abi::TimestampUs::ZERO, x: 0.0, y: 0.0, width: vp.width, height: vp.height });
        let _ = app.dispatch_events(ev.as_validated());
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
        impl nativeview_backend_web_runtime::WebSessionApp for $ty {
            fn register_web_systems(&self, b: &mut nativeview_backend_web::WebBackend) { $reg(b.table_registry_mut()); let _ = nativeview_shortcuts_web::install_shortcuts_web(b); }
            fn app_slug(&self) -> Option<&'static str> { Some($slug) }
            fn schema_version(&self) -> u32 { $ver }
            fn apply_initial_viewport(&mut self, $sid_vp: nativeview_abi::SurfaceId, $vp: nativeview_engine::Viewport) { let $s_vp = self; $vp_body }
            fn commit_to_timed(&mut self, f: nativeview_abi::FrameId, b: &mut nativeview_backend_web::WebBackend) -> Result<(u64, nativeview_engine::BackendApplyStats), nativeview_engine::BackendError> { self.0.commit_to_timed(f, b) }
            fn store(&self) -> &nativeview_store::NodeStore { self.0.surface().store() }
            #[cfg(feature = "dev")]
            fn apply_hot_patch(&mut self, p: &nativeview_engine::HotPatchMsg) -> bool { self.0.apply_hot_patch(p) }
            fn poll_work(&mut self, w: &core::task::Waker) -> bool { self.0.poll_work(w) }
            fn dispatch_events(&mut self, e: nativeview_abi::ValidatedEvents<'_>) -> bool { self.0.dispatch_events(e) }
            fn take_unconsumed_key(&mut self) -> bool { self.0.surface_mut().take_unconsumed_key() }
            fn drain_pointer_capture_requests(&mut self, s: &mut dyn FnMut(nativeview_engine::tracker::PointerCaptureRequest)) { self.0.surface_mut().drain_pointer_capture_requests(s) }
            fn bind_host(&mut self, $cbs: Option<nativeview_abi::NvHostCallbacks>) -> bool { let $s_bh = self; $bh }
            fn dispatch_host_events(&mut self, b: &[u8]) -> bool { self.0.dispatch_host_events(b) }
            fn bind_direct_host(&mut self, e: Option<nativeview_abi::NvDirectHostEnv>) -> bool { self.0.bind_direct_host_sync(e) }
            fn dispatch_direct_completion(&mut self, id: u64, st: i32, p: &[u8]) -> bool { self.0.dispatch_direct_completion(id, st, p) }
            fn dispatch_direct_event(&mut self, sid: nativeview_abi::HostServiceId, eid: u32, f: u32, p: &[u8]) -> bool { self.0.dispatch_direct_event(sid, eid, f, p) }
            fn snapshot_state(&mut self) -> Option<Vec<u8>> { Some(self.0.snapshot_state().to_vec()) }
            fn try_restore_state(&mut self, b: &[u8]) -> bool { self.0.try_restore_state(b) }
            fn build_canonical_for_state(&self, $sid_c: nativeview_abi::SurfaceId, $vp_c: nativeview_engine::Viewport, $bytes: &[u8]) -> Option<Box<dyn nativeview_backend_web_runtime::WebSessionApp>> { $canon }
            fn as_any(&self) -> &dyn std::any::Any { self }
            fn as_any_mut(&mut self) -> &mut dyn std::any::Any { self }
        }
    };
}

#[cfg(all(target_arch = "wasm32", any(feature = "app-studio", feature = "app-kitchen-sink")))]
macro_rules! export_wasm_app_aliases {
    ($slug:literal, $start:ident, $start_s:ident, $hyd:ident, $hyd_s:ident, $ssr:ident $(, $doc:ident)?) => {
        pub mod wasm_exports {
            use nativeview_backend_web_runtime::SsrRenderResult;
            use wasm_bindgen::prelude::*;
            use crate::wasm_shell::{hydrate_web_app, hydrate_web_app_on_surface, render_web_app_ssr_bundle, start_web_app, start_web_app_on_surface, WebAppController};
            #[wasm_bindgen] pub fn $start(m: &str, w: Option<String>) -> Result<WebAppController, JsValue> { start_web_app($slug, m, w) }
            #[wasm_bindgen] pub fn $start_s(s: u32, m: &str, w: Option<String>) -> Result<WebAppController, JsValue> { start_web_app_on_surface($slug, s, m, w) }
            #[wasm_bindgen] pub fn $hyd(m: &str, w: Option<String>) -> Result<WebAppController, JsValue> { hydrate_web_app($slug, m, w) }
            #[wasm_bindgen] pub fn $hyd_s(s: u32, m: &str, w: Option<String>) -> Result<WebAppController, JsValue> { hydrate_web_app_on_surface($slug, s, m, w) }
            #[wasm_bindgen] pub fn $ssr() -> Result<SsrRenderResult, JsValue> { render_web_app_ssr_bundle($slug) }
            $(#[wasm_bindgen] pub fn $doc(t: &str) -> Result<String, JsValue> { crate::wasm_shell::render_web_app_ssr_document($slug, t) })?
        }
    };
}

#[cfg(any(feature = "app-studio", feature = "app-kitchen-sink"))]
pub(crate) use impl_module_web_app;
#[cfg(all(target_arch = "wasm32", any(feature = "app-studio", feature = "app-kitchen-sink")))]
pub(crate) use export_wasm_app_aliases;

pub(crate) fn builtin_descriptors() -> Vec<WebAppDescriptor> {
    vec![
        #[cfg(feature = "app-studio")]
        studio::descriptor(),
        #[cfg(feature = "app-kitchen-sink")]
        kitchen_sink::descriptor(),
        #[cfg(all(target_arch = "wasm32", feature = "app-issues"))]
        issues::descriptor(),
    ]
}
