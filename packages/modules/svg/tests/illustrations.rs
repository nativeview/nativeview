//! Comprehensive Slice S1 tests: gradients, dashes, nested clips & layers, adversarial
//! validation, inline `<svg>` `<defs>` emission, and Figma-style `from_markup` round-trips.

use std::sync::Arc;

use nativeview_abi::Xxh64Hasher;
use nativeview_store::{FlatResource, ValidatedWords};
use nativeview_svg::{
    Affine2D, ColorRgba, DropShadow, FillRule, Gradient, GradientStop, LayerEffect,
    LinearGradient, Paint, RadialGradient, SpreadMethod, StrokeCap, StrokeDash, StrokeJoin,
    SvgItem, SvgPicture, SvgStreamOp, VectorPathCmd, VectorShape, GRADIENT_SLOT_FILL,
    GRADIENT_SLOT_STROKE, MAX_SVG_DASH_PAIRS, MAX_SVG_FILTER_SIGMA, MAX_SVG_GRADIENT_STOPS,
    MAX_SVG_SCOPE_DEPTH, PAINT_EVEN_ODD, PAINT_FILL, PAINT_FILL_CURRENT_COLOR, PAINT_FILL_GRADIENT,
    PAINT_STROKE, PAINT_STROKE_CURRENT_COLOR, PAINT_STROKE_GRADIENT, SPREAD_PAD, SPREAD_REPEAT,
};

const OP_MOVE_TO: u32 = 1;
const OP_LINE_TO: u32 = 2;
const OP_CLOSE: u32 = 5;
const OP_PAINT_PATH: u32 = 6;
const OP_BEGIN_LINEAR_GRADIENT: u32 = 7;
const OP_BEGIN_RADIAL_GRADIENT: u32 = 8;
const OP_GRADIENT_STOP: u32 = 9;
const OP_STROKE_DASH_PAIR: u32 = 10;
const OP_STROKE_DASH_OFFSET: u32 = 11;
const OP_PUSH_CLIP: u32 = 12;
const OP_POP_CLIP: u32 = 13;
const OP_PUSH_LAYER: u32 = 14;
const OP_POP_LAYER: u32 = 15;

fn rehash(mut w: Vec<u32>) -> Vec<u32> {
    let mut h = Xxh64Hasher::new(0);
    for &x in &w[3..] {
        h.update_u32(x);
    }
    let d = h.digest();
    w[1] = d as u32;
    w[2] = (d >> 32) as u32;
    w
}

fn build_raw(op_count: u32, ops: &[u32]) -> Vec<u32> {
    let mut w = vec![
        op_count,
        0,
        0,
        0.0f32.to_bits(),
        0.0f32.to_bits(),
        100.0f32.to_bits(),
        100.0f32.to_bits(),
    ];
    w.extend_from_slice(ops);
    rehash(w)
}

fn rect_cmds(x: f32, y: f32, w: f32, h: f32) -> Vec<VectorPathCmd> {
    vec![
        VectorPathCmd::MoveTo(x, y),
        VectorPathCmd::LineTo(x + w, y),
        VectorPathCmd::LineTo(x + w, y + h),
        VectorPathCmd::LineTo(x, y + h),
        VectorPathCmd::Close,
    ]
}

