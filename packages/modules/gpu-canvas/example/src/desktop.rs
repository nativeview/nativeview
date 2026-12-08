//! Desktop Skia window runner and headless CPU-Skia pixel smoke verifier for the GPU canvas
//! showcase (`GpuSurfaceSkiaSystem` + `GpuSurfaceFrameHub` + `GpuCanvasRenderer`).

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
    HeadlessRgbaFrame, ShellSkiaBackend, has_non_uniform_pixels, press_test_id,
    render_node_interior, render_reactive_headless_screenshot_with_bridge,
    run_reactive_app_with_bridge,
};
use nativeview_gpu_canvas_skia::{GpuSurface, GpuSurfaceFrameHub, GpuSurfaceSkiaSystem};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::TextContent;
use nativeview_view::ReactiveSurface;

use crate::app::ShowcaseApp;
use crate::raster::DesktopSurfaceProducer;
use crate::state::ScenePreset;

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 772;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 592;

/// Cropped straight RGBA8 pixel buffer for the GPU canvas viewport interior.
pub type ViewportFrame = HeadlessRgbaFrame;

/// Minimal [`DesktopHostBridge`] registering [`GpuSurfaceSkiaSystem`] and
/// [`GpuSurfaceFrameHub::shared`] on every Skia desktop surface.
pub struct GpuCanvasDesktopBridge {
    core: Arc<CoreHostServices>,
    hub: Arc<GpuSurfaceFrameHub>,
}

impl Default for GpuCanvasDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl GpuCanvasDesktopBridge {
    #[must_use]
    pub fn new() -> Self {
        Self {
            core: CoreHostServices::new(),
            hub: GpuSurfaceFrameHub::shared(),
        }
    }
}

impl DesktopHostBridge for GpuCanvasDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }

    fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
        backend.register_table_system(GpuSurfaceSkiaSystem::with_hub(Arc::clone(&self.hub)));
        let source: Arc<GpuSurfaceFrameHub> = Arc::clone(&self.hub);
        let _ = backend.register_external_frame_source(source);
    }
}

/// Summary produced by [`run_headless_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmokeReport {
    pub renderer_kind: &'static str,
    pub presets_verified: usize,
    pub bare_vs_gpu_diff_pixels: usize,
    pub zoom_diff_pixels: usize,
    pub pan_diff_pixels: usize,
    pub pick_diff_pixels: usize,
    pub geometry_gen_unchanged_on_camera_move: bool,
    pub gpu_geometry_uploads: u64,
    pub gpu_frames_rendered: u64,
}

/// Counts how many RGBA pixels differ between two equal-sized frames.
#[must_use]
pub fn diff_pixel_count(a: &[u8], b: &[u8]) -> usize {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(pa, pb)| pa != pb)
        .count()
}

fn find_text_by_test_id(surface: &ReactiveSurface, test_id: &str) -> Option<String> {
    let store = surface.store();
    let node = store.find_by_test_id(test_id)?;
    if let Some(txt) = store.try_row::<TextContent>(node) {
        return Some(txt.text().to_owned());
    }
    for &child in store.children(node) {
        if let Some(txt) = store.try_row::<TextContent>(child) {
            return Some(txt.text().to_owned());
        }
    }
    None
}

fn find_surface_id(surface: &ReactiveSurface) -> Result<u32, String> {
    surface
        .store()
        .find_by_test_id("showcase-viewport")
        .and_then(|n| surface.store().try_row::<GpuSurface>(n))
        .map(|g| g.surface_id())
        .ok_or_else(|| "missing GpuSurface row on showcase-viewport".to_owned())
}

fn surface_metrics(surface_id: u32) -> Result<crate::raster::DesktopRenderMetrics, String> {
    DesktopSurfaceProducer::shared()
        .lock()
        .map_err(|_| "producer mutex poisoned".to_owned())?
        .metrics_for(surface_id)
        .ok_or_else(|| format!("missing desktop render metrics for surface_id {surface_id}"))
}

/// Renders `surface` and crops the RGBA8 output strictly to `showcase-viewport`'s laid-out interior.
pub fn render_viewport_interior(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    frame_id: FrameId,
    width: u32,
    height: u32,
) -> Result<ViewportFrame, String> {
    render_node_interior(
        surface,
        backend,
        frame_id,
        width,
        height,
        ColorRgba::rgb(11, 17, 32),
        "showcase-viewport",
        0,
    )
}

