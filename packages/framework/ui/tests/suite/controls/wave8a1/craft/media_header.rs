//! `MediaHeader`: contrast on the wash, forced colors, what paints above what, and a broken image.

use nativeview_abi::{ColorRgba, EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_interop::traits::{HighContrast, SizeClass};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    Accessibility, AriaRole, BlendMode, CornerRadiusMode, Layout, Position, Visual,
};
use nativeview_ui::prelude::*;
use nativeview_ui::theme::wcag_contrast;
use nativeview_view::{AnyView, Node};

use crate::common::{TextScope, UiHarness, subtree_text};

fn composite_blend(fg: ColorRgba, bg: ColorRgba, mode: BlendMode) -> ColorRgba {
    let a = f32::from(fg.a) / 255.0;
    let sr = f32::from(fg.r) / 255.0;
    let sg = f32::from(fg.g) / 255.0;
    let sb = f32::from(fg.b) / 255.0;
    let br = f32::from(bg.r) / 255.0;
    let bg_c = f32::from(bg.g) / 255.0;
    let bb = f32::from(bg.b) / 255.0;
    let ch = |s: f32, d: f32| -> u8 {
        let out = match mode {
            BlendMode::PlusLighter => (d + s * a).clamp(0.0, 1.0),
            BlendMode::Multiply => (d * (1.0 - a) + a * (d * s)).clamp(0.0, 1.0),
            _ => (d * (1.0 - a) + s * a).clamp(0.0, 1.0),
        };
        (out * 255.0).round() as u8
    };
    ColorRgba::rgb(ch(sr, br), ch(sg, bg_c), ch(sb, bb))
}

