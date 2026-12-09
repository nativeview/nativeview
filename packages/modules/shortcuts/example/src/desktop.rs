//! Desktop Skia window runner and deterministic headless CPU-Skia smoke verifier for the
//! `nativeview-shortcuts` showcase.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, EventBatchBuf, EventFlags, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
    DesktopWindowHost, ShellSkiaBackend, has_non_uniform_pixels, render_node_interior,
    render_reactive_headless_screenshot_with_bridge,
};
use nativeview_engine::Viewport;
use nativeview_shortcuts::{PlatformKeyStyle, Shortcuts, install_shortcuts_runtime};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::TextContent;
use nativeview_text_input_skia::TextInputSkiaSystem;
use nativeview_view::ReactiveSurface;
use nv_runtime::{Disposition, RuntimeBuilder};

use crate::app::{SHORTCUTS_SURFACE, ShowcaseApp};

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 756;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 660;
/// Canvas backdrop matching `app.rs`.
const BACKDROP: ColorRgba = ColorRgba::rgb(2, 6, 23);

/// Minimal [`DesktopHostBridge`] registering [`TextInputSkiaSystem`] on Skia desktop surfaces.
pub struct ShortcutsDesktopBridge {
    core: Arc<CoreHostServices>,
}

impl Default for ShortcutsDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl ShortcutsDesktopBridge {
    /// Creates a bridge backed by `CoreHostServices`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            core: CoreHostServices::new(),
        }
    }
}

impl DesktopHostBridge for ShortcutsDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }

    fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
        backend.register_table_system(TextInputSkiaSystem::new());
    }
}

fn window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Shortcuts Showcase".to_string(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Launches the interactive Skia desktop window.
pub fn run_window() -> Result<(), DesktopHostError> {
    let bridge = Arc::new(ShortcutsDesktopBridge::new());
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || ShowcaseApp::builder().build());
    DesktopWindowHost::new_runtime_app_with_bridge(app, window_options(), bridge)?.run()
}

fn text_of(surface: &ReactiveSurface, id: &str) -> Option<String> {
    let node = surface.store().find_by_test_id(id)?;
    surface
        .store()
        .try_row::<TextContent>(node)
        .map(|row| row.text().to_owned())
}

fn key_down_batch(key: &str, code: &str, flags: EventFlags) -> EventBatchBuf {
    let mut buf = EventBatchBuf::new();
    buf.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(1), key, code, flags, key_code: 0 });
    buf
}

fn count_diff_pixels(a: &[u8], b: &[u8]) -> usize {
    if a.len() != b.len() {
        return usize::MAX;
    }
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(pa, pb)| pa != pb)
        .count()
}

