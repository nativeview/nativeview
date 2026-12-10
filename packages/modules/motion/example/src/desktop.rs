//! Desktop Skia window runner and headless CPU-Skia smoke verifier for the Motion showcase.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_backend_skia_desktop::{
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge, write_pixel_buffer_png,
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
    ShellSkiaBackend,
};
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_gestures::{GestureTable, RuntimeGestureEngine};
use nativeview_store::NvTable;
use nativeview_motion::MotionValues;
use nativeview_motion_skia::{MotionDriver, MotionValueSkiaHook};
use nativeview_tables::TestIdExt;
use nativeview_view::ReactiveSurface;

use crate::app::MotionShowcaseApp;
use crate::create_showcase_surface;
use crate::state::{MotionPreset, StagePose};

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 720;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 760;
/// Height of the headless CPU surface: tall enough to lay out every card without scrolling.
pub const HEADLESS_HEIGHT: u32 = 1700;

/// Cropped straight RGBA8 pixel buffer of the laid-out `motion-stage-frame` interior.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Minimal [`DesktopHostBridge`] registering [`MotionDriver`] and [`MotionValueSkiaHook`] on every
/// Skia desktop surface.
pub struct MotionDesktopBridge {
    core: Arc<CoreHostServices>,
}

impl Default for MotionDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl MotionDesktopBridge {
    #[must_use]
    pub fn new() -> Self {
        Self {
            core: CoreHostServices::new(),
        }
    }
}

impl DesktopHostBridge for MotionDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }

    fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
        let _ = GestureTable::slot();
        backend.set_gesture_engine(Box::new(RuntimeGestureEngine::new()));
        backend.register_frame_hook(MotionDriver::new());
        backend.register_frame_hook(MotionValueSkiaHook::new(MotionValues::global()));
    }
}

/// Summary produced by [`run_headless_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmokeReport {
    pub presets_verified: usize,
    pub mid_flight_distinct: bool,
    pub reduced_motion_snapped: bool,
    pub settled_idle: bool,
    /// The motion value puck sprang to its target, repainted, and let the backend idle.
    pub motion_values_settled: bool,
}

/// Renders the full headless showcase framebuffer (`WINDOW_WIDTH x HEADLESS_HEIGHT`).
pub fn render_full(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    cpu: &mut CpuSkiaSurface,
    frame_id: FrameId,
) -> Result<PixelBuffer, String> {
    surface
        .commit_to(frame_id, backend)
        .map_err(|e| format!("commit failed: {e}"))?;
    let (scene, registry) = backend.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(
        scene,
        1.0,
        ColorRgba::rgb(10, 14, 22),
        Some((surface.store(), registry)),
    )
    .map_err(|e| format!("render failed: {e}"))?;
    let mut fb = PixelBuffer::new_transparent_rgba(WINDOW_WIDTH, HEADLESS_HEIGHT);
    cpu.copy_to_pixel_buffer(&mut fb)
        .map_err(|e| format!("readback failed: {e}"))?;
    Ok(fb)
}

/// [`render_full`] as straight RGBA8 (`WINDOW_WIDTH * HEADLESS_HEIGHT * 4`).
pub fn render_full_rgba(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    cpu: &mut CpuSkiaSurface,
    frame_id: FrameId,
) -> Result<Vec<u8>, String> {
    render_full(surface, backend, cpu, frame_id).map(|fb| fb.to_rgba8())
}

