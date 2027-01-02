use nativeview_abi::svg_path::{parse_svg_path_with_status, SvgPathCmd, SvgPathParseStatus};
use nativeview_abi::{
    EventBatchBuf, InteractionEvent, NodeId, NvEvent, NvPointerExt, NvPointerSample,
    PointerEventInput, SurfaceId, TimestampUs, NV_POINTER_ID_ALL, NV_POINTER_TYPE_MOUSE,
    NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH,
};
use nativeview_ink::{
    CodecError, ColorRgba, ExtendOutcome, InkBinaryEncoding, InkDocument, InkEventOutcome,
    InkPoint, InkRect, InkSession, InkStroke, PointerKind, ResizePolicy, StrokeOutline,
    StrokeStyle, SvgExportOptions, INK_BINARY_MAGIC, INK_BINARY_VERSION,
};

fn assert_outline_valid_and_closed(outline: &StrokeOutline) {
    let cmds = outline.to_path_commands();
    assert!(!cmds.is_empty(), "non-empty outline must emit path commands");
    assert!(matches!(cmds.first(), Some(SvgPathCmd::MoveTo(_, _))));
    assert!(matches!(cmds.last(), Some(SvgPathCmd::Close)));
    for cmd in &cmds {
        match *cmd {
            SvgPathCmd::MoveTo(x, y) | SvgPathCmd::LineTo(x, y) => {
                assert!(x.is_finite() && y.is_finite(), "non-finite coord: {cmd:?}");
            }
            SvgPathCmd::QuadTo(cx, cy, x, y) => {
                assert!(cx.is_finite() && cy.is_finite() && x.is_finite() && y.is_finite());
            }
            SvgPathCmd::CubicTo(x1, y1, x2, y2, x, y) => {
                assert!(
                    x1.is_finite()
                        && y1.is_finite()
                        && x2.is_finite()
                        && y2.is_finite()
                        && x.is_finite()
                        && y.is_finite()
                );
            }
            SvgPathCmd::Close => {}
        }
    }
    let d = outline.to_svg_path_d();
    let (count, status) = parse_svg_path_with_status(&d, 1024 * 1024, 65_536, true, |_| {});
    assert_eq!(status, SvgPathParseStatus::Complete, "SVG path must parse cleanly: {d}");
    assert!(count >= 4);
}

#[test]
fn single_point_tap_produces_dot_with_round_bounds_and_valid_svg() {
    let mut session = InkSession::new(200.0, 100.0);
    assert!(session.begin(1, PointerKind::Touch, InkPoint::new(50.0, 40.0, 1_000, None), None));
    assert!(session.active_outline().expect("active").is_dot());
    assert!(session.end(1));

    let doc = session.to_document();
    assert_eq!(doc.len(), 1);
    let outline = doc.strokes[0].outline();
    assert!(outline.is_dot());
    assert_outline_valid_and_closed(&outline);

    let r = doc.strokes[0].style.nominal_width() * 0.5;
    let b = doc.bounds().expect("dot bounds");
    assert!((b.x - (50.0 - r)).abs() < 1e-3);
    assert!((b.y - (40.0 - r)).abs() < 1e-3);
    assert!((b.width - 2.0 * r).abs() < 1e-3);
    assert!((b.height - 2.0 * r).abs() < 1e-3);
}

