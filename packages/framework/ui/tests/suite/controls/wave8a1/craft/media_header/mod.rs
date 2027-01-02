//! `MediaHeader`: unsmothered dominant-color gradient wash, WCAG AA contrast across light/dark/HC,
//! zero-shift forced-colors 2 px border/ring fallback, zero-copy `Arc<[u8]>` pixels, automatic
//! extraction from `ImageSrc::EncodedBytes`, RTL gradient/layout mirroring, reactive
//! `Image::inset_ring`, and `CountingAlloc == 0` steady-state + memo caching proofs.

mod edge_cases;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_image::{Image as ImageTable, encode_rgba_png};
use nativeview_interop::traits::{HighContrast, Locale, SizeClass};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::LayoutDirection;
use nativeview_tables::paint::BackgroundFill;
use nativeview_tables::tables::{
    Accessibility, AriaRole, BackgroundFillRes, BlendMode, BoxBorders, BoxShadows,
    CornerRadiusMode, Direction, Layout, Visual,
};
use nativeview_test_support::measure_allocs;
use nativeview_ui::prelude::*;
use nativeview_ui::resolve_media_header_gradient_angle;
use nativeview_ui::theme::wcag_contrast;
use nativeview_view::{AnyView, Node, Prop};

use crate::common::{TextScope, UiHarness, subtree_text};

pub(super) fn composite_blend(fg: ColorRgba, bg: ColorRgba, mode: BlendMode) -> ColorRgba {
    let a = f32::from(fg.a) / 255.0;
    let ch = |s: u8, d: u8| -> u8 {
        let (s, d) = (f32::from(s) / 255.0, f32::from(d) / 255.0);
        let out = match mode {
            BlendMode::PlusLighter => (d + s * a).clamp(0.0, 1.0),
            BlendMode::Multiply => (d * (1.0 - a) + a * (d * s)).clamp(0.0, 1.0),
            _ => (d * (1.0 - a) + s * a).clamp(0.0, 1.0),
        };
        (out * 255.0).round() as u8
    };
    ColorRgba::rgb(ch(fg.r, bg.r), ch(fg.g, bg.g), ch(fg.b, bg.b))
}

pub(super) fn rgb_l1_dist(a: (u8, u8, u8), b: ColorRgba) -> i32 {
    (i32::from(a.0) - i32::from(b.r)).abs()
        + (i32::from(a.1) - i32::from(b.g)).abs()
        + (i32::from(a.2) - i32::from(b.b)).abs()
}

pub(super) fn chroma_spread(rgb: (u8, u8, u8)) -> u8 {
    rgb.0.max(rgb.1).max(rgb.2) - rgb.0.min(rgb.1).min(rgb.2)
}

pub(super) fn find_slot(
    h: &UiHarness,
    root: nativeview_abi::NodeId,
    slot: &str,
) -> Option<nativeview_abi::NodeId> {
    let store = h.surface.store();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if h.raw_str(id, "data-slot") == Some(slot) {
            return Some(id);
        }
        stack.extend_from_slice(store.children(id));
    }
    None
}

pub(super) fn find_image_leaf(
    h: &UiHarness,
    root: nativeview_abi::NodeId,
) -> Option<nativeview_abi::NodeId> {
    let store = h.surface.store();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if store.try_row::<ImageTable>(id).is_some() {
            return Some(id);
        }
        stack.extend_from_slice(store.children(id));
    }
    None
}

pub(super) fn skia_commit_and_raster(
    h: &UiHarness,
    width: u32,
    height: u32,
) -> (SkiaBackend, PixelBuffer) {
    let mut skia = SkiaBackend::new();
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: width as f32, height: height as f32, scale_factor: 1.0 },
    );
    skia.commit(h.surface.store(), h.surface.last_changes()).expect("skia commit");
    let mut pixels = PixelBuffer::new(width, height);
    skia.rasterize(&mut pixels, ColorRgba::BLACK);
    (skia, pixels)
}

pub(super) fn maybe_save_skia_shot(pixels: &PixelBuffer, name: &str) {
    if let Ok(dir) = std::env::var("NV_MEDIA_HEADER_SKIA_DIR") {
        let png = encode_rgba_png(pixels.width(), pixels.height(), &pixels.to_rgba8()).expect("png");
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(std::path::Path::new(&dir).join(format!("{name}.png")), png).expect("write");
    }
}

