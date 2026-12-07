//! Desktop Skia window runner and headless CPU-Skia smoke verifier using pure-spec
//! `MemoryClipboard` over Direct-FFI (`OwnedHostOps<NvModClipboardHostOps>`) so the standalone
//! showcase crate never links OS ObjC/C cores (`os_native_features_stay_opt_in_and_isolated_from_app_dylibs`)
//! and never clobbers the user's real OS clipboard during tests or smoke runs.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, FrameId, OwnedHostOps, SurfaceId, SurfaceToken};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    has_non_uniform_pixels, press_test_id, render_node_interior,
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
};
use nativeview_backend_web_runtime::{DirectOpsEntry, WebDirectState};
use nativeview_clipboard::{
    box_clipboard_host_ops, ClipboardAsyncBackend, ClipboardBackend, ClipboardFormat,
    MemoryClipboard, NvModClipboardHostOps,
};

use crate::app::ClipboardShowcaseApp;
use crate::create_clipboard_surface;

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 760;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 580;

/// [`DesktopHostBridge`] registering a [`ClipboardAsyncBackend`] into Direct-FFI
/// (`NV_MOD_CLIPBOARD_SERVICE_ID = 0x0010`) and unregistering cleanly on drop.
pub struct ClipboardDesktopBridge {
    core: Arc<CoreHostServices>,
    _clipboard_ops: OwnedHostOps<NvModClipboardHostOps>,
}

impl Default for ClipboardDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl ClipboardDesktopBridge {
    /// Creates a pure-spec bridge backed by an isolated [`MemoryClipboard`] registered in the
    /// process Direct-FFI ops table (`NV_MOD_CLIPBOARD_SERVICE_ID = 0x0010`).
    #[must_use]
    pub fn new() -> Self {
        Self::with_backend(Arc::new(MemoryClipboard::new()))
    }

    /// Creates a bridge backed by any [`ClipboardAsyncBackend`] (e.g. [`MemoryClipboard`] in tests).
    #[must_use]
    pub fn with_backend<B: ClipboardAsyncBackend + Send + Sync + 'static>(
        backend: Arc<B>,
    ) -> Self {
        let ops = box_clipboard_host_ops(backend);
        let _ = ops.register_global();
        Self {
            core: CoreHostServices::new(),
            _clipboard_ops: ops,
        }
    }
}

impl DesktopHostBridge for ClipboardDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }
}

/// Summary produced by [`run_clipboard_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardSmokeReport {
    pub rendered_non_blank: bool,
    pub text_write_distinct: bool,
    pub rich_write_distinct: bool,
    pub clear_distinct: bool,
}

/// Executes a headless CPU-Skia verification pass against an isolated [`MemoryClipboard`]
/// (never mutating the real OS clipboard) confirming non-blank paint and pixel-distinct plain
/// text, rich HTML+plain, and clear transitions.
pub fn run_clipboard_smoke(
    screenshot_path: Option<&Path>,
) -> Result<ClipboardSmokeReport, String> {
    let memory = Arc::new(MemoryClipboard::new());
    let ops: Vec<Box<dyn DirectOpsEntry>> =
        vec![Box::new(box_clipboard_host_ops(Arc::clone(&memory)))];
    let direct = WebDirectState::new(SurfaceToken::new(SurfaceId::ROOT, 1), ops);

    let mut app = ReactiveRuntimeApp::new(create_clipboard_surface());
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
        "clipboard-showcase-root",
        0,
    )?;
    if !has_non_uniform_pixels(&initial.rgba) {
        return Err("clipboard showcase root rendered uniform/blank pixels".to_owned());
    }

    press_test_id(app.surface_mut(), "preset-hello")?;
    let after_text = render_node_interior(
        app.surface_mut(),
        &mut backend,
        FrameId(2),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "clipboard-showcase-root",
        0,
    )?;
    if memory.read_text().ok().flatten().as_deref() != Some("Hello, Native View! 🚀") {
        return Err("pressing preset-hello did not write UTF-8 snippet to MemoryClipboard".to_owned());
    }
    if after_text.rgba == initial.rgba {
        return Err("writing plain text produced identical Skia pixels".to_owned());
    }

    press_test_id(app.surface_mut(), "preset-rich-html")?;
    let after_rich = render_node_interior(
        app.surface_mut(),
        &mut backend,
        FrameId(3),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "clipboard-showcase-root",
        0,
    )?;
    if memory.has_format(ClipboardFormat::Html) != Ok(true) {
        return Err("pressing preset-rich-html did not populate Html format".to_owned());
    }
    if after_rich.rgba == after_text.rgba {
        return Err("writing rich HTML payload produced identical Skia pixels".to_owned());
    }

    press_test_id(app.surface_mut(), "action-clear")?;
    let after_clear = render_node_interior(
        app.surface_mut(),
        &mut backend,
        FrameId(4),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "clipboard-showcase-root",
        0,
    )?;
    if memory.has_text() != Ok(false) {
        return Err("pressing action-clear did not empty MemoryClipboard".to_owned());
    }
    if after_clear.rgba == after_rich.rgba {
        return Err("clearing clipboard produced identical Skia pixels".to_owned());
    }

    if let Some(path) = screenshot_path {
        render_reactive_headless_screenshot_with_bridge(
            clipboard_window_options(),
            path.to_path_buf(),
            Arc::new(ClipboardDesktopBridge::with_backend(Arc::new(
                MemoryClipboard::new(),
            ))),
            ClipboardShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(ClipboardSmokeReport {
        rendered_non_blank: true,
        text_write_distinct: true,
        rich_write_distinct: true,
        clear_distinct: true,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive Clipboard desktop showcase window.
#[must_use]
pub fn clipboard_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Clipboard Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Launches the live interactive Skia desktop window backed by [`ClipboardDesktopBridge`].
pub fn run_clipboard_desktop() -> Result<(), DesktopHostError> {
    run_reactive_app_with_bridge(
        clipboard_window_options(),
        Arc::new(ClipboardDesktopBridge::new()),
        ClipboardShowcaseApp::new,
    )
}
