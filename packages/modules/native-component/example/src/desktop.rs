//! Desktop Skia window runner, `NativeComponentSkiaSystem` factory painter for `RatingCard`,
//! and headless CPU-Skia smoke verifier.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{
    BinValueView, ColorRgba, EventBatchBuf, EventFlags, FrameId, SurfaceId, TimestampUs,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::{PluginCanvas, PluginTextStyle, SkiaBackend};
use nativeview_backend_skia_desktop::{
    has_non_uniform_pixels, press_test_id, render_node_interior,
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
    ShellSkiaBackend,
};
use nativeview_native_component::NATIVE_COMPONENT_PLACEHOLDER_FILL_RGBA;
use nativeview_native_component_skia::NativeComponentSkiaSystem;
use nativeview_store::Rgba;
use nativeview_tables::TestIdExt;
use nativeview_ui::{Appearance, Skin, TenantBrand, ThemeConfig};
use skia_safe::{Color, Paint, PaintStyle, RRect, Rect};

use crate::app::NativeComponentShowcaseApp;
use crate::rating_card::{self, RatingCardRateEvent};

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 780;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 780;

/// Decoded `RatingCard` props unpacked from the binary `NvBinValue` map handed to host factories.
#[derive(Debug, Clone, PartialEq)]
pub struct DecodedRatingCardProps {
    pub title: String,
    pub rating: i32,
    pub max_rating: i32,
    pub interactive: bool,
    pub variant: String,
    pub accent_rgba: u32,
    pub highlight_opacity: f64,
}

impl Default for DecodedRatingCardProps {
    fn default() -> Self {
        Self {
            title: "RatingCard".to_owned(),
            rating: 3,
            max_rating: 5,
            interactive: true,
            variant: "detailed".to_owned(),
            accent_rgba: ColorRgba::rgb(245, 158, 11).to_u32(),
            highlight_opacity: 1.0,
        }
    }
}

/// Decodes a `RatingCard` binary `NvBinValue` props map emitted by `rating_card::RatingCard`.
#[must_use]
pub fn decode_rating_card_props(props: &[u8]) -> DecodedRatingCardProps {
    let mut out = DecodedRatingCardProps::default();
    let Ok(view) = BinValueView::parse(props) else {
        return out;
    };
    if let Some(title) = view.map_get("title").and_then(|v| v.as_str()) {
        out.title = title.to_owned();
    }
    if let Some(rating) = view.map_get("rating").and_then(|v| v.as_i64()) {
        out.rating = rating.clamp(0, 20) as i32;
    }
    if let Some(max_rating) = view.map_get("maxRating").and_then(|v| v.as_i64()) {
        out.max_rating = max_rating.clamp(1, 20) as i32;
    }
    if let Some(interactive) = view.map_get("interactive").and_then(|v| v.as_bool()) {
        out.interactive = interactive;
    }
    if let Some(variant) = view.map_get("variant").and_then(|v| v.as_str()) {
        out.variant = variant.to_owned();
    }
    if let Some(accent) = view.map_get("accentColor").and_then(|v| v.as_i64()) {
        out.accent_rgba = accent as u32;
    }
    if let Some(opacity) = view.map_get("highlightOpacity").and_then(|v| v.as_f64())
        && opacity.is_finite()
    {
        out.highlight_opacity = opacity.clamp(0.15, 1.0);
    }
    out
}

fn skia_color(rgba: u32, opacity: f64) -> Color {
    let c = ColorRgba::from_u32(rgba);
    let alpha = ((f64::from(c.a) * opacity).round()).clamp(0.0, 255.0) as u8;
    Color::from_argb(alpha, c.r, c.g, c.b)
}