pub(super) fn read_gradient(
    h: &UiHarness,
    node: nativeview_abi::NodeId,
) -> Option<BackgroundFill> {
    let store = h.surface.store();
    let vis = store.try_row::<Visual>(node)?;
    store.resource::<BackgroundFillRes>(vis.background_fill()).map(|v| v.to_owned())
}

#[test]
fn media_header_wcag_aa_wash_polarity_forced_colors_inset_ring_and_fallback() {
    // 1. Full 36-wedge hue sweep + extremes + Pixels (Arc<[u8]>) + Auto + Fallback satisfy WCAG AA
    //    (>= 4.5:1) directly over the unsmothered gradient wash for title and composited muted ink.
    let vibrant_blue: Arc<[u8]> = Arc::from([0x1E, 0x64, 0xD8, 0xFF].repeat(16));
    let mut sources = vec![
        MediaWashSource::from_pixels(Arc::clone(&vibrant_blue), 4, 4, 16, PixelFormat::Rgba8),
        MediaWashSource::Dominant(ColorRgba::rgb(0xD9, 0x38, 0x4E)),
        MediaWashSource::Dominant(ColorRgba::rgb(0xFA, 0xD4, 0x22)),
        MediaWashSource::Dominant(ColorRgba::rgb(0x14, 0x8F, 0x5A)),
        MediaWashSource::Dominant(ColorRgba::rgb(0xFF, 0xFF, 0x00)),
        MediaWashSource::Dominant(ColorRgba::rgb(0x00, 0xFF, 0x00)),
        MediaWashSource::Dominant(ColorRgba::rgb(0x00, 0xFF, 0xFF)),
        MediaWashSource::Dominant(ColorRgba::rgb(0xFF, 0x00, 0xFF)),
        MediaWashSource::Dominant(ColorRgba::rgb(0xFF, 0xFF, 0xFF)),
        MediaWashSource::Dominant(ColorRgba::rgb(0x00, 0x00, 0x00)),
        MediaWashSource::Dominant(ColorRgba::rgb(0x80, 0x80, 0x80)),
        MediaWashSource::Auto,
        MediaWashSource::Fallback,
    ];
    for deg in (0..360).step_by(10) {
        let c = nativeview_abi::num::oklch::oklch_to_srgb_rgba(0.65, 0.20, deg as f32, 255);
        sources.push(MediaWashSource::Dominant(c));
    }

    for src in &sources {
        let palette = src.resolve_palette();
        for theme in [&Theme::LIGHT, &Theme::DARK] {
            let c = resolve_media_header_wash(palette, theme, false);
            assert!(!c.opaque_fallback);
            assert_eq!(
                c.muted_blend,
                if theme.is_dark() { BlendMode::PlusLighter } else { BlendMode::Multiply }
            );
            let mid = ColorRgba::rgb(
                ((u16::from(c.wash_start.r) + u16::from(c.wash_end.r)) / 2) as u8,
                ((u16::from(c.wash_start.g) + u16::from(c.wash_end.g)) / 2) as u8,
                ((u16::from(c.wash_start.b) + u16::from(c.wash_end.b)) / 2) as u8,
            );
            for behind in [c.wash_start, mid, c.wash_end] {
                let title = wcag_contrast(c.foreground, behind);
                let muted = wcag_contrast(composite_blend(c.muted_foreground, behind, c.muted_blend), behind);
                assert!(
                    title >= 4.5 && muted >= 4.5,
                    "text on {behind:?} (dark={}, blend={:?}) failed WCAG AA: title={title:.2}, muted={muted:.2}",
                    theme.is_dark(),
                    c.muted_blend,
                );
            }
        }
        for theme in [&Theme::LIGHT, &Theme::DARK, &Theme::HIGH_CONTRAST_LIGHT, &Theme::HIGH_CONTRAST_DARK] {
            let fc = resolve_media_header_wash(palette, theme, true);
            assert!(fc.opaque_fallback && fc.muted_blend == BlendMode::Normal);
            assert_eq!(fc.foreground, theme.text.primary);
            assert_eq!(fc.muted_foreground, theme.text.secondary);
            assert!(wcag_contrast(fc.foreground, fc.wash_start) >= 4.5);
            assert!(wcag_contrast(fc.muted_foreground, fc.wash_start) >= 4.5);
        }
        for hc_theme in [&Theme::HIGH_CONTRAST_LIGHT, &Theme::HIGH_CONTRAST_DARK] {
            let hc = resolve_media_header_wash(palette, hc_theme, false);
            assert!(hc.opaque_fallback && hc.muted_blend == BlendMode::Normal);
            assert!(wcag_contrast(hc.foreground, hc.wash_start) >= 4.5);
            assert!(wcag_contrast(hc.muted_foreground, hc.wash_start) >= 4.5);
        }
    }

    // 2. Mounted tree: Region role, concentric artwork with reactive Image::inset_ring (disabled in
    //    HighContrast / forced_colors so no double stroke), NO full-bleed scrim layer, and error fallback.
    let mut h = UiHarness::new(|| {
        ThemeProvider::builder()
            .theme(Theme::DARK)
            .children(AnyView::new(
                MediaHeader::builder()
                    .test_id("mh")
                    .eyebrow("ALBUM")
                    .title("Midnight Horizon")
                    .subtitle("2026 • Electronic")
                    .artwork_src(ImageSrc::Url("https://example.invalid/cover.png".into()))
                    .wash_source(MediaWashSource::Dominant(ColorRgba::rgb(0x28, 0x62, 0xC4)))
                    .build(),
            ))
            .build()
    });

    let root = h.find("mh");
    assert_eq!(h.surface.store().try_row::<Accessibility>(root).and_then(|a| a.role()), Some(AriaRole::Region));
    assert!(subtree_text(h.surface.store(), root, TextScope::All).contains("Midnight Horizon"));

    let slots: Vec<_> = h.children_of(root).into_iter().map(|id| h.raw_str(id, "data-slot")).collect();
    assert_eq!(slots, [Some("media-header-artwork"), Some("media-header-meta")]);
    assert!(find_slot(&h, root, "media-header-scrim").is_none());

    let artwork = find_slot(&h, root, "media-header-artwork").expect("artwork slot");
    assert_eq!(
        h.surface.store().try_row::<Visual>(artwork).expect("artwork vis").corner_radius_mode(),
        CornerRadiusMode::Concentric
    );
    let ring_id = find_slot(&h, artwork, "image-inset-ring").expect("inset ring overlay");
    let ring_has_shadow = |h: &UiHarness, id: nativeview_abi::NodeId| {
        let store = h.surface.store();
        store
            .try_row::<Visual>(id)
            .and_then(|v| store.resource::<BoxShadows>(v.box_shadows()))
            .is_some_and(|s| !s.is_empty())
    };
    assert!(ring_has_shadow(&h, ring_id), "cover Image inset ring active in normal Dark mode");
    assert!(!artwork_border_active(&h, artwork), "artwork border inactive in normal Dark mode");

    // Under HighContrast with valid artwork: inset_ring clears so only artwork-border paints (P2-1).
    let traits = h.traits.clone();
    h.surface.in_root_scope(|| traits.set::<HighContrast>(true));
    h.render();
    assert!(!ring_has_shadow(&h, ring_id), "HighContrast must disable image-inset-ring to avoid double border");
    assert!(artwork_border_active(&h, artwork), "HighContrast activates 1px artwork border");
    assert!(read_gradient(&h, root).is_none(), "HighContrast clears gradient to opaque surface");

    h.surface.in_root_scope(|| traits.set::<HighContrast>(false));
    h.render();
    assert!(ring_has_shadow(&h, ring_id), "returning from HighContrast restores image-inset-ring");
    assert!(!artwork_border_active(&h, artwork), "returning from HighContrast clears artwork border");

    // Non-bubbling "error" event directly on the `nv.image` (`image-media`) leaf unmounts broken Image.
    let image_leaf = find_image_leaf(&h, artwork).expect("nv.image leaf mounted");
    let mut b_err = EventBatchBuf::new();
    b_err.push_custom(SurfaceId::ROOT, image_leaf, TimestampUs(h.next_ts()), "error", b"");
    let _ = h.dispatch_events(b_err.as_validated());
    h.render();
    assert!(!h.surface.store().is_live(image_leaf), "error on nv.image leaf must unmount broken Image");
    assert!(artwork_border_active(&h, artwork), "decode error activates placeholder artwork border");

    let has_plus_lighter = |h: &UiHarness| -> bool {
        let store = h.surface.store();
        let mut stack = vec![h.find("mh")];
        while let Some(id) = stack.pop() {
            if store.try_row::<Visual>(id).is_some_and(|v| v.mix_blend_mode() == BlendMode::PlusLighter) {
                return true;
            }
            stack.extend_from_slice(store.children(id));
        }
        false
    };
    assert!(has_plus_lighter(&h));
    h.surface.in_root_scope(|| {
        traits.set::<HighContrast>(true);
        traits.set::<SizeClass>(SizeClass::Compact);
    });
    h.render();
    assert!(!has_plus_lighter(&h));
}

