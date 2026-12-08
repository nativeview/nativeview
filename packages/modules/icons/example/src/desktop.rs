//! Desktop Skia window runner and deterministic headless CPU-Skia smoke verifier for the
//! `nativeview-icons` showcase.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
    HeadlessRgbaFrame, ShellSkiaBackend, render_node_interior,
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
};
pub use nativeview_backend_skia_desktop::{has_non_uniform_pixels, press_test_id};
use nativeview_svg_skia::SvgSkiaSystem;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::TextContent;
use nativeview_text_input::TextInputEventBufExt;
use nativeview_text_input_skia::TextInputSkiaSystem;
use nativeview_view::ReactiveSurface;

use crate::app::{ICON_WELL_BG, ShowcaseApp};
use crate::state::{CATALOG, ShowcasePack, ShowcaseSize, ShowcaseSwatch};

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 760;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 540;

/// Cropped straight RGBA8 pixel buffer for one laid-out `<Icon>` node interior.
pub type IconFrame = HeadlessRgbaFrame;

/// [`DesktopHostBridge`] registering both [`SvgSkiaSystem`] and [`TextInputSkiaSystem`].
pub struct IconsDesktopBridge {
    core: Arc<CoreHostServices>,
}

impl Default for IconsDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl IconsDesktopBridge {
    /// Creates a bridge wired with `CoreHostServices`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            core: CoreHostServices::new(),
        }
    }
}

impl DesktopHostBridge for IconsDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }

    fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
        backend.register_table_system(SvgSkiaSystem);
        backend.register_table_system(TextInputSkiaSystem::new());
    }
}

/// Summary produced by [`run_headless_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmokeReport {
    pub icons_verified: usize,
    pub pack_bytes: usize,
    pub rtl_mirrored: bool,
    pub search_invariant: bool,
    pub suggest_verified: bool,
}

