//! Comprehensive `NVLT` v2 feature, validator, and zero-allocation (`CountingAlloc == 0`) tests:
//! Lottie 2.0 property slots, named markers, stroke dashes, linear & radial gradients (static +
//! keyframed + alpha stops + focal points), alpha/inverted-alpha track mattes, and RTL mirroring.

use nativeview_abi::{ColorRgba, Key64};
use nativeview_lottie::policy::{
    LOTTIE_COMP_WORDS, LOTTIE_HEADER_WORDS, LOTTIE_LAYER_WORDS, LOTTIE_SHAPE_GROUP_START,
    LOTTIE_SLOT_COLOR, LOTTIE_SLOT_SCALAR,
};
use nativeview_lottie::{
    compute_lottie_content_hash, validate_lottie_slot_overrides_words, validate_lottie_words,
    DrawPaint, GradientStopInput, LottieAsset, LottieBuilder, LottieConfig, LottieDashItem,
    LottieDashKind, LottieEvalOptions, LottieEvalScratch, LottieFillRule, LottieFit,
    LottieGradientKind, LottieLoopMode, LottieMatteMode, LottiePlaybackState, LottieSlotOverrides,
    LottieSpec, LottieStrokeCap, LottieStrokeJoin, PathCmd, TransformTracks,
    LOTTIE_REDUCED_MOTION_BIT,
};
use nativeview_store::Rgba;
use nativeview_test_support::measure_allocs;

nativeview_test_support::install_counting_allocator!();

const FULL_V2_JSON: &str = r##"{
  "v": "5.12.0",
  "fr": 60,
  "ip": 0,
  "op": 60,
  "w": 120,
  "h": 120,
  "markers": [
    { "cm": "idle", "tm": 0, "dr": 20 },
    { "cm": "action", "tm": 20, "dr": 40 }
  ],
  "slots": {
    "color.primary": { "p": { "a": 0, "k": [0.1, 0.2, 0.9, 1] } },
    "style.solid": { "p": { "a": 0, "k": 100 } },
    "style.outline.width": { "p": { "a": 0, "k": 4 } }
  },
  "layers": [
    {
      "ty": 4,
      "ind": 10,
      "td": 1,
      "ip": 0,
      "op": 60,
      "ks": { "p": {"a":0,"k":[60,60]}, "a": {"a":0,"k":[0,0]}, "s": {"a":0,"k":[100,100]}, "r": {"a":0,"k":0}, "o": {"a":0,"k":100} },
      "shapes": [{
        "ty": "gr",
        "it": [
          { "ty": "el", "p": {"a":0,"k":[0,0]}, "s": {"a":0,"k":[80,80]} },
          { "ty": "fl", "c": {"a":0,"k":[1,1,1,1]}, "o": {"a":0,"k":100}, "r": 1 },
          { "ty": "tr", "p": {"a":0,"k":[0,0]}, "a": {"a":0,"k":[0,0]}, "s": {"a":0,"k":[100,100]}, "r": {"a":0,"k":0}, "o": {"a":0,"k":100} }
        ]
      }]
    },
    {
      "ty": 4,
      "ind": 11,
      "tt": 1,
      "ip": 0,
      "op": 60,
      "ks": { "p": {"a":0,"k":[60,60]}, "a": {"a":0,"k":[0,0]}, "s": {"a":0,"k":[100,100]}, "r": {"a":0,"k":0}, "o": {"a":0,"k":100} },
      "shapes": [{
        "ty": "gr",
        "it": [
          { "ty": "rc", "p": {"a":0,"k":[0,0]}, "s": {"a":0,"k":[100,100]}, "r": {"a":0,"k":8} },
          {
            "ty": "gf",
            "t": 2,
            "s": {"a":0,"k":[0,0]},
            "e": {"a":0,"k":[50,0]},
            "h": {"a":0,"k":50},
            "a": {"a":0,"k":90},
            "o": {"a":0,"k":100},
            "r": 1,
            "g": {
              "p": 2,
              "k": {
                "a": 1,
                "k": [
                  { "t": 0, "s": [0, 1, 0, 0, 1, 0, 0, 1, 0, 1, 1, 0.5] },
                  { "t": 60, "s": [0, 0, 1, 0, 1, 1, 1, 0, 0, 1, 1, 1.0] }
                ]
              }
            }
          },
          { "ty": "tr", "p": {"a":0,"k":[0,0]}, "a": {"a":0,"k":[0,0]}, "s": {"a":0,"k":[100,100]}, "r": {"a":0,"k":0}, "o": {"a":0,"k":100} }
        ]
      }]
    },
    {
      "ty": 4,
      "ind": 12,
      "ip": 0,
      "op": 60,
      "ks": { "p": {"a":0,"k":[30,60]}, "a": {"a":0,"k":[0,0]}, "s": {"a":0,"k":[100,100]}, "r": {"a":0,"k":0}, "o": {"a":0,"k":100} },
      "shapes": [{
        "ty": "gr",
        "it": [
          { "ty": "rc", "p": {"a":0,"k":[0,0]}, "s": {"a":0,"k":[30,30]}, "r": {"a":0,"k":0} },
          { "ty": "fl", "c": {"sid": "color.primary", "a":0,"k":[0,0,0,1]}, "o": {"sid": "style.solid", "a":0,"k":50}, "r": 1 },
          {
            "ty": "st",
            "c": {"sid": "color.primary", "a":0,"k":[0,0,0,1]},
            "o": {"a":0,"k":100},
            "w": {"sid": "style.outline.width", "a":0,"k":2},
            "lc": 2, "lj": 2, "ml": 4,
            "d": [
              { "n": "d", "v": {"a":0,"k":8} },
              { "n": "g", "v": {"a":0,"k":4} },
              { "n": "o", "v": {"a":1,"k":[{"t":0,"s":[0]},{"t":60,"s":[12]}]} }
            ]
          },
          { "ty": "tr", "p": {"a":0,"k":[0,0]}, "a": {"a":0,"k":[0,0]}, "s": {"a":0,"k":[100,100]}, "r": {"a":0,"k":0}, "o": {"a":0,"k":100} }
        ]
      }]
    }
  ]
}"##;

