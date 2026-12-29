//! Optional Studio Workspace demo app plugin (`feature = "app-studio"`).

use nativeview_abi::SurfaceId;
use nativeview_backend_web::WebBackend;
use nativeview_backend_web_runtime::WebAppSession;
use nativeview_engine::{NvApp, Viewport};
use nativeview_studio_workspace_app::{sdk_color_scheme_to_trait, StudioWorkspaceModule, STUDIO_SNAPSHOT_SCHEMA_VERSION};

use super::module::{self, ModuleHooks, WebModule};
use crate::registry::WebAppDescriptor;

impl WebModule for StudioWorkspaceModule {
    const WEB: ModuleHooks<Self> = ModuleHooks {
        runtime: Self::runtime_app,
        runtime_mut: Self::runtime_app_mut,
        commit: Self::commit_to_timed,
        bind_direct: Self::bind_direct_host_sync,
        restore: Self::try_restore_state,
        register: nativeview_studio_workspace_app::register_web_systems,
    };

    fn create_web(surface: SurfaceId) -> Self {
        let app = Self::create(surface);
        // Use Studio's initial appearance before the browser seeds Light, the runtime default.
        app.runtime_app().set_color_scheme(sdk_color_scheme_to_trait(None));
        app
    }
}

pub fn new_session_with_state(sid: SurfaceId, backend: WebBackend, vp: Viewport, state: Option<&[u8]>) -> (WebAppSession, bool) {
    module::session::<StudioWorkspaceModule>(descriptor(), sid, backend, vp, state)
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
        #[cfg(target_arch = "wasm32")] on_live_mount: None,
    }
}

#[cfg(target_arch = "wasm32")]
crate::apps::export_wasm_app_aliases!(
    "studio", start_studio_workspace_app, start_studio_workspace_app_on_surface,
    hydrate_studio_workspace_app, hydrate_studio_workspace_app_on_surface,
    render_studio_ssr_bundle, render_studio_ssr_document
);