/// Skia painter registered for `rating_card::COMPONENT_NAME` (`"RatingCard"`).
///
/// Decodes the binary `NvBinValue` props map and paints a distinct native card: background panel,
/// accent header strip, interactive status dot, filled vs outline rating pills, and summary text.
pub fn paint_rating_card(props: &[u8], target: &PluginCanvas<'_>) -> bool {
    let (w, h) = (target.width(), target.height());
    if !w.is_finite() || !h.is_finite() || w <= 4.0 || h <= 4.0 {
        return false;
    }
    let decoded = decode_rating_card_props(props);
    let accent = skia_color(decoded.accent_rgba, decoded.highlight_opacity);
    let is_compact = decoded.variant == "compact";
    let canvas = target.canvas();

    // Card surface
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_style(PaintStyle::Fill);
    paint.set_color(if is_compact {
        Color::from_argb(255, 22, 30, 46)
    } else {
        Color::from_argb(255, 17, 24, 39)
    });
    let card_rect = Rect::from_wh(w, h);
    canvas.draw_rrect(RRect::new_rect_xy(card_rect, 10.0, 10.0), &paint);

    // Accent strip along the left edge (width differentiates detailed vs compact).
    let strip_w = if is_compact { 6.0 } else { 12.0 };
    paint.set_color(accent);
    canvas.draw_rrect(
        RRect::new_rect_xy(Rect::from_xywh(0.0, 0.0, strip_w, h), 10.0, 10.0),
        &paint,
    );

    // Border tinted with accent when interactive, muted slate when locked.
    paint
        .set_style(PaintStyle::Stroke)
        .set_stroke_width(if decoded.interactive { 1.5 } else { 1.0 })
        .set_color(if decoded.interactive {
            accent
        } else {
            Color::from_argb(255, 71, 85, 105)
        });
    canvas.draw_rrect(
        RRect::new_rect_xy(
            Rect::from_xywh(1.0, 1.0, (w - 2.0).max(0.0), (h - 2.0).max(0.0)),
            9.0,
            9.0,
        ),
        &paint,
    );

    // Title & metadata line
    let left_pad = strip_w + 14.0;
    let title_style = PluginTextStyle {
        color: Rgba::rgb(241, 245, 249),
        font_size: if is_compact { 13.0 } else { 15.0 },
        ..PluginTextStyle::default()
    };
    target.draw_text(
        &format!(
            "{}  [{}/{}]  ({})",
            decoded.title, decoded.rating, decoded.max_rating, decoded.variant
        ),
        left_pad,
        12.0,
        title_style,
    );

    // Rating pills bar: filled pills for 0..rating, outlined pills for rating..max_rating.
    let pill_y = if is_compact { 38.0 } else { 44.0 };
    let pill_h = if is_compact { 18.0 } else { 26.0 };
    let gap = 8.0;
    let avail_w = (w - left_pad - 20.0).max(20.0);
    let count = decoded.max_rating.max(1) as f32;
    let pill_w = ((avail_w - gap * (count - 1.0)) / count).clamp(12.0, 72.0);
    for idx in 0..decoded.max_rating {
        let px = left_pad + (idx as f32) * (pill_w + gap);
        let rect = Rect::from_xywh(px, pill_y, pill_w, pill_h);
        if idx < decoded.rating {
            paint.set_style(PaintStyle::Fill).set_color(accent);
            canvas.draw_rrect(RRect::new_rect_xy(rect, 5.0, 5.0), &paint);
        } else {
            paint
                .set_style(PaintStyle::Stroke)
                .set_stroke_width(1.5)
                .set_color(Color::from_argb(255, 100, 116, 139));
            canvas.draw_rrect(RRect::new_rect_xy(rect, 5.0, 5.0), &paint);
        }
    }

    // Interactive status badge
    let status_text = if decoded.interactive {
        "Skia Native Painter • Interactive"
    } else {
        "Skia Native Painter • Read-Only"
    };
    let sub_style = PluginTextStyle {
        color: Rgba::rgb(148, 163, 184),
        font_size: 11.0,
        ..PluginTextStyle::default()
    };
    target.draw_text(status_text, left_pad, pill_y + pill_h + 10.0, sub_style);
    true
}

/// Builds a [`NativeComponentSkiaSystem`] registering the `RatingCard` painter while leaving
/// `UNREGISTERED_COMPONENT_NAME` unregistered so the canonical placeholder renders.
#[must_use]
pub fn make_skia_native_component_system() -> NativeComponentSkiaSystem {
    NativeComponentSkiaSystem::new().with_painter(rating_card::COMPONENT_NAME, paint_rating_card)
}

/// [`DesktopHostBridge`] installing [`make_skia_native_component_system`] onto the Skia backend.
pub struct NativeComponentDesktopBridge {
    core: Arc<CoreHostServices>,
}

impl Default for NativeComponentDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeComponentDesktopBridge {
    /// Creates a new desktop bridge ready to configure `SkiaBackend`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            core: CoreHostServices::new(),
        }
    }
}

impl DesktopHostBridge for NativeComponentDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }

    fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
        nativeview_native_component_skia::register(
            backend.table_registry_mut(),
            make_skia_native_component_system(),
        );
    }
}

/// Summary produced by [`run_native_component_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeComponentSmokeReport {
    pub rendered_non_blank: bool,
    pub card_pixels_distinct: bool,
    pub placeholder_pixels_ok: bool,
    pub events_roundtrip_ok: bool,
}

