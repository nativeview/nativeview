//! Optional Studio Workspace demo app plugin (`feature = "app-studio"`).

use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs, ROOT_NODE_ID};
use nativeview_backend_web::WebBackend;
use nativeview_backend_web_runtime::{WebAppSession, WebSessionApp};
use nativeview_engine::{NvApp, Viewport};
use nativeview_studio_workspace_app::{StudioHostServices, StudioWorkspaceModule, STUDIO_SNAPSHOT_SCHEMA_VERSION};

use crate::apps::impl_module_web_app;
use crate::registry::WebAppDescriptor;

fn dispatch_studio_viewport_layout(surface_id: SurfaceId, module: &mut StudioWorkspaceModule, vp: Viewport) {
    if vp.width > 0.0 && vp.height > 0.0 {
        let mut ev = EventBatchBuf::with_capacity(1, 0);
        ev.push_layout(surface_id, ROOT_NODE_ID, TimestampUs::ZERO, 0.0, 0.0, vp.width, vp.height);
        let _ = module.dispatch_events(ev.as_validated());
    }
}

struct StudioWebApp(StudioWorkspaceModule);

impl_module_web_app!(
    StudioWebApp, "studio", STUDIO_SNAPSHOT_SCHEMA_VERSION, nativeview_studio_workspace_app::register_web_systems,
    bind_host = |this, cbs| this.0.bind_host_sync(cbs),
    viewport = |this, sid, vp| dispatch_studio_viewport_layout(sid, &mut this.0, vp),
    canonical = |sid, vp, bytes| {
        let mut m = StudioWorkspaceModule::with_services(sid, Arc::new(StudioHostServices::new()));
        if !m.try_restore_state(bytes) { return None; }
        dispatch_studio_viewport_layout(sid, &mut m, vp);
        Some(Box::new(StudioWebApp(m)) as Box<dyn WebSessionApp>)
    }
);

pub fn new_session_with_state(sid: SurfaceId, backend: WebBackend, vp: Viewport, state: Option<&[u8]>) -> (WebAppSession, bool) {
    let mut m = StudioWorkspaceModule::with_services(sid, Arc::new(StudioHostServices::new()));
    let restored = state.is_some_and(|b| m.try_restore_state(b));
    dispatch_studio_viewport_layout(sid, &mut m, vp);
    (WebAppSession::with_app(sid, Box::new(StudioWebApp(m)), backend, vp), restored)
}

/// Optional Studio demo extension methods on [`WebAppSession`] (`feature = "app-studio"`).
pub trait StudioWebAppSessionExt: Sized {
    fn new_studio_workspace(sid: SurfaceId, b: WebBackend, vp: Viewport) -> Self;
    fn new_studio_workspace_with_state(sid: SurfaceId, b: WebBackend, vp: Viewport, s: Option<&[u8]>) -> (Self, bool);
}

impl StudioWebAppSessionExt for WebAppSession {
    fn new_studio_workspace(sid: SurfaceId, b: WebBackend, vp: Viewport) -> Self { new_session_with_state(sid, b, vp, None).0 }
    fn new_studio_workspace_with_state(sid: SurfaceId, b: WebBackend, vp: Viewport, s: Option<&[u8]>) -> (Self, bool) { new_session_with_state(sid, b, vp, s) }
}

pub fn descriptor() -> WebAppDescriptor {
    WebAppDescriptor {
        slug: "studio", app_name: "StudioWorkspaceApp", label: "Studio",
        title: "Aether Workspace · Native View Engine Web WASM", brand_title: "Aether Workspace + NV Studio · Web WASM",
        schema_version: STUDIO_SNAPSHOT_SCHEMA_VERSION, supports_tv_mode: false,
        build_session_with_state: new_session_with_state, #[cfg(target_arch = "wasm32")] attach_tv: None,
    }
}

#[cfg(target_arch = "wasm32")]
crate::apps::export_wasm_app_aliases!(
    "studio", start_studio_workspace_app, start_studio_workspace_app_on_surface,
    hydrate_studio_workspace_app, hydrate_studio_workspace_app_on_surface,
    render_studio_ssr_bundle, render_studio_ssr_document
);
