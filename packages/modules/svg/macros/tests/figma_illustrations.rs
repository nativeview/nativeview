//! Integration tests verifying `svg_picture!` compile-time `usvg` lowering on real-world
//! Figma-exported SVG illustrations, CSS `currentColor` styling, SVG 1.1 filter chains,
//! `FlatResource::validate` + inline `<defs>` round-trips, and zero-allocation steady-state
//! cloning/interning via `CountingAlloc`.

use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore, ResourceStore};
use nativeview_svg::{
    ColorRgba, Gradient, Paint, SpreadMethod, StrokeCap, StrokeJoin, Svg, SvgItem, SvgPicture,
};
use nativeview_svg_macros::svg_picture;
use nativeview_test_support::{install_counting_allocator, measure_allocs};

install_counting_allocator!();

const FIGMA_CARD: SvgPicture = svg_picture!("tests/fixtures/figma_card.svg");
const CSS_CURRENT_COLOR: SvgPicture = svg_picture!("tests/fixtures/css_current_color.svg");
const CLASSIC_SHADOW: SvgPicture = svg_picture!("tests/fixtures/classic_svg11_shadow.svg");

#[test]
fn figma_card_bakes_to_static_words_with_defs_and_round_trips() {
    let words = FIGMA_CARD
        .as_static_words()
        .expect("baked Figma illustration must borrow static words");
    assert!(FIGMA_CARD.has_defs(), "Figma illustration must report has_defs()");
    assert!(!FIGMA_CARD.has_current_color());
    assert_eq!(FIGMA_CARD.view_box, (0.0, 0.0, 120.0, 100.0));

    // Canonical FlatResource validation and word round-trip.
    assert!(SvgPicture::validate(words), "static words must pass FlatResource::validate");
    let round_tripped = SvgPicture::from_words(words).expect("from_words round-trip");
    assert_eq!(round_tripped, FIGMA_CARD);

    // Inline HTML emission contains all expected `<defs>` and stroke/layer attributes.
    let html = FIGMA_CARD.to_inline_svg_html(120.0, 100.0, None);
    for needle in [
        "<defs>",
        "<linearGradient",
        "<radialGradient",
        "<clipPath",
        "<filter",
        "<feDropShadow",
        "<feGaussianBlur",
        "stroke-dasharray=",
        "stroke-dashoffset=\"1.5\"",
        "opacity=\"0.85\"",
    ] {
        assert!(html.contains(needle), "missing `{needle}` in emitted HTML:\n{html}");
    }

    // Verify lowered scene tree structure.
    let figma_card = FIGMA_CARD;
    let items = figma_card.items();
    assert_eq!(items.len(), 1, "outer multi-clip should wrap the card");
    let SvgItem::Clip {
        path: outer_clip_path,
        children: root_children,
        ..
    } = &items[0]
    else {
        unreachable!("expected outer SvgItem::Clip, got {:?}", items[0]);
    };
    assert!(outer_clip_path.len() >= 8, "multi-shape clipPath should combine rect + circle");
    assert_eq!(root_children.len(), 4);

    // 1. Figma multi-primitive drop shadow + linear gradient with xlink:href + gradientTransform.
    let SvgItem::Layer {
        effect: figma_ds_effect,
        children: ds_children,
    } = &root_children[0]
    else {
        unreachable!("expected Figma drop-shadow Layer");
    };
    let ds = figma_ds_effect
        .drop_shadow
        .expect("Figma multi-primitive filter must lower to DropShadow");
    assert!((ds.dx - 2.0).abs() < 1e-3);
    assert!((ds.dy - 4.0).abs() < 1e-3);
    assert!((ds.sigma - 3.0).abs() < 1e-3);
    assert_eq!(ds.color, ColorRgba::rgba(15, 23, 41, 64));
    assert_eq!(ds_children.len(), 1);
    let SvgItem::Shape(card_bg) = &ds_children[0] else {
        unreachable!("expected gradient card background shape");
    };
    match card_bg.fill_gradient.as_ref() {
        Some(Gradient::Linear(lg)) => {
            assert_eq!(lg.stops.len(), 3);
            assert_eq!(lg.spread, SpreadMethod::Reflect);
            assert!(!lg.transform.is_identity());
        }
        other => unreachable!("expected linear gradient fill, got {other:?}"),
    }

    // 2. Opacity 0.85 + objectBoundingBox clip + radial stroked odd dash + paint-order stroke fill.
    let SvgItem::Clip {
        children: clip_children,
        ..
    } = &root_children[1]
    else {
        unreachable!("expected objectBoundingBox SvgItem::Clip");
    };
    assert_eq!(clip_children.len(), 1);
    let SvgItem::Layer {
        effect: opacity_effect,
        children: group_shapes,
    } = &clip_children[0]
    else {
        unreachable!("expected opacity Layer inside Clip");
    };
    assert!((opacity_effect.opacity - 0.85).abs() < 1e-3);
    // 1 dashed rect + 2 split shapes for `paint-order: stroke fill`.
    assert_eq!(group_shapes.len(), 3);

    let SvgItem::Shape(dashed) = &group_shapes[0] else {
        unreachable!("expected dashed shape");
    };
    assert_eq!(dashed.stroke_cap, StrokeCap::Square);
    assert_eq!(dashed.stroke_join, StrokeJoin::Bevel);
    match dashed.stroke_gradient.as_ref() {
        Some(Gradient::Radial(rg)) => {
            assert_eq!(rg.stops.len(), 2);
            assert_eq!(rg.spread, SpreadMethod::Repeat);
        }
        other => unreachable!("expected radial gradient stroke, got {other:?}"),
    }
    let dash = dashed.stroke_dash.as_ref().expect("odd dasharray must double");
    assert_eq!(dash.pairs.as_ref(), &[(6.0, 3.0), (2.0, 6.0), (3.0, 2.0)]);
    assert!((dash.offset - 1.5).abs() < 1e-3);

    // `paint-order: stroke fill`: stroke shape emitted before fill shape.
    let (SvgItem::Shape(po_stroke), SvgItem::Shape(po_fill)) =
        (&group_shapes[1], &group_shapes[2])
    else {
        unreachable!("expected stroke-then-fill shapes");
    };
    assert!(po_stroke.fill.is_none() && po_stroke.stroke.is_some());
    assert!(po_fill.fill.is_some() && po_fill.stroke.is_none());

    // 3. Figma layer blur (`BackgroundImageFix` + `feBlend` + `feGaussianBlur`).
    let SvgItem::Layer {
        effect: blur_effect,
        ..
    } = &root_children[2]
    else {
        unreachable!("expected Figma blur Layer");
    };
    assert!((blur_effect.blur_sigma - 2.5).abs() < 1e-3);
    assert!(blur_effect.drop_shadow.is_none());

    // 4. Direct `<feDropShadow>` wrapping `<symbol>` + `<use>` badge (`usvg` clips `<symbol>`
    //    viewport per SVG `overflow: hidden`, containing the 2 badge shapes).
    let SvgItem::Layer {
        effect: direct_ds_effect,
        children: badge_children,
    } = &root_children[3]
    else {
        unreachable!("expected direct feDropShadow Layer");
    };
    let badge_ds = direct_ds_effect.drop_shadow.expect("direct feDropShadow");
    assert!((badge_ds.dx - 1.0).abs() < 1e-3);
    assert!((badge_ds.dy - 2.0).abs() < 1e-3);
    assert!((badge_ds.sigma - 1.5).abs() < 1e-3);
    assert_eq!(badge_children.len(), 1);
    let SvgItem::Clip {
        children: symbol_shapes,
        ..
    } = &badge_children[0]
    else {
        unreachable!("expected <symbol> viewport Clip, got {:?}", badge_children[0]);
    };
    assert_eq!(symbol_shapes.len(), 2);
}