/// Renders the full framebuffer and, when `NV_MOTION_QA_DIR` is set, writes it to
/// `$NV_MOTION_QA_DIR/nv-motion-qa-skia-<name>.png` for visual inspection.
pub fn write_qa_png(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    cpu: &mut CpuSkiaSurface,
    frame_id: FrameId,
    name: &str,
) -> Result<(), String> {
    let Some(dir) = std::env::var_os("NV_MOTION_QA_DIR") else {
        return Ok(());
    };
    let fb = render_full(surface, backend, cpu, frame_id)?;
    let path = Path::new(&dir).join(format!("nv-motion-qa-skia-{name}.png"));
    write_pixel_buffer_png(&fb, &path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Advances the backend's frame hooks by `frames` steps of 1/60 s; `true` while still animating.
pub fn advance_frames(surface: &ReactiveSurface, backend: &mut SkiaBackend, frames: u32) -> bool {
    let mut active = false;
    for _ in 0..frames {
        active = backend.advance_animations(surface.store(), 1.0 / 60.0);
    }
    active
}

/// Drags a touch pointer from `from` to `to` (window coordinates) in `steps` moves 16 ms apart,
/// holds still for `hold_ms`, then lifts, dispatching the resolved events (gesture recognition
/// included) to `surface`. A `hold_ms` of 100 or more releases with no velocity.
pub fn drag_touch(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    from: (f32, f32),
    to: (f32, f32),
    steps: u32,
    hold_ms: u64,
) {
    use nativeview_abi::InteractionEvent::{PointerDown, PointerMove, PointerUp};
    use nativeview_abi::{EventFlags, InteractionEvent, RawPointerInput, NV_POINTER_TYPE_TOUCH};
    let (mut raw, mut out) = (EventBatchBuf::with_capacity(1, 0), EventBatchBuf::with_capacity(64, 2048));
    let mut send = |surface: &mut ReactiveSurface, backend: &mut SkiaBackend, event: InteractionEvent, ms: u64, (x, y): (f32, f32)| {
        raw.clear();
        out.clear();
        raw.push_pointer_raw(RawPointerInput {
            surface: SurfaceId::ROOT,
            timestamp: TimestampUs(ms * 1_000),
            event,
            x,
            y,
            pointer_id: 1,
            buttons: u16::from(event != PointerUp),
            pointer_type: NV_POINTER_TYPE_TOUCH,
            flags: EventFlags::EMPTY,
        });
        if let Some(ev) = raw.as_validated().get(0) {
            let _ = backend.resolve_pointer(surface.store(), &ev, &mut out);
        }
        let _ = surface.dispatch_events(out.as_validated());
    };
    let t0 = 1_000;
    send(surface, backend, PointerDown, t0, from);
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let at = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
        send(surface, backend, PointerMove, t0 + u64::from(i) * 16, at);
    }
    let end = t0 + u64::from(steps) * 16;
    if hold_ms > 0 {
        send(surface, backend, PointerMove, end + hold_ms, to);
    }
    send(surface, backend, PointerUp, end + hold_ms, to);
}

/// Dispatches the changed `LayoutEvent::Layout` observer rects of the last commit to `surface`
/// (what the desktop host does after every frame; `Presence`'s `PopLayout` pins from them).
pub fn dispatch_layout_events(surface: &mut ReactiveSurface, backend: &mut SkiaBackend) {
    let mut batch = EventBatchBuf::new();
    let empty = nativeview_store::ChangeSet::default();
    backend
        .layout_tree_mut()
        .scene_mut()
        .push_changed_layout_events(surface.store(), &empty, SurfaceId::ROOT, TimestampUs(0), &mut batch);
    if !batch.is_empty() {
        let _ = surface.dispatch_events(batch.as_validated());
    }
}

/// Laid-out visual rect of the node carrying `test_id`.
pub fn rect_of(surface: &ReactiveSurface, backend: &SkiaBackend, test_id: &str) -> Result<LayoutRect, String> {
    let node = surface
        .store()
        .find_by_test_id(test_id)
        .ok_or_else(|| format!("{test_id} not found"))?;
    backend
        .visual_rect_of(surface.store(), node)
        .ok_or_else(|| format!("{test_id} has no laid-out rect"))
}

/// Crops `full_rgba` strictly to the interior of `rect` (insetting 2 px past the border).
pub fn crop_stage_interior(full_rgba: &[u8], rect: LayoutRect) -> Result<StageFrame, String> {
    let x0 = ((rect.x.floor() as i64).max(0) + 2) as u32;
    let y0 = ((rect.y.floor() as i64).max(0) + 2) as u32;
    let x1 = ((rect.x + rect.width).ceil() as u32)
        .min(WINDOW_WIDTH)
        .saturating_sub(2);
    let y1 = ((rect.y + rect.height).ceil() as u32)
        .min(HEADLESS_HEIGHT)
        .saturating_sub(2);
    if x1 <= x0 || y1 <= y0 {
        return Err(format!("empty stage interior rect: {rect:?}"));
    }
    let width = x1 - x0;
    let height = y1 - y0;
    let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for y in y0..y1 {
        let row_start = ((y as usize) * (WINDOW_WIDTH as usize) + (x0 as usize)) * 4;
        let row_end = row_start + (width as usize) * 4;
        let slice = full_rgba
            .get(row_start..row_end)
            .ok_or_else(|| "framebuffer shorter than expected".to_string())?;
        rgba.extend_from_slice(slice);
    }
    Ok(StageFrame {
        width,
        height,
        rgba,
    })
}

/// Renders and crops strictly to the interior of the node carrying `test_id`.
pub fn render_test_id_interior(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    cpu: &mut CpuSkiaSurface,
    frame_id: FrameId,
    test_id: &str,
) -> Result<StageFrame, String> {
    let full = render_full_rgba(surface, backend, cpu, frame_id)?;
    crop_stage_interior(&full, rect_of(surface, backend, test_id)?)
}

/// Renders and crops strictly to the `motion-stage-frame` interior.
pub fn render_stage_interior(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    cpu: &mut CpuSkiaSurface,
    frame_id: FrameId,
) -> Result<StageFrame, String> {
    render_test_id_interior(surface, backend, cpu, frame_id, "motion-stage-frame")
}

/// Dispatches a synthetic press on the node carrying `test_id`.
pub fn press_test_id(surface: &mut ReactiveSurface, test_id: &str) -> Result<bool, String> {
    let node = surface
        .store()
        .find_by_test_id(test_id)
        .ok_or_else(|| format!("test_id `{test_id}` not found"))?;
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, node, TimestampUs(1_000), 10.0, 10.0);
    Ok(surface.dispatch_events(batch.as_validated()))
}

