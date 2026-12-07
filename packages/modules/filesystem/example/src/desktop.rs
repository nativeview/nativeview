//! Desktop Skia runner and headless CPU-Skia smoke verifier wiring pure-spec
//! `MemoryFilesystem` into Direct-FFI (`OwnedHostOps<NvModFilesystemHostOps>`).

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{FrameId, NvModStatus, OwnedHostOps};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    has_non_uniform_pixels, press_test_id, render_node_interior,
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
};
use nativeview_filesystem::{
    box_filesystem_host_ops, MemoryFilesystem, NvModFilesystemHostOps,
};
use nativeview_ui::{AppBrand, Appearance, ThemeConfig};
use nv_runtime::direct::DirectHostPump;

use crate::app::FilesystemShowcaseApp;
use crate::create_filesystem_surface;

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 760;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 640;

/// Pure-spec [`DesktopHostBridge`] registering [`MemoryFilesystem`] into the process Direct-FFI
/// ops table (`NV_MOD_FILESYSTEM_SERVICE_ID = 0x0011`) and unregistering cleanly on drop.
pub struct FilesystemDesktopBridge {
    core: Arc<CoreHostServices>,
    backend: Arc<MemoryFilesystem>,
    _ops: OwnedHostOps<NvModFilesystemHostOps>,
}

impl FilesystemDesktopBridge {
    /// Creates a pure-spec bridge backed by a fresh [`MemoryFilesystem`], failing fast if global
    /// Direct-FFI registration returns a non-`Ok` status.
    pub fn try_new() -> Result<Self, NvModStatus> {
        Self::try_with_backend(Arc::new(MemoryFilesystem::new()))
    }

    /// Creates a bridge backed by an explicit [`MemoryFilesystem`] instance.
    pub fn try_with_backend(backend: Arc<MemoryFilesystem>) -> Result<Self, NvModStatus> {
        let ops = box_filesystem_host_ops(Arc::clone(&backend));
        let status = ops.register_global();
        if status != NvModStatus::Ok {
            return Err(status);
        }
        Ok(Self {
            core: CoreHostServices::new(),
            backend,
            _ops: ops,
        })
    }

    /// Returns the underlying [`MemoryFilesystem`] backend.
    #[must_use]
    pub fn backend(&self) -> &Arc<MemoryFilesystem> {
        &self.backend
    }
}

impl DesktopHostBridge for FilesystemDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }
}

/// Summary produced by [`run_filesystem_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilesystemSmokeReport {
    pub rendered_non_blank: bool,
    pub path_pixels_distinct: bool,
    pub pick_pixels_distinct: bool,
    pub save_pixels_distinct: bool,
}

/// Default [`DesktopPreviewOptions`] for the interactive Filesystem showcase window.
#[must_use]
pub fn filesystem_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Filesystem Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Runs a headless CPU-Skia verification pass driving `FilesystemShowcaseApp` through
/// [`FilesystemDesktopBridge`] (`standard_path` -> `pick_files` -> `save_file`), asserting
/// distinct rendered inspector pixels at every transition.
pub fn run_filesystem_smoke(
    screenshot_path: Option<&Path>,
) -> Result<FilesystemSmokeReport, String> {
    let clear = ThemeConfig::new(AppBrand::Default)
        .resolve(Appearance::DARK)
        .surface
        .base;
    let report = {
        let bridge = FilesystemDesktopBridge::try_new()
            .map_err(|st| format!("FilesystemDesktopBridge register_global failed: {st:?}"))?;
        let mut pump = DirectHostPump::new();
        let mut app = ReactiveRuntimeApp::new(create_filesystem_surface());
        let _ = app.bind_direct_host_sync(Some(pump.env()));
        let mut skia = SkiaBackend::new();

        let initial_root = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(1),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "filesystem-showcase-root",
            0,
        )?;
        let initial_card = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(2),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "filesystem-inspector",
            0,
        )?;

        press_test_id(app.surface_mut(), "path-config")?;
        press_test_id(app.surface_mut(), "action-resolve-path")?;
        pump.drain(&mut app);
        let path_card = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(3),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "filesystem-inspector",
            0,
        )?;

        press_test_id(app.surface_mut(), "action-pick-files")?;
        pump.drain(&mut app);
        let pick_card = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(4),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "filesystem-inspector",
            0,
        )?;

        press_test_id(app.surface_mut(), "action-save-file")?;
        pump.drain(&mut app);
        let save_card = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(5),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "filesystem-inspector",
            0,
        )?;

        let _ = app.bind_direct_host_sync(None);
        drop(pump);
        drop(bridge);

        FilesystemSmokeReport {
            rendered_non_blank: has_non_uniform_pixels(&initial_root.rgba),
            path_pixels_distinct: path_card.rgba != initial_card.rgba,
            pick_pixels_distinct: pick_card.rgba != path_card.rgba,
            save_pixels_distinct: save_card.rgba != pick_card.rgba,
        }
    };

    if let Some(path) = screenshot_path {
        let shot_bridge = FilesystemDesktopBridge::try_new()
            .map_err(|st| format!("screenshot bridge register_global failed: {st:?}"))?;
        render_reactive_headless_screenshot_with_bridge(
            filesystem_window_options(),
            path.to_path_buf(),
            Arc::new(shot_bridge),
            FilesystemShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(report)
}

/// Launches the interactive Desktop Skia window hosting `FilesystemShowcaseApp`.
pub fn run_filesystem_desktop() -> Result<(), DesktopHostError> {
    let bridge = FilesystemDesktopBridge::try_new()
        .map_err(|st| DesktopHostError::Window(format!("register_global failed: {st:?}")))?;
    run_reactive_app_with_bridge(
        filesystem_window_options(),
        Arc::new(bridge),
        FilesystemShowcaseApp::new,
    )
}
