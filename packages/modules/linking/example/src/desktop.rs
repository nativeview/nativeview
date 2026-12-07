//! Desktop Skia window runner and headless CPU-Skia smoke verifier using pure-spec
//! `MemoryLinking` over Direct-FFI (`OwnedHostOps<NvModLinkingHostOps>`) so the standalone
//! showcase crate never links OS ObjC/C cores (`os_native_features_stay_opt_in_and_isolated_from_app_dylibs`)
//! and never launches real browser tabs during automated tests or smoke runs.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{
    get_direct_host_ops, ColorRgba, FrameId, NvDirectHostEnv, NvModStatus, OwnedHostOps,
    SurfaceId, SurfaceToken,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    has_non_uniform_pixels, press_test_id, render_node_interior,
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
};
use nativeview_linking::{
    box_linking_host_ops, LinkingBackend, MemoryLinking, NvModLinkingHostOps,
};

use crate::app::LinkingShowcaseApp;
use crate::state::DEMO_INBOX_URL;

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 780;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 620;

/// [`DesktopHostBridge`] registering a [`LinkingBackend`] into Direct-FFI
/// (`NV_MOD_LINKING_SERVICE_ID = 0x0013`) and unregistering cleanly on drop.
pub struct LinkingDesktopBridge {
    core: Arc<CoreHostServices>,
    memory: Option<Arc<MemoryLinking>>,
    _linking_ops: OwnedHostOps<NvModLinkingHostOps>,
}

impl Default for LinkingDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl LinkingDesktopBridge {
    /// Creates a pure-spec bridge backed by an isolated [`MemoryLinking`] pre-seeded with
    /// [`DEMO_INBOX_URL`] in its pending deep-link queue.
    #[must_use]
    pub fn new() -> Self {
        let memory = Arc::new(MemoryLinking::new());
        let _ = memory.enqueue_url(DEMO_INBOX_URL);
        let ops = box_linking_host_ops(Arc::clone(&memory));
        let status = ops.register_global();
        debug_assert_eq!(status, NvModStatus::Ok, "failed to register linking ops");
        Self {
            core: CoreHostServices::new(),
            memory: Some(memory),
            _linking_ops: ops,
        }
    }

    /// Creates a bridge backed by any [`LinkingBackend`].
    #[must_use]
    pub fn with_backend<B: LinkingBackend + Send + Sync + 'static>(backend: Arc<B>) -> Self {
        let ops = box_linking_host_ops(backend);
        let status = ops.register_global();
        debug_assert_eq!(status, NvModStatus::Ok, "failed to register linking ops");
        Self {
            core: CoreHostServices::new(),
            memory: None,
            _linking_ops: ops,
        }
    }

    /// Returns a Direct-FFI [`NvDirectHostEnv`] backed by the process global ops table for
    /// headless desktop verification with this bridge.
    #[must_use]
    pub fn direct_env(&self) -> NvDirectHostEnv {
        NvDirectHostEnv {
            surface: SurfaceToken::new(SurfaceId::ROOT, 1),
            get_host_ops: Some(get_direct_host_ops),
            ..NvDirectHostEnv::EMPTY
        }
    }

    /// Returns the backing [`MemoryLinking`] instance when constructed with [`Self::new`].
    #[must_use]
    pub fn memory(&self) -> Option<&Arc<MemoryLinking>> {
        self.memory.as_ref()
    }
}

impl DesktopHostBridge for LinkingDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }
}

/// Summary produced by [`run_linking_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkingSmokeReport {
    pub rendered_non_blank: bool,
    pub opened_https_url: bool,
    pub blocked_js_url: bool,
    pub drained_pending_url: bool,
    pub state_pixels_distinct: bool,
}

/// Executes a headless CPU-Skia verification pass against [`LinkingDesktopBridge`] (the exact
/// pure-spec Direct-FFI bridge used by [`run_linking_desktop`]), verifying non-blank paint,
/// HTTPS open, `javascript:` rejection, pending deep-link drain, and pixel-distinct UI transitions.
pub fn run_linking_smoke(screenshot_path: Option<&Path>) -> Result<LinkingSmokeReport, String> {
    let bridge = LinkingDesktopBridge::new();
    let memory = bridge
        .memory()
        .cloned()
        .ok_or_else(|| "default LinkingDesktopBridge missing MemoryLinking".to_owned())?;

    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, LinkingShowcaseApp::new);
    app.bind_direct_host_sync(Some(bridge.direct_env()));
    let mut backend = SkiaBackend::new();
    let clear = ColorRgba::rgb(11, 16, 27);

    let initial = render_node_interior(
        app.surface_mut(),
        &mut backend,
        FrameId(1),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "linking-showcase-root",
        0,
    )?;
    if !has_non_uniform_pixels(&initial.rgba) {
        return Err("linking showcase root rendered uniform/blank pixels".to_owned());
    }

    press_test_id(app.surface_mut(), "btn-open-url")?;
    press_test_id(app.surface_mut(), "btn-drain-pending")?;
    press_test_id(app.surface_mut(), "preset-blocked")?;
    press_test_id(app.surface_mut(), "btn-open-url")?;

    let after = render_node_interior(
        app.surface_mut(),
        &mut backend,
        FrameId(2),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "linking-showcase-root",
        0,
    )?;

    let opened = memory.opened_urls();
    let opened_https_url = opened == vec!["https://nativeview.org/docs".to_owned()];
    let blocked_js_url = !opened.iter().any(|u| u.starts_with("javascript:"));
    let drained_pending_url = memory
        .take_pending_url()
        .map_err(|s| format!("take_pending_url: {s:?}"))?
        .is_none();
    let state_pixels_distinct = after.rgba != initial.rgba;

    if !opened_https_url || !blocked_js_url || !drained_pending_url || !state_pixels_distinct {
        return Err(format!(
            "linking smoke invariant failed: opened={opened:?} drained={drained_pending_url} distinct={state_pixels_distinct}"
        ));
    }

    app.bind_direct_host_sync(None);
    drop(bridge);
    if let Some(path) = screenshot_path {
        render_reactive_headless_screenshot_with_bridge(
            linking_window_options(),
            path.to_path_buf(),
            Arc::new(LinkingDesktopBridge::new()),
            LinkingShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(LinkingSmokeReport {
        rendered_non_blank: true,
        opened_https_url,
        blocked_js_url,
        drained_pending_url,
        state_pixels_distinct,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive Linking desktop showcase window.
#[must_use]
pub fn linking_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Deep Linking Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Launches the interactive desktop Skia window backed by [`LinkingDesktopBridge`].
pub fn run_linking_desktop() -> Result<(), DesktopHostError> {
    run_reactive_app_with_bridge(
        linking_window_options(),
        Arc::new(LinkingDesktopBridge::new()),
        LinkingShowcaseApp::new,
    )
}