#[test]
fn zero_lag_tip_smoothing_keeps_tip_exact_while_smoothing_interior() {
    let style = StrokeStyle { smoothing: 0.7, min_distance: 0.1, ..StrokeStyle::signature() };
    let mut outline = StrokeOutline::new(style);
    // Zig-zag jitter around y=50, ending at exact raw tip (100, 80).
    let pts = [
        (0.0, 50.0, 0),
        (20.0, 62.0, 8_000),
        (40.0, 38.0, 16_000),
        (60.0, 62.0, 24_000),
        (80.0, 38.0, 32_000),
        (100.0, 80.0, 40_000),
    ];
    for (x, y, t) in pts {
        outline.push_point(InkPoint::new(x, y, t, Some(0.5)));
        // At EVERY step, the active tip has zero lag from the raw input point.
        let tip = outline.spine().last().expect("tip");
        assert!((tip.x - x).abs() < 1e-5, "tip x lagged: {} vs {x}", tip.x);
        assert!((tip.y - y).abs() < 1e-5, "tip y lagged: {} vs {y}", tip.y);
    }
    // Interior vertices were smoothed toward the mean y=50 (smaller deviation than raw ±12).
    let interior_dev = (outline.spine()[3].y - 50.0).abs();
    assert!(interior_dev < 10.0, "interior must smooth jitter, got dev {interior_dev}");
    assert_outline_valid_and_closed(&outline);
}

#[test]
fn width_follows_pressure_when_present_and_speed_when_absent() {
    let style = StrokeStyle {
        min_width: 1.0,
        max_width: 8.0,
        velocity_sensitivity: 0.9,
        velocity_max_px_per_s: 1_500.0,
        ..StrokeStyle::signature()
    };

    // 1. Pressure-driven stroke: heavy press > light press.
    let mut light = StrokeOutline::new(style);
    let mut heavy = StrokeOutline::new(style);
    for i in 0..8 {
        let x = i as f32 * 10.0;
        let t = i as u64 * 10_000;
        light.push_point(InkPoint::new(x, 20.0, t, Some(0.1)));
        heavy.push_point(InkPoint::new(x, 20.0, t, Some(0.95)));
    }
    let light_r = light.spine().last().unwrap().radius;
    let heavy_r = heavy.spine().last().unwrap().radius;
    assert!(heavy_r > light_r * 2.5, "heavy={heavy_r}, light={light_r}");

    // 2. Speed-driven stroke (pressure = None): slow movement thicker than fast movement.
    let mut slow = StrokeOutline::new(style);
    let mut fast = StrokeOutline::new(style);
    for i in 0..10 {
        slow.push_point(InkPoint::new(i as f32 * 4.0, 20.0, i as u64 * 40_000, None)); // 100 px/s
        fast.push_point(InkPoint::new(i as f32 * 40.0, 20.0, i as u64 * 10_000, None)); // 4000 px/s
    }
    let slow_r = slow.spine().last().unwrap().radius;
    let fast_r = fast.spine().last().unwrap().radius;
    assert!(slow_r > fast_r * 1.8, "slow={slow_r}, fast={fast_r}");
    assert_outline_valid_and_closed(&slow);
    assert_outline_valid_and_closed(&fast);
}

#[test]
fn edge_cases_same_place_same_time_fast_out_of_order_nan_hairpin() {
    let mut session = InkSession::new(400.0, 200.0);

    // NaN begin is rejected cleanly.
    assert!(!session.begin(1, PointerKind::Pen, InkPoint { x: f32::NAN, y: 10.0, time_us: 0, pressure: Some(0.5) }, None));
    assert!(!session.is_drawing());

    assert!(session.begin(1, PointerKind::Pen, InkPoint::new(50.0, 50.0, 10_000, Some(0.2)), None));

    // Same place, higher pressure -> grows dot cleanly without NaN or extra zero-length segments.
    let r = session.extend(1, PointerKind::Pen, InkPoint::new(50.0, 50.0, 10_000, Some(0.9)));
    assert!(matches!(r, ExtendOutcome::Applied(_)));
    assert!(session.active_outline().unwrap().is_dot());

    // Out-of-order timestamp -> rejected safely.
    assert_eq!(
        session.extend(1, PointerKind::Pen, InkPoint::new(80.0, 50.0, 9_000, Some(0.5))),
        ExtendOutcome::IgnoredInvalidSample
    );

    // NaN / Infinity coordinates -> rejected; NaN pressure -> falls back to speed cleanly.
    assert_eq!(
        session.extend(1, PointerKind::Pen, InkPoint { x: f32::INFINITY, y: 50.0, time_us: 11_000, pressure: None }),
        ExtendOutcome::IgnoredInvalidSample
    );
    assert!(matches!(
        session.extend(1, PointerKind::Pen, InkPoint { x: 70.0, y: 50.0, time_us: 10_000, pressure: Some(f32::NAN) }),
        ExtendOutcome::Applied(_)
    ));

    // Same timestamp (dt == 0) + very fast jump (1000 px in 100 us = 10M px/s) + exact 180° hairpin reversal.
    assert!(matches!(
        session.extend(1, PointerKind::Pen, InkPoint::new(90.0, 50.0, 10_000, None)),
        ExtendOutcome::Applied(_)
    ));
    assert!(matches!(
        session.extend(1, PointerKind::Pen, InkPoint::new(1090.0, 50.0, 10_100, None)),
        ExtendOutcome::Applied(_)
    ));
    assert!(matches!(
        session.extend(1, PointerKind::Pen, InkPoint::new(90.0, 50.0, 10_200, None)),
        ExtendOutcome::Applied(_)
    ));
    assert_outline_valid_and_closed(session.active_outline().unwrap());
    assert!(session.end(1));
}