#[test]
fn css_style_current_color_and_scoped_color_override_work() {
    assert!(CSS_CURRENT_COLOR.as_static_words().is_some());
    assert!(CSS_CURRENT_COLOR.has_current_color());
    assert!(!CSS_CURRENT_COLOR.has_defs());
    let css_cc = CSS_CURRENT_COLOR;
    let shapes = css_cc.shapes();
    assert_eq!(shapes.len(), 4);
    assert_eq!(shapes[0].fill, Some(Paint::CurrentColor { alpha: 128 }));
    assert_eq!(shapes[1].stroke, Some(Paint::CurrentColor { alpha: 255 }));
    assert_eq!(shapes[2].fill, Some(Paint::Color(ColorRgba::rgb(239, 68, 68))));
    assert_eq!(shapes[3].fill, Some(Paint::Color(ColorRgba::rgb(16, 185, 129))));
}

#[test]
fn classic_svg11_drop_shadow_patterns_lower_cleanly() {
    assert!(CLASSIC_SHADOW.as_static_words().is_some());
    assert!(CLASSIC_SHADOW.has_defs());
    let classic = CLASSIC_SHADOW;
    let items = classic.items();
    assert_eq!(items.len(), 2);

    let SvgItem::Layer { effect: e0, .. } = &items[0] else {
        unreachable!("expected feMerge drop-shadow Layer");
    };
    let s0 = e0.drop_shadow.expect("SVG 1.1 feMerge drop shadow");
    assert!((s0.dx - 2.0).abs() < 1e-3);
    assert!((s0.dy - 3.0).abs() < 1e-3);
    assert!((s0.sigma - 2.0).abs() < 1e-3);
    assert_eq!(s0.color, ColorRgba::rgba(30, 58, 138, 128));

    let SvgItem::Layer { effect: e1, .. } = &items[1] else {
        unreachable!("expected feComponentTransfer drop-shadow Layer");
    };
    let s1 = e1
        .drop_shadow
        .expect("SVG 1.1 feComponentTransfer drop shadow");
    assert!((s1.dx - 1.0).abs() < 1e-3);
    assert!((s1.dy - 2.0).abs() < 1e-3);
    assert!((s1.sigma - 1.5).abs() < 1e-3);
    assert_eq!(s1.color, ColorRgba::rgba(0, 0, 0, 102));
}