#[test]
fn v2_markers_slots_gradients_dashes_mattes_and_zero_alloc() {
    let asset = LottieAsset::from_json(FULL_V2_JSON).expect("parse v2 JSON");
    let hdr = asset.header();
    assert_eq!(hdr.marker_count, 2);
    assert_eq!(hdr.slot_count, 3);
    assert_eq!(hdr.gradient_count, 1);
    assert_eq!(hdr.dash_count, 2);

    // Markers binary search + LottieSpec::marker helper.
    let m_idle = asset.marker("idle").expect("idle marker");
    assert_eq!(m_idle.time, 0.0);
    assert_eq!(m_idle.duration, 20.0);
    let m_action = asset.marker("action").expect("action marker");
    assert_eq!(m_action.time, 20.0);
    assert_eq!(m_action.end_frame(), 60.0);
    assert!(asset.marker("missing").is_none());

    let spec = LottieSpec::new(asset.clone()).marker(&asset, "action");
    assert_eq!(spec.start_frame, 20.0);
    assert_eq!(spec.end_frame, 60.0);

    // Slot overrides resource: dedup, sorted O(log N) lookup, validation.
    let overrides = LottieSlotOverrides::new()
        .with_color("color.primary", ColorRgba::rgba(255, 64, 32, 128))
        .with_scalar("style.solid", 50.0)
        .with_scalar("style.outline.width", 10.0)
        .build();
    assert!(validate_lottie_slot_overrides_words(overrides.as_words()));
    let sv = overrides.view();
    assert_eq!(sv.len(), 3);
    let (kind_c, vals_c) = sv.get(Key64::of("color.primary")).expect("color slot");
    assert_eq!(kind_c, LOTTIE_SLOT_COLOR);
    assert!((vals_c[0] - 1.0).abs() < 1e-3);
    assert!((vals_c[3] - 128.0 / 255.0).abs() < 1e-3);
    let (kind_s, vals_s) = sv.get(Key64::of("style.outline.width")).expect("width slot");
    assert_eq!(kind_s, LOTTIE_SLOT_SCALAR);
    assert_eq!(vals_s[0], 10.0);

    let view = asset.view();
    let mut scratch = LottieEvalScratch::with_capacity(64, 512);
    let opts = LottieEvalOptions {
        slots: Some(sv),
        primary_color: Some(ColorRgba::rgb(0, 255, 0)), // overridden by explicit slot
        mirror_x: true,
    };

    // Warm up on frame 30.
    scratch.evaluate_frame_with_options(view, 30.0, opts);

    // Inspect evaluated commands:
    // Layer 12 (bottom, ind=12): Fill + dashed Stroke
    // Layer 11 (top, ind=11, tt=1 -> matte ind=10): BeginMatteLayer, GradientFill, BeginMatteMask{false}, Fill, EndMatteLayer
    let cmds = scratch.commands();
    assert!(
        cmds.iter().any(|c| matches!(c.paint, DrawPaint::BeginMatteLayer)),
        "expected BeginMatteLayer"
    );
    assert!(
        cmds.iter()
            .any(|c| matches!(c.paint, DrawPaint::BeginMatteMask { inverted: false })),
        "expected BeginMatteMask(inverted=false)"
    );
    assert!(
        cmds.iter().any(|c| matches!(c.paint, DrawPaint::EndMatteLayer)),
        "expected EndMatteLayer"
    );

    // Check color slot override (explicit slot wins over primary_color) and alpha multiplication:
    // style.solid = 50% (0.5) * color.alpha (128/255 ≈ 0.502) * 255 ≈ 64
    let fill_cmd = cmds
        .iter()
        .find_map(|c| match c.paint {
            DrawPaint::Fill { color, .. } if color.r == 255 && color.g == 64 => Some(color),
            _ => None,
        })
        .expect("expected slot-overridden fill");
    assert!((i32::from(fill_cmd.a) - 64).abs() <= 2, "got alpha {}", fill_cmd.a);

    // Check dashed stroke with width overridden to 10.0 and animated offset at frame 30 (= 6.0).
    let stroke_cmd = cmds
        .iter()
        .find_map(|c| match c.paint {
            DrawPaint::Stroke {
                width,
                dash_start,
                dash_end,
                dash_offset,
                ..
            } => Some((width, dash_start, dash_end, dash_offset)),
            _ => None,
        })
        .expect("expected dashed stroke");
    assert!((stroke_cmd.0 - 10.0).abs() < 1e-3);
    assert_eq!(scratch.dashes_for(stroke_cmd.1, stroke_cmd.2), &[8.0, 4.0]);
    assert!((stroke_cmd.3 - 6.0).abs() < 1e-3);

    // Check radial gradient focal point (h=50%, a=90deg, start=[60,60], end=[110,60] mirrored -> start=[60,60], end=[10,60], focal=[60,85]).
    let grad_cmd = cmds
        .iter()
        .find_map(|c| match c.paint {
            DrawPaint::GradientFill {
                kind,
                start,
                end,
                focal,
                stop_start,
                stop_end,
                ..
            } => Some((kind, start, end, focal, stop_start, stop_end)),
            _ => None,
        })
        .expect("expected radial gradient fill");
    assert_eq!(grad_cmd.0, LottieGradientKind::Radial);
    assert!((grad_cmd.1[0] - 60.0).abs() < 1e-3);
    assert!((grad_cmd.2[0] - 10.0).abs() < 1e-3, "mirrored end X should be 120 - 110 = 10");
    assert!((grad_cmd.3[0] - 60.0).abs() < 1e-3);
    assert!((grad_cmd.3[1] - 85.0).abs() < 1e-3);
    let stops = scratch.gradient_stops_for(grad_cmd.4, grad_cmd.5);
    assert_eq!(stops.len(), 2);
    // At frame 30 (midpoint): stop 0 interpolates red->green (128,128,0,255); stop 1 alpha interpolates 0.5->1.0 (~191).
    assert!((i32::from(stops[0].color.r) - 128).abs() <= 2);
    assert!((i32::from(stops[0].color.g) - 128).abs() <= 2);
    assert!((i32::from(stops[1].color.a) - 191).abs() <= 2);

    // RTL mirroring flips layer 12 center from x=30 to x=90.
    let first_fill_cmd = cmds
        .iter()
        .find(|c| matches!(c.paint, DrawPaint::Fill { color, .. } if color.r == 255))
        .unwrap();
    let xs: Vec<f32> = scratch
        .path_cmds_for(first_fill_cmd)
        .iter()
        .filter_map(|pc| match *pc {
            PathCmd::MoveTo(x, _) | PathCmd::LineTo(x, _) => Some(x),
            _ => None,
        })
        .collect();
    let avg_x = xs.iter().sum::<f32>() / (xs.len() as f32);
    assert!((avg_x - 90.0).abs() < 1e-2, "expected mirrored center x=90, got {avg_x}");

    // Strict 0-allocation per-frame evaluation check across all 60 frames with ALL v2 features!
    let (total_cmds, stats) = measure_allocs(|| {
        let mut count = 0usize;
        for f in 0..60 {
            scratch.evaluate_frame_with_options(view, f as f32, opts);
            count += scratch.commands().len();
        }
        count
    });
    assert!(total_cmds >= 360);
    assert_eq!(
        stats.allocs, 0,
        "60-frame NVLT v2 evaluation (slots+gradients+dashes+mattes+RTL) must allocate 0 bytes, got {stats:?}"
    );
}