fn rich_illustration() -> SvgPicture {
    let lin = LinearGradient {
        x1: 0.0,
        y1: 0.0,
        x2: 100.0,
        y2: 50.0,
        stops: Arc::from([
            GradientStop::new(0.0, ColorRgba::rgb(255, 0, 128)),
            GradientStop::new(0.5, ColorRgba::rgba(128, 64, 255, 180)),
            GradientStop::new(1.0, ColorRgba::rgb(0, 200, 255)),
        ]),
        spread: SpreadMethod::Reflect,
        transform: Affine2D::new(1.0, 0.25, -0.25, 1.0, 4.0, 8.0),
    };
    let rad = RadialGradient {
        cx: 50.0,
        cy: 50.0,
        r: 40.0,
        fx: 35.0,
        fy: 35.0,
        fr: 5.0,
        stops: Arc::from([
            GradientStop::new(0.0, ColorRgba::rgb(255, 255, 255)),
            GradientStop::new(1.0, ColorRgba::rgba(0, 0, 0, 128)),
        ]),
        spread: SpreadMethod::Repeat,
        transform: Affine2D::new(1.2, 0.0, 0.0, 0.8, 0.0, 0.0),
    };

    let grad_shape = VectorShape::filled_gradient(rect_cmds(10.0, 10.0, 80.0, 80.0), lin)
        .with_stroke_gradient(rad, 3.0)
        .with_stroke_cap(StrokeCap::Square)
        .with_stroke_join(StrokeJoin::Bevel)
        .with_stroke_dash(StrokeDash::new(vec![(6.0, 3.0), (2.0, 3.0)], 1.5));

    let cc_shape = VectorShape::filled(rect_cmds(20.0, 20.0, 30.0, 30.0), Paint::CurrentColor { alpha: 200 })
        .with_fill_rule(FillRule::EvenOdd);

    let inner_clip = SvgItem::Clip {
        path: Arc::from(rect_cmds(5.0, 5.0, 90.0, 90.0)),
        fill_rule: FillRule::EvenOdd,
        children: Arc::from([SvgItem::Shape(grad_shape), SvgItem::Shape(cc_shape)]),
    };

    let layer = SvgItem::Layer {
        effect: LayerEffect {
            opacity: 0.85,
            blur_sigma: 2.0,
            drop_shadow: Some(DropShadow {
                dx: 3.0,
                dy: 4.0,
                sigma: 5.0,
                color: ColorRgba::rgba(10, 20, 30, 153),
            }),
            ..LayerEffect::default()
        },
        children: Arc::from([inner_clip]),
    };

    SvgPicture::from_items((0.0, 0.0, 100.0, 100.0), vec![layer])
}

#[test]
fn roundtrip_encode_validate_decode_full_illustration() {
    let pic = rich_illustration();
    assert!(pic.has_defs());
    assert!(pic.has_current_color());
    assert_eq!(pic.shape_count(), 2);

    let mut words = Vec::new();
    assert!(pic.write_words(&mut words), "rich illustration must encode cleanly");
    let vw = ValidatedWords::<SvgPicture>::try_new(&words).expect("must validate");
    let view = SvgPicture::view(vw);
    assert!(view.has_defs());
    assert!(view.has_current_color());
    assert_eq!(view.content_hash(), pic.content_hash);
    assert_eq!(view.view_box(), pic.view_box);

    let owned = view.to_owned();
    assert_eq!(owned, pic);
    assert_eq!(pic, owned);
    assert_eq!(owned.items().as_ref(), pic.items().as_ref());
    assert_eq!(owned.shapes().as_ref(), pic.shapes().as_ref());

    // Stream visitor yields every op faithfully.
    let mut ops = Vec::new();
    view.visit_ops(&mut |op| ops.push(op));
    assert!(ops.iter().any(|o| matches!(o, SvgStreamOp::PushLayer { .. })));
    assert!(ops.iter().any(|o| matches!(o, SvgStreamOp::PushClip { fill_rule: FillRule::EvenOdd })));
    assert!(ops.iter().any(|o| matches!(o, SvgStreamOp::BeginLinearGradient { slot: GRADIENT_SLOT_FILL, spread: SpreadMethod::Reflect, .. })));
    assert!(ops.iter().any(|o| matches!(o, SvgStreamOp::BeginRadialGradient { slot: GRADIENT_SLOT_STROKE, spread: SpreadMethod::Repeat, .. })));
    assert!(ops.iter().any(|o| matches!(o, SvgStreamOp::StrokeDashPair { on, off } if *on == 6.0 && *off == 3.0)));
    assert!(ops.iter().any(|o| matches!(o, SvgStreamOp::StrokeDashOffset(o) if *o == 1.5)));
    assert!(ops.iter().any(|o| matches!(o, SvgStreamOp::PopClip)));
    assert!(ops.iter().any(|o| matches!(o, SvgStreamOp::PopLayer)));
}