/// Whether the border over the cover is to be seen. It keeps its width while it is not, so that nothing moves.
fn artwork_border_active(h: &UiHarness, artwork: nativeview_abi::NodeId) -> bool {
    let id = find_slot(h, artwork, "media-header-artwork-border").expect("artwork border");
    let store = h.surface.store();
    let vis = store.try_row::<Visual>(id).expect("artwork border vis");
    assert_eq!(vis.border_width(), 1.0, "the border keeps its width");
    ColorRgba::from(vis.border_color()).a > 0
}

/// Rendered Skia pixels visibly transition in chroma from `wash_start` to `wash_end` (zero flat
/// scrim washout) across Dark & Light polarity, keep action ink crisp, and fall back to solid
/// opaque surface with a rendered 2 px border under `forced_colors`.
#[test]
fn media_header_skia_gradient_chroma_transition_without_scrim_washout() {
    const ACTION_INK: ColorRgba = ColorRgba::rgb(0xFF, 0x00, 0xFF);
    for (name, dom) in [("cobalt", ColorRgba::rgb(0x1E, 0x64, 0xD8)), ("crimson", ColorRgba::rgb(0xD9, 0x38, 0x4E))] {
        for theme in [Theme::DARK, Theme::LIGHT] {
            let expected = resolve_media_header_wash(cover_wash_from_color(dom, false), &theme, false);
            let mut h = UiHarness::new(move || {
                ThemeProvider::builder()
                    .theme(theme)
                    .children(AnyView::new(
                        MediaHeader::builder()
                            .test_id("mh")
                            .title("Midnight Horizon")
                            .wash_source(MediaWashSource::Dominant(dom))
                            .actions(AnyView::new(
                                Node::new().style(TypedStyle::new().width_px(40.0).height_px(40.0).bg(ACTION_INK)),
                            ))
                            .build(),
                    ))
                    .build()
            });
            let traits = h.traits.clone();
            h.surface.in_root_scope(|| traits.set::<SizeClass>(SizeClass::Expanded));
            h.render();

            let (skia, pixels) = skia_commit_and_raster(&h, 800, 240);
            maybe_save_skia_shot(&pixels, &format!("skia_{name}_{}", if theme.is_dark() { "dark" } else { "light" }));
            let rect = skia.visual_rect_of(h.surface.store(), h.find("mh")).expect("header rect");
            assert!(rect.width > 400.0 && rect.height >= 120.0, "valid rect {rect:?}");

            let lead_px = pixels.get_rgb((rect.x + 12.0) as u32, (rect.y + 8.0) as u32).expect("lead");
            let trail_px = pixels
                .get_rgb((rect.x + rect.width - 12.0) as u32, (rect.y + rect.height - 8.0) as u32)
                .expect("trail");

            let d_start = rgb_l1_dist(lead_px, expected.wash_start);
            let d_end = rgb_l1_dist(trail_px, expected.wash_end);
            assert!(d_start <= 24, "{name} (dark={}): lead {lead_px:?} vs {:?} (L1={d_start})", theme.is_dark(), expected.wash_start);
            assert!(d_end <= 24, "{name} (dark={}): trail {trail_px:?} vs {:?} (L1={d_end})", theme.is_dark(), expected.wash_end);

            let (c_lead, c_trail) = (chroma_spread(lead_px), chroma_spread(trail_px));
            assert!(c_lead >= c_trail + 10, "{name} (dark={}): expected chroma decay {lead_px:?} ({c_lead}) -> {trail_px:?} ({c_trail})", theme.is_dark());

            let inked = (0..240)
                .flat_map(|y| (0..800).map(move |x| (x, y)))
                .filter(|&(x, y)| pixels.get_rgb(x, y) == Some((ACTION_INK.r, ACTION_INK.g, ACTION_INK.b)))
                .count();
            assert_eq!(inked, 40 * 40, "action pixels must paint cleanly over the wash");
        }
    }

    // Forced colors: solid opaque surface AND rendered 2px visual border (1px border + 1px inset ring).
    for theme in [Theme::DARK, Theme::LIGHT] {
        let mut h_fc = UiHarness::new(move || {
            ThemeProvider::builder()
                .theme(theme)
                .children(AnyView::new(
                    MediaHeader::builder()
                        .test_id("mh")
                        .title("Midnight Horizon")
                        .forced_colors(true)
                        .wash_source(MediaWashSource::Dominant(ColorRgba::rgb(0x1E, 0x64, 0xD8)))
                        .build(),
                ))
                .build()
        });
        let traits = h_fc.traits.clone();
        h_fc.surface.in_root_scope(|| traits.set::<SizeClass>(SizeClass::Expanded));
        h_fc.render();
        let (skia_fc, px_fc) = skia_commit_and_raster(&h_fc, 800, 240);
        if theme.is_dark() {
            maybe_save_skia_shot(&px_fc, "skia_cobalt_forced_colors");
        }
        let r = skia_fc.visual_rect_of(h_fc.surface.store(), h_fc.find("mh")).expect("fc rect");
        let a = px_fc.get_rgb((r.x + 12.0) as u32, (r.y + 8.0) as u32).expect("fc lead");
        let b = px_fc.get_rgb((r.x + r.width - 12.0) as u32, (r.y + r.height - 8.0) as u32).expect("fc trail");
        assert_eq!(a, b);
        assert_eq!(a, (theme.surface.raised.r, theme.surface.raised.g, theme.surface.raised.b));

        // Verify actual rendered 2px border on left edge (mid-height, clear of rounded corners).
        let mid_y = (r.y + r.height * 0.5) as u32;
        let expected_border = theme.border.strong;
        let p0 = px_fc.get_rgb(r.x as u32, mid_y).expect("border px 0");
        let p1 = px_fc.get_rgb(r.x as u32 + 1, mid_y).expect("border px 1");
        let p2 = px_fc.get_rgb(r.x as u32 + 2, mid_y).expect("fill px 2");
        assert!(rgb_l1_dist(p0, expected_border) <= 8, "outer border px0 {p0:?} vs {expected_border:?}");
        assert!(rgb_l1_dist(p1, expected_border) <= 8, "inset ring px1 {p1:?} vs {expected_border:?} (2px parity with Web)");
        assert_eq!(p2, (theme.surface.raised.r, theme.surface.raised.g, theme.surface.raised.b), "surface starts at px2");
    }
}