#[test]
fn pointer_type_change_second_finger_palm_rejection_and_coalesced_events() {
    let mut session = InkSession::new(400.0, 300.0);

    // Start stroke with finger 1 (Touch).
    assert!(session.begin(10, PointerKind::Touch, InkPoint::new(20.0, 20.0, 1_000, None), None));
    // Second finger (pointer_id 11) while drawing is ignored cleanly.
    assert!(!session.begin(11, PointerKind::Touch, InkPoint::new(200.0, 200.0, 2_000, None), None));
    assert_eq!(
        session.extend(11, PointerKind::Touch, InkPoint::new(210.0, 210.0, 3_000, None)),
        ExtendOutcome::IgnoredSecondaryPointer
    );
    assert!(!session.end(11));
    assert!(session.is_drawing());

    // Change of pointer type mid-stroke on the same pointer id is rejected.
    assert_eq!(
        session.extend(10, PointerKind::Pen, InkPoint::new(40.0, 20.0, 4_000, Some(0.5))),
        ExtendOutcome::IgnoredPointerTypeMismatch
    );
    assert!(session.end(10));
    assert_eq!(session.strokes().len(), 1);

    // Route real ValidatedEvents with coalesced samples + resting palm rejection.
    let mut batch = EventBatchBuf::new();
    let pen_down = NvEvent::pointer(PointerEventInput {
        pointer_id: 2,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_PEN,
        primary: true,
        ..PointerEventInput::at(SurfaceId::ROOT, NodeId::ROOT, TimestampUs(50_000), InteractionEvent::PointerDown, 10.0, 10.0)
    });
    batch.try_push_pointer(pen_down, Some(NvPointerExt { pressure: 0.3, ..Default::default() }), &[]).unwrap();

    // Resting palm (large contact width 40 dp while pen is active) -> RejectedPalm.
    let palm_down = NvEvent::pointer(PointerEventInput {
        pointer_id: 99,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        primary: false,
        ..PointerEventInput::at(SurfaceId::ROOT, NodeId::ROOT, TimestampUs(55_000), InteractionEvent::PointerDown, 120.0, 120.0)
    });
    batch.try_push_pointer(palm_down, Some(NvPointerExt { pressure: 0.2, width: 40.0, height: 42.0, ..Default::default() }), &[]).unwrap();

    // Coalesced move with 3 sub-frame samples (last matches main timestamp -> deduplicated).
    let pen_move = NvEvent::pointer(PointerEventInput {
        pointer_id: 2,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_PEN,
        primary: true,
        ..PointerEventInput::at(SurfaceId::ROOT, NodeId::ROOT, TimestampUs(66_000), InteractionEvent::PointerMove, 40.0, 25.0)
    });
    let samples = [
        NvPointerSample { timestamp: TimestampUs(56_000), x: 20.0, y: 15.0, pressure: 0.5, _pad: 0 },
        NvPointerSample { timestamp: TimestampUs(61_000), x: 30.0, y: 20.0, pressure: 0.7, _pad: 0 },
        NvPointerSample { timestamp: TimestampUs(66_000), x: 40.0, y: 25.0, pressure: 0.8, _pad: 0 },
    ];
    batch.try_push_pointer(pen_move, Some(NvPointerExt { pressure: 0.8, ..Default::default() }), &samples).unwrap();

    // Cancel all pointers.
    let cancel_all = NvEvent::pointer(PointerEventInput {
        pointer_id: NV_POINTER_ID_ALL,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: false,
        ..PointerEventInput::at(SurfaceId::ROOT, NodeId::ROOT, TimestampUs(70_000), InteractionEvent::PointerCancel, 0.0, 0.0)
    });
    batch.try_push_pointer(cancel_all, None, &[]).unwrap();

    let v = batch.as_validated();
    assert_eq!(session.handle_event(&v.get(0).unwrap()), InkEventOutcome::Began);
    assert_eq!(session.handle_event(&v.get(1).unwrap()), InkEventOutcome::RejectedPalm);
    match session.handle_event(&v.get(2).unwrap()) {
        InkEventOutcome::Extended(d) => assert_eq!(d.accepted_samples, 3),
        other => panic!("expected Extended(3), got {other:?}"),
    }
    // 1 down + 3 coalesced (main deduplicated because ts matched last coalesced).
    assert_eq!(session.active_points().unwrap().len(), 4);
    assert_eq!(session.handle_event(&v.get(3).unwrap()), InkEventOutcome::Cancelled);
    assert!(!session.is_drawing());
    // Cancelled stroke must not enter committed strokes.
    assert_eq!(session.strokes().len(), 1);
}