/// Executes a headless CPU-Skia verification pass asserting:
/// 1. Non-vacuous GPU external-texture rendering (`GpuSurfaceSkiaSystem` paints thousands of
///    `GpuScene2D` pixels over a bare `SkiaBackend` without the table system registered).
/// 2. Non-uniform, pairwise-distinct pixels across all 3 scene presets (`Cluster Network`,
///    `Chip Topology`, `Stress 1k`).
/// 3. O(1) camera zoom and pan produce measurable Skia pixel diffs while keeping
///    `geometry_generation` strictly constant and avoiding redundant GPU geometry buffer uploads.
/// 4. Spatial picking (`pick-probe-btn`) updates the picked `PrimitiveId` badge and draws a
///    visible target reticle onto the viewport.
pub fn run_headless_smoke(screenshot_path: Option<&Path>) -> Result<SmokeReport, String> {
    // 1. Non-vacuity baseline without `GpuSurfaceSkiaSystem` registered
    let bare_frame = {
        let mut bare_surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
        let mut bare_backend = SkiaBackend::new();
        render_viewport_interior(
            &mut bare_surface,
            &mut bare_backend,
            FrameId(1),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )?
    };

    let hub = GpuSurfaceFrameHub::shared();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(GpuSurfaceSkiaSystem::with_hub(Arc::clone(&hub)));
    let source: Arc<GpuSurfaceFrameHub> = Arc::clone(&hub);
    let _ext_handle = backend.register_external_frame_source(source);

    let mut frame_id = FrameId(1);
    let cluster_frame = render_viewport_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    let surface_id = find_surface_id(&surface)?;
    if !has_non_uniform_pixels(&cluster_frame.rgba) {
        return Err("initial Cluster Network frame rendered uniform pixels".to_owned());
    }
    let bare_vs_gpu_diff_pixels = diff_pixel_count(&bare_frame.rgba, &cluster_frame.rgba);
    if bare_vs_gpu_diff_pixels < 5_000 {
        return Err(format!(
            "expected GpuSurfaceSkiaSystem to composite >= 5000 pixels over bare backend, got {bare_vs_gpu_diff_pixels}"
        ));
    }

    // 2. Verify all 3 presets are non-uniform and pairwise distinct
    let mut preset_frames = vec![cluster_frame.clone()];
    for preset in ScenePreset::ALL.into_iter().skip(1) {
        press_test_id(&mut surface, preset.test_id())?;
        frame_id = frame_id.next();
        let frame = render_viewport_interior(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )?;
        if !has_non_uniform_pixels(&frame.rgba) {
            return Err(format!(
                "preset `{}` rendered uniform pixels",
                preset.label()
            ));
        }
        preset_frames.push(frame);
    }

    for i in 0..preset_frames.len() {
        for j in (i + 1)..preset_frames.len() {
            let diff = diff_pixel_count(&preset_frames[i].rgba, &preset_frames[j].rgba);
            if diff < 2_000 {
                return Err(format!(
                    "presets `{}` and `{}` differed by only {diff} pixels (expected >= 2000)",
                    ScenePreset::ALL[i].label(),
                    ScenePreset::ALL[j].label(),
                ));
            }
        }
    }

    // 3. Return to Stress 1k (already active), verify O(1) zoom + pan keep GeoGen constant while
    //    changing rendered Skia pixels and culling counts.
    let geo_gen_before = find_text_by_test_id(&surface, "badge-geo-gen")
        .ok_or_else(|| "missing badge-geo-gen before camera move".to_owned())?;
    let stress_fit = preset_frames[2].clone();
    let uploads_before_cam = surface_metrics(surface_id)?.geometry_uploads;

    press_test_id(&mut surface, "zoom-in-btn")?;
    press_test_id(&mut surface, "zoom-in-btn")?;
    frame_id = frame_id.next();
    let stress_zoomed = render_viewport_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    let zoom_metrics = surface_metrics(surface_id)?;
    if zoom_metrics.last_geometry_uploaded {
        return Err("O(1) camera zoom unexpectedly re-uploaded GPU geometry".to_owned());
    }
    let zoom_diff_pixels = diff_pixel_count(&stress_fit.rgba, &stress_zoomed.rgba);
    if zoom_diff_pixels < 3_000 {
        return Err(format!(
            "camera zoom-in changed only {zoom_diff_pixels} pixels (expected >= 3000)"
        ));
    }

    press_test_id(&mut surface, "pan-right-btn")?;
    frame_id = frame_id.next();
    let stress_panned = render_viewport_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    let pan_metrics = surface_metrics(surface_id)?;
    if pan_metrics.last_geometry_uploaded {
        return Err("O(1) camera pan unexpectedly re-uploaded GPU geometry".to_owned());
    }
    let pan_diff_pixels = diff_pixel_count(&stress_zoomed.rgba, &stress_panned.rgba);
    if pan_diff_pixels < 3_000 {
        return Err(format!(
            "camera pan-right changed only {pan_diff_pixels} pixels (expected >= 3000)"
        ));
    }

    let geo_gen_after = find_text_by_test_id(&surface, "badge-geo-gen")
        .ok_or_else(|| "missing badge-geo-gen after camera move".to_owned())?;
    let geometry_gen_unchanged_on_camera_move = geo_gen_before == geo_gen_after;
    if !geometry_gen_unchanged_on_camera_move {
        return Err(format!(
            "O(1) camera moves changed GeoGen: `{geo_gen_before}` -> `{geo_gen_after}`"
        ));
    }

    if pan_metrics.geometry_uploads != uploads_before_cam {
        return Err(format!(
            "expected zero GPU geometry uploads on O(1) camera moves, got {} -> {}",
            uploads_before_cam, pan_metrics.geometry_uploads
        ));
    }

    // 4. Switch back to Cluster Network and exercise spatial picking (`pick-probe-btn`)
    press_test_id(&mut surface, ScenePreset::ClusterNetwork.test_id())?;
    frame_id = frame_id.next();
    let before_pick = render_viewport_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    press_test_id(&mut surface, "pick-probe-btn")?;
    frame_id = frame_id.next();
    let after_pick = render_viewport_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    let pick_diff_pixels = diff_pixel_count(&before_pick.rgba, &after_pick.rgba);
    if pick_diff_pixels < 40 {
        return Err(format!(
            "spatial pick reticle changed only {pick_diff_pixels} pixels (expected >= 40)"
        ));
    }
    let pick_badge = find_text_by_test_id(&surface, "badge-picked")
        .ok_or_else(|| "missing badge-picked".to_owned())?;
    if !pick_badge.contains('#') {
        return Err(format!("expected picked PrimitiveId badge, got `{pick_badge}`"));
    }

    let final_metrics = surface_metrics(surface_id)?;

    if let Some(path) = screenshot_path {
        render_reactive_headless_screenshot_with_bridge(
            default_window_options(),
            path.to_path_buf(),
            Arc::new(GpuCanvasDesktopBridge::new()),
            ShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(SmokeReport {
        renderer_kind: final_metrics.renderer_kind,
        presets_verified: ScenePreset::ALL.len(),
        bare_vs_gpu_diff_pixels,
        zoom_diff_pixels,
        pan_diff_pixels,
        pick_diff_pixels,
        geometry_gen_unchanged_on_camera_move,
        gpu_geometry_uploads: final_metrics.geometry_uploads,
        gpu_frames_rendered: final_metrics.frames_rendered,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive desktop showcase window.
#[must_use]
pub fn default_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView GPU Canvas Showcase".to_owned(),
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
        Arc::new(GpuCanvasDesktopBridge::new()),
        ShowcaseApp::new,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static SHARED_PRODUCER_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn headless_skia_smoke_verifies_gpu_surface_presets_o1_camera_and_picking() {
        let _guard = SHARED_PRODUCER_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let report = run_headless_smoke(None).expect("headless Skia smoke");
        assert_eq!(report.presets_verified, 3);
        assert!(report.bare_vs_gpu_diff_pixels >= 5_000);
        assert!(report.zoom_diff_pixels >= 3_000);
        assert!(report.pan_diff_pixels >= 3_000);
        assert!(report.pick_diff_pixels >= 40);
        assert!(report.geometry_gen_unchanged_on_camera_move);
    }

    #[test]
    fn showcase_instances_use_distinct_surface_ids_and_unregister_on_drop() {
        let _guard = SHARED_PRODUCER_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let hub = GpuSurfaceFrameHub::shared();
        let mut s1 = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
        let mut s2 = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
        let _ = s1.reconcile_frame(FrameId(1));
        let _ = s2.reconcile_frame(FrameId(1));

        let id1 = s1
            .store()
            .find_by_test_id("showcase-viewport")
            .and_then(|n| s1.store().try_row::<GpuSurface>(n))
            .map(|g| g.surface_id())
            .expect("surface 1 GpuSurface row");
        let id2 = s2
            .store()
            .find_by_test_id("showcase-viewport")
            .and_then(|n| s2.store().try_row::<GpuSurface>(n))
            .map(|g| g.surface_id())
            .expect("surface 2 GpuSurface row");
        assert_ne!(id1, id2, "concurrent ShowcaseApp instances must not collide on surface_id");
        assert!(hub.acquire_latest_surface(id1).is_some(), "slot 1 must be published");
        assert!(hub.acquire_latest_surface(id2).is_some(), "slot 2 must be published");

        drop(s1);
        assert!(hub.acquire_latest_surface(id1).is_none(), "dropping surface 1 must clear its frame");
        assert!(!hub.remove_surface(id1), "dropping surface 1 must unregister its hub slot");
        assert!(hub.acquire_latest_surface(id2).is_some(), "slot 2 must remain intact");

        drop(s2);
        assert!(hub.acquire_latest_surface(id2).is_none(), "dropping surface 2 must clear its frame");
        assert!(!hub.remove_surface(id2), "dropping surface 2 must unregister its hub slot");
    }
}
