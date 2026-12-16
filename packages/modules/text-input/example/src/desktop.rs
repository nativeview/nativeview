//! Desktop Skia window runner and deterministic headless CPU-Skia smoke verifier for the
//! `TextInput` showcase.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
    DesktopWindowHost, HeadlessRgbaFrame, ShellSkiaBackend, render_node_interior,
    render_reactive_headless_screenshot_with_bridge,
};
pub use nativeview_backend_skia_desktop::{has_non_uniform_pixels, press_test_id};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::TextContent;
use nativeview_text_input::{
    TextInput as TextInputTable, TextInputEventBufExt, effective_multiline, is_password_input,
};
use nativeview_text_input_skia::TextInputSkiaSystem;
use nativeview_view::ReactiveSurface;

use crate::app::{INPUT_SURFACE, ShowcaseApp};
use crate::state::FieldPreset;

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 768;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 460;

/// Cropped straight RGBA8 pixel buffer for the laid-out `showcase-input` node interior.
pub type InputFrame = HeadlessRgbaFrame;

/// Minimal [`DesktopHostBridge`] registering [`TextInputSkiaSystem`] on every Skia desktop surface.
pub struct TextInputDesktopBridge {
    core: Arc<CoreHostServices>,
}

impl Default for TextInputDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl TextInputDesktopBridge {
    /// Creates a bridge wired with `CoreHostServices`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            core: CoreHostServices::new(),
        }
    }
}

impl DesktopHostBridge for TextInputDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }

    fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
        backend.register_table_system(TextInputSkiaSystem::new());
    }
}

/// Summary produced by [`run_headless_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmokeReport {
    pub presets_verified: usize,
    pub secure_mask_diff_pixels: usize,
    pub spans_diff_pixels: usize,
    pub events_verified: bool,
}

fn count_diff_pixels(a: &[u8], b: &[u8]) -> usize {
    if a.len() != b.len() {
        return 0;
    }
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(pa, pb)| pa != pb)
        .count()
}

/// Renders `surface` and crops the RGBA8 output strictly to `showcase-input`'s laid-out interior.
pub fn render_input_interior(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    frame_id: FrameId,
    width: u32,
    height: u32,
) -> Result<InputFrame, String> {
    render_node_interior(
        surface,
        backend,
        frame_id,
        width,
        height,
        INPUT_SURFACE,
        "showcase-input",
        0,
    )
}

fn text_of(surface: &ReactiveSurface, test_id: &str) -> Result<String, String> {
    let id = surface
        .store()
        .find_by_test_id(test_id)
        .ok_or_else(|| format!("missing test_id '{test_id}'"))?;
    let row = surface
        .store()
        .try_row::<TextContent>(id)
        .ok_or_else(|| format!("missing TextContent for '{test_id}'"))?;
    Ok(row.text().to_owned())
}