#[test]
fn media_header_wcag_aa_wash_polarity_forced_colors_and_fallback() {
    // 1. Pixel extraction + Dominant + Fallback all satisfy WCAG AA (>= 4.5:1) on Light & Dark,
    //    including REAL Porter-Duff composited muted text (Dark PlusLighter, Light Multiply)!
    let vibrant_blue = [0x1E, 0x64, 0xD8, 0xFF].repeat(16);
    let sources = [
        MediaWashSource::Pixels {
            pixels: vibrant_blue,
            width: 4,
            height: 4,
            stride_bytes: 16,
            format: PixelFormat::Rgba8,
        },
        MediaWashSource::Dominant(ColorRgba::rgb(0xD9, 0x38, 0x4E)),
        MediaWashSource::Dominant(ColorRgba::rgb(0xFA, 0xD4, 0x22)),
        MediaWashSource::Dominant(ColorRgba::rgb(0x14, 0x8F, 0x5A)),
        MediaWashSource::Fallback,
    ];
    for src in &sources {
        let palette = src.resolve_palette();
        for theme in [&Theme::LIGHT, &Theme::DARK] {
            let c = resolve_media_header_wash(palette, theme, false);
            assert!(!c.opaque_fallback);
            let expected_blend = if theme.is_dark() {
                BlendMode::PlusLighter
            } else {
                BlendMode::Multiply
            };
            assert_eq!(c.muted_blend, expected_blend);
            let cr_start = wcag_contrast(c.foreground, c.wash_start);
            let cr_end = wcag_contrast(c.foreground, c.wash_end);
            assert!(
                cr_start >= 4.5 && cr_end >= 4.5,
                "MediaHeader wash contrast must meet WCAG AA >= 4.5:1 (got start={cr_start:.2}, end={cr_end:.2})"
            );
            // What is behind the text: the wash alone, and the wash under the mounted scrim.
            for wash in [c.wash_start, c.wash_end] {
                for behind in [wash, composite_blend(c.scrim, wash, BlendMode::Normal)] {
                    let title = wcag_contrast(c.foreground, behind);
                    let muted = composite_blend(c.muted_foreground, behind, c.muted_blend);
                    let muted = wcag_contrast(muted, behind);
                    assert!(
                        title >= 4.5 && muted >= 4.5,
                        "text on {behind:?} ({:?}, dark={}) must meet WCAG AA (title {title:.2}, muted {muted:.2})",
                        c.muted_blend,
                        theme.is_dark(),
                    );
                }
            }
        }
        // Forced-colors and HighContrast fall back to opaque surface + BlendMode::Normal.
        let fc = resolve_media_header_wash(palette, &Theme::LIGHT, true);
        assert!(fc.opaque_fallback);
        assert_eq!(fc.muted_blend, BlendMode::Normal);
        assert_eq!(fc.foreground, Theme::LIGHT.text.primary);

        let hc = resolve_media_header_wash(palette, &Theme::HIGH_CONTRAST_DARK, false);
        assert!(hc.opaque_fallback);
        assert_eq!(hc.muted_blend, BlendMode::Normal);
    }

    // 2. Mounted UI uses AriaRole::Region, concentric artwork radius AFTER surface, scrim overlay,
    //    applies PlusLighter in Dark mode, drops to Normal in HighContrast, and falls back to
    //    scrim placeholder on Image "error" event.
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
    assert_eq!(
        h.surface
            .store()
            .try_row::<Accessibility>(root)
            .and_then(|a| a.role()),
        Some(AriaRole::Region)
    );
    assert!(subtree_text(h.surface.store(), root, TextScope::All).contains("Midnight Horizon"));

    // Verify artwork frame preserves CornerRadiusMode::Concentric (not clobbered by .surface)
    // and scrim overlay layer is mounted when non-HC.
    let mut found_artwork_concentric = false;
    let mut found_scrim = false;
    let mut image_node = None;
    {
        let store = h.surface.store();
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            if h.raw_str(id, "data-slot") == Some("media-header-artwork") {
                let vis = store.try_row::<Visual>(id).expect("artwork visual");
                assert_eq!(vis.corner_radius_mode(), CornerRadiusMode::Concentric);
                found_artwork_concentric = true;
            }
            if h.raw_str(id, "data-slot") == Some("media-header-scrim") {
                found_scrim = true;
            }
            if store.try_row::<Accessibility>(id).and_then(|a| a.role()) == Some(AriaRole::Image) {
                image_node = Some(id);
            }
            stack.extend_from_slice(store.children(id));
        }
    }
    assert!(
        found_artwork_concentric,
        "artwork frame must preserve CornerRadiusMode::Concentric"
    );
    assert!(
        found_scrim,
        "chromatic MediaHeader should mount media-header-scrim layer"
    );

    // The scrim is absolutely positioned, so only positioned siblings after it paint above it.
    let layers = h.children_of(root);
    let slots: Vec<_> = layers
        .iter()
        .map(|&id| h.raw_str(id, "data-slot"))
        .collect();
    assert_eq!(
        slots,
        [
            Some("media-header-scrim"),
            Some("media-header-artwork"),
            Some("media-header-meta")
        ]
    );
    for &layer in &layers[1..] {
        let layout = h
            .surface
            .store()
            .try_row::<Layout>(layer)
            .expect("layer layout");
        assert_eq!(
            layout.position(),
            Position::Relative,
            "the scrim would cover {layer:?}"
        );
    }

    // Dispatching custom "error" event on the Image falls back to the scrim placeholder cleanly!
    let img_id = image_node.expect("artwork image mounted");
    let ts_err = TimestampUs(h.next_ts());
    let mut b_err = EventBatchBuf::new();
    b_err.push_custom(SurfaceId::ROOT, img_id, ts_err, "error", b"");
    let _ = h.dispatch_events(b_err.as_validated());
    h.render();
    assert!(
        !h.surface.store().is_live(img_id),
        "image load error must unmount broken Image and reveal scrim placeholder"
    );

    // Locate eyebrow/subtitle blend modes before vs after HighContrast.
    let has_plus_lighter = |h: &UiHarness| -> bool {
        let store = h.surface.store();
        let mut stack = vec![h.find("mh")];
        while let Some(id) = stack.pop() {
            if store
                .try_row::<Visual>(id)
                .is_some_and(|v| v.mix_blend_mode() == BlendMode::PlusLighter)
            {
                return true;
            }
            stack.extend_from_slice(store.children(id));
        }
        false
    };
    assert!(
        has_plus_lighter(&h),
        "chromatic MediaHeader should apply PlusLighter to muted labels"
    );

    let traits = h.traits.clone();
    h.surface.in_root_scope(|| {
        traits.set::<HighContrast>(true);
        traits.set::<SizeClass>(SizeClass::Compact);
    });
    h.render();
    assert!(
        !has_plus_lighter(&h),
        "HighContrast MediaHeader must drop PlusLighter to opaque BlendMode::Normal"
    );
}

/// The scrim lies over the wash and under everything people read or press.
#[test]
fn media_header_paints_its_content_above_the_scrim() {
    const INK: ColorRgba = ColorRgba::rgb(0xFF, 0x00, 0xFF);
    let h = UiHarness::new(|| {
        ThemeProvider::builder()
            .theme(Theme::DARK)
            .children(AnyView::new(
                MediaHeader::builder()
                    .title("Midnight Horizon")
                    .wash_source(MediaWashSource::Dominant(ColorRgba::rgb(0x28, 0x62, 0xC4)))
                    .actions(AnyView::new(
                        Node::new().style(TypedStyle::new().width_px(40.0).height_px(40.0).bg(INK)),
                    ))
                    .build(),
            ))
            .build()
    });
    let mut skia = SkiaBackend::new();
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        },
    );
    skia.commit(h.surface.store(), h.surface.last_changes())
        .expect("skia commit");
    let mut pixels = PixelBuffer::new(800, 600);
    skia.rasterize(&mut pixels, ColorRgba::BLACK);
    let inked = (0..600)
        .flat_map(|y| (0..800).map(move |x| (x, y)))
        .filter(|&(x, y)| pixels.get_rgb(x, y) == Some((INK.r, INK.g, INK.b)))
        .count();
    assert_eq!(inked, 40 * 40, "pixels of the action in its own color");
}