#[test]
fn procedural_builder_v2_and_strict_validator_rejects_corrupt_v2_slabs() {
    let mut b = LottieBuilder::new(100.0, 100.0, 60.0, 0.0, 60.0);
    b.add_marker("b_end", 30.0, 30.0);
    b.add_marker("a_start", 0.0, 30.0);

    let primary_slot = b.add_color_slot("color.primary", Rgba::rgb(10, 20, 30));
    let width_slot = b.add_scalar_slot("stroke.w", 4.0);
    let grad = b.add_static_gradient(&[
        GradientStopInput::rgb(0.0, 1.0, 0.0, 0.0),
        GradientStopInput::rgb(1.0, 0.0, 0.0, 1.0),
    ]);

    let p = b.vec2(50.0, 50.0);
    let sz = b.vec2(60.0, 60.0);
    let r = b.scalar(0.0);
    let raw_c = b.color(Rgba::rgb(10, 20, 30));
    let c = b.bind_slot(raw_c, primary_slot);
    let op = b.scalar(100.0);
    let raw_w = b.scalar(4.0);
    let w = b.bind_slot(raw_w, width_slot);
    let dash_len = b.scalar(6.0);
    let s_pt = b.vec2(-30.0, 0.0);
    let e_pt = b.vec2(30.0, 0.0);

    let mask_layer = b.add_shape_layer(None, TransformTracks::default(), |sl| {
        sl.group(TransformTracks::default(), |g| {
            g.ellipse(p, sz);
            g.fill(c, op, LottieFillRule::NonZero);
        });
    });
    let content_layer = b.add_shape_layer(None, TransformTracks::default(), |sl| {
        sl.group(TransformTracks::default(), |g| {
            g.rect(p, sz, r);
            g.gradient_fill(
                LottieGradientKind::Linear,
                s_pt,
                e_pt,
                op,
                None,
                None,
                grad,
                LottieFillRule::NonZero,
            );
            g.stroke_dashed(
                c,
                op,
                w,
                LottieStrokeCap::Round,
                LottieStrokeJoin::Round,
                4.0,
                &[LottieDashItem {
                    kind: LottieDashKind::Dash,
                    track: dash_len,
                }],
                None,
            );
        });
    });
    b.set_layer_matte(content_layer, LottieMatteMode::AlphaInverted, mask_layer);

    let asset = b.build();
    assert_eq!(asset.header().marker_count, 2);
    assert_eq!(asset.header().slot_count, 2);
    assert!(asset.marker("a_start").is_some());
    assert!(asset.marker("b_end").is_some());

    // Single dash item automatically duplicates to even `[6.0, 6.0]`, and `primary_color` fallback works.
    let mut scratch = LottieEvalScratch::default();
    scratch.evaluate_frame_with_options(
        asset.view(),
        0.0,
        LottieEvalOptions {
            slots: None,
            primary_color: Some(ColorRgba::rgb(200, 100, 50)),
            mirror_x: false,
        },
    );
    let stroke = scratch
        .commands()
        .iter()
        .find_map(|cmd| match cmd.paint {
            DrawPaint::Stroke {
                color,
                dash_start,
                dash_end,
                ..
            } => Some((color, dash_start, dash_end)),
            _ => None,
        })
        .expect("stroke");
    assert_eq!(stroke.0, ColorRgba::rgb(200, 100, 50));
    assert_eq!(scratch.dashes_for(stroke.1, stroke.2), &[6.0, 6.0]);

    // Validator rejects v1 version word.
    let mut v1_bad = asset.as_words().to_vec();
    v1_bad[1] = 1;
    assert!(!validate_lottie_words(&v1_bad));

    // Validator rejects unsorted slot overrides.
    let ov = LottieSlotOverrides::new()
        .with_scalar("alpha", 1.0)
        .with_scalar("beta", 2.0)
        .build();
    let mut bad_ov = ov.as_words().to_vec();
    // Swap the two 7-word entries so keys are descending.
    for i in 0..7 {
        bad_ov.swap(4 + i, 4 + 7 + i);
    }
    assert!(!validate_lottie_slot_overrides_words(&bad_ov));
}

