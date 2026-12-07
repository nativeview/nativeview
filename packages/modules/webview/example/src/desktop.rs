//! Desktop Skia window runner and headless CPU-Skia smoke verifier using pure-spec
//! `MemoryWebView` over Direct-FFI (`OwnedHostOps<NvModWebViewHostOps>`) so the standalone
//! showcase crate never links OS ObjC/C cores (`os_native_features_stay_opt_in_and_isolated_from_app_dylibs`).

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{
    get_direct_host_ops, FrameId, NvDirectHostEnv, NvModStatus, OwnedHostOps, SurfaceId,
    SurfaceToken,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    has_non_uniform_pixels, press_test_id, render_node_interior,
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
};
use nativeview_engine::{RuntimeApp, WakeBridge};
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;
use nativeview_ui::{AppBrand, Appearance, ThemeConfig};
use nativeview_webview::{box_web_view_host_ops, MemoryWebView, NvModWebViewHostOps};
use nv_runtime::direct::{next_global_reload_gen, DirectDrainScratch, DirectSurfaceBinding};
use nv_runtime::nv_runtime_direct_event_sink;

use crate::app::WebViewShowcaseApp;

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 780;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 780;

/// Returns a Direct-FFI host environment bound to the process global ops table.
#[must_use]
pub fn webview_direct_host_env() -> NvDirectHostEnv {
    NvDirectHostEnv {
        surface: SurfaceToken::new(SurfaceId::ROOT, 1),
        get_host_ops: Some(get_direct_host_ops),
        ..NvDirectHostEnv::EMPTY
    }
}

/// Pure-spec [`DesktopHostBridge`] registering [`MemoryWebView`] into the process Direct-FFI
/// ops table (`NV_MOD_WEB_VIEW_SERVICE_ID = 0x001B`) and unregistering cleanly on drop.
pub struct WebViewDesktopBridge {
    core: Arc<CoreHostServices>,
    backend: Arc<MemoryWebView>,
    _webview_ops: OwnedHostOps<NvModWebViewHostOps>,
}

impl Drop for WebViewDesktopBridge {
    fn drop(&mut self) {
        self.backend.set_event_sink(None);
    }
}

impl WebViewDesktopBridge {
    /// Creates a pure-spec bridge backed by a fresh [`MemoryWebView`] with a deterministic
    /// script evaluator, returning the exact [`NvModStatus`] if global registration fails.
    pub fn try_new() -> Result<Self, NvModStatus> {
        let backend = Arc::new(MemoryWebView::new());
        backend.set_script_evaluator(Some(Arc::new(|sid, script| {
            Ok(format!("eval#{sid}:{script}"))
        })));
        Self::try_with_backend(backend)
    }

    /// Creates a bridge backed by an explicit [`MemoryWebView`] instance, returning the exact
    /// [`NvModStatus`] if global Direct-FFI ops registration fails.
    pub fn try_with_backend(backend: Arc<MemoryWebView>) -> Result<Self, NvModStatus> {
        let ops = box_web_view_host_ops(Arc::clone(&backend));
        let status = ops.register_global();
        if !status.is_ok() {
            return Err(status);
        }
        backend.set_event_sink(Some(nv_runtime_direct_event_sink()));
        Ok(Self {
            core: CoreHostServices::new(),
            backend,
            _webview_ops: ops,
        })
    }

    /// Returns the underlying [`MemoryWebView`] backend.
    #[must_use]
    pub fn backend(&self) -> &Arc<MemoryWebView> {
        &self.backend
    }
}

impl DesktopHostBridge for WebViewDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }
}

/// Summary produced by [`run_webview_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebViewSmokeReport {
    pub rendered_non_blank: bool,
    pub inspector_pixels_distinct: bool,
    pub session_lifecycle_ok: bool,
    pub blocked_urls_rejected: bool,
    pub eval_script_ok: bool,
}

fn read_webview_node_text(app: &ReactiveRuntimeApp, test_id: &str) -> Result<String, String> {
    let store = app.surface().store();
    let id = store
        .find_by_test_id(test_id)
        .ok_or_else(|| format!("missing test_id {test_id}"))?;
    Ok(store
        .try_row::<TextContent>(id)
        .map(|row| row.text().to_owned())
        .unwrap_or_default())
}