/// Creates a headless CPU-Skia backend with [`MotionDriver`] and a [`MotionValueSkiaHook`]
/// painting `values` installed.
pub fn create_headless_motion_backend(values: MotionValues) -> Result<(SkiaBackend, CpuSkiaSurface), String> {
    let mut backend = SkiaBackend::new();
    let _ = GestureTable::slot();
    backend.set_gesture_engine(Box::new(RuntimeGestureEngine::new()));
    backend.register_frame_hook(MotionDriver::new());
    backend.register_frame_hook(MotionValueSkiaHook::new(values));
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: WINDOW_WIDTH as f32,
            height: HEADLESS_HEIGHT as f32,
            scale_factor: 1.0,
        },
    );
    let cpu = CpuSkiaSurface::new(WINDOW_WIDTH, HEADLESS_HEIGHT)
        .map_err(|e| format!("CpuSkiaSurface failed: {e}"))?;
    Ok((backend, cpu))
}

/// Runs headless smoke checks verifying mid-flight interpolation, reduced-motion snap, and idle settle.
pub fn run_headless_smoke() -> Result<SmokeReport, String> {
    let values = MotionValues::new();
    let mut surface = create_showcase_surface(values);
    let (mut backend, mut cpu) = create_headless_motion_backend(values)?;
    let mut frame = FrameId(1);
    let _ = render_stage_interior(&mut surface, &mut backend, &mut cpu, frame)?;
    frame = frame.next();
    // Stop the infinite keyframe tiles so the stage alone decides when frames go idle.
    let _ = press_test_id(&mut surface, "kf-toggle-play")?;

    let rest = render_stage_interior(&mut surface, &mut backend, &mut cpu, frame)?;
    frame = frame.next();

    // Trigger Resting -> Elevated under SnappySpring and step mid-flight.
    let _ = press_test_id(&mut surface, StagePose::Elevated.test_id())?;
    let _ = render_stage_interior(&mut surface, &mut backend, &mut cpu, frame)?;
    frame = frame.next();

    let still_animating = backend.advance_animations(surface.store(), 0.08);
    if !still_animating {
        return Err("expected MotionDriver to remain active 80ms into transition".to_string());
    }
    let mid = render_stage_interior(&mut surface, &mut backend, &mut cpu, frame)?;
    frame = frame.next();

    // Advance until fully settled.
    for _ in 0..300 {
        if !backend.advance_animations(surface.store(), 0.02) {
            break;
        }
    }
    let settled_idle = !backend.needs_next_frame();
    if !settled_idle {
        return Err("expected MotionDriver to settle cleanly to idle".to_string());
    }
    let end = render_stage_interior(&mut surface, &mut backend, &mut cpu, frame)?;
    frame = frame.next();

    let mid_flight_distinct = mid != rest && mid != end && rest != end;
    if !mid_flight_distinct {
        return Err("mid-flight pixels must differ from both start and settled end poses".to_string());
    }

    // Exercise all remaining presets + reduced-motion instant snap.
    for preset in MotionPreset::ALL {
        let _ = press_test_id(&mut surface, preset.test_id())?;
        let _ = render_stage_interior(&mut surface, &mut backend, &mut cpu, frame)?;
        frame = frame.next();
    }

    let motion_values_settled = run_motion_values_smoke(&mut surface, &mut backend, &mut cpu, &mut frame)?;

    backend.set_reduce_animations(surface.store(), true);
    let _ = press_test_id(&mut surface, StagePose::Accent.test_id())?;
    let reduced_first = render_stage_interior(&mut surface, &mut backend, &mut cpu, frame)?;
    let reduced_motion_snapped = !backend.needs_next_frame() && reduced_first != end;
    if !reduced_motion_snapped {
        return Err("reduced motion must snap immediately to target pose and stay idle".to_string());
    }

    Ok(SmokeReport {
        presets_verified: MotionPreset::ALL.len(),
        mid_flight_distinct,
        reduced_motion_snapped,
        settled_idle,
        motion_values_settled,
    })
}