#[test]
fn masks_properties_subtract_lowers_to_inverted_matte() {
    let json = r#"{
      "v": "5.7.0", "fr": 60, "ip": 0, "op": 60, "w": 32, "h": 32,
      "layers": [{
        "ty": 4, "ind": 1, "ip": 0, "op": 60,
        "ks": { "p": {"a":0,"k":[0,0]}, "a": {"a":0,"k":[0,0]}, "s": {"a":0,"k":[100,100]}, "r": {"a":0,"k":0}, "o": {"a":0,"k":100} },
        "masksProperties": [{
          "mode": "s",
          "inv": false,
          "o": {"a": 0, "k": 100},
          "pt": {"a": 0, "k": {"c": true, "v": [[10,10],[22,10],[22,22],[10,22]], "i": [[0,0],[0,0],[0,0],[0,0]], "o": [[0,0],[0,0],[0,0],[0,0]]}}
        }],
        "shapes": [{
          "ty": "gr",
          "it": [
            { "ty": "rc", "p": {"a":0,"k":[16,16]}, "s": {"a":0,"k":[24,24]}, "r": {"a":0,"k":2} },
            { "ty": "fl", "c": {"a":0,"k":[0.1,0.5,0.9]}, "o": {"a":0,"k":100} },
            { "ty": "tr", "p": {"a":0,"k":[0,0]}, "a": {"a":0,"k":[0,0]}, "s": {"a":0,"k":[100,100]}, "r": {"a":0,"k":0}, "o": {"a":0,"k":100} }
          ]
        }]
      }]
    }"#;

    let asset = LottieAsset::from_json(json).expect("masksProperties json");
    assert_eq!(asset.header().layer_count, 2, "original + synthetic matte source layer");
    let mut scratch = LottieEvalScratch::default();
    scratch.evaluate_frame(asset.view(), 0.0);
    let cmds = scratch.commands();
    assert_eq!(cmds.len(), 5, "BeginMatteLayer + content Fill + BeginMatteMask + mask Fill + EndMatteLayer");
    assert_eq!(cmds[0].paint, DrawPaint::BeginMatteLayer);
    assert!(matches!(cmds[1].paint, DrawPaint::Fill { .. }));
    assert_eq!(cmds[2].paint, DrawPaint::BeginMatteMask { inverted: true });
    assert_eq!(cmds[3].paint, DrawPaint::Fill { color: ColorRgba::rgb(255, 255, 255), rule: LottieFillRule::NonZero });
    assert_eq!(cmds[4].paint, DrawPaint::EndMatteLayer);
}

