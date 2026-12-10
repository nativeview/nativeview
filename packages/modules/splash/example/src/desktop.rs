//! Desktop Skia window runner and headless CPU-Skia verification harness for the Cove Splash
//! showcase (`SkiaSplash` Direct-FFI + `MotionDriver`).

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, EventBatchBuf, FrameId, NvModStatus, OwnedHostOps, SurfaceId, SurfaceToken, TimestampUs};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_backend_skia_desktop::{
    has_non_uniform_pixels, press_test_id, run_reactive_app_with_bridge, write_pixel_buffer_png,
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions, ShellSkiaBackend,
};
use nativeview_backend_web_runtime::{DirectOpsEntry, WebDirectState};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::{RuntimeApp as _, StoreBackend, Viewport};
use nativeview_motion_skia::MotionDriver;
use nativeview_splash::{box_splash_host_ops, MemorySplash, NvModSplashHostOps, SplashBackend, SplashState};
use nativeview_splash_skia::{skia_splash, skia_splash_host_ops};
use nativeview_view::ReactiveSurface;

use crate::app::CoveSplashApp;
use crate::create_splash_surface;

/// Default mobile-framed showcase window width in logical pixels (matches `nativeview.toml`).
pub const WINDOW_WIDTH: u32 = 412;
/// Default mobile-framed showcase window height in logical pixels (matches `nativeview.toml`).
pub const WINDOW_HEIGHT: u32 = 844;

/// [`DesktopHostBridge`] registering `SkiaSplash` into Direct-FFI (`NV_MOD_SPLASH_SERVICE_ID`)
/// and attaching [`MotionDriver`] to the Skia desktop shell.
pub struct SplashDesktopBridge {
    core: Arc<CoreHostServices>,
    _splash_ops: OwnedHostOps<NvModSplashHostOps>,
}

impl SplashDesktopBridge {
    /// Creates a desktop bridge backed by [`skia_splash`].
    pub fn try_new() -> Result<Self, NvModStatus> {
        let ops = skia_splash_host_ops(skia_splash());
        let status = ops.register_global();
        if !status.is_ok() {
            return Err(status);
        }
        Ok(Self {
            core: CoreHostServices::new(),
            _splash_ops: ops,
        })
    }

    /// Creates a desktop bridge backed by any [`SplashBackend`].
    pub fn try_with_backend<B: SplashBackend + Send + Sync + 'static>(
        backend: Arc<B>,
    ) -> Result<Self, NvModStatus> {
        let ops = box_splash_host_ops(backend);
        let status = ops.register_global();
        if !status.is_ok() {
            return Err(status);
        }
        Ok(Self {
            core: CoreHostServices::new(),
            _splash_ops: ops,
        })
    }
}

impl DesktopHostBridge for SplashDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }

    fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
        backend.register_frame_hook(MotionDriver::new());
    }
}

/// Summary produced by [`run_splash_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplashSmokeReport {
    pub splash_non_blank: bool,
    pub home_non_blank: bool,
    pub splash_home_distinct: bool,
    pub mid_flight_distinct: bool,
    pub settled_idle: bool,
}

/// Creates a headless CPU-Skia backend with [`MotionDriver`] at `scale_factor` (`1.0` or `2.0`).
pub fn create_headless_splash_backend(
    scale_factor: f32,
) -> Result<(SkiaBackend, CpuSkiaSurface), String> {
    let mut backend = SkiaBackend::new();
    backend.register_frame_hook(MotionDriver::new());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: WINDOW_WIDTH as f32,
            height: WINDOW_HEIGHT as f32,
            scale_factor,
        },
    );
    let px_w = ((WINDOW_WIDTH as f32) * scale_factor).round() as u32;
    let px_h = ((WINDOW_HEIGHT as f32) * scale_factor).round() as u32;
    let cpu = CpuSkiaSurface::new(px_w, px_h)
        .map_err(|e| format!("CpuSkiaSurface({px_w}x{px_h}) failed: {e}"))?;
    Ok((backend, cpu))
}

/// Dispatches changed layout events from `backend` back to `surface` so `Presence` / projection
/// observers stay synchronized.
pub fn dispatch_layout_events(surface: &mut ReactiveSurface, backend: &mut SkiaBackend) {
    let mut batch = EventBatchBuf::new();
    let empty = nativeview_store::ChangeSet::default();
    backend
        .layout_tree_mut()
        .scene_mut()
        .push_changed_layout_events(
            surface.store(),
            &empty,
            SurfaceId::ROOT,
            TimestampUs(0),
            &mut batch,
        );
    if !batch.is_empty() {
        let _ = surface.dispatch_events(batch.as_validated());
    }
}

/// Commits `surface` to `backend` and rasterizes the full framebuffer at `scale_factor`.
pub fn render_surface_buffer(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    cpu: &mut CpuSkiaSurface,
    frame_id: FrameId,
    scale_factor: f32,
) -> Result<PixelBuffer, String> {
    surface
        .commit_to(frame_id, backend)
        .map_err(|e| format!("commit failed: {e}"))?;
    dispatch_layout_events(surface, backend);
    let (scene, registry) = backend.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(
        scene,
        scale_factor,
        ColorRgba::rgb(29, 66, 255),
        Some((surface.store(), registry)),
    )
    .map_err(|e| format!("render failed: {e}"))?;
    let px_w = ((WINDOW_WIDTH as f32) * scale_factor).round() as u32;
    let px_h = ((WINDOW_HEIGHT as f32) * scale_factor).round() as u32;
    let mut fb = PixelBuffer::new_transparent_rgba(px_w, px_h);
    cpu.copy_to_pixel_buffer(&mut fb)
        .map_err(|e| format!("readback failed: {e}"))?;
    Ok(fb)
}