/// Runs deterministic headless CPU-Skia pixel verification plus `SurfaceRuntime` +
/// `ShortcutsRuntimeInterceptor` `preventDefault` and modal-barrier checks.
pub fn run_headless_smoke(screenshot: Option<&Path>) -> Result<(), String> {
    let bridge = Arc::new(ShortcutsDesktopBridge::new());

    if let Some(path) = screenshot {
        render_reactive_headless_screenshot_with_bridge(
            window_options(),
            path.to_path_buf(),
            Arc::clone(&bridge) as Arc<dyn DesktopHostBridge>,
            || ShowcaseApp::builder().platform(PlatformKeyStyle::Apple).build(),
        )
        .map_err(|err| format!("screenshot render failed: {err}"))?;
    }

    // 1. Verify CPU-Skia pixel output, `nv.shortcuts` table publication, and full keyboard
    //    navigation / modal barrier flow on `ReactiveSurface`.
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        ShowcaseApp::builder().platform(PlatformKeyStyle::Apple).build()
    });
    let mut backend = SkiaBackend::new();
    backend.register_table_system(TextInputSkiaSystem::new());
    let closed_frame = render_node_interior(
        &mut surface,
        &mut backend,
        FrameId(1),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        BACKDROP,
        SHORTCUTS_SURFACE,
        0,
    )?;
    if !has_non_uniform_pixels(&closed_frame.rgba) {
        return Err("shortcuts-surface rendered uniform pixels".to_string());
    }
    if surface.store().row_owners::<Shortcuts>().is_empty() {
        return Err("ShortcutProvider did not publish nv.shortcuts row".to_string());
    }

    // Bare `J` advances selection 0 -> 1.
    let j_batch = key_down_batch("j", "KeyJ", EventFlags::EMPTY);
    let _ = surface.dispatch_events(j_batch.as_validated());
    let _ = render_node_interior(
        &mut surface,
        &mut backend,
        FrameId(2),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        BACKDROP,
        SHORTCUTS_SURFACE,
        0,
    )?;
    let counts = text_of(&surface, "telemetry-counts").unwrap_or_default();
    if !counts.contains("Selected: 1") {
        return Err(format!("expected Selected: 1 after J, got '{counts}'"));
    }

    // `Meta+S` increments Saves.
    let save_batch = key_down_batch("s", "KeyS", EventFlags::MOD_META);
    let _ = surface.dispatch_events(save_batch.as_validated());
    let _ = render_node_interior(
        &mut surface,
        &mut backend,
        FrameId(3),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        BACKDROP,
        SHORTCUTS_SURFACE,
        0,
    )?;
    let counts = text_of(&surface, "telemetry-counts").unwrap_or_default();
    if !counts.contains("Saves: 1") {
        return Err(format!("expected Saves: 1 after Meta+S, got '{counts}'"));
    }

    // `Meta+K` opens modal barrier palette (and visibly changes Skia pixels!).
    let pal_batch = key_down_batch("k", "KeyK", EventFlags::MOD_META);
    let _ = surface.dispatch_events(pal_batch.as_validated());
    let open_frame = render_node_interior(
        &mut surface,
        &mut backend,
        FrameId(4),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        BACKDROP,
        SHORTCUTS_SURFACE,
        0,
    )?;
    let counts = text_of(&surface, "telemetry-counts").unwrap_or_default();
    if !counts.contains("Palette: OPEN") {
        return Err(format!("expected Palette: OPEN after Meta+K, got '{counts}'"));
    }
    if count_diff_pixels(&closed_frame.rgba, &open_frame.rgba) < 100 {
        return Err("opening Command Palette did not visibly update Skia pixels".to_string());
    }

    // Bare `J` must be blocked by priority-100 `ShortcutScope(blocks_lower_scopes: true)`.
    let j_blocked = key_down_batch("j", "KeyJ", EventFlags::EMPTY);
    let _ = surface.dispatch_events(j_blocked.as_validated());
    let _ = render_node_interior(
        &mut surface,
        &mut backend,
        FrameId(5),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        BACKDROP,
        SHORTCUTS_SURFACE,
        0,
    )?;
    let counts = text_of(&surface, "telemetry-counts").unwrap_or_default();
    if !counts.contains("Selected: 1") {
        return Err(format!(
            "modal barrier failed to block J: expected Selected: 1, got '{counts}'"
        ));
    }

    // `Escape` closes the palette cleanly.
    let esc_batch = key_down_batch("Escape", "Escape", EventFlags::EMPTY);
    let _ = surface.dispatch_events(esc_batch.as_validated());
    let _ = render_node_interior(
        &mut surface,
        &mut backend,
        FrameId(6),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        BACKDROP,
        SHORTCUTS_SURFACE,
        0,
    )?;
    let counts = text_of(&surface, "telemetry-counts").unwrap_or_default();
    if !counts.contains("Palette: CLOSED") {
        return Err(format!("expected Palette: CLOSED after Escape, got '{counts}'"));
    }

    // 2. Drive a real `SurfaceRuntime` + `install_shortcuts_runtime` to prove `ConsumedPreventDefault`.
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
        ShowcaseApp::builder().platform(PlatformKeyStyle::Apple).build()
    });
    let mut runtime = RuntimeBuilder::new()
        .viewport(Viewport {
            width: WINDOW_WIDTH as f32,
            height: WINDOW_HEIGHT as f32,
            scale_factor: 1.0,
        })
        .app(Box::new(app))
        .build();
    let _hook = install_shortcuts_runtime(&mut runtime, PlatformKeyStyle::Apple)
        .map_err(|e| format!("install_shortcuts_runtime failed: {e:?}"))?;
    let _ = runtime
        .tick(0.0)
        .map_err(|e| format!("initial runtime tick failed: {e:?}"))?;

    let meta_s = key_down_batch("s", "KeyS", EventFlags::MOD_META);
    let out_s = runtime
        .dispatch_events_with_outcome(meta_s.as_validated())
        .map_err(|e| format!("runtime dispatch Meta+S failed: {e:?}"))?;
    if out_s.disposition != Disposition::ConsumedPreventDefault {
        return Err(format!(
            "expected ConsumedPreventDefault for Meta+S, got {:?}",
            out_s.disposition
        ));
    }

    let j_in_text = key_down_batch("j", "KeyJ", EventFlags::IN_TEXT_INPUT);
    let out_j_text = runtime
        .dispatch_events_with_outcome(j_in_text.as_validated())
        .map_err(|e| format!("runtime dispatch J in text input failed: {e:?}"))?;
    if out_j_text.disposition == Disposition::ConsumedPreventDefault {
        return Err("bare J inside text input must NOT trigger preventDefault".to_string());
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_smoke_passes_skia_pixels_and_runtime_interceptor() {
        run_headless_smoke(None).expect("shortcuts headless smoke must pass");
    }
}
