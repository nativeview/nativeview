//! Desktop Skia window runner and headless CPU-Skia smoke verifier using pure-spec
//! `MemoryShare` over Direct-FFI (`OwnedHostOps<NvModShareHostOps>`).

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{
    get_direct_host_ops, ColorRgba, FrameId, NvDirectHostEnv, NvModStatus, OwnedHostOps, SurfaceId,
    SurfaceToken,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    has_non_uniform_pixels, press_test_id, render_node_interior,
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
};
use nativeview_backend_web_runtime::{DirectOpsEntry, WebDirectState};
use nativeview_engine::RuntimeApp as _;
use nativeview_share::{
    box_share_host_ops, MemoryShare, NvModShareHostOps, ShareAsyncBackend, ShareBackend,
    ShareOutcome, ShareResult,
};

use crate::app::ShareShowcaseApp;
use crate::create_share_surface;

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 760;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 540;

/// Builds a lightweight [`NvDirectHostEnv`] resolving ops from the process global Direct-FFI
/// registry (`DirectHostRegistry::global`).
#[must_use]
pub fn global_direct_env(surface: SurfaceToken) -> NvDirectHostEnv {
    NvDirectHostEnv {
        surface,
        get_host_ops: Some(get_direct_host_ops),
        ..NvDirectHostEnv::EMPTY
    }
}

/// Drains all queued Direct-FFI async completions & events from `direct` into `app`.
pub fn pump_direct_state(app: &mut ReactiveRuntimeApp, direct: &WebDirectState) {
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

/// [`DesktopHostBridge`] registering a [`ShareAsyncBackend`] into Direct-FFI
/// (`NV_MOD_SHARE_SERVICE_ID`) and unregistering cleanly on drop.
pub struct ShareDesktopBridge {
    core: Arc<CoreHostServices>,
    _share_ops: OwnedHostOps<NvModShareHostOps>,
}

impl ShareDesktopBridge {
    /// Creates a pure-spec bridge backed by an isolated [`MemoryShare`].
    pub fn try_new() -> Result<Self, NvModStatus> {
        Self::try_with_backend(Arc::new(MemoryShare::new()))
    }

    /// Creates a bridge backed by any [`ShareAsyncBackend`].
    pub fn try_with_backend<B: ShareBackend + ShareAsyncBackend + Send + Sync + 'static>(
        backend: Arc<B>,
    ) -> Result<Self, NvModStatus> {
        let ops = box_share_host_ops(backend);
        let status = ops.register_global();
        if !status.is_ok() {
            return Err(status);
        }
        Ok(Self {
            core: CoreHostServices::new(),
            _share_ops: ops,
        })
    }
}

impl DesktopHostBridge for ShareDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }
}

/// Summary produced by [`run_share_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareSmokeReport {
    pub rendered_non_blank: bool,
    pub share_pixels_distinct: bool,
    pub validation_pixels_distinct: bool,
    pub dismissed_pixels_distinct: bool,
}

/// Executes a headless CPU-Skia verification pass against an isolated [`MemoryShare`], confirming
/// non-blank paint and pixel-distinct outcome transitions (`Completed`, `ValidationError`, `Dismissed`).
pub fn run_share_smoke(screenshot_path: Option<&Path>) -> Result<ShareSmokeReport, String> {
    {
        let memory = Arc::new(MemoryShare::new());
        let ops: Vec<Box<dyn DirectOpsEntry>> =
            vec![Box::new(box_share_host_ops(Arc::clone(&memory)))];
        let direct = WebDirectState::new(SurfaceToken::new(SurfaceId::ROOT, 1), ops);

        let mut app = ReactiveRuntimeApp::new(create_share_surface());
        app.bind_direct_host(Some(direct.direct_env()));

        let mut backend = SkiaBackend::new();
        let clear = ColorRgba::rgb(11, 16, 27);

        let initial = render_node_interior(
            app.surface_mut(),
            &mut backend,
            FrameId(1),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "share-showcase-root",
            0,
        )?;
        if !has_non_uniform_pixels(&initial.rgba) {
            return Err("share showcase root rendered uniform/blank pixels".to_owned());
        }

        press_test_id(app.surface_mut(), "action-share")?;
        pump_direct_state(&mut app, &direct);
        let after_share = render_node_interior(
            app.surface_mut(),
            &mut backend,
            FrameId(2),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "share-showcase-root",
            0,
        )?;
        if memory.shared_payloads().len() != 1 {
            return Err("pressing action-share did not invoke MemoryShare".to_owned());
        }
        if after_share.rgba == initial.rgba {
            return Err("completing share produced identical Skia pixels".to_owned());
        }

        // Test blocked scheme -> ValidationError.
        press_test_id(app.surface_mut(), "preset-invalid-url")?;
        press_test_id(app.surface_mut(), "action-share")?;
        pump_direct_state(&mut app, &direct);
        let after_validation = render_node_interior(
            app.surface_mut(),
            &mut backend,
            FrameId(3),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "share-showcase-root",
            0,
        )?;
        if memory.shared_payloads().len() != 1 {
            return Err("invalid URL preset should have been rejected before backend".to_owned());
        }
        if after_validation.rgba == after_share.rgba {
            return Err("validation error produced identical Skia pixels".to_owned());
        }

        // Test dismissed outcome.
        memory.set_next_result(Ok(ShareResult {
            outcome: ShareOutcome::Dismissed,
            activity_type: None,
        }));
        press_test_id(app.surface_mut(), "preset-text-only")?;
        press_test_id(app.surface_mut(), "action-share")?;
        pump_direct_state(&mut app, &direct);
        let after_dismiss = render_node_interior(
            app.surface_mut(),
            &mut backend,
            FrameId(4),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "share-showcase-root",
            0,
        )?;
        if after_dismiss.rgba == after_validation.rgba {
            return Err("dismissed outcome produced identical Skia pixels".to_owned());
        }
    }

    if let Some(path) = screenshot_path {
        let bridge = ShareDesktopBridge::try_new()
            .map_err(|st| format!("register screenshot share Direct-FFI ops: {st:?}"))?;
        render_reactive_headless_screenshot_with_bridge(
            share_window_options(),
            path.to_path_buf(),
            Arc::new(bridge),
            ShareShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(ShareSmokeReport {
        rendered_non_blank: true,
        share_pixels_distinct: true,
        validation_pixels_distinct: true,
        dismissed_pixels_distinct: true,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive Share desktop showcase window.
#[must_use]
pub fn share_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Share Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Launches the live interactive Skia desktop window backed by [`ShareDesktopBridge`].
pub fn run_share_desktop() -> Result<(), DesktopHostError> {
    let bridge = ShareDesktopBridge::try_new()
        .map_err(|st| DesktopHostError::Surface(format!("register share Direct-FFI ops: {st:?}")))?;
    run_reactive_app_with_bridge(share_window_options(), Arc::new(bridge), ShareShowcaseApp::new)
}