/// Advances [`MotionDriver`] by `steps` 60 Hz frames, committing after each step.
pub fn advance_motion_frames(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    frame_id: &mut FrameId,
    steps: u32,
) -> Result<bool, String> {
    let mut active = false;
    for _ in 0..steps {
        active = backend.advance_animations(surface.store(), 1.0 / 60.0);
        surface
            .commit_to(*frame_id, backend)
            .map_err(|e| format!("commit failed: {e}"))?;
        *frame_id = frame_id.next();
        dispatch_layout_events(surface, backend);
    }
    Ok(active)
}

/// Advances animations until [`MotionDriver`] settles to idle (up to `max_frames`).
pub fn settle_motion(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    frame_id: &mut FrameId,
    max_frames: u32,
) -> Result<bool, String> {
    for _ in 0..max_frames {
        let active = advance_motion_frames(surface, backend, frame_id, 1)?;
        if !active && !backend.needs_next_frame() {
            return Ok(true);
        }
    }
    Ok(!backend.needs_next_frame())
}

/// Executes a headless CPU-Skia verification pass at 2x scale (`824x1688`), optionally writing
/// splash and home PNGs for visual inspection.
pub fn run_splash_smoke(
    splash_png: Option<&Path>,
    home_png: Option<&Path>,
) -> Result<SplashSmokeReport, String> {
    let scale = 2.0;
    let mem = Arc::new(MemorySplash::new());
    let ops: Vec<Box<dyn DirectOpsEntry>> = vec![Box::new(box_splash_host_ops(Arc::clone(&mem)))];
    let direct = WebDirectState::new(SurfaceToken::new(SurfaceId::ROOT, 1), ops);

    let mut app = ReactiveRuntimeApp::new(create_splash_surface());
    app.bind_direct_host(Some(direct.direct_env()));

    let (mut backend, mut cpu) = create_headless_splash_backend(scale)?;
    let mut frame = FrameId(1);

    let splash_fb = render_surface_buffer(app.surface_mut(), &mut backend, &mut cpu, frame, scale)?;
    frame = frame.next();
    let splash_rgba = splash_fb.to_rgba8();
    if !has_non_uniform_pixels(&splash_rgba) {
        return Err("splash screen rendered uniform/blank pixels".to_owned());
    }
    if mem.state() != Ok(SplashState::Visible) || mem.hide_calls() != 0 {
        return Err(format!(
            "expected OS splash still Visible before post-paint frame tick, got state={:?} calls={}",
            mem.state(),
            mem.hide_calls()
        ));
    }
    if app.surface().tick_demand(0) != TickDemand::NextFrame {
        return Err(format!(
            "expected TickDemand::NextFrame after frame 1 mount, got {:?}",
            app.surface().tick_demand(0)
        ));
    }
    if !app.surface_mut().tick(16) {
        return Err("expected post-paint splash tick to fire hide(Instant)".to_owned());
    }
    if mem.state() != Ok(SplashState::Hidden) || mem.hide_calls() != 1 {
        return Err(format!(
            "expected OS splash hidden once after post-paint tick, got state={:?} calls={}",
            mem.state(),
            mem.hide_calls()
        ));
    }
    if app.surface().tick_demand(16) != TickDemand::Idle {
        return Err(format!(
            "expected TickDemand::Idle after splash hide, got {:?}",
            app.surface().tick_demand(16)
        ));
    }
    if let Some(path) = splash_png {
        write_pixel_buffer_png(&splash_fb, path)
            .map_err(|e| format!("write splash screenshot {}: {e}", path.display()))?;
    }

    // Trigger splash -> stacked wallet home transition.
    press_test_id(app.surface_mut(), "cove-enter-btn")?;
    let _ = render_surface_buffer(app.surface_mut(), &mut backend, &mut cpu, frame, scale)?;
    frame = frame.next();

    // Capture a mid-flight animation frame.
    let _ = advance_motion_frames(app.surface_mut(), &mut backend, &mut frame, 5)?;
    let mid_fb = render_surface_buffer(app.surface_mut(), &mut backend, &mut cpu, frame, scale)?;
    frame = frame.next();
    let mid_rgba = mid_fb.to_rgba8();

    // Settle completely into the home screen.
    let settled = settle_motion(app.surface_mut(), &mut backend, &mut frame, 240)?;
    let home_fb = render_surface_buffer(app.surface_mut(), &mut backend, &mut cpu, frame, scale)?;
    let home_rgba = home_fb.to_rgba8();

    if !has_non_uniform_pixels(&home_rgba) {
        return Err("home screen rendered uniform/blank pixels".to_owned());
    }
    if splash_rgba == home_rgba {
        return Err("splash and home screens rendered identical pixels".to_owned());
    }
    if let Some(path) = home_png {
        write_pixel_buffer_png(&home_fb, path)
            .map_err(|e| format!("write home screenshot {}: {e}", path.display()))?;
    }

    Ok(SplashSmokeReport {
        splash_non_blank: true,
        home_non_blank: true,
        splash_home_distinct: splash_rgba != home_rgba,
        mid_flight_distinct: mid_rgba != splash_rgba && mid_rgba != home_rgba,
        settled_idle: settled,
    })
}

/// Default [`DesktopPreviewOptions`] for the Cove Splash showcase desktop window.
#[must_use]
pub fn splash_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "Cove Splash Demo".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Launches the live interactive Skia desktop window backed by [`SplashDesktopBridge`].
pub fn run_splash_desktop() -> Result<(), DesktopHostError> {
    let bridge = SplashDesktopBridge::try_new().map_err(|st| {
        DesktopHostError::Surface(format!("register splash Direct-FFI ops: {st:?}"))
    })?;
    run_reactive_app_with_bridge(splash_window_options(), Arc::new(bridge), CoveSplashApp::new)
}