/// Renders `surface` and crops straight RGBA8 output strictly to `test_id`'s laid-out interior.
pub fn render_icon_interior(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    frame_id: FrameId,
    test_id: &str,
) -> Result<IconFrame, String> {
    render_node_interior(
        surface,
        backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        ICON_WELL_BG,
        test_id,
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

/// Executes a headless CPU-Skia verification pass validating:
/// 1. Non-vacuous check: icons are blank without `SvgSkiaSystem`.
/// 2. All 8 icons in the `NVIP` v1 pack render non-uniform pixels.
/// 3. Switching `LTR` ↔ `RTL` flips directional `arrow-right` pixels & ink balance while leaving
///    non-directional `search` pixels byte-for-byte identical.
/// 4. Switching color swatch (`Amber`) updates rendered icon pixels and switching size (`36px`)
///    updates rendered dimensions.
/// 5. Typing `"serch"` triggers `IconPack::suggest` surfacing `"search"`.
pub fn run_headless_smoke(screenshot_path: Option<&Path>) -> Result<SmokeReport, String> {
    let pack = ShowcasePack::build()?;

    // 1. Non-vacuous check: without SvgSkiaSystem, cropped icon interior must be uniform/blank.
    {
        let mut bare_surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
        let mut bare_backend = SkiaBackend::new();
        bare_backend.register_table_system(TextInputSkiaSystem::new());
        let blank = render_icon_interior(
            &mut bare_surface,
            &mut bare_backend,
            FrameId(1),
            "icon-svg-arrow-right",
        )?;
        if has_non_uniform_pixels(&blank.rgba) {
            return Err("cropped icon interior was non-blank without SvgSkiaSystem".to_owned());
        }
    }

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(SvgSkiaSystem);
    backend.register_table_system(TextInputSkiaSystem::new());

    let mut frame_n = 1u64;
    let mut next_frame = || {
        let f = FrameId(frame_n);
        frame_n += 1;
        f
    };

    // 2. Verify all 8 icons render non-uniform pixels in LTR.
    let mut arrow_ltr: Option<IconFrame> = None;
    let mut search_ltr: Option<IconFrame> = None;
    for item in CATALOG {
        let frame = render_icon_interior(&mut surface, &mut backend, next_frame(), item.svg_test_id)?;
        if !has_non_uniform_pixels(&frame.rgba) {
            return Err(format!("icon `{}` rendered uniform/blank pixels", item.name));
        }
        if item.name == "arrow-right" {
            arrow_ltr = Some(frame);
        } else if item.name == "search" {
            search_ltr = Some(frame);
        }
    }
    let arrow_ltr = arrow_ltr.ok_or_else(|| "missing arrow-right LTR frame".to_owned())?;
    let search_ltr = search_ltr.ok_or_else(|| "missing search LTR frame".to_owned())?;

    // Arrow-right points right in LTR, so its arrowhead puts more ink on the right half.
    let (ltr_left, ltr_right) = arrow_ltr.horizontal_ink_balance();
    if ltr_right <= ltr_left {
        return Err(format!(
            "expected right-heavy LTR ink balance on arrow-right, got left={ltr_left} right={ltr_right}"
        ));
    }

    // 3. Switch to RTL: directional `arrow-right` MUST flip to left-heavy, while non-directional
    //    `search` MUST stay byte-for-byte invariant.
    press_test_id(&mut surface, "dir-btn-rtl")?;
    let arrow_rtl = render_icon_interior(
        &mut surface,
        &mut backend,
        next_frame(),
        "icon-svg-arrow-right",
    )?;
    let search_rtl =
        render_icon_interior(&mut surface, &mut backend, next_frame(), "icon-svg-search")?;

    let (rtl_left, rtl_right) = arrow_rtl.horizontal_ink_balance();
    if rtl_left <= rtl_right || arrow_rtl.rgba == arrow_ltr.rgba {
        return Err(format!(
            "expected left-heavy mirrored RTL ink balance on arrow-right, got left={rtl_left} right={rtl_right}"
        ));
    }
    if search_rtl.rgba != search_ltr.rgba {
        return Err(
            "non-directional `search` icon changed pixels between LTR and RTL".to_owned(),
        );
    }

    // 4. Switch swatch to Amber and verify rendered pixels update.
    press_test_id(&mut surface, ShowcaseSwatch::Amber.test_id())?;
    let arrow_amber = render_icon_interior(
        &mut surface,
        &mut backend,
        next_frame(),
        "icon-svg-arrow-right",
    )?;
    if arrow_amber.rgba == arrow_rtl.rgba {
        return Err("switching color swatch to Amber did not change icon pixels".to_owned());
    }

    // 5. Switch size preset to 36px and verify rendered icon dimensions scale up.
    press_test_id(&mut surface, ShowcaseSize::Px36.test_id())?;
    let arrow_36 = render_icon_interior(
        &mut surface,
        &mut backend,
        next_frame(),
        "icon-svg-arrow-right",
    )?;
    if arrow_36.width != 36 || arrow_36.height != 36 {
        return Err(format!(
            "expected 36x36 cropped frame after Px36 toggle, got {}x{}",
            arrow_36.width, arrow_36.height
        ));
    }

    // 6. Dispatch a typo `"serch"` into the search TextInput and verify fuzzy suggestions surface.
    let input_id = surface
        .store()
        .find_by_test_id("icon-search-input")
        .ok_or_else(|| "missing icon-search-input".to_owned())?;
    let mut batch = EventBatchBuf::new();
    batch.push_text_change(SurfaceId::ROOT, input_id, TimestampUs(100_000), "serch");
    if !surface.dispatch_events(batch.as_validated()) {
        return Err("TextInput change event for `serch` was not handled".to_owned());
    }
    let _ = render_node_interior(
        &mut surface,
        &mut backend,
        next_frame(),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        ICON_WELL_BG,
        "telemetry-strip",
        0,
    )?;
    let resolved_txt = text_of(&surface, "telemetry-resolved")?;
    let suggest_txt = text_of(&surface, "telemetry-suggestions")?;
    if !resolved_txt.contains("0 / 8") {
        return Err(format!(
            "expected `0 / 8` resolved matches for `serch`, got `{resolved_txt}`"
        ));
    }
    if !suggest_txt.contains("search") {
        return Err(format!(
            "expected `search` suggestion for `serch`, got `{suggest_txt}`"
        ));
    }

    // 7. Optional full-window PNG screenshot for visual inspection.
    if let Some(path) = screenshot_path {
        render_reactive_headless_screenshot_with_bridge(
            default_window_options(),
            path.to_path_buf(),
            Arc::new(IconsDesktopBridge::new()),
            ShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(SmokeReport {
        icons_verified: CATALOG.len(),
        pack_bytes: pack.byte_len(),
        rtl_mirrored: true,
        search_invariant: true,
        suggest_verified: true,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive desktop showcase window.
#[must_use]
pub fn default_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Icons Showcase".to_owned(),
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
        Arc::new(IconsDesktopBridge::new()),
        ShowcaseApp::new,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_smoke_verifies_pixels_rtl_invariance_and_fuzzy_suggestions() {
        let report = run_headless_smoke(None).expect("headless smoke");
        assert_eq!(report.icons_verified, 8);
        assert!(report.pack_bytes > 256);
        assert!(report.rtl_mirrored);
        assert!(report.search_invariant);
        assert!(report.suggest_verified);
    }
}