/// Toggling `forced_colors` must cause strictly zero `LayoutRect` shift (`[INV:ui-state-invariant-border-width]`).
#[test]
fn media_header_forced_colors_toggle_has_zero_layout_shift() {
    let forced_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));
    let forced_slot_init = Rc::clone(&forced_slot);
    let mut h = UiHarness::new(move || {
        let forced_sig = LocalSignal::new(false);
        forced_slot_init.set(Some(forced_sig));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                MediaHeader::builder()
                    .test_id("mh")
                    .eyebrow("ALBUM")
                    .title("Midnight Horizon")
                    .subtitle("2026 • Electronic")
                    .forced_colors(move || forced_sig.get())
                    .wash_source(MediaWashSource::Dominant(ColorRgba::rgb(0x1E, 0x64, 0xD8)))
                    .build(),
            ))
            .build()
    });
    let forced_sig = forced_slot.get().expect("forced signal");
    let traits = h.traits.clone();
    h.surface.in_root_scope(|| traits.set::<SizeClass>(SizeClass::Expanded));
    h.render();

    let root = h.find("mh");
    let artwork = find_slot(&h, root, "media-header-artwork").expect("artwork");
    let meta = find_slot(&h, root, "media-header-meta").expect("meta");
    let title = find_slot(&h, root, "media-header-title").expect("title");

    let mut skia = SkiaBackend::new();
    skia.set_viewport(SurfaceId::ROOT, Viewport { width: 800.0, height: 400.0, scale_factor: 1.0 });
    let measure = |h: &UiHarness, skia: &mut SkiaBackend| -> [LayoutRect; 4] {
        skia.commit(h.surface.store(), h.surface.last_changes()).expect("commit");
        let store = h.surface.store();
        [root, artwork, meta, title].map(|id| skia.visual_rect_of(store, id).expect("rect"))
    };

    let before = measure(&h, &mut skia);
    let vis = h.surface.store().try_row::<Visual>(root).expect("vis");
    assert_eq!(vis.border_width(), 1.0);
    assert!(h.surface.store().resource::<BoxBorders>(vis.box_borders()).is_none());

    h.surface.in_root_scope(|| forced_sig.set(true));
    h.render();
    assert_eq!(before, measure(&h, &mut skia), "forced_colors toggle must cause zero LayoutRect shift");
    let vis_fc = h.surface.store().try_row::<Visual>(root).expect("vis");
    assert_eq!(vis_fc.border_width(), 1.0);
    let bb = h.surface.store().resource::<BoxBorders>(vis_fc.box_borders()).expect("inset ring").to_owned();
    assert_eq!(bb.ring_width, 1.0);
    assert!(bb.ring_inset);

    h.surface.in_root_scope(|| forced_sig.set(false));
    h.render();
    assert_eq!(before, measure(&h, &mut skia));
    let vis_after = h.surface.store().try_row::<Visual>(root).expect("vis");
    assert_eq!(vis_after.border_width(), 1.0);
    assert!(h.surface.store().resource::<BoxBorders>(vis_after.box_borders()).is_none());

    let h_hc = UiHarness::new(|| {
        ThemeProvider::builder()
            .theme(Theme::HIGH_CONTRAST_DARK)
            .children(AnyView::new(MediaHeader::builder().test_id("mh-hc").title("HC").forced_colors(true).build()))
            .build()
    });
    let vis_hc = h_hc.surface.store().try_row::<Visual>(h_hc.find("mh-hc")).expect("hc vis");
    assert_eq!(vis_hc.border_width(), 2.0);
    assert!(h_hc.surface.store().resource::<BoxBorders>(vis_hc.box_borders()).is_none());
}