/// Presses the motion value card's spring button and verifies the puck travels to its target
/// on the compositor without a re-render, then idles.
fn run_motion_values_smoke(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    cpu: &mut CpuSkiaSurface,
    frame: &mut FrameId,
) -> Result<bool, String> {
    let card = "motion-values-card";
    let puck = surface
        .store()
        .find_by_test_id("mv-puck")
        .ok_or_else(|| "mv-puck not found".to_string())?;
    let before = render_test_id_interior(surface, backend, cpu, *frame, card)?;
    *frame = frame.next();
    let _ = press_test_id(surface, "mv-spring")?;
    let _ = render_test_id_interior(surface, backend, cpu, *frame, card)?;
    *frame = frame.next();
    if !backend.needs_next_frame() {
        return Err("motion value spring must request frames".to_string());
    }
    for _ in 0..600 {
        if !backend.advance_animations(surface.store(), 1.0 / 120.0) && !backend.needs_next_frame() {
            break;
        }
    }
    let translate = backend
        .scene()
        .transform_for_node(puck)
        .map(|t| t.local_transform.translate_x);
    if translate != Some(crate::values_card::TRAVEL) {
        return Err(format!("puck must rest at {} px, got {translate:?}", crate::values_card::TRAVEL));
    }
    let after = render_test_id_interior(surface, backend, cpu, *frame, card)?;
    *frame = frame.next();
    Ok(before != after && !backend.needs_next_frame())
}

/// Default [`DesktopPreviewOptions`] for the interactive desktop showcase window.
#[must_use]
pub fn default_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Motion Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Renders a headless PNG screenshot of the showcase.
pub fn render_screenshot(path: &Path) -> Result<(), DesktopHostError> {
    render_reactive_headless_screenshot_with_bridge(
        default_window_options(),
        path.to_path_buf(),
        Arc::new(MotionDesktopBridge::new()),
        MotionShowcaseApp::new,
    )
}

/// Launches the interactive desktop Skia window.
pub fn run_desktop() -> Result<(), DesktopHostError> {
    run_reactive_app_with_bridge(
        default_window_options(),
        Arc::new(MotionDesktopBridge::new()),
        MotionShowcaseApp::new,
    )
}
