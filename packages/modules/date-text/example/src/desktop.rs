//! Desktop Skia window runner and deterministic headless CPU-Skia smoke verifier for the
//! `DateText` showcase.

use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
    DesktopWindowHost, HeadlessRgbaFrame, ShellSkiaBackend, render_node_interior,
    render_reactive_headless_screenshot_with_bridge,
};
pub use nativeview_backend_skia_desktop::{has_non_uniform_pixels, press_test_id};
use nativeview_date_text::{DateTextMode, DateTextTickHook};
use nativeview_date_text_skia::DateTextSkiaSystem;
use nativeview_engine::TickPriority;
use nativeview_view::ReactiveSurface;

use crate::app::ShowcaseApp;
use crate::state::{ALL_MODES, EpochPreset, REFERENCE_EPOCH_S, TimestampPreset, mode_test_id};

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 768;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 456;

/// Cropped straight RGBA8 pixel buffer for the laid-out `showcase-date-text` node interior.
pub type DateTextFrame = HeadlessRgbaFrame;

/// Minimal [`DesktopHostBridge`] registering [`DateTextSkiaSystem`] on every Skia desktop surface.
pub struct DateTextDesktopBridge {
    core: Arc<CoreHostServices>,
    pinned_epoch_s: Option<i64>,
}

impl Default for DateTextDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl DateTextDesktopBridge {
    /// Creates a bridge reading the live system wall clock.
    #[must_use]
    pub fn new() -> Self {
        Self {
            core: CoreHostServices::new(),
            pinned_epoch_s: None,
        }
    }

    /// Creates a bridge pinned to `epoch_s` for deterministic headless rendering.
    #[must_use]
    pub fn with_fixed_now(epoch_s: i64) -> Self {
        Self {
            core: CoreHostServices::new(),
            pinned_epoch_s: Some(epoch_s),
        }
    }
}

impl DesktopHostBridge for DateTextDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }

    fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
        let system = match self.pinned_epoch_s {
            Some(ts) => DateTextSkiaSystem::with_fixed_now(ts),
            None => DateTextSkiaSystem::new(),
        };
        backend.register_table_system(system);
    }
}

/// Summary produced by [`run_headless_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmokeReport {
    pub modes_verified: usize,
    pub distinct_mode_frames: usize,
    pub presets_verified: usize,
    pub nudge_verified: bool,
    pub epoch_switched: bool,
}

/// Renders `surface` and crops the RGBA8 output strictly to `showcase-date-text`'s laid-out interior.
pub fn render_date_text_interior(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    frame_id: FrameId,
    width: u32,
    height: u32,
) -> Result<DateTextFrame, String> {
    render_node_interior(
        surface,
        backend,
        frame_id,
        width,
        height,
        ColorRgba::rgb(15, 23, 42),
        "showcase-date-text",
        0,
    )
}

