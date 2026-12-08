//! Desktop Skia window runner and headless CPU-Skia verifier for the gauge showcase.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
    HeadlessRgbaFrame, ShellSkiaBackend, render_node_interior,
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
};
pub use nativeview_backend_skia_desktop::{has_non_uniform_pixels, press_test_id};
use nativeview_gauge_skia::GaugeSkiaSystem;
use nativeview_view::ReactiveSurface;

use crate::app::ShowcaseApp;
use crate::state::{GaugeStep, GaugeTint};

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 680;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 420;

/// Cropped straight RGBA8 pixel buffer for one laid-out `<Gauge>` node interior.
pub type GaugeFrame = HeadlessRgbaFrame;

/// Minimal [`DesktopHostBridge`] registering [`GaugeSkiaSystem`] on every Skia desktop surface.
pub struct GaugeDesktopBridge {
    core: Arc<CoreHostServices>,
}

impl Default for GaugeDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl GaugeDesktopBridge {
    #[must_use]
    pub fn new() -> Self {
        Self {
            core: CoreHostServices::new(),
        }
    }
}

impl DesktopHostBridge for GaugeDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }

    fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
        backend.register_table_system(GaugeSkiaSystem);
    }
}

/// Summary produced by [`run_headless_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmokeReport {
    pub steps_verified: usize,
    pub tint_verified: bool,
    pub inherited_verified: bool,
}

/// Renders `surface` and crops the RGBA8 output strictly to `test_id`'s laid-out interior.
pub fn render_gauge_interior(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    frame_id: FrameId,
    width: u32,
    height: u32,
    test_id: &str,
) -> Result<GaugeFrame, String> {
    render_node_interior(
        surface,
        backend,
        frame_id,
        width,
        height,
        ColorRgba::rgb(15, 23, 42),
        test_id,
        0,
    )
}

/// Executes a headless CPU-Skia verification pass over both Linear and Circular gauges across
/// fill steps (`0%`, `50%`, `100%`), tint presets, and `Inherited` (`tint: None`).
pub fn run_headless_smoke(screenshot_path: Option<&Path>) -> Result<SmokeReport, String> {
    // Non-vacuous check: without `GaugeSkiaSystem`, both gauge interiors must be uniform/blank.
    {
        let mut bare_surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
        let mut bare_backend = SkiaBackend::new();
        for tid in ["showcase-gauge-circular", "showcase-gauge-linear"] {
            let blank = render_gauge_interior(
                &mut bare_surface,
                &mut bare_backend,
                FrameId(1),
                WINDOW_WIDTH,
                WINDOW_HEIGHT,
                tid,
            )?;
            if has_non_uniform_pixels(&blank.rgba) {
                return Err(format!(
                    "cropped `{tid}` interior was non-blank without GaugeSkiaSystem"
                ));
            }
        }
    }

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(GaugeSkiaSystem);

    let mut frame_id = FrameId(1);
    // Commit initial default (50%) frame so the reactive tree is mounted before dispatching presses.
    let initial_lin = render_gauge_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        "showcase-gauge-linear",
    )?;
    if !has_non_uniform_pixels(&initial_lin.rgba) {
        return Err("initial 50% linear gauge rendered blank pixels".to_owned());
    }

    let mut linear_frames = Vec::with_capacity(3);
    let mut circular_frames = Vec::with_capacity(3);

    for step in [GaugeStep::P0, GaugeStep::P50, GaugeStep::P100] {
        press_test_id(&mut surface, step.test_id())?;
        frame_id = frame_id.next();
        let lin = render_gauge_interior(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            "showcase-gauge-linear",
        )?;
        let circ = render_gauge_interior(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            "showcase-gauge-circular",
        )?;
        if !has_non_uniform_pixels(&lin.rgba) || !has_non_uniform_pixels(&circ.rgba) {
            return Err(format!("step `{}` rendered blank gauge interior", step.label()));
        }
        linear_frames.push(lin);
        circular_frames.push(circ);
    }

    if linear_frames[0].rgba == linear_frames[1].rgba
        || linear_frames[1].rgba == linear_frames[2].rgba
        || circular_frames[0].rgba == circular_frames[1].rgba
        || circular_frames[1].rgba == circular_frames[2].rgba
    {
        return Err("stepping 0% -> 50% -> 100% must produce distinct gauge pixel frames".to_owned());
    }

    // Verify tint switch (Ocean -> Amber -> Inherited) updates rendered pixels.
    press_test_id(&mut surface, GaugeStep::P50.test_id())?;
    press_test_id(&mut surface, GaugeTint::Amber.test_id())?;
    frame_id = frame_id.next();
    let amber_lin = render_gauge_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        "showcase-gauge-linear",
    )?;
    if amber_lin.rgba == linear_frames[1].rgba {
        return Err("switching tint to Amber did not change linear gauge pixels".to_owned());
    }

    press_test_id(&mut surface, GaugeTint::Inherited.test_id())?;
    frame_id = frame_id.next();
    let inherited_lin = render_gauge_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        "showcase-gauge-linear",
    )?;
    if inherited_lin.rgba == amber_lin.rgba || inherited_lin.rgba == linear_frames[1].rgba {
        return Err("switching tint to Inherited did not produce distinct inherited color".to_owned());
    }

    if let Some(path) = screenshot_path {
        render_reactive_headless_screenshot_with_bridge(
            default_window_options(),
            path.to_path_buf(),
            Arc::new(GaugeDesktopBridge::new()),
            ShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(SmokeReport {
        steps_verified: 3,
        tint_verified: true,
        inherited_verified: true,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive desktop showcase window.
#[must_use]
pub fn default_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Gauge Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Launches the live interactive Skia desktop window.
pub fn run_desktop_window() -> Result<(), DesktopHostError> {
    run_reactive_app_with_bridge(
        default_window_options(),
        Arc::new(GaugeDesktopBridge::new()),
        ShowcaseApp::new,
    )
}