#[test]
fn resize_while_drawing_keeps_active_stroke_live_and_consistent() {
    let mut session = InkSession::new(200.0, 100.0);
    session.begin(1, PointerKind::Mouse, InkPoint::new(20.0, 20.0, 0, None), None);
    session.extend(1, PointerKind::Mouse, InkPoint::new(100.0, 50.0, 10_000, None));
    session.end(1);

    // Begin second stroke and resize mid-stroke!
    session.begin(1, PointerKind::Mouse, InkPoint::new(40.0, 40.0, 20_000, None), None);
    session.extend(1, PointerKind::Mouse, InkPoint::new(80.0, 40.0, 30_000, None));

    // Invalid resizes (0, negative, NaN) are ignored safely.
    session.resize(0.0, 100.0, ResizePolicy::ScaleUniform);
    session.resize(f32::NAN, 100.0, ResizePolicy::ScaleUniform);
    assert_eq!(session.viewport(), (200.0, 100.0));

    // Double viewport uniformly (200x100 -> 400x200): coordinates double cleanly.
    session.resize(400.0, 200.0, ResizePolicy::ScaleUniform);
    assert_eq!(session.viewport(), (400.0, 200.0));
    assert!(session.is_drawing());
    let active_pts = session.active_points().unwrap();
    assert!((active_pts[0].x - 80.0).abs() < 1e-3);
    assert!((active_pts[1].x - 160.0).abs() < 1e-3);

    // Continuing to extend in the new coordinate space works without breaks.
    assert!(matches!(
        session.extend(1, PointerKind::Mouse, InkPoint::new(240.0, 80.0, 40_000, None)),
        ExtendOutcome::Applied(_)
    ));
    assert_outline_valid_and_closed(session.active_outline().unwrap());
    assert!(session.end(1));
    assert_eq!(session.strokes().len(), 2);
}