#[test]
fn adversarial_validation_rejects_every_malformed_extended_stream() {
    let f = |v: f32| v.to_bits();
    let lin_hdr = |slot: u32, spread: u32| -> Vec<u32> {
        vec![
            OP_BEGIN_LINEAR_GRADIENT,
            slot,
            spread,
            f(0.0), f(0.0), f(10.0), f(10.0),
            f(1.0), f(0.0), f(0.0), f(1.0), f(0.0), f(0.0),
        ]
    };
    let stop = |off: f32, c: u32| -> Vec<u32> { vec![OP_GRADIENT_STOP, f(off), c] };
    let paint = |flags: u32, fill: u32, stroke: u32, sw: f32| -> Vec<u32> {
        vec![OP_PAINT_PATH, flags, fill, stroke, f(sw)]
    };

    // Baseline valid linear gradient fill (sanity check).
    let mut ok = vec![OP_MOVE_TO, f(0.0), f(0.0), OP_CLOSE];
    ok.extend(lin_hdr(GRADIENT_SLOT_FILL, SPREAD_PAD));
    ok.extend(stop(0.0, 0xFF00_00FF));
    ok.extend(stop(1.0, 0xFFFF_0000));
    ok.extend(paint(PAINT_FILL | PAINT_FILL_GRADIENT, 0, 0, 0.0));
    assert!(SvgPicture::validate(&build_raw(6, &ok)));

    // 1. Gradient with 0 stops and 1 stop.
    {
        let mut w = vec![OP_CLOSE];
        w.extend(lin_hdr(GRADIENT_SLOT_FILL, SPREAD_PAD));
        w.extend(paint(PAINT_FILL | PAINT_FILL_GRADIENT, 0, 0, 0.0));
        assert!(!SvgPicture::validate(&build_raw(3, &w)), "0 stops must fail");

        let mut w1 = vec![OP_CLOSE];
        w1.extend(lin_hdr(GRADIENT_SLOT_FILL, SPREAD_PAD));
        w1.extend(stop(0.0, 0xFFFF_FFFF));
        w1.extend(paint(PAINT_FILL | PAINT_FILL_GRADIENT, 0, 0, 0.0));
        assert!(!SvgPicture::validate(&build_raw(4, &w1)), "1 stop must fail");
    }

    // 2. Gradient with MAX_SVG_GRADIENT_STOPS + 1 stops.
    {
        let mut w = vec![OP_CLOSE];
        w.extend(lin_hdr(GRADIENT_SLOT_FILL, SPREAD_PAD));
        for i in 0..=MAX_SVG_GRADIENT_STOPS {
            let t = (i as f32) / (MAX_SVG_GRADIENT_STOPS as f32);
            w.extend(stop(t.min(1.0), 0xFFFF_FFFF));
        }
        w.extend(paint(PAINT_FILL | PAINT_FILL_GRADIENT, 0, 0, 0.0));
        assert!(
            !SvgPicture::validate(&build_raw((3 + MAX_SVG_GRADIENT_STOPS + 1) as u32, &w)),
            "65 stops must fail"
        );
    }

    // 3. Unsorted stops and offset > 1.0.
    {
        let mut w = vec![OP_CLOSE];
        w.extend(lin_hdr(GRADIENT_SLOT_FILL, SPREAD_PAD));
        w.extend(stop(0.6, 0xFFFF_FFFF));
        w.extend(stop(0.4, 0xFF00_0000));
        w.extend(paint(PAINT_FILL | PAINT_FILL_GRADIENT, 0, 0, 0.0));
        assert!(!SvgPicture::validate(&build_raw(5, &w)), "unsorted stops must fail");

        let mut w2 = vec![OP_CLOSE];
        w2.extend(lin_hdr(GRADIENT_SLOT_FILL, SPREAD_PAD));
        w2.extend(stop(0.0, 0xFFFF_FFFF));
        w2.extend(stop(1.01, 0xFF00_0000));
        w2.extend(paint(PAINT_FILL | PAINT_FILL_GRADIENT, 0, 0, 0.0));
        assert!(!SvgPicture::validate(&build_raw(5, &w2)), "offset > 1 must fail");
    }

    // 4. Duplicate fill gradient on one shape.
    {
        let mut w = vec![OP_CLOSE];
        w.extend(lin_hdr(GRADIENT_SLOT_FILL, SPREAD_PAD));
        w.extend(stop(0.0, 0xFFFF_FFFF));
        w.extend(stop(1.0, 0xFF00_0000));
        w.extend(lin_hdr(GRADIENT_SLOT_FILL, SPREAD_PAD));
        w.extend(stop(0.0, 0xFFFF_FFFF));
        w.extend(stop(1.0, 0xFF00_0000));
        w.extend(paint(PAINT_FILL | PAINT_FILL_GRADIENT, 0, 0, 0.0));
        assert!(!SvgPicture::validate(&build_raw(8, &w)), "duplicate fill gradient must fail");
    }

    // 5. Missing gradient when flag set; stray gradient when flag clear; non-zero fill word; mutual exclusion.
    {
        let mut missing = vec![OP_CLOSE];
        missing.extend(paint(PAINT_FILL | PAINT_FILL_GRADIENT, 0, 0, 0.0));
        assert!(!SvgPicture::validate(&build_raw(2, &missing)), "missing fill gradient must fail");

        let mut stray = vec![OP_CLOSE];
        stray.extend(lin_hdr(GRADIENT_SLOT_FILL, SPREAD_PAD));
        stray.extend(stop(0.0, 0xFFFF_FFFF));
        stray.extend(stop(1.0, 0xFF00_0000));
        stray.extend(paint(PAINT_FILL, 0xFFFF_0000, 0, 0.0));
        assert!(!SvgPicture::validate(&build_raw(5, &stray)), "stray fill gradient must fail");

        let mut nonzero_word = vec![OP_CLOSE];
        nonzero_word.extend(lin_hdr(GRADIENT_SLOT_FILL, SPREAD_PAD));
        nonzero_word.extend(stop(0.0, 0xFFFF_FFFF));
        nonzero_word.extend(stop(1.0, 0xFF00_0000));
        nonzero_word.extend(paint(PAINT_FILL | PAINT_FILL_GRADIENT, 1, 0, 0.0));
        assert!(!SvgPicture::validate(&build_raw(5, &nonzero_word)), "non-zero fill with gradient must fail");

        let mut mutex_fill = vec![OP_CLOSE];
        mutex_fill.extend(lin_hdr(GRADIENT_SLOT_FILL, SPREAD_PAD));
        mutex_fill.extend(stop(0.0, 0xFFFF_FFFF));
        mutex_fill.extend(stop(1.0, 0xFF00_0000));
        mutex_fill.extend(paint(PAINT_FILL | PAINT_FILL_GRADIENT | PAINT_FILL_CURRENT_COLOR, 0, 0, 0.0));
        assert!(!SvgPicture::validate(&build_raw(5, &mutex_fill)), "FILL_GRADIENT | FILL_CURRENT_COLOR must fail");

        let mut mutex_stroke = vec![OP_CLOSE];
        mutex_stroke.extend(lin_hdr(GRADIENT_SLOT_STROKE, SPREAD_PAD));
        mutex_stroke.extend(stop(0.0, 0xFFFF_FFFF));
        mutex_stroke.extend(stop(1.0, 0xFF00_0000));
        mutex_stroke.extend(paint(PAINT_STROKE | PAINT_STROKE_GRADIENT | PAINT_STROKE_CURRENT_COLOR, 0, 0, 1.0));
        assert!(!SvgPicture::validate(&build_raw(5, &mutex_stroke)), "STROKE_GRADIENT | STROKE_CURRENT_COLOR must fail");
    }

    // 6. Invalid slot > 1, spread > 2, negative radial r/fr, stray stop.
    {
        let mut bad_slot = vec![OP_CLOSE];
        bad_slot.extend(lin_hdr(2, SPREAD_PAD));
        bad_slot.extend(stop(0.0, 0xFFFF_FFFF));
        bad_slot.extend(stop(1.0, 0xFF00_0000));
        bad_slot.extend(paint(PAINT_FILL | PAINT_FILL_GRADIENT, 0, 0, 0.0));
        assert!(!SvgPicture::validate(&build_raw(5, &bad_slot)), "slot > 1 must fail");

        let mut bad_spread = vec![OP_CLOSE];
        bad_spread.extend(lin_hdr(GRADIENT_SLOT_FILL, 3));
        bad_spread.extend(stop(0.0, 0xFFFF_FFFF));
        bad_spread.extend(stop(1.0, 0xFF00_0000));
        bad_spread.extend(paint(PAINT_FILL | PAINT_FILL_GRADIENT, 0, 0, 0.0));
        assert!(!SvgPicture::validate(&build_raw(5, &bad_spread)), "spread > 2 must fail");

        let mut neg_r = vec![
            OP_CLOSE,
            OP_BEGIN_RADIAL_GRADIENT, GRADIENT_SLOT_FILL, SPREAD_REPEAT,
            f(5.0), f(5.0), f(-1.0), f(5.0), f(5.0), f(0.0),
            f(1.0), f(0.0), f(0.0), f(1.0), f(0.0), f(0.0),
        ];
        neg_r.extend(stop(0.0, 0xFFFF_FFFF));
        neg_r.extend(stop(1.0, 0xFF00_0000));
        neg_r.extend(paint(PAINT_FILL | PAINT_FILL_GRADIENT, 0, 0, 0.0));
        assert!(!SvgPicture::validate(&build_raw(5, &neg_r)), "negative radial r must fail");

        let mut stray_stop = vec![OP_CLOSE];
        stray_stop.extend(stop(0.5, 0xFFFF_FFFF));
        stray_stop.extend(paint(PAINT_FILL, 0xFFFF_0000, 0, 0.0));
        assert!(!SvgPicture::validate(&build_raw(3, &stray_stop)), "stray stop must fail");
    }

    // 7. Clip and Layer scope invariants: empty clip, misnested, unbalanced, depth > 32, no-op layer, non-canonical shadow.
    {
        // Empty clip path.
        assert!(!SvgPicture::validate(&build_raw(2, &[OP_PUSH_CLIP, 0, OP_POP_CLIP])));
        // Invalid even_odd > 1.
        assert!(!SvgPicture::validate(&build_raw(3, &[OP_CLOSE, OP_PUSH_CLIP, 2, OP_POP_CLIP])));
        // Misnested PushClip + PopLayer.
        assert!(!SvgPicture::validate(&build_raw(3, &[OP_CLOSE, OP_PUSH_CLIP, 0, OP_POP_LAYER])));
        // Misnested PushLayer + PopClip.
        let push_op = [OP_PUSH_LAYER, f(0.5), f(0.0), f(0.0), f(0.0), f(0.0), 0];
        let mut mis = push_op.to_vec();
        mis.push(OP_POP_CLIP);
        assert!(!SvgPicture::validate(&build_raw(2, &mis)));
        // Unclosed scope.
        assert!(!SvgPicture::validate(&build_raw(1, &push_op)));
        // Depth > MAX_SVG_SCOPE_DEPTH (33 nested layers).
        let mut deep = Vec::new();
        for _ in 0..=MAX_SVG_SCOPE_DEPTH {
            deep.extend_from_slice(&push_op);
        }
        deep.extend(std::iter::repeat_n(OP_POP_LAYER, MAX_SVG_SCOPE_DEPTH + 1));
        assert!(!SvgPicture::validate(&build_raw(((MAX_SVG_SCOPE_DEPTH + 1) * 2) as u32, &deep)));
        // Exact depth == MAX_SVG_SCOPE_DEPTH succeeds!
        let mut exact_deep = Vec::new();
        for _ in 0..MAX_SVG_SCOPE_DEPTH {
            exact_deep.extend_from_slice(&push_op);
        }
        exact_deep.extend(std::iter::repeat_n(OP_POP_LAYER, MAX_SVG_SCOPE_DEPTH));
        assert!(SvgPicture::validate(&build_raw((MAX_SVG_SCOPE_DEPTH * 2) as u32, &exact_deep)));

        // No-op PushLayer (opacity=1, blur=0, shadow=0).
        let noop_layer = [OP_PUSH_LAYER, f(1.0), f(0.0), f(0.0), f(0.0), f(0.0), 0, OP_POP_LAYER];
        assert!(!SvgPicture::validate(&build_raw(2, &noop_layer)));
        // Opacity > 1.0.
        let over_op = [OP_PUSH_LAYER, f(1.1), f(0.0), f(0.0), f(0.0), f(0.0), 0, OP_POP_LAYER];
        assert!(!SvgPicture::validate(&build_raw(2, &over_op)));
        // Non-canonical shadow fields when shadow_color.a == 0.
        let bad_shadow_dx = [OP_PUSH_LAYER, f(0.5), f(0.0), f(1.0), f(0.0), f(0.0), 0, OP_POP_LAYER];
        assert!(!SvgPicture::validate(&build_raw(2, &bad_shadow_dx)));
        let bad_shadow_rgb = [OP_PUSH_LAYER, f(0.5), f(0.0), f(0.0), f(0.0), f(0.0), 0x0000_00FF, OP_POP_LAYER];
        assert!(!SvgPicture::validate(&build_raw(2, &bad_shadow_rgb)));

        // Upper-bound DoS guards on PushLayer filter sigmas and shadow offsets.
        let ok_max_sigma = [
            OP_PUSH_LAYER, f(1.0), f(MAX_SVG_FILTER_SIGMA),
            f(1.0e7), f(-1.0e7), f(MAX_SVG_FILTER_SIGMA), 0xFF00_0000, OP_POP_LAYER,
        ];
        assert!(SvgPicture::validate(&build_raw(2, &ok_max_sigma)));
        for bad in [
            [OP_PUSH_LAYER, f(1.0), f(MAX_SVG_FILTER_SIGMA + 1.0), f(0.0), f(0.0), f(0.0), 0, OP_POP_LAYER],
            [OP_PUSH_LAYER, f(1.0), f(f32::MAX), f(0.0), f(0.0), f(0.0), 0, OP_POP_LAYER],
            [OP_PUSH_LAYER, f(1.0), f(0.0), f(0.0), f(0.0), f(MAX_SVG_FILTER_SIGMA + 1.0), 0xFF00_0000, OP_POP_LAYER],
            [OP_PUSH_LAYER, f(1.0), f(0.0), f(1.0e7 + 1.0), f(0.0), f(1.0), 0xFF00_0000, OP_POP_LAYER],
            [OP_PUSH_LAYER, f(1.0), f(0.0), f(-1.0e7 - 1.0), f(0.0), f(1.0), 0xFF00_0000, OP_POP_LAYER],
            [OP_PUSH_LAYER, f(1.0), f(0.0), f(0.0), f(f32::MAX), f(1.0), 0xFF00_0000, OP_POP_LAYER],
        ] {
            assert!(!SvgPicture::validate(&build_raw(2, &bad)), "oversized PushLayer params must fail");
        }
    }

    // 8. Dash invariants: zero-length dash, > 16 pairs, dash without stroke, offset without pairs, duplicate offset.
    {
        let mut zero_dash = vec![OP_CLOSE, OP_STROKE_DASH_PAIR, f(0.0), f(0.0)];
        zero_dash.extend(paint(PAINT_STROKE, 0, 0xFFFF_0000, 2.0));
        assert!(!SvgPicture::validate(&build_raw(3, &zero_dash)), "all-zero dash must fail");

        let mut dash_no_stroke = vec![OP_CLOSE, OP_STROKE_DASH_PAIR, f(4.0), f(2.0)];
        dash_no_stroke.extend(paint(PAINT_FILL, 0xFFFF_0000, 0, 0.0));
        assert!(!SvgPicture::validate(&build_raw(3, &dash_no_stroke)), "dash without stroke must fail");

        let mut offset_only = vec![OP_CLOSE, OP_STROKE_DASH_OFFSET, f(1.0)];
        offset_only.extend(paint(PAINT_STROKE, 0, 0xFFFF_0000, 2.0));
        assert!(!SvgPicture::validate(&build_raw(3, &offset_only)), "dash offset without pairs must fail");

        let mut dup_offset = vec![
            OP_CLOSE,
            OP_STROKE_DASH_PAIR, f(4.0), f(2.0),
            OP_STROKE_DASH_OFFSET, f(1.0),
            OP_STROKE_DASH_OFFSET, f(2.0),
        ];
        dup_offset.extend(paint(PAINT_STROKE, 0, 0xFFFF_0000, 2.0));
        assert!(!SvgPicture::validate(&build_raw(5, &dup_offset)), "duplicate dash offset must fail");

        let mut too_many_dash = vec![OP_CLOSE];
        for _ in 0..=MAX_SVG_DASH_PAIRS {
            too_many_dash.extend_from_slice(&[OP_STROKE_DASH_PAIR, f(2.0), f(2.0)]);
        }
        too_many_dash.extend(paint(PAINT_STROKE, 0, 0xFFFF_0000, 2.0));
        assert!(
            !SvgPicture::validate(&build_raw((2 + MAX_SVG_DASH_PAIRS + 1) as u32, &too_many_dash)),
            "17 dash pairs must fail"
        );
    }

    // Sanity check valid clip + stroke dash + gradient via flat words.
    let mut valid_combo = vec![
        OP_MOVE_TO, f(0.0), f(0.0), OP_LINE_TO, f(50.0), f(50.0), OP_CLOSE,
        OP_PUSH_CLIP, 1,
        OP_MOVE_TO, f(0.0), f(0.0), OP_LINE_TO, f(50.0), f(50.0),
        OP_STROKE_DASH_PAIR, f(4.0), f(2.0),
        OP_STROKE_DASH_OFFSET, f(1.0),
    ];
    valid_combo.extend(paint(PAINT_STROKE | PAINT_EVEN_ODD, 0, 0xFFFF_0000, 2.0));
    valid_combo.push(OP_POP_CLIP);
    assert!(SvgPicture::validate(&build_raw(10, &valid_combo)));
}

