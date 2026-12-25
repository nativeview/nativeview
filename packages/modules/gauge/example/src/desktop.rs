//! Desktop Skia window runner and headless CPU-Skia verifier for the gauge showcase.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_backend_skia_desktop::{
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
    HeadlessRgbaFrame, ShellSkiaBackend, crop_rect_rgba,
    render_reactive_headless_screenshot_with_bridge, render_surface_rgba,
    run_reactive_app_with_bridge, write_pixel_buffer_png,
};
pub use nativeview_backend_skia_desktop::{has_non_uniform_pixels, press_test_id};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_gauge::{Gauge, GaugeStyle};
use nativeview_gauge_skia::GaugeSkiaSystem;
use nativeview_layout::StoreLayoutEngine;
use nativeview_motion::MotionDriver;
use nativeview_svg_skia::SvgSkiaSystem;
use nativeview_tables::TestIdExt;
use nativeview_view::ReactiveSurface;

use crate::dials::DialGallery;
use crate::app::{CIRCULAR_SIZE, LINEAR_HEIGHT, ShowcaseApp};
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
        register_systems(backend);
    }
}

fn register_systems<L: StoreLayoutEngine>(backend: &mut SkiaBackend<L>) {
    backend.register_table_system(GaugeSkiaSystem);
    backend.register_table_system(SvgSkiaSystem);
    // Rolls the digits of `TransitionText`.
    backend.register_frame_hook(MotionDriver::new());
}

/// Summary produced by [`run_headless_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmokeReport {
    pub steps_verified: usize,
    pub tint_verified: bool,
    pub inherited_verified: bool,
    pub range_verified: bool,
    pub capacity_verified: bool,
}

/// Renders `surface` once for `frame_id` and crops both the linear and circular `<Gauge>`
/// interiors as `(linear, circular)` straight RGBA8 buffers.
pub fn render_gauge_pair(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    frame_id: FrameId,
    width: u32,
    height: u32,
) -> Result<(GaugeFrame, GaugeFrame), String> {
    let full = render_surface_rgba(
        surface,
        backend,
        frame_id,
        width,
        height,
        ColorRgba::rgb(15, 23, 42),
    )?;
    let crop = |test_id: &str| {
        let node = surface
            .store()
            .get_by_test_id(test_id)
            .map_err(|e| format!("missing `{test_id}` node: {e}"))?;
        let rect = backend
            .visual_rect_of(surface.store(), node)
            .ok_or_else(|| format!("missing laid-out rect for `{test_id}`"))?;
        crop_rect_rgba(&full, width, height, rect, 0)
    };
    Ok((
        crop("showcase-gauge-linear")?,
        crop("showcase-gauge-circular")?,
    ))
}

fn rgb_at(frame: &GaugeFrame, x: u32, y: u32) -> (u8, u8, u8) {
    let [r, g, b, _] = frame.pixel(x, y);
    (r, g, b)
}