#[test]
fn undo_redo_clear_cancel_trim_scale_to_box_and_replay_by_time() {
    let mut session = InkSession::new(400.0, 200.0);
    // Stroke 1: t=1000..=3000
    session.begin(1, PointerKind::Pen, InkPoint::new(100.0, 60.0, 1_000, Some(0.5)), None);
    session.extend(1, PointerKind::Pen, InkPoint::new(200.0, 60.0, 3_000, Some(0.5)));
    session.end(1);
    // Stroke 2: t=5000..=9000
    session.begin(1, PointerKind::Pen, InkPoint::new(120.0, 110.0, 5_000, Some(0.8)), None);
    session.extend(1, PointerKind::Pen, InkPoint::new(240.0, 130.0, 9_000, Some(0.4)));
    session.end(1);
    // Cancelled stroke 3 leaves undo stack untouched.
    session.begin(1, PointerKind::Pen, InkPoint::new(10.0, 10.0, 10_000, Some(0.5)), None);
    assert!(session.cancel());
    assert_eq!(session.strokes().len(), 2);

    // Undo / redo / undoable clear.
    assert!(session.can_undo() && !session.can_redo());
    assert!(session.undo());
    assert_eq!(session.strokes().len(), 1);
    assert!(session.can_redo());
    assert!(session.redo());
    assert_eq!(session.strokes().len(), 2);
    assert!(session.clear());
    assert!(session.is_empty());
    assert!(session.undo(), "clear must be undoable");
    assert_eq!(session.strokes().len(), 2);

    // Trim tightly around drawn ink with 6 px padding.
    let trimmed = session.trim(6.0);
    let tb = trimmed.bounds().expect("trimmed bounds");
    assert!((tb.x - 6.0).abs() < 0.25, "tb.x={}", tb.x);
    assert!((tb.y - 6.0).abs() < 0.25, "tb.y={}", tb.y);
    assert!((trimmed.width - (tb.width + 12.0)).abs() < 0.5);
    assert!((trimmed.height - (tb.height + 12.0)).abs() < 0.5);

    // Scale to box preserving aspect ratio.
    let target = InkRect::new(10.0, 20.0, 80.0, 80.0);
    let scaled = trimmed.scale_to_box(target, true);
    let sb = scaled.bounds().expect("scaled bounds");
    assert!(sb.x >= target.x - 0.5 && sb.max_x() <= target.max_x() + 0.5);
    assert!(sb.y >= target.y - 0.5 && sb.max_y() <= target.max_y() + 0.5);

    // Replay by time: t0=1000, total=8000 us.
    let full = session.to_document();
    assert_eq!(full.total_duration_us(), 8_000);
    let mid_s1 = full.replay_at(1_000); // t=2000 -> halfway along stroke 1
    assert_eq!(mid_s1.len(), 1);
    let tip = mid_s1.strokes[0].points.last().unwrap();
    assert!((tip.x - 150.0).abs() < 1e-3 && (tip.y - 60.0).abs() < 1e-3);
    let pause = full.replay_at(3_000); // t=4000 -> stroke 1 done, stroke 2 not started
    assert_eq!(pause.len(), 1);
    let done = full.replay_at(8_000);
    assert_eq!(done.len(), 2);
    assert_eq!(done.strokes[1].points.len(), 2);
}

