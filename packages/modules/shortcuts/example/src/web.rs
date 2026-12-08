//! Browser `wasm32` mount entrypoint wiring `WebBackend` + `install_shortcuts_web` +
//! `TextInputWebSystem` for `web/index.html` and live headless-Chrome tests.

use nativeview_backend_web::{WebBackend, WebTableRegistry};
use nativeview_backend_web_runtime::{
    DEFAULT_SURFACE_ID, MountMode, ReactiveWebApp, SurfaceRuntimeHooks, WebAppSession,
    WebSurfaceController, start_surface_app_with_mode,
};
use nativeview_shortcuts::PlatformKeyStyle;
use nativeview_shortcuts_web::{install_shortcuts_web, install_shortcuts_web_with_platform};
use nativeview_text_input_web::TextInputWebSystem;
use wasm_bindgen::prelude::*;

use crate::app::ShowcaseApp;

fn register_tables(reg: &mut WebTableRegistry) {
    reg.register(TextInputWebSystem::new());
}

fn setup_detected_shortcuts(backend: &mut WebBackend) {
    let _ = install_shortcuts_web(backend);
}

fn setup_apple_shortcuts(backend: &mut WebBackend) {
    let _ = install_shortcuts_web_with_platform(backend, PlatformKeyStyle::Apple);
}

fn setup_standard_shortcuts(backend: &mut WebBackend) {
    let _ = install_shortcuts_web_with_platform(backend, PlatformKeyStyle::Standard);
}

/// Live handle keeping a mounted browser shortcuts showcase surface alive until dropped.
#[wasm_bindgen]
pub struct WebShortcutsShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebShortcutsShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebShortcutsShowcaseHandle {
    /// Flushes any queued DOM events synchronously (useful in headless browser tests).
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }

    /// Renders the current surface HTML snapshot from `WebBackend`.
    pub fn render_html(&self) -> String {
        self.controller.render_html()
    }
}

/// Mounts [`ShowcaseApp`] into `#<container_id>` using the detected browser [`PlatformKeyStyle`].
#[wasm_bindgen]
pub fn start_shortcuts_showcase(
    container_id: &str,
) -> Result<WebShortcutsShowcaseHandle, JsValue> {
    let controller = start_surface_app_with_mode(
        "app",
        DEFAULT_SURFACE_ID,
        container_id,
        None,
        false,
        MountMode::Standalone,
        move |sid, backend, vp| {
            let app = ReactiveWebApp::from_view(
                sid,
                || ShowcaseApp::builder().build(),
                register_tables,
            )
            .with_backend_setup(setup_detected_shortcuts);
            WebAppSession::with_app(sid, Box::new(app), backend, vp)
        },
        SurfaceRuntimeHooks::default(),
    )?;
    Ok(WebShortcutsShowcaseHandle { controller })
}

/// Mounts [`ShowcaseApp`] with an explicit [`PlatformKeyStyle`] (used by deterministic browser tests).
pub fn start_shortcuts_showcase_with_platform(
    container_id: &str,
    platform: PlatformKeyStyle,
) -> Result<WebShortcutsShowcaseHandle, JsValue> {
    let setup = match platform {
        PlatformKeyStyle::Apple => setup_apple_shortcuts,
        PlatformKeyStyle::Standard => setup_standard_shortcuts,
    };
    let controller = start_surface_app_with_mode(
        "app",
        DEFAULT_SURFACE_ID,
        container_id,
        None,
        false,
        MountMode::Standalone,
        move |sid, backend, vp| {
            let app = ReactiveWebApp::from_view(
                sid,
                move || ShowcaseApp::builder().platform(platform).build(),
                register_tables,
            )
            .with_backend_setup(setup);
            WebAppSession::with_app(sid, Box::new(app), backend, vp)
        },
        SurfaceRuntimeHooks::default(),
    )?;
    Ok(WebShortcutsShowcaseHandle { controller })
}