#[test]
fn validator_rejects_crafted_group_child_count_overflow() {
    let mut b = LottieBuilder::new(24.0, 24.0, 60.0, 0.0, 30.0);
    let p = b.vec2(12.0, 12.0);
    let sz = b.vec2(10.0, 10.0);
    let c = b.color(Rgba::rgb(255, 0, 0));
    let op = b.scalar(100.0);
    b.add_shape_layer(None, TransformTracks::default(), |sl| {
        sl.group(TransformTracks::default(), |g| {
            g.ellipse(p, sz);
            g.fill(c, op, LottieFillRule::NonZero);
        });
    });
    let asset = b.build();
    let hdr = asset.header();
    let shapes_off = LOTTIE_HEADER_WORDS
        + (hdr.comp_count as usize) * LOTTIE_COMP_WORDS
        + (hdr.layer_count as usize) * LOTTIE_LAYER_WORDS;
    assert_eq!(asset.as_words()[shapes_off], LOTTIE_SHAPE_GROUP_START);

    // Crafted child_count = 0xFFFF_FFFE with freshly re-sealed content hash must be rejected!
    let mut bad = asset.as_words().to_vec();
    bad[shapes_off + 8] = 0xFFFF_FFFE;
    let h = compute_lottie_content_hash(&bad);
    bad[2] = h as u32;
    bad[3] = (h >> 32) as u32;
    assert!(!validate_lottie_words(&bad));

    // Wrong child_count pointing to a non-GROUP_END shape must also be rejected!
    let mut mismatch = asset.as_words().to_vec();
    mismatch[shapes_off + 8] = 1;
    let h2 = compute_lottie_content_hash(&mismatch);
    mismatch[2] = h2 as u32;
    mismatch[3] = (h2 >> 32) as u32;
    assert!(!validate_lottie_words(&mismatch));
}