/// RTL mirrors CSS gradient angle (`(360 - angle) % 360`), normalizes LTR/RTL identically into
/// `[0.0, 360.0)`, flips desktop flex layout so artwork anchors on the right edge, honors ambient
/// `Locale` RTL, and keeps `SizeClass::Compact` stacked.
#[test]
fn media_header_rtl_mirrors_gradient_angle_and_flips_layout() {
    assert_eq!(resolve_media_header_gradient_angle(135.0, false), 135.0);
    assert_eq!(resolve_media_header_gradient_angle(135.0, true), 225.0);
    assert_eq!(resolve_media_header_gradient_angle(90.0, true), 270.0);
    assert_eq!(resolve_media_header_gradient_angle(0.0, true), 0.0);
    assert_eq!(resolve_media_header_gradient_angle(360.0, false), 0.0);
    assert_eq!(resolve_media_header_gradient_angle(180.0, true), 180.0);
    assert_eq!(resolve_media_header_gradient_angle(45.0, true), 315.0);
    assert_eq!(resolve_media_header_gradient_angle(-45.0, false), 315.0);
    assert_eq!(resolve_media_header_gradient_angle(-45.0, true), 45.0);
    assert_eq!(resolve_media_header_gradient_angle(495.0, false), 135.0);
    assert_eq!(resolve_media_header_gradient_angle(495.0, true), 225.0);
    let neg_zero_ltr = resolve_media_header_gradient_angle(-0.0, false);
    assert_eq!(neg_zero_ltr, 0.0);
    assert!(!neg_zero_ltr.is_sign_negative(), "-0.0 must normalize to +0.0");
    let neg_zero_rtl = resolve_media_header_gradient_angle(-0.0, true);
    assert_eq!(neg_zero_rtl, 0.0);
    assert!(!neg_zero_rtl.is_sign_negative(), "-0.0 RTL must normalize to +0.0");
    assert_eq!(resolve_media_header_gradient_angle(f32::NAN, false), 135.0);
    assert_eq!(resolve_media_header_gradient_angle(f32::NAN, true), 225.0);
    assert_eq!(resolve_media_header_gradient_angle(f32::INFINITY, true), 225.0);

    let dir_slot: Rc<Cell<Option<LocalSignal<Option<LayoutDirection>>>>> = Rc::new(Cell::new(None));
    let dir_slot_init = Rc::clone(&dir_slot);
    let mut h = UiHarness::new(move || {
        let dir_sig = LocalSignal::new(None::<LayoutDirection>);
        dir_slot_init.set(Some(dir_sig));
        ThemeProvider::builder()
            .theme(Theme::DARK)
            .children(AnyView::new(
                MediaHeader::builder()
                    .test_id("mh")
                    .eyebrow("ALBUM")
                    .title("Midnight Horizon")
                    .subtitle("2026 • Electronic")
                    .direction(move || dir_sig.get())
                    .wash_source(MediaWashSource::Dominant(ColorRgba::rgb(0x1E, 0x64, 0xD8)))
                    .build(),
            ))
            .build()
    });
    let dir_sig = dir_slot.get().expect("dir signal");
    let traits = h.traits.clone();
    h.surface.in_root_scope(|| traits.set::<SizeClass>(SizeClass::Expanded));
    h.render();

    let root = h.find("mh");
    let artwork = find_slot(&h, root, "media-header-artwork").expect("artwork");
    let meta = find_slot(&h, root, "media-header-meta").expect("meta");
    let angle_of = |h: &UiHarness| -> f32 {
        match read_gradient(h, root).expect("grad") {
            BackgroundFill::Linear(lg) => lg.angle_deg,
            other => panic!("expected LinearGradient, got {other:?}"),
        }
    };

    assert_eq!(angle_of(&h), 135.0);
    assert_eq!(h.surface.store().try_row::<Layout>(root).unwrap().direction(), Direction::Ltr);
    let (skia_ltr, px_ltr) = skia_commit_and_raster(&h, 800, 240);
    let art_ltr = skia_ltr.visual_rect_of(h.surface.store(), artwork).expect("art ltr");
    let meta_ltr = skia_ltr.visual_rect_of(h.surface.store(), meta).expect("meta ltr");
    assert!(art_ltr.x + art_ltr.width <= meta_ltr.x + 1.0, "LTR artwork left of meta: {art_ltr:?} vs {meta_ltr:?}");

    h.surface.in_root_scope(|| dir_sig.set(Some(LayoutDirection::Rtl)));
    h.render();
    assert_eq!(angle_of(&h), 225.0);
    assert_eq!(h.surface.store().try_row::<Layout>(root).unwrap().direction(), Direction::Rtl);
    let (skia_rtl, px_rtl) = skia_commit_and_raster(&h, 800, 240);
    maybe_save_skia_shot(&px_rtl, "skia_cobalt_dark_rtl");
    let root_rtl = skia_rtl.visual_rect_of(h.surface.store(), root).expect("root rtl");
    let art_rtl = skia_rtl.visual_rect_of(h.surface.store(), artwork).expect("art rtl");
    let meta_rtl = skia_rtl.visual_rect_of(h.surface.store(), meta).expect("meta rtl");
    assert!(art_rtl.x >= meta_rtl.x + meta_rtl.width - 1.0, "RTL artwork right of meta: {art_rtl:?} vs {meta_rtl:?}");

    let rtl_top_right = px_rtl.get_rgb((root_rtl.x + root_rtl.width - 12.0) as u32, (root_rtl.y + 8.0) as u32).unwrap();
    let rtl_bot_left = px_rtl.get_rgb((root_rtl.x + 12.0) as u32, (root_rtl.y + root_rtl.height - 8.0) as u32).unwrap();
    let ltr_top_left = px_ltr.get_rgb((root_rtl.x + 12.0) as u32, (root_rtl.y + 8.0) as u32).unwrap();
    assert!(
        chroma_spread(rtl_top_right) >= chroma_spread(rtl_bot_left) + 10,
        "RTL 225° wash anchors chroma top-right ({rtl_top_right:?}) -> bottom-left ({rtl_bot_left:?})"
    );
    assert!(
        rgb_l1_dist(rtl_top_right, ColorRgba::rgb(ltr_top_left.0, ltr_top_left.1, ltr_top_left.2)) <= 6,
        "RTL top-right ({rtl_top_right:?}) mirrors LTR top-left ({ltr_top_left:?})"
    );

    h.surface.in_root_scope(|| {
        dir_sig.set(None);
        traits.set::<Locale>(Locale::new("ar"));
        traits.set::<SizeClass>(SizeClass::Compact);
    });
    h.render();
    assert_eq!(angle_of(&h), 225.0);
    let (skia_c, _) = skia_commit_and_raster(&h, 360, 420);
    let art_c = skia_c.visual_rect_of(h.surface.store(), artwork).expect("art compact");
    let meta_c = skia_c.visual_rect_of(h.surface.store(), meta).expect("meta compact");
    assert!(meta_c.height >= 40.0 && meta_c.y >= art_c.y + art_c.height, "Compact stack: {art_c:?}, {meta_c:?}");
}