#[test]
fn svg_and_binary_codec_roundtrip_version_and_fuzz_safety() {
    let mut doc = InkDocument::new(300.0, 120.0);
    doc.strokes.push(InkStroke::new(
        PointerKind::Pen,
        StrokeStyle { color: ColorRgba::rgba(17, 24, 39, 200), ..StrokeStyle::signature() },
        vec![
            InkPoint::new(12.25, 48.5, 1_000_000, Some(0.3)),
            InkPoint::new(84.75, 22.0, 1_016_000, Some(0.8)),
            InkPoint::new(190.5, 76.25, 1_032_000, Some(0.5)),
        ],
    ));
    doc.strokes.push(InkStroke::new(
        PointerKind::Mouse,
        StrokeStyle::fine_pen(),
        vec![InkPoint::new(220.0, 60.0, 1_080_000, None)], // single-point tap dot
    ));

    // SVG export (fixed color with fill-opacity + currentColor mode).
    let svg = doc.to_svg(&SvgExportOptions::default());
    assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 300 120\">"));
    assert!(svg.contains("fill=\"#111827\""));
    assert!(svg.contains("fill-opacity=\""));
    assert!(svg.ends_with("</svg>"));

    let cc_svg = doc.to_svg(&SvgExportOptions {
        use_current_color: true,
        trim_padding: Some(4.0),
        ..Default::default()
    });
    assert!(cc_svg.contains("fill=\"currentColor\""));
    assert!(!cc_svg.contains("fill-opacity="));

    // Exact binary round-trip is bit-exact.
    let exact = doc.encode().expect("encode exact");
    assert_eq!(&exact[0..4], &INK_BINARY_MAGIC);
    assert_eq!(u16::from_le_bytes([exact[4], exact[5]]), INK_BINARY_VERSION);
    let restored = InkDocument::decode(&exact).expect("decode exact");
    assert_eq!(restored, doc);

    // Compact binary round-trip is smaller and within 1/64 px / 1e-4 pressure tolerance.
    let compact = doc.encode_with(InkBinaryEncoding::Compact).expect("encode compact");
    assert!(compact.len() < exact.len(), "compact={} exact={}", compact.len(), exact.len());
    let restored_c = InkDocument::decode(&compact).expect("decode compact");
    assert_eq!(restored_c.len(), doc.len());
    for (a, b) in doc.strokes[0].points.iter().zip(&restored_c.strokes[0].points) {
        assert!((a.x - b.x).abs() <= 1.0 / 64.0 + 1e-5);
        assert!((a.y - b.y).abs() <= 1.0 / 64.0 + 1e-5);
        assert_eq!(a.time_us, b.time_us);
        assert!((a.pressure.unwrap() - b.pressure.unwrap()).abs() < 1e-4);
    }

    // Bad magic, bad version, reserved flags, trailing bytes, and every truncation cut fail cleanly.
    let mut bad_magic = exact.clone();
    bad_magic[0] ^= 0xFF;
    assert_eq!(InkDocument::decode(&bad_magic), Err(CodecError::BadMagic));

    let mut bad_ver = exact.clone();
    bad_ver[4] = 99;
    assert_eq!(InkDocument::decode(&bad_ver), Err(CodecError::BadVersion(99)));

    let mut bad_flags = exact.clone();
    bad_flags[6] = 0x02;
    assert!(matches!(InkDocument::decode(&bad_flags), Err(CodecError::NonZeroReserved(_))));

    let mut trailing = exact.clone();
    trailing.push(0);
    assert_eq!(InkDocument::decode(&trailing), Err(CodecError::TrailingBytes(1)));

    for cut in 0..exact.len() {
        assert!(InkDocument::decode(&exact[..cut]).is_err(), "cut {cut} must fail");
    }
    for cut in 0..compact.len() {
        assert!(InkDocument::decode(&compact[..cut]).is_err(), "compact cut {cut} must fail");
    }
}

#[cfg(feature = "canvas")]
#[test]
fn canvas_output_paints_dot_and_variable_width_segments() {
    use nativeview_canvas::{CanvasOpRef, DrawListRecorder};

    let mut doc = InkDocument::new(200.0, 100.0);
    doc.strokes.push(InkStroke::new(
        PointerKind::Touch,
        StrokeStyle::signature(),
        vec![InkPoint::new(20.0, 20.0, 0, None)],
    ));
    doc.strokes.push(InkStroke::new(
        PointerKind::Pen,
        StrokeStyle::signature(),
        vec![
            InkPoint::new(40.0, 40.0, 1_000, Some(0.2)),
            InkPoint::new(80.0, 40.0, 9_000, Some(0.8)),
            InkPoint::new(120.0, 60.0, 17_000, Some(0.9)),
        ],
    ));

    let mut rec = DrawListRecorder::new();
    doc.paint_canvas(&mut rec);
    let dl = rec.finish();
    assert!(dl.ops().any(|op| matches!(op, CanvasOpRef::FillCircle { .. })));
    assert!(dl.ops().filter(|op| matches!(op, CanvasOpRef::StrokeLine { .. })).count() >= 2);
}