#[test]
fn inline_svg_defs_emission_and_prefix_scoping() {
    let pic = rich_illustration();
    let html_owned = pic.to_inline_svg_html(100.0, 100.0, Some(ColorRgba::rgb(10, 20, 30)));
    assert!(html_owned.contains("<defs>"), "{html_owned}");
    assert!(html_owned.contains("</defs>"), "{html_owned}");
    assert!(html_owned.contains("<linearGradient id=\"nv-"), "{html_owned}");
    assert!(html_owned.contains("spreadMethod=\"reflect\""), "{html_owned}");
    assert!(html_owned.contains("gradientTransform=\"matrix("), "{html_owned}");
    assert!(html_owned.contains("<radialGradient id=\"nv-"), "{html_owned}");
    assert!(html_owned.contains("spreadMethod=\"repeat\""), "{html_owned}");
    assert!(html_owned.contains("fr=\"5\""), "{html_owned}");
    assert!(html_owned.contains("<clipPath id=\"nv-"), "{html_owned}");
    assert!(html_owned.contains("clip-rule=\"evenodd\""), "{html_owned}");
    assert!(html_owned.contains("<filter id=\"nv-"), "{html_owned}");
    assert!(
        html_owned.contains("filterUnits=\"userSpaceOnUse\" x=\"-24\" y=\"-25\" width=\"148\" height=\"150\""),
        "filter must expand userSpaceOnUse bounds by blur + drop shadow pad: {html_owned}"
    );
    assert!(html_owned.contains("<feGaussianBlur stdDeviation=\"2\"/>"), "{html_owned}");
    assert!(html_owned.contains("<feDropShadow dx=\"3\" dy=\"4\" stdDeviation=\"5\" flood-color=\"#0a141e\""), "{html_owned}");
    assert!(html_owned.contains("stroke-dasharray=\"6 3 2 3\""), "{html_owned}");
    assert!(html_owned.contains("stroke-dashoffset=\"1.5\""), "{html_owned}");
    assert!(html_owned.contains("opacity=\"0.85\""), "{html_owned}");

    // Owned items emitter and zero-copy flat view emitter produce identical HTML.
    let mut words = Vec::new();
    assert!(pic.write_words(&mut words));
    let from_words = SvgPicture::from_words(&words).expect("valid words");
    assert_eq!(
        from_words.to_inline_svg_html(100.0, 100.0, Some(ColorRgba::rgb(10, 20, 30))),
        html_owned
    );

    // Custom prefix scoping + XSS sanitization.
    let mut custom = String::new();
    from_words.write_svg_children_current_color_with_prefix_into("node_42\"><script>", &mut custom);
    assert!(custom.contains("id=\"node_42script-g0\""), "{custom}");
    assert!(custom.contains("fill=\"url(#node_42script-g0)\""), "{custom}");
    assert!(!custom.contains("<script>"), "XSS characters must be stripped from id_prefix");

    // Plain icon emits ZERO `<defs>`.
    let plain = SvgPicture::from_paths(24.0, 24.0, &["M2 2 L22 22 Z"]);
    assert!(!plain.has_defs());
    let plain_html = plain.to_inline_svg_html(24.0, 24.0, None);
    assert!(!plain_html.contains("<defs>"), "{plain_html}");

    // Opacity-only layer needs NO `<defs>` and sets `has_defs() == false`.
    let op_only = SvgPicture::from_items(
        (0.0, 0.0, 24.0, 24.0),
        vec![SvgItem::Layer {
            effect: LayerEffect::opacity(0.5),
            children: Arc::from([SvgItem::Shape(VectorShape::filled(
                rect_cmds(0.0, 0.0, 10.0, 10.0),
                ColorRgba::BLACK,
            ))]),
        }],
    );
    assert!(!op_only.has_defs());
    let op_html = op_only.to_inline_svg_html(24.0, 24.0, None);
    assert!(!op_html.contains("<defs>"), "{op_html}");
    assert!(op_html.contains("<g opacity=\"0.5\">"), "{op_html}");

    // Extreme filter padding clamps endpoints independently so `[vx, vx + vw]` always stays covered.
    let huge_pad = SvgPicture::from_items(
        (100.0, 200.0, 50.0, 60.0),
        vec![SvgItem::Layer {
            effect: LayerEffect::drop_shadow(DropShadow {
                dx: 1.0e7,
                dy: 1.0e7,
                sigma: 200.0,
                color: ColorRgba::BLACK,
            }),
            children: Arc::from([SvgItem::Shape(VectorShape::filled(
                rect_cmds(100.0, 200.0, 50.0, 60.0),
                ColorRgba::BLACK,
            ))]),
        }],
    );
    let huge_html = huge_pad.to_inline_svg_html(50.0, 60.0, None);
    assert!(
        huge_html.contains("filterUnits=\"userSpaceOnUse\" x=\"-10000000\" y=\"-10000000\" width=\"20000000\" height=\"20000000\""),
        "clamped filter box must cover full [-1e7, +1e7] range around viewBox: {huge_html}"
    );
}