/// Default [`DesktopPreviewOptions`] for the interactive desktop showcase window.
#[must_use]
pub fn default_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView TextInput Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Runs deterministic CPU-Skia pixel, invariant, and event verification across presets, password
/// masking, styled spans, and `Change`/`Submit` events.
pub fn run_headless_smoke(screenshot: Option<&Path>) -> Result<SmokeReport, String> {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(TextInputSkiaSystem::new());

    let mut frame_n = 1u64;
    let mut next_frame = || {
        let f = FrameId(frame_n);
        frame_n += 1;
        f
    };

    // Initial mount frame so buttons and input are mounted in `NodeStore`.
    let _ = render_input_interior(
        &mut surface,
        &mut backend,
        next_frame(),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;

    // 1. All 5 presets render non-blank, and single-line presets are pairwise distinct.
    let mut preset_frames = Vec::with_capacity(FieldPreset::ALL.len());
    for preset in FieldPreset::ALL {
        press_test_id(&mut surface, preset.test_id())?;
        let img = render_input_interior(
            &mut surface,
            &mut backend,
            next_frame(),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )?;
        if !has_non_uniform_pixels(&img.rgba) {
            return Err(format!("blank Skia output for preset {preset:?}"));
        }
        // Verify canonical Password rule on the Password preset (`secure && multiline` -> single-line).
        if preset == FieldPreset::Password {
            let input_id = surface
                .store()
                .find_by_test_id("showcase-input")
                .ok_or_else(|| "missing showcase-input".to_owned())?;
            let row = surface
                .store()
                .try_row::<TextInputTable>(input_id)
                .ok_or_else(|| "missing TextInput row".to_owned())?;
            if !is_password_input(row) || effective_multiline(row) {
                return Err(
                    "Password preset must be masked and force effective_multiline == false"
                        .to_owned(),
                );
            }
        }
        preset_frames.push((preset, img));
    }

    // Compare same-dimension presets (`PlainText` vs `Email` vs `Password` vs `StyledSpans`).
    let single_line: Vec<&(FieldPreset, InputFrame)> = preset_frames
        .iter()
        .filter(|(p, _)| *p != FieldPreset::Multiline)
        .collect();
    for i in 0..single_line.len() {
        for j in (i + 1)..single_line.len() {
            let diff = count_diff_pixels(&single_line[i].1.rgba, &single_line[j].1.rgba);
            if diff < 32 {
                return Err(format!(
                    "presets {:?} and {:?} rendered too similarly (diff={diff})",
                    single_line[i].0, single_line[j].0
                ));
            }
        }
    }

    // 2. Password masking pixel verification: toggling Secure on PlainText replaces plain glyphs
    //    with password bullets.
    press_test_id(&mut surface, FieldPreset::PlainText.test_id())?;
    let plain_img = render_input_interior(
        &mut surface,
        &mut backend,
        next_frame(),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    press_test_id(&mut surface, "toggle-secure")?;
    let masked_img = render_input_interior(
        &mut surface,
        &mut backend,
        next_frame(),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    let secure_mask_diff_pixels = count_diff_pixels(&plain_img.rgba, &masked_img.rgba);
    if secure_mask_diff_pixels < 32 {
        return Err(format!(
            "Secure masking produced insufficient pixel diff ({secure_mask_diff_pixels})"
        ));
    }

    // 3. StyledSpans verification: toggling Spans off vs on produces distinct styled glyph pixels.
    press_test_id(&mut surface, FieldPreset::StyledSpans.test_id())?;
    let spans_on = render_input_interior(
        &mut surface,
        &mut backend,
        next_frame(),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    press_test_id(&mut surface, "toggle-spans")?;
    let spans_off = render_input_interior(
        &mut surface,
        &mut backend,
        next_frame(),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    let spans_diff_pixels = count_diff_pixels(&spans_on.rgba, &spans_off.rgba);
    if spans_diff_pixels < 48 {
        return Err(format!(
            "TextInputSpans on vs off produced insufficient pixel diff ({spans_diff_pixels})"
        ));
    }
    press_test_id(&mut surface, "toggle-spans")?;

    // 4. TextInputEvent::Change and Submit round-trip verification.
    let input_id = surface
        .store()
        .find_by_test_id("showcase-input")
        .ok_or_else(|| "missing showcase-input".to_owned())?;
    let mut batch = EventBatchBuf::new();
    batch.push_text_change(
        SurfaceId::ROOT,
        input_id,
        TimestampUs(320_000),
        "deploy nv.text_input @urgent old_api!",
    );
    batch.push_submit(
        SurfaceId::ROOT,
        input_id,
        TimestampUs(320_001),
        "deploy nv.text_input @urgent old_api!",
    );
    if !surface.dispatch_events(batch.as_validated()) {
        return Err("TextInput Change/Submit batch was not handled".to_owned());
    }
    let _ = render_input_interior(
        &mut surface,
        &mut backend,
        next_frame(),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )?;
    let counts = text_of(&surface, "telemetry-counts")?;
    let submit_txt = text_of(&surface, "telemetry-submit")?;
    if !counts.contains("Changes: 1") || !counts.contains("Submits: 1") {
        return Err(format!("unexpected telemetry-counts: '{counts}'"));
    }
    if !submit_txt.contains("deploy nv.text_input @urgent old_api!") {
        return Err(format!("unexpected telemetry-submit: '{submit_txt}'"));
    }

    // 5. Optional full-window PNG screenshot for visual inspection.
    if let Some(path) = screenshot {
        render_reactive_headless_screenshot_with_bridge(
            default_window_options(),
            path.to_path_buf(),
            Arc::new(TextInputDesktopBridge::new()),
            ShowcaseApp::new,
        )
        .map_err(|e| format!("failed to write screenshot {}: {e}", path.display()))?;
    }

    Ok(SmokeReport {
        presets_verified: FieldPreset::ALL.len(),
        secure_mask_diff_pixels,
        spans_diff_pixels,
        events_verified: true,
    })
}

/// Opens an interactive native desktop window running [`ShowcaseApp`] with [`TextInputSkiaSystem`].
pub fn run_window() -> Result<(), DesktopHostError> {
    nativeview_backend_skia::CosmicTextEngine::prewarm_shared();
    let options = default_window_options();
    let host = DesktopWindowHost::new_runtime_app_with_bridge(
        ReactiveRuntimeApp::from_view(options.surface_id, ShowcaseApp::new),
        options,
        Arc::new(TextInputDesktopBridge::new()),
    )?;
    host.run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_skia_smoke_verifies_presets_masking_spans_and_events() {
        let report = run_headless_smoke(None).expect("text-input Skia smoke must succeed");
        assert_eq!(report.presets_verified, FieldPreset::ALL.len());
        assert!(report.secure_mask_diff_pixels >= 32);
        assert!(report.spans_diff_pixels >= 48);
        assert!(report.events_verified);
    }
}