/// Executes a deterministic headless CPU-Skia verification pass cycling through all 6
/// [`DateTextMode`] variants, timestamp presets, target nudges, and UTC reference epochs.
pub fn run_headless_smoke(screenshot_path: Option<&Path>) -> Result<SmokeReport, String> {
    // 1. Non-vacuity check: without `DateTextSkiaSystem`, cropped `showcase-date-text` is blank.
    {
        let mut bare_surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
        let mut bare_backend = SkiaBackend::new();
        let blank = render_date_text_interior(
            &mut bare_surface,
            &mut bare_backend,
            FrameId(1),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )?;
        if has_non_uniform_pixels(&blank.rgba) {
            return Err(
                "cropped date-text interior was non-blank without DateTextSkiaSystem".to_owned(),
            );
        }
    }

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(DateTextSkiaSystem::with_fixed_now(REFERENCE_EPOCH_S));

    let mut frame_id = FrameId(1);
    let initial = render_date_text_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    if !has_non_uniform_pixels(&initial.rgba) {
        return Err("initial DateText interior rendered blank pixels".to_owned());
    }

    // Verify target nudge (`+60s`: `2:30` -> `3:30`) updates glyph pixels and `Reset` restores them.
    press_test_id(&mut surface, "nudge-plus-btn")?;
    frame_id = frame_id.next();
    let nudged = render_date_text_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    if !has_non_uniform_pixels(&nudged.rgba) {
        return Err("nudged DateText interior rendered blank pixels".to_owned());
    }
    if nudged.rgba == initial.rgba {
        return Err("pressing nudge-plus-btn did not change DateText pixels".to_owned());
    }
    press_test_id(&mut surface, "reset-nudge-btn")?;
    frame_id = frame_id.next();
    let reset = render_date_text_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    if reset.rgba != initial.rgba {
        return Err("pressing reset-nudge-btn did not restore initial DateText pixels".to_owned());
    }

    // Switch to `RecentPast` (-45m) where every one of the 6 `DateTextMode` variants produces a
    // distinct formatted string ("45:00", "0:00", "45m", "-45m", "13:20", "2024-02-29").
    press_test_id(&mut surface, TimestampPreset::RecentPast.test_id())?;
    let mut mode_frames: Vec<DateTextFrame> = Vec::with_capacity(ALL_MODES.len());
    for mode in ALL_MODES {
        press_test_id(&mut surface, mode_test_id(mode))?;
        frame_id = frame_id.next();
        let frame = render_date_text_interior(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )?;
        if !has_non_uniform_pixels(&frame.rgba) {
            return Err(format!(
                "mode `{}` rendered blank pixels on RecentPast",
                mode.as_str()
            ));
        }
        mode_frames.push(frame);
    }

    let mut distinct_mode_frames = 0usize;
    for (idx, frame) in mode_frames.iter().enumerate() {
        if !mode_frames[..idx].iter().any(|prev| prev.rgba == frame.rgba) {
            distinct_mode_frames += 1;
        }
    }
    if distinct_mode_frames != ALL_MODES.len() {
        return Err(format!(
            "expected {} distinct rendered mode frames, got {distinct_mode_frames}",
            ALL_MODES.len()
        ));
    }

    // Verify all 5 timestamp presets render non-blank pixels in Timer mode.
    press_test_id(&mut surface, mode_test_id(DateTextMode::Timer))?;
    let mut presets_verified = 0usize;
    for preset in TimestampPreset::ALL {
        press_test_id(&mut surface, preset.test_id())?;
        frame_id = frame_id.next();
        let frame = render_date_text_interior(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )?;
        if !has_non_uniform_pixels(&frame.rgba) {
            return Err(format!(
                "preset `{}` rendered blank pixels",
                preset.label()
            ));
        }
        presets_verified += 1;
    }

    // Verify switching UTC reference epoch changes `Date` mode pixels (`2024-02-29` -> `2030-06-21`).
    press_test_id(&mut surface, TimestampPreset::SoonFuture.test_id())?;
    press_test_id(&mut surface, mode_test_id(DateTextMode::Date))?;
    frame_id = frame_id.next();
    let date_2024 = render_date_text_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    press_test_id(&mut surface, EpochPreset::Solstice2030.test_id())?;
    frame_id = frame_id.next();
    let date_2030 = render_date_text_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    if date_2024.rgba == date_2030.rgba {
        return Err("switching reference epoch did not change Date mode pixels".to_owned());
    }

    if let Some(path) = screenshot_path {
        render_reactive_headless_screenshot_with_bridge(
            default_window_options(),
            path.to_path_buf(),
            Arc::new(DateTextDesktopBridge::with_fixed_now(REFERENCE_EPOCH_S)),
            ShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(SmokeReport {
        modes_verified: ALL_MODES.len(),
        distinct_mode_frames,
        presets_verified,
        nudge_verified: true,
        epoch_switched: true,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive desktop showcase window.
#[must_use]
pub fn default_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView DateText Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Launches the live interactive Skia desktop window anchored to the current system wall clock
/// and driven by [`DateTextTickHook`] at [`TickPriority::TIMER`].
pub fn run_desktop_window() -> Result<(), DesktopHostError> {
    nativeview_backend_skia::CosmicTextEngine::prewarm_shared();
    let now_s = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(REFERENCE_EPOCH_S, |dur| dur.as_secs() as i64);
    let options = default_window_options();
    let mut host = DesktopWindowHost::new_runtime_app_with_bridge(
        ReactiveRuntimeApp::from_view(options.surface_id, move || {
            ShowcaseApp::new().initial_anchor_s(now_s)
        }),
        options,
        Arc::new(DateTextDesktopBridge::new()),
    )?;
    let _ = host
        .session_mut()?
        .add_tick_hook_with_priority(TickPriority::TIMER, Box::new(DateTextTickHook::new()));
    host.run()
}