/// Runs headless CPU-Skia verification of `NativeComponentShowcaseApp`:
/// 1. Confirms non-blank root paint with registered `RatingCard` Skia painter.
/// 2. Confirms cropped `RatingCard` pixels change when rating/accent/variant buttons are pressed.
/// 3. Confirms the unregistered component renders the canonical magenta placeholder fill.
/// 4. Dispatches binary `onRate` and unit `onReset` custom events back to `RatingCard` and checks
///    the updated Rust UI readouts.
pub fn run_native_component_smoke(
    screenshot_path: Option<&Path>,
) -> Result<NativeComponentSmokeReport, String> {
    let clear = ThemeConfig::new(Skin::Precision)
        .with_tenant(TenantBrand::DOCS)
        .resolve(Appearance::DARK)
        .surface
        .base;

    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, NativeComponentShowcaseApp::new);
    let mut skia = SkiaBackend::new();
    nativeview_native_component_skia::register(
        skia.table_registry_mut(),
        make_skia_native_component_system(),
    );

    let root_shot = render_node_interior(
        app.surface_mut(),
        &mut skia,
        FrameId(1),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "native-component-showcase-root",
        0,
    )?;
    if !has_non_uniform_pixels(&root_shot.rgba) {
        return Err("native-component showcase root rendered uniform/blank pixels".to_owned());
    }

    let initial_card = render_node_interior(
        app.surface_mut(),
        &mut skia,
        FrameId(2),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "rating-card-node",
        2,
    )?;
    if !has_non_uniform_pixels(&initial_card.rgba) {
        return Err("rating-card-node rendered uniform/blank pixels".to_owned());
    }

    // Verify unregistered component renders the canonical magenta placeholder fill.
    let placeholder_shot = render_node_interior(
        app.surface_mut(),
        &mut skia,
        FrameId(3),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "unregistered-component-node",
        2,
    )?;
    let fill = Rgba(NATIVE_COMPONENT_PLACEHOLDER_FILL_RGBA as u32);
    let placeholder_pixels_ok = has_non_uniform_pixels(&placeholder_shot.rgba)
        && placeholder_shot
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[0] > px[1].saturating_add(10) && px[2] > px[1].saturating_add(10))
        && fill.r() > fill.g();

    // Mutate props via reactive controls -> card pixels must change.
    press_test_id(app.surface_mut(), "btn-rating-inc")?;
    press_test_id(app.surface_mut(), "accent-emerald")?;
    press_test_id(app.surface_mut(), "btn-toggle-variant")?;
    let updated_card = render_node_interior(
        app.surface_mut(),
        &mut skia,
        FrameId(4),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "rating-card-node",
        2,
    )?;
    let card_pixels_distinct = updated_card.rgba != initial_card.rgba;

    // Dispatch typed `onRate` (NvBinValue payload) and `onReset` (unit) custom events back to Rust.
    let rating_node = app
        .surface()
        .store()
        .find_by_test_id("rating-card-node")
        .ok_or_else(|| "missing rating-card-node".to_owned())?;
    let rate_payload = RatingCardRateEvent {
        rating: 5,
        previous_rating: 4,
        source: "skia-smoke".to_owned(),
    }
    .to_bin_bytes()
    .map_err(|err| format!("encode RatingCardRateEvent: {err:?}"))?;

    let mut rate_batch = EventBatchBuf::new();
    rate_batch.push_custom_with_flags(
        SurfaceId::ROOT,
        rating_node,
        TimestampUs(10),
        "onRate",
        &rate_payload,
        EventFlags::NO_BUBBLE,
    );
    app.surface_mut().dispatch_events(rate_batch.as_validated());
    let _ = render_node_interior(
        app.surface_mut(),
        &mut skia,
        FrameId(5),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "inspector-card",
        2,
    )?;
    let after_rate = app
        .surface()
        .store()
        .text_by_test_id("events-readout")
        .ok_or_else(|| "missing test_id events-readout".to_owned())?
        .to_owned();

    let mut reset_batch = EventBatchBuf::new();
    reset_batch.push_custom_with_flags(
        SurfaceId::ROOT,
        rating_node,
        TimestampUs(20),
        "onReset",
        &[],
        EventFlags::NO_BUBBLE,
    );
    app.surface_mut()
        .dispatch_events(reset_batch.as_validated());
    let _ = render_node_interior(
        app.surface_mut(),
        &mut skia,
        FrameId(6),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "inspector-card",
        2,
    )?;
    let after_reset = app
        .surface()
        .store()
        .text_by_test_id("events-readout")
        .ok_or_else(|| "missing test_id events-readout".to_owned())?
        .to_owned();
    let props_after_reset = app
        .surface()
        .store()
        .text_by_test_id("props-readout")
        .ok_or_else(|| "missing test_id props-readout".to_owned())?
        .to_owned();

    let events_roundtrip_ok = after_rate.contains("onRate=1")
        && after_rate.contains("source=skia-smoke")
        && after_reset.contains("onReset=1")
        && props_after_reset.contains("rating=0/5");

    if !card_pixels_distinct || !placeholder_pixels_ok || !events_roundtrip_ok {
        return Err(format!(
            "native-component smoke invariant failed: card_diff={card_pixels_distinct} placeholder_ok={placeholder_pixels_ok} events_ok={events_roundtrip_ok}"
        ));
    }

    if let Some(path) = screenshot_path {
        render_reactive_headless_screenshot_with_bridge(
            native_component_window_options(),
            path.to_path_buf(),
            Arc::new(NativeComponentDesktopBridge::new()),
            NativeComponentShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(NativeComponentSmokeReport {
        rendered_non_blank: true,
        card_pixels_distinct,
        placeholder_pixels_ok,
        events_roundtrip_ok,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive desktop showcase window.
#[must_use]
pub fn native_component_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Native Component (RN Import)".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Launches the live interactive Skia desktop window with `RatingCard` registered.
pub fn run_native_component_desktop() -> Result<(), DesktopHostError> {
    run_reactive_app_with_bridge(
        native_component_window_options(),
        Arc::new(NativeComponentDesktopBridge::new()),
        NativeComponentShowcaseApp::new,
    )
}
