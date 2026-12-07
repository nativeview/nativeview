//! Desktop Skia window runner and headless CPU-Skia smoke verifier using pure-spec
//! `MemoryClipboard` over Direct-FFI (`OwnedHostOps<NvModClipboardHostOps>`) so the standalone
//! showcase crate never links OS ObjC/C cores (`os_native_features_stay_opt_in_and_isolated_from_app_dylibs`)
//! and never clobbers the user's real OS clipboard during tests or smoke runs.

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

/// Builds a lightweight [`NvDirectHostEnv`] resolving ops from the process global Direct-FFI
/// registry (`DirectHostRegistry::global`), matching the live desktop Skia host path.
#[must_use]
pub fn global_direct_env(surface: SurfaceToken) -> NvDirectHostEnv {
    NvDirectHostEnv {
        surface,
        get_host_ops: Some(get_direct_host_ops),
        ..NvDirectHostEnv::EMPTY
    }
}

/// [`DesktopHostBridge`] registering a [`ClipboardAsyncBackend`] into Direct-FFI
/// (`NV_MOD_CLIPBOARD_SERVICE_ID = 0x0010`) and unregistering cleanly on drop.
pub struct ClipboardDesktopBridge {
    core: Arc<CoreHostServices>,
    _clipboard_ops: OwnedHostOps<NvModClipboardHostOps>,
}

impl ClipboardDesktopBridge {
    /// Creates a pure-spec bridge backed by an isolated [`MemoryClipboard`] registered in the
    /// process Direct-FFI ops table (`NV_MOD_CLIPBOARD_SERVICE_ID = 0x0010`).
    pub fn try_new() -> Result<Self, NvModStatus> {
        Self::try_with_backend(Arc::new(MemoryClipboard::new()))
    }

    /// Creates a bridge backed by any [`ClipboardAsyncBackend`] (e.g. [`MemoryClipboard`] in tests),
    /// returning the exact [`NvModStatus`] if global registration fails.
    pub fn try_with_backend<B: ClipboardAsyncBackend + Send + Sync + 'static>(
        backend: Arc<B>,
    ) -> Result<Self, NvModStatus> {
        let ops = box_clipboard_host_ops(backend);
        let status = ops.register_global();
        if !status.is_ok() {
            return Err(status);
        }
        Ok(Self {
            core: CoreHostServices::new(),
            _clipboard_ops: ops,
        })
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

/// Executes a headless CPU-Skia verification pass through [`ClipboardDesktopBridge`] against an
/// isolated [`MemoryClipboard`] (never mutating the real OS clipboard), confirming non-blank
/// paint and pixel-distinct plain text, rich HTML+plain, and clear transitions.
pub fn run_clipboard_smoke(
    screenshot_path: Option<&Path>,
) -> Result<ClipboardSmokeReport, String> {
    {
        let memory = Arc::new(MemoryClipboard::new());
        let _bridge = ClipboardDesktopBridge::try_with_backend(Arc::clone(&memory))
            .map_err(|st| format!("register clipboard Direct-FFI ops: {st:?}"))?;

        let mut app = ReactiveRuntimeApp::new(create_clipboard_surface());
        let _ = app.bind_direct_host_sync(Some(global_direct_env(SurfaceToken::new(
            SurfaceId::ROOT,
            1,
        ))));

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
            return Err(
                "pressing preset-hello did not write UTF-8 snippet to MemoryClipboard".to_owned(),
            );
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
    }

    if let Some(path) = screenshot_path {
        let bridge = ClipboardDesktopBridge::try_new()
            .map_err(|st| format!("register screenshot clipboard Direct-FFI ops: {st:?}"))?;
        render_reactive_headless_screenshot_with_bridge(
            clipboard_window_options(),
            path.to_path_buf(),
            Arc::new(bridge),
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
    let bridge = ClipboardDesktopBridge::try_new().map_err(|st| {
        DesktopHostError::Surface(format!("register clipboard Direct-FFI ops: {st:?}"))
    })?;
    run_reactive_app_with_bridge(
        clipboard_window_options(),
        Arc::new(bridge),
        ClipboardShowcaseApp::new,
    )
}