/// Executes a headless CPU-Skia verification pass against [`WebViewDesktopBridge`], confirming
/// non-blank paint, cropped inspector-card pixel transitions, session lifecycle, URL blocking,
/// and async `evaluate_script` completion.
pub fn run_webview_smoke(screenshot_path: Option<&Path>) -> Result<WebViewSmokeReport, String> {
    let clear = ThemeConfig::new(AppBrand::Docs)
        .resolve(Appearance::DARK)
        .surface
        .base;

    let (inspector_pixels_distinct, session_lifecycle_ok, blocked_urls_rejected, eval_script_ok) = {
        let bridge = WebViewDesktopBridge::try_new()
            .map_err(|st| format!("WebViewDesktopBridge register_global failed: {st:?}"))?;
        let surface_token = SurfaceToken::new(SurfaceId::ROOT, next_global_reload_gen());
        let (binding, _) = DirectSurfaceBinding::new(surface_token, Arc::new(WakeBridge::new()));
        let mut drain_scratch = DirectDrainScratch::default();

        let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, WebViewShowcaseApp::new);
        let _ = app.bind_direct_host_sync(Some(binding.env()));

        let mut skia = SkiaBackend::new();
        let root_shot = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(1),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "webview-showcase-root",
            0,
        )?;
        if !has_non_uniform_pixels(&root_shot.rgba) {
            return Err("webview showcase root rendered uniform/blank pixels".to_owned());
        }

        let initial_card = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(2),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "webview-inspector-card",
            2,
        )?;
        if !has_non_uniform_pixels(&initial_card.rgba) {
            return Err("webview inspector card rendered uniform/blank pixels".to_owned());
        }

        press_test_id(app.surface_mut(), "btn-create-session")?;
        press_test_id(app.surface_mut(), "preset-about")?;
        press_test_id(app.surface_mut(), "btn-navigate")?;
        press_test_id(app.surface_mut(), "btn-load-html")?;
        press_test_id(app.surface_mut(), "btn-go-back")?;
        press_test_id(app.surface_mut(), "btn-go-forward")?;
        press_test_id(app.surface_mut(), "btn-post-message")?;
        press_test_id(app.surface_mut(), "btn-eval-script")?;
        let _ = binding.queue().drain_with(
            &mut drain_scratch,
            &mut app,
            |a, req_id, status, payload| a.dispatch_direct_completion(req_id, status, payload),
            |a, svc_id, ev_id, flags, payload| {
                a.dispatch_direct_event(svc_id, ev_id, flags, payload)
            },
        );

        let mid_card = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(3),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "webview-inspector-card",
            2,
        )?;
        let inspector_pixels_distinct = mid_card.rgba != initial_card.rgba;
        let eval_text = read_webview_node_text(&app, "webview-eval-readout")?;
        let eval_script_ok = eval_text.contains("eval#1:document.title");

        press_test_id(app.surface_mut(), "preset-js")?;
        press_test_id(app.surface_mut(), "btn-navigate")?;
        let _ = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(4),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "webview-inspector-card",
            2,
        )?;
        let js_err = read_webview_node_text(&app, "webview-error-readout")?;

        press_test_id(app.surface_mut(), "preset-file")?;
        press_test_id(app.surface_mut(), "btn-navigate")?;
        let _ = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(5),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "webview-inspector-card",
            2,
        )?;
        let file_err = read_webview_node_text(&app, "webview-error-readout")?;
        let blocked_urls_rejected = js_err.contains("InvalidArg") && file_err.contains("InvalidArg");

        let count_before_close = bridge.backend().session_count();
        press_test_id(app.surface_mut(), "btn-close-session")?;
        let _ = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(6),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "webview-inspector-card",
            2,
        )?;
        let session_lifecycle_ok =
            count_before_close == 1 && bridge.backend().session_count() == 0;

        let _ = app.bind_direct_host_sync(None);
        (
            inspector_pixels_distinct,
            session_lifecycle_ok,
            blocked_urls_rejected,
            eval_script_ok,
        )
    };

    if !inspector_pixels_distinct
        || !session_lifecycle_ok
        || !blocked_urls_rejected
        || !eval_script_ok
    {
        return Err(format!(
            "webview smoke invariant failed: inspector_diff={inspector_pixels_distinct} lifecycle={session_lifecycle_ok} blocked={blocked_urls_rejected} eval={eval_script_ok}"
        ));
    }

    if let Some(path) = screenshot_path {
        let shot_bridge = WebViewDesktopBridge::try_new()
            .map_err(|st| format!("register screenshot webview Direct-FFI ops: {st:?}"))?;
        render_reactive_headless_screenshot_with_bridge(
            webview_window_options(),
            path.to_path_buf(),
            Arc::new(shot_bridge),
            WebViewShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(WebViewSmokeReport {
        rendered_non_blank: true,
        inspector_pixels_distinct,
        session_lifecycle_ok,
        blocked_urls_rejected,
        eval_script_ok,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive WebView desktop showcase window.
#[must_use]
pub fn webview_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView WebView Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Launches the live interactive Skia desktop window backed by [`WebViewDesktopBridge`].
pub fn run_webview_desktop() -> Result<(), DesktopHostError> {
    let bridge = WebViewDesktopBridge::try_new().map_err(|st| {
        DesktopHostError::Surface(format!("register webview Direct-FFI ops: {st:?}"))
    })?;
    run_reactive_app_with_bridge(
        webview_window_options(),
        Arc::new(bridge),
        WebViewShowcaseApp::new,
    )
}
