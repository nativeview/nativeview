//! Desktop Skia window runner and headless CPU-Skia smoke verifier using pure-spec
//! `MemoryWebAuth` over Direct-FFI (`OwnedHostOps<NvModWebAuthHostOps>`).

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{
    ColorRgba, FrameId, NvModStatus, OwnedHostOps, SurfaceId, SurfaceToken,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    has_non_uniform_pixels, press_test_id, render_node_interior,
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
};
use nativeview_backend_web_runtime::{DirectOpsEntry, WebDirectState};
use nativeview_engine::RuntimeApp;
use nativeview_web_auth::{
    box_web_auth_host_ops, MemoryAuthMode, MemoryWebAuth, NvModWebAuthHostOps,
    WebAuthAsyncBackend, WebAuthBackend,
};

use crate::app::WebAuthShowcaseApp;
use crate::create_web_auth_surface;

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 760;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 620;

fn pump_direct(app: &mut ReactiveRuntimeApp, direct: &WebDirectState) {
    let mut completions = Vec::new();
    let mut events = Vec::new();
    if direct.drain_into(&mut completions, &mut events) > 0 {
        for c in completions {
            let _ = app.dispatch_direct_completion(c.local_req_id, c.status, &c.payload);
        }
        for ev in events {
            let _ = app.dispatch_direct_event(ev.service_id, ev.event_id, ev.flags, &ev.payload);
        }
    }
}

/// [`DesktopHostBridge`] registering a [`WebAuthAsyncBackend`] into Direct-FFI and unregistering on drop.
pub struct WebAuthDesktopBridge {
    core: Arc<CoreHostServices>,
    _web_auth_ops: OwnedHostOps<NvModWebAuthHostOps>,
}

impl WebAuthDesktopBridge {
    /// Creates a pure-spec bridge backed by an isolated [`MemoryWebAuth`].
    pub fn try_new() -> Result<Self, NvModStatus> {
        Self::try_with_backend(Arc::new(MemoryWebAuth::new()))
    }

    /// Creates a bridge backed by any [`WebAuthBackend`] + [`WebAuthAsyncBackend`].
    pub fn try_with_backend<
        B: WebAuthBackend + WebAuthAsyncBackend + Send + Sync + 'static,
    >(
        backend: Arc<B>,
    ) -> Result<Self, NvModStatus> {
        let ops = box_web_auth_host_ops(backend);
        let status = ops.register_global();
        if !status.is_ok() {
            return Err(status);
        }
        Ok(Self {
            core: CoreHostServices::new(),
            _web_auth_ops: ops,
        })
    }
}

impl DesktopHostBridge for WebAuthDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }
}

/// Summary produced by [`run_web_auth_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebAuthSmokeReport {
    pub rendered_non_blank: bool,
    pub sign_in_pixels_distinct: bool,
    pub cancel_pixels_distinct: bool,
    pub theme_pixels_distinct: bool,
}

/// Executes a headless CPU-Skia verification pass through [`WebAuthDesktopBridge`], confirming
/// non-blank paint and pixel-distinct sign-in, cancel, and Light/Dark theme transitions.
pub fn run_web_auth_smoke(screenshot_path: Option<&Path>) -> Result<WebAuthSmokeReport, String> {
    {
        let memory = Arc::new(MemoryWebAuth::new());
        let ops: Vec<Box<dyn DirectOpsEntry>> =
            vec![Box::new(box_web_auth_host_ops(Arc::clone(&memory)))];
        let mut app = ReactiveRuntimeApp::new(create_web_auth_surface());
        let direct = WebDirectState::new(SurfaceToken::new(SurfaceId::ROOT, 1), ops);
        let _ = app.bind_direct_host_sync(Some(direct.direct_env()));

        let mut backend = SkiaBackend::new();
        let clear = ColorRgba::rgb(11, 16, 27);

        let initial = render_node_interior(
            app.surface_mut(),
            &mut backend,
            FrameId(1),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "web-auth-showcase-root",
            0,
        )?;
        if !has_non_uniform_pixels(&initial.rgba) {
            return Err("web-auth showcase root rendered uniform/blank pixels".to_owned());
        }

        press_test_id(app.surface_mut(), "action-check-can-auth")?;
        press_test_id(app.surface_mut(), "action-sign-in")?;
        pump_direct(&mut app, &direct);
        let after_sign_in = render_node_interior(
            app.surface_mut(),
            &mut backend,
            FrameId(2),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "web-auth-showcase-root",
            0,
        )?;
        if memory.recorded_requests().len() != 1 {
            return Err("pressing action-sign-in did not invoke WebAuth backend".to_owned());
        }
        if after_sign_in.rgba == initial.rgba {
            return Err("sign-in transition produced identical Skia pixels".to_owned());
        }

        memory.set_mode(MemoryAuthMode::Deferred);
        press_test_id(app.surface_mut(), "action-sign-in")?;
        press_test_id(app.surface_mut(), "action-cancel")?;
        pump_direct(&mut app, &direct);
        let after_cancel = render_node_interior(
            app.surface_mut(),
            &mut backend,
            FrameId(3),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "web-auth-showcase-root",
            0,
        )?;
        if after_cancel.rgba == after_sign_in.rgba {
            return Err("cancel transition produced identical Skia pixels".to_owned());
        }

        press_test_id(app.surface_mut(), "toggle-theme")?;
        let after_theme = render_node_interior(
            app.surface_mut(),
            &mut backend,
            FrameId(4),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "web-auth-showcase-root",
            0,
        )?;
        if after_theme.rgba == after_cancel.rgba {
            return Err("theme toggle produced identical Skia pixels".to_owned());
        }
    }

    if let Some(path) = screenshot_path {
        let bridge = WebAuthDesktopBridge::try_new()
            .map_err(|st| format!("register screenshot web-auth Direct-FFI ops: {st:?}"))?;
        render_reactive_headless_screenshot_with_bridge(
            web_auth_window_options(),
            path.to_path_buf(),
            Arc::new(bridge),
            WebAuthShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(WebAuthSmokeReport {
        rendered_non_blank: true,
        sign_in_pixels_distinct: true,
        cancel_pixels_distinct: true,
        theme_pixels_distinct: true,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive WebAuth desktop showcase window.
#[must_use]
pub fn web_auth_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView WebAuth Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Launches the live interactive Skia desktop window backed by [`WebAuthDesktopBridge`].
pub fn run_web_auth_desktop() -> Result<(), DesktopHostError> {
    let bridge = WebAuthDesktopBridge::try_new().map_err(|st| {
        DesktopHostError::Surface(format!("register web-auth Direct-FFI ops: {st:?}"))
    })?;
    run_reactive_app_with_bridge(
        web_auth_window_options(),
        Arc::new(bridge),
        WebAuthShowcaseApp::new,
    )
}