#[test]
fn figma_card_clone_eq_and_warm_intern_are_zero_alloc() {
    let (_, probe) = measure_allocs(|| std::hint::black_box(vec![1u8; 32]));
    assert!(probe.allocs >= 1, "CountingAlloc must observe heap allocations");

    let mut resources = ResourceStore::default();
    let first_id = resources.intern(&FIGMA_CARD);
    assert!(!first_id.is_none());
    let dup = resources.intern(&FIGMA_CARD);
    assert_eq!(dup, first_id);
    resources.release(dup);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Svg>(n).picture(Some(&FIGMA_CARD));
        tx.commit_into(&mut changes);
        n
    };
    {
        let mut tx = store.tx();
        tx.edit::<Svg>(node).picture(Some(&FIGMA_CARD));
        tx.commit_into(&mut changes);
    }

    let (_, stats) = measure_allocs(|| {
        let p1 = svg_picture!("tests/fixtures/figma_card.svg");
        let p2 = p1.clone();
        assert_eq!(p1, p2);
        assert!(p1.as_static_words().is_some());
        let id = resources.intern(&p1);
        assert_eq!(id, first_id);
        resources.release(id);

        let mut tx = store.tx();
        tx.edit::<Svg>(node).picture(Some(&p1));
        tx.commit_into(&mut changes);
    });
    assert_eq!(
        (stats.allocs, stats.bytes),
        (0, 0),
        "baked Figma svg_picture! clone/eq/warm intern/commit must perform 0 heap allocations"
    );
}