#[test]
fn slot_default_track_and_mismatched_nvls_kind_are_handled_safely() {
    let mut b = LottieBuilder::new(24.0, 24.0, 60.0, 0.0, 30.0);
    // Slot default is bright green, whereas inline track is pure blue.
    let color_slot = b.add_color_slot("color.primary", Rgba::rgb(10, 220, 40));
    let p = b.vec2(12.0, 12.0);
    let sz = b.vec2(12.0, 12.0);
    let inline_blue = b.color(Rgba::rgb(0, 0, 255));
    let bound = b.bind_slot(inline_blue, color_slot);
    let op = b.scalar(100.0);
    b.add_shape_layer(None, TransformTracks::default(), |sl| {
        sl.group(TransformTracks::default(), |g| {
            g.ellipse(p, sz);
            g.fill(bound, op, LottieFillRule::NonZero);
        });
    });
    let asset = b.build();

    // 1. With no NVLS override and no primary_color, `slot.default_track` wins over inline track!
    let mut scratch = LottieEvalScratch::default();
    scratch.evaluate_frame_with_options(asset.view(), 0.0, LottieEvalOptions::default());
    let fill_default = scratch
        .commands()
        .iter()
        .find_map(|c| match c.paint {
            DrawPaint::Fill { color, .. } => Some(color),
            _ => None,
        })
        .expect("default slot fill");
    assert_eq!(fill_default, ColorRgba::rgba(10, 220, 40, 255));

    // 2. Mismatched SCALAR / VEC2 NVLS override on a color slot is ignored (alpha stays 255, not 0)!
    let bad_scalar = LottieSlotOverrides::new()
        .with_scalar("color.primary", 42.0)
        .build();
    scratch.evaluate_frame_with_options(
        asset.view(),
        0.0,
        LottieEvalOptions {
            slots: Some(bad_scalar.view()),
            primary_color: None,
            mirror_x: false,
        },
    );
    let fill_after_scalar = scratch
        .commands()
        .iter()
        .find_map(|c| match c.paint {
            DrawPaint::Fill { color, .. } => Some(color),
            _ => None,
        })
        .expect("fill after mismatched scalar override");
    assert_eq!(fill_after_scalar, ColorRgba::rgba(10, 220, 40, 255));

    let bad_vec2 = LottieSlotOverrides::new()
        .with_vec2("color.primary", [0.5, 0.5])
        .build();
    scratch.evaluate_frame_with_options(
        asset.view(),
        0.0,
        LottieEvalOptions {
            slots: Some(bad_vec2.view()),
            primary_color: Some(ColorRgba::rgba(200, 50, 80, 255)),
            mirror_x: false,
        },
    );
    let fill_after_vec2 = scratch
        .commands()
        .iter()
        .find_map(|c| match c.paint {
            DrawPaint::Fill { color, .. } => Some(color),
            _ => None,
        })
        .expect("fill after mismatched vec2 override");
    assert_eq!(fill_after_vec2, ColorRgba::rgba(200, 50, 80, 255));
}