#[cfg(feature = "markup")]
#[test]
fn figma_illustration_markup_parses_and_roundtrips() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 120 80">
      <defs>
        <linearGradient id="baseStops">
          <stop offset="0%" stop-color="#ff0080"/>
          <stop offset="100%" stop-color="#00c8ff" stop-opacity="0.5"/>
        </linearGradient>
        <linearGradient id="gradBox" xlink:href="#baseStops" x1="0" y1="0" x2="1" y2="0" spreadMethod="reflect"/>
        <radialGradient id="gradStroke" gradientUnits="userSpaceOnUse" cx="60" cy="40" r="30" fx="50" fy="35" fr="4" gradientTransform="translate(2 3)">
          <stop offset="0" stop-color="white"/>
          <stop offset="1" stop-color="#112233"/>
        </radialGradient>
        <clipPath id="clipCard" clipPathUnits="userSpaceOnUse">
          <rect x="4" y="4" width="112" height="72" rx="8" clip-rule="evenodd"/>
        </clipPath>
        <filter id="cardShadow">
          <feGaussianBlur stdDeviation="1.5"/>
          <feDropShadow dx="2" dy="4" stdDeviation="3" flood-color="#000000" flood-opacity="0.25"/>
        </filter>
      </defs>
      <g clip-path="url(#clipCard)" filter="url(#cardShadow)" opacity="0.9">
        <rect x="10" y="10" width="100" height="60" fill="url(#gradBox)" stroke="url(#gradStroke)" stroke-width="2" stroke-dasharray="5 3 2" stroke-dashoffset="1.5"/>
      </g>
    </svg>"##;

    let pic = SvgPicture::from_markup(svg).expect("figma svg must parse");
    assert!(pic.has_defs());
    assert_eq!(pic.shape_count(), 1);

    let mut words = Vec::new();
    assert!(pic.write_words(&mut words), "parsed figma svg must intern cleanly");
    let decoded = SvgPicture::from_words(&words).expect("re-validated");
    assert_eq!(decoded, pic);

    let shapes = decoded.shapes();
    let s = &shapes[0];
    // Horizontal objectBoundingBox linear gradient on rect(10, 10, 100, 60) folds cleanly to x1=10..x2=110.
    match s.fill_gradient.as_ref().expect("fill gradient") {
        Gradient::Linear(g) => {
            assert!((g.x1 - 10.0).abs() < 1e-4 && (g.x2 - 110.0).abs() < 1e-4);
            assert_eq!(g.spread, SpreadMethod::Reflect);
            assert_eq!(g.stops.len(), 2);
            assert_eq!(g.stops[0].color, ColorRgba::rgb(255, 0, 128));
            assert_eq!(g.stops[1].color, ColorRgba::rgba(0, 200, 255, 128));
        }
        other => panic!("expected linear gradient, got {other:?}"),
    }
    match s.stroke_gradient.as_ref().expect("stroke gradient") {
        Gradient::Radial(g) => {
            assert_eq!((g.cx, g.cy, g.r, g.fx, g.fy, g.fr), (60.0, 40.0, 30.0, 50.0, 35.0, 4.0));
            assert_eq!(g.transform, Affine2D::new(1.0, 0.0, 0.0, 1.0, 2.0, 3.0));
        }
        other => panic!("expected radial gradient, got {other:?}"),
    }
    // Odd dash array `5 3 2` duplicates per SVG spec to `5 3 2 5 3 2` -> 3 pairs.
    let dash = s.stroke_dash.as_ref().expect("stroke dash");
    assert_eq!(dash.pairs.as_ref(), &[(5.0, 3.0), (2.0, 5.0), (3.0, 2.0)]);
    assert_eq!(dash.offset, 1.5);

    let html = decoded.to_inline_svg_html(120.0, 80.0, None);
    assert!(html.contains("<defs>"), "{html}");
    assert!(html.contains("<linearGradient"), "{html}");
    assert!(html.contains("<radialGradient"), "{html}");
    assert!(html.contains("<clipPath"), "{html}");
    assert!(html.contains("<filter"), "{html}");
}