/// Executes a headless CPU-Skia verification pass over both Linear and Circular gauges:
/// bare-backend non-vacuity, `0%`/`50%`/`100%` fill regions, explicit tint (`Amber`),
/// inherited `Typography::color` gold (`tint: None`), thermal `-20..120` range toggle,
/// and `Capacity` style toggle.
pub fn run_headless_smoke(screenshot_path: Option<&Path>) -> Result<SmokeReport, String> {
    // Non-vacuous check: without `GaugeSkiaSystem`, both gauge interiors must be uniform/blank.
    {
        let mut bare_surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
        let mut bare_backend = SkiaBackend::new();
        let (blank_lin, blank_circ) = render_gauge_pair(
            &mut bare_surface,
            &mut bare_backend,
            FrameId(1),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )?;
        if has_non_uniform_pixels(&blank_lin.rgba) {
            return Err(
                "cropped `showcase-gauge-linear` interior was non-blank without GaugeSkiaSystem"
                    .to_owned(),
            );
        }
        if has_non_uniform_pixels(&blank_circ.rgba) {
            return Err(
                "cropped `showcase-gauge-circular` interior was non-blank without GaugeSkiaSystem"
                    .to_owned(),
            );
        }
    }

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(GaugeSkiaSystem);

    let mut frame_id = FrameId(1);
    // Commit initial default (50%) frame so the reactive tree is mounted before dispatching presses.
    let (initial_lin, initial_circ) = render_gauge_pair(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    if !has_non_uniform_pixels(&initial_lin.rgba) || !has_non_uniform_pixels(&initial_circ.rgba) {
        return Err("initial 50% gauge pair rendered blank pixels".to_owned());
    }

    let lin_y = (LINEAR_HEIGHT as u32) / 2;
    let circ_mid = (CIRCULAR_SIZE as u32) / 2;
    let circ_right_x = (CIRCULAR_SIZE as u32) - 6;
    let circ_left_x = 6u32;

    let mut linear_frames = Vec::with_capacity(3);
    let mut circular_frames = Vec::with_capacity(3);

    for step in [GaugeStep::P0, GaugeStep::P50, GaugeStep::P100] {
        press_test_id(&mut surface, step.test_id())?;
        frame_id = frame_id.next();
        let (lin, circ) = render_gauge_pair(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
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

    // Fill-region channel checks under Ocean tint (rgb(56, 189, 248)):
    // 0% dim on both halves; 50% bright cyan on filled half, dim on unfilled; 100% bright on both.
    let (l0_l, l0_r) = (rgb_at(&linear_frames[0], 40, lin_y), rgb_at(&linear_frames[0], 240, lin_y));
    let (c0_r, c0_l) = (rgb_at(&circular_frames[0], circ_right_x, circ_mid), rgb_at(&circular_frames[0], circ_left_x, circ_mid));
    if l0_l.2 >= 120 || l0_r.2 >= 120 || c0_r.2 >= 120 || c0_l.2 >= 120 {
        return Err(format!(
            "0% fill must stay dim track: lin=({l0_l:?},{l0_r:?}) circ=({c0_r:?},{c0_l:?})"
        ));
    }
    let (l50_l, l50_r) = (rgb_at(&linear_frames[1], 40, lin_y), rgb_at(&linear_frames[1], 240, lin_y));
    let (c50_r, c50_l) = (rgb_at(&circular_frames[1], circ_right_x, circ_mid), rgb_at(&circular_frames[1], circ_left_x, circ_mid));
    if !(l50_l.2 > 200 && l50_l.1 > 160 && l50_r.2 < 120 && c50_r.2 > 200 && c50_r.1 > 160 && c50_l.2 < 120) {
        return Err(format!(
            "50% fill-region mismatch: lin=({l50_l:?},{l50_r:?}) circ=({c50_r:?},{c50_l:?})"
        ));
    }
    let (l100_l, l100_r) = (rgb_at(&linear_frames[2], 40, lin_y), rgb_at(&linear_frames[2], 240, lin_y));
    let (c100_r, c100_l) = (rgb_at(&circular_frames[2], circ_right_x, circ_mid), rgb_at(&circular_frames[2], circ_left_x, circ_mid));
    if l100_l.2 <= 200 || l100_r.2 <= 200 || c100_r.2 <= 200 || c100_l.2 <= 200 {
        return Err(format!(
            "100% fill must paint both halves: lin=({l100_l:?},{l100_r:?}) circ=({c100_r:?},{c100_l:?})"
        ));
    }

    // Verify explicit tint (Amber: rgb(249, 115, 22)) paints orange-dominant fill on both gauges.
    press_test_id(&mut surface, GaugeStep::P50.test_id())?;
    press_test_id(&mut surface, GaugeTint::Amber.test_id())?;
    frame_id = frame_id.next();
    let (amber_lin, amber_circ) = render_gauge_pair(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    let am_lin_px = rgb_at(&amber_lin, 40, lin_y);
    let am_circ_px = rgb_at(&amber_circ, circ_right_x, circ_mid);
    if !(am_lin_px.0 > 210 && am_lin_px.1 > 90 && am_lin_px.1 < 150 && am_lin_px.2 < 50
        && am_circ_px.0 > 210 && am_circ_px.1 > 90 && am_circ_px.1 < 150 && am_circ_px.2 < 50)
    {
        return Err(format!(
            "Amber tint did not paint orange-dominant fill: lin={am_lin_px:?} circ={am_circ_px:?}"
        ));
    }

    // Verify Inherited tint (tint: None) inherits ancestor warm gold rgb(250, 204, 21) on both gauges.
    press_test_id(&mut surface, GaugeTint::Inherited.test_id())?;
    frame_id = frame_id.next();
    let (inherited_lin, inherited_circ) = render_gauge_pair(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    let inh_lin_px = rgb_at(&inherited_lin, 40, lin_y);
    let inh_circ_px = rgb_at(&inherited_circ, circ_right_x, circ_mid);
    if !(inh_lin_px.0 > 220 && inh_lin_px.1 > 180 && inh_lin_px.2 < 60
        && inh_circ_px.0 > 220 && inh_circ_px.1 > 180 && inh_circ_px.2 < 60)
    {
        return Err(format!(
            "Inherited tint did not paint ancestor gold fill: lin={inh_lin_px:?} circ={inh_circ_px:?}"
        ));
    }

    // Verify custom thermal range `-20..120` updates bounds and centered circular value_text pixels.
    press_test_id(&mut surface, "toggle-range-btn")?;
    frame_id = frame_id.next();
    let (thermal_lin, thermal_circ) = render_gauge_pair(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    if !has_non_uniform_pixels(&thermal_lin.rgba) || thermal_circ.rgba == inherited_circ.rgba {
        return Err(
            "toggling range to thermal -20..120 did not update circular value_text pixels"
                .to_owned(),
        );
    }
    let circ_node = surface
        .store()
        .get_by_test_id("showcase-gauge-circular")
        .map_err(|e| format!("missing circular node: {e}"))?;
    let lin_node = surface
        .store()
        .get_by_test_id("showcase-gauge-linear")
        .map_err(|e| format!("missing linear node: {e}"))?;
    {
        let row = surface
            .store()
            .try_row::<Gauge>(circ_node)
            .ok_or_else(|| "missing Gauge row on circular node".to_owned())?;
        if row.min() != -20.0 || row.max() != 120.0 || row.value() != 50.0 || row.value_text() != "50°C" {
            return Err(format!(
                "unexpected thermal range row: min={} max={} value={} text={:?}",
                row.min(),
                row.max(),
                row.value(),
                row.value_text()
            ));
        }
    }

    // Verify Capacity style toggle transitions both Gauge::style() variants with non-blank frames.
    press_test_id(&mut surface, "toggle-capacity-btn")?;
    frame_id = frame_id.next();
    let (cap_lin, cap_circ) = render_gauge_pair(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    if !has_non_uniform_pixels(&cap_lin.rgba) || !has_non_uniform_pixels(&cap_circ.rgba) {
        return Err("Capacity style toggle rendered blank gauge pixels".to_owned());
    }
    let lin_style = surface
        .store()
        .try_row::<Gauge>(lin_node)
        .ok_or_else(|| "missing Gauge row on linear node".to_owned())?
        .style();
    let circ_style = surface
        .store()
        .try_row::<Gauge>(circ_node)
        .ok_or_else(|| "missing Gauge row on circular node".to_owned())?
        .style();
    if lin_style != GaugeStyle::LinearCapacity || circ_style != GaugeStyle::CircularCapacity {
        return Err(format!(
            "toggle-capacity-btn did not set Capacity styles: lin={lin_style:?} circ={circ_style:?}"
        ));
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
        range_verified: true,
        capacity_verified: true,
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

/// Runs [`DialGallery`] in a desktop window.
pub fn run_dials_window(dark: bool) -> Result<(), DesktopHostError> {
    let mut opts = default_window_options();
    opts.width = 440.0;
    opts.height = 440.0;
    run_reactive_app_with_bridge(
        opts,
        Arc::new(GaugeDesktopBridge::new()),
        move || DialGallery::builder().dark(dark).build(),
    )
}

/// Plays [`DialGallery`] in real time at 60 Hz and writes one PNG at every time in `at_ms`
/// (milliseconds, ascending) as `<dir>/dials-<ms>.png`, at twice the logical size.
pub fn capture_dials(dir: &Path, dark: bool, at_ms: &[u64]) -> Result<(), String> {
    const SCALE: f32 = 2.0;
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || DialGallery::builder().dark(dark).build());
    let mut backend = SkiaBackend::new();
    register_systems(&mut backend);
    let (width, height) = (440u32, 440u32);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: width as f32, height: height as f32, scale_factor: SCALE },
    );
    let (px_w, px_h) = ((width as f32 * SCALE) as u32, (height as f32 * SCALE) as u32);
    let mut cpu = CpuSkiaSurface::new(px_w, px_h).map_err(|e| e.to_string())?;
    let start = Instant::now();
    let mut last = start;
    let mut frame = FrameId(1);
    for &ms in at_ms {
        loop {
            let now = Instant::now();
            let elapsed = now.duration_since(start).as_millis() as u64;
            surface.tick(elapsed);
            surface.commit_to(frame, &mut backend).map_err(|e| e.to_string())?;
            backend.advance_animations(surface.store(), now.duration_since(last).as_secs_f32());
            (last, frame) = (now, frame.next());
            if elapsed >= ms {
                break;
            }
            std::thread::sleep(Duration::from_millis(16));
        }
        let clear = if dark { ColorRgba::rgb(15, 15, 17) } else { ColorRgba::WHITE };
        let (scene, registry) = backend.scene_paint_parts();
        cpu.render_scene_cached_with_plugins(scene, SCALE, clear, Some((surface.store(), registry)))
            .map_err(|e| e.to_string())?;
        let mut pixels = PixelBuffer::new_transparent_rgba(px_w, px_h);
        cpu.copy_to_pixel_buffer(&mut pixels).map_err(|e| e.to_string())?;
        write_pixel_buffer_png(&pixels, &dir.join(format!("dials-{ms:05}.png"))).map_err(|e| e.to_string())?;
    }
    Ok(())
}