#[test]
fn radial_gradient_focal_clamps_under_non_uniform_scale() {
    let mut b = LottieBuilder::new(100.0, 100.0, 60.0, 0.0, 30.0);
    let grad = b.add_static_gradient(&[
        GradientStopInput::rgb(0.0, 1.0, 0.0, 0.0),
        GradientStopInput::rgb(1.0, 0.0, 0.0, 1.0),
    ]);
    let scale_non_uniform = b.vec2(20.0, 200.0); // 0.2x on X, 2.0x on Y
    let p = b.vec2(0.0, 0.0);
    let sz = b.vec2(40.0, 40.0);
    let s_pt = b.vec2(0.0, 0.0);
    let e_pt = b.vec2(50.0, 0.0);
    let op = b.scalar(100.0);
    let hl_len = b.scalar(95.0);
    let hl_ang = b.scalar(90.0);
    b.add_shape_layer(
        None,
        TransformTracks {
            scale: scale_non_uniform,
            ..TransformTracks::default()
        },
        |sl| {
            sl.group(TransformTracks::default(), |g| {
                g.ellipse(p, sz);
                g.gradient_fill(
                    LottieGradientKind::Radial,
                    s_pt,
                    e_pt,
                    op,
                    Some(hl_len),
                    Some(hl_ang),
                    grad,
                    LottieFillRule::NonZero,
                );
            });
        },
    );
    let asset = b.build();
    let mut scratch = LottieEvalScratch::default();
    scratch.evaluate_frame(asset.view(), 0.0);
    let (start, end, focal) = scratch
        .commands()
        .iter()
        .find_map(|c| match c.paint {
            DrawPaint::GradientFill {
                kind: LottieGradientKind::Radial,
                start,
                end,
                focal,
                ..
            } => Some((start, end, focal)),
            _ => None,
        })
        .expect("radial gradient");
    let radius = (end[0] - start[0]).hypot(end[1] - start[1]);
    let fdist = (focal[0] - start[0]).hypot(focal[1] - start[1]);
    assert!(
        fdist <= radius * 0.99 + 1e-4,
        "focal distance {fdist} must stay within 0.99 * radius ({radius})"
    );
}

#[test]
fn reduced_motion_poster_frame_clamps_to_asset_range_not_segment() {
    let cfg = LottieConfig::sanitize(
        true,
        LottieLoopMode::Once,
        LottieFit::Contain,
        LOTTIE_REDUCED_MOTION_BIT,
        1.0,
        -1.0,
        30.0, // deselect segment [30..60]
        60.0,
        0.0, // explicit reduced_motion_frame = rest (0.0)
        1,
        None,
    );
    assert_eq!(cfg.resolve_poster_frame(0.0, 60.0), 0.0);
    let step = LottiePlaybackState::new().step(&cfg, 60.0, 0.0, 60.0, 123, 0.016);
    assert_eq!(step.frame, 0.0);

    // When reduced_motion_frame is unset (< 0.0), defaults to seg_start (30.0).
    let cfg_default = LottieConfig::sanitize(
        true,
        LottieLoopMode::Once,
        LottieFit::Contain,
        LOTTIE_REDUCED_MOTION_BIT,
        1.0,
        -1.0,
        30.0,
        60.0,
        -1.0,
        1,
        None,
    );
    assert_eq!(cfg_default.resolve_poster_frame(0.0, 60.0), 30.0);
}