/// Steady-state wash resolution, `MediaWashSource::Pixels::clone`, `resolve_palette`, and
/// `extract_cover_wash_palette` allocate 0 bytes; theme switches keep `palette_memo` cached.
#[test]
fn media_header_hot_paths_zero_alloc_and_theme_switch_keeps_palette_memo_cached() {
    let ((), probe) = measure_allocs(|| drop(std::hint::black_box(Box::new(42u64))));
    assert!(probe.allocs >= 1, "CountingAlloc positive control must observe >= 1 alloc");

    let buf: Arc<[u8]> = Arc::from([0x1Eu8, 0x64, 0xD8, 0xFF].repeat(64 * 64));
    let src_pixels = MediaWashSource::from_pixels(Arc::clone(&buf), 64, 64, 64 * 4, PixelFormat::Rgba8);
    let src_palette = MediaWashSource::Palette(src_pixels.resolve_palette());
    let src_dominant = MediaWashSource::Dominant(ColorRgba::rgb(0xD9, 0x38, 0x4E));
    let src_fallback = MediaWashSource::Fallback;
    let src_auto = MediaWashSource::Auto;
    let remote_url = ImageSrc::Url("https://cdn.example.invalid/cover.png".into());
    let empty_bytes = ImageSrc::EncodedBytes(Arc::from(&[][..]));

    let ((), stats) = measure_allocs(|| {
        for _ in 0..8 {
            let cloned = std::hint::black_box(src_pixels.clone());
            let pals = [
                std::hint::black_box(cloned.resolve_palette()),
                std::hint::black_box(src_palette.resolve_palette()),
                std::hint::black_box(src_dominant.resolve_palette()),
                std::hint::black_box(src_fallback.resolve_palette()),
                std::hint::black_box(src_auto.resolve_palette_with_artwork(None)),
                std::hint::black_box(src_auto.resolve_palette_with_artwork(Some(&remote_url))),
                std::hint::black_box(src_auto.resolve_palette_with_artwork(Some(&empty_bytes))),
                std::hint::black_box(extract_cover_wash_palette(&buf, 64, 64, 64 * 4, PixelFormat::Rgba8)),
            ];
            for pal in pals {
                for theme in [&Theme::LIGHT, &Theme::DARK, &Theme::HIGH_CONTRAST_DARK] {
                    let _ = std::hint::black_box(resolve_media_header_wash(pal, theme, false));
                    let _ = std::hint::black_box(resolve_media_header_wash(pal, theme, true));
                }
            }
            let _ = std::hint::black_box(resolve_media_header_gradient_angle(135.0, false));
            let _ = std::hint::black_box(resolve_media_header_gradient_angle(135.0, true));
        }
    });
    assert_eq!(stats.allocs, 0, "steady-state wash & Arc clone must allocate 0 bytes (got {} / {} B)", stats.allocs, stats.bytes);

    let theme_slot: Rc<Cell<Option<LocalSignal<Theme>>>> = Rc::new(Cell::new(None));
    let theme_slot_init = Rc::clone(&theme_slot);
    let forced_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));
    let forced_slot_init = Rc::clone(&forced_slot);
    let extract_runs = Rc::new(Cell::new(0u32));
    let extract_runs_inner = Rc::clone(&extract_runs);
    let buf_for_ui = Arc::clone(&buf);

    let mut h = UiHarness::new(move || {
        let theme_sig = LocalSignal::new(Theme::LIGHT);
        let forced_sig = LocalSignal::new(false);
        theme_slot_init.set(Some(theme_sig));
        forced_slot_init.set(Some(forced_sig));
        let runs = Rc::clone(&extract_runs_inner);
        let px = Arc::clone(&buf_for_ui);
        ThemeProvider::builder()
            .theme(move || theme_sig.get())
            .children(AnyView::new(
                MediaHeader::builder()
                    .test_id("mh-cache")
                    .title("Cached Extraction")
                    .forced_colors(move || forced_sig.get())
                    .wash_source(Prop::Derived(Box::new(move || {
                        runs.set(runs.get() + 1);
                        MediaWashSource::from_pixels(Arc::clone(&px), 64, 64, 64 * 4, PixelFormat::Rgba8)
                    })))
                    .build(),
            ))
            .build()
    });
    let theme_sig = theme_slot.get().expect("theme signal");
    let forced_sig = forced_slot.get().expect("forced signal");
    assert_eq!(extract_runs.get(), 1);

    for (next_theme, next_forced) in [
        (Theme::DARK, false),
        (Theme::DARK, true),
        (Theme::HIGH_CONTRAST_DARK, false),
        (Theme::LIGHT, false),
    ] {
        h.surface.in_root_scope(|| {
            theme_sig.set(next_theme);
            forced_sig.set(next_forced);
        });
        h.render();
    }
    assert_eq!(extract_runs.get(), 1, "theme/polarity switches must keep palette_memo cached");
}
