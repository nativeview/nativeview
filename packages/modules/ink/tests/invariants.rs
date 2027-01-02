use nativeview_ink::{
    InkPoint, InkSession, InkStroke, PointerKind, ResizePolicy, StrokeStyle,
};

struct Rng64(u64);

impl Rng64 {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn usize(&mut self, bound: usize) -> usize {
        (self.next_u64() as usize) % bound
    }

    fn f32_range(&mut self, lo: f32, hi: f32) -> f32 {
        let u = (self.next_u64() >> 40) as f32 / ((1u32 << 24) as f32);
        lo + (hi - lo) * u
    }
}

fn transform_stroke(stroke: &mut InkStroke, sx: f32, sy: f32, dx: f32, dy: f32) {
    let ws = sx.min(sy).max(0.0);
    if ws > 0.0 && ws.is_finite() {
        stroke.style.min_width = (stroke.style.min_width * ws).clamp(0.1, 256.0);
        stroke.style.max_width =
            (stroke.style.max_width * ws).clamp(stroke.style.min_width, 512.0);
        stroke.style.min_distance = (stroke.style.min_distance * ws).clamp(0.0, 64.0);
    }
    for pt in &mut stroke.points {
        pt.x = pt.x * sx + dx;
        pt.y = pt.y * sy + dy;
    }
}

#[derive(Default)]
struct SimpleHistoryModel {
    width: f32,
    height: f32,
    strokes: Vec<InkStroke>,
    undo_snaps: Vec<Vec<InkStroke>>,
    redo_snaps: Vec<Vec<InkStroke>>,
}

impl SimpleHistoryModel {
    fn new(width: f32, height: f32) -> Self {
        Self { width, height, ..Self::default() }
    }

    fn push_stroke(&mut self, stroke: InkStroke) {
        self.undo_snaps.push(self.strokes.clone());
        self.strokes.push(stroke);
        self.redo_snaps.clear();
    }

    fn clear(&mut self) -> bool {
        if self.strokes.is_empty() {
            return false;
        }
        self.undo_snaps.push(self.strokes.clone());
        self.strokes.clear();
        self.redo_snaps.clear();
        true
    }

    fn undo(&mut self) -> bool {
        let Some(prev) = self.undo_snaps.pop() else {
            return false;
        };
        self.redo_snaps.push(core::mem::replace(&mut self.strokes, prev));
        true
    }

    fn redo(&mut self) -> bool {
        let Some(next) = self.redo_snaps.pop() else {
            return false;
        };
        self.undo_snaps.push(core::mem::replace(&mut self.strokes, next));
        true
    }

    fn resize(&mut self, width: f32, height: f32, policy: ResizePolicy) {
        if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
            return;
        }
        let old_w = self.width;
        let old_h = self.height;
        self.width = width;
        self.height = height;
        if policy == ResizePolicy::KeepCoordinates || old_w <= 0.0 || old_h <= 0.0 {
            return;
        }
        let (sx, sy, dx, dy) = match policy {
            ResizePolicy::KeepCoordinates => (1.0, 1.0, 0.0, 0.0),
            ResizePolicy::ScaleUniform => {
                let s = (width / old_w).min(height / old_h);
                (s, s, (width - old_w * s) * 0.5, (height - old_h * s) * 0.5)
            }
            ResizePolicy::ScaleStretch => (width / old_w, height / old_h, 0.0, 0.0),
        };
        for s in &mut self.strokes {
            transform_stroke(s, sx, sy, dx, dy);
        }
        for snap in &mut self.undo_snaps {
            for s in snap {
                transform_stroke(s, sx, sy, dx, dy);
            }
        }
        for snap in &mut self.redo_snaps {
            for s in snap {
                transform_stroke(s, sx, sy, dx, dy);
            }
        }
    }
}

#[test]
fn resize_transforms_undo_redo_and_clear_history() {
    // Exact Finding H repro: draw at x=20 on 100x100, stretch to 200x200, undo, redo -> x=40.
    let mut session = InkSession::new(100.0, 100.0);
    assert!(session.begin(1, PointerKind::Mouse, InkPoint::new(20.0, 25.0, 0, None), None));
    session.extend(1, PointerKind::Mouse, InkPoint::new(40.0, 50.0, 16_000, None));
    assert!(session.end(1));

    session.resize(200.0, 200.0, ResizePolicy::ScaleStretch);
    assert!((session.strokes()[0].points[0].x - 40.0).abs() < 1e-4);

    assert!(session.undo());
    assert!(session.strokes().is_empty());
    assert!(session.redo());
    assert!(
        (session.strokes()[0].points[0].x - 40.0).abs() < 1e-4,
        "after stretch->undo->redo, expected x=40, got {}",
        session.strokes()[0].points[0].x
    );
    assert!((session.strokes()[0].points[1].x - 80.0).abs() < 1e-4);

    // Clear snapshot must also follow resize before undo.
    assert!(session.clear());
    assert!(session.strokes().is_empty());
    session.resize(400.0, 200.0, ResizePolicy::ScaleStretch);
    assert!(session.undo(), "undo clear after resize");
    assert!(
        (session.strokes()[0].points[0].x - 80.0).abs() < 1e-4,
        "after clear->resize->undo, expected x=80, got {}",
        session.strokes()[0].points[0].x
    );

    // Undone stroke sitting in redo stack must also follow resize before redo.
    assert!(session.undo());
    session.resize(100.0, 100.0, ResizePolicy::ScaleStretch);
    assert!(session.redo());
    assert!(
        (session.strokes()[0].points[0].x - 20.0).abs() < 1e-4,
        "after undo->resize->redo, expected x=20, got {}",
        session.strokes()[0].points[0].x
    );
    assert!((session.strokes()[0].points[0].y - 25.0).abs() < 1e-4);
}

#[test]
fn random_resize_undo_redo_clear_matches_snapshot_model() {
    let mut rng = Rng64(0xDEAD_BEEF_CAFE_BABE);
    let mut session = InkSession::new(160.0, 120.0);
    let mut model = SimpleHistoryModel::new(160.0, 120.0);
    let mut ts = 1_000u64;

    for step in 0..250 {
        match rng.usize(6) {
            0 | 1 => {
                // Draw a 1..5 point stroke and commit (or occasionally cancel).
                let style = StrokeStyle {
                    min_width: rng.f32_range(0.5, 2.5),
                    max_width: rng.f32_range(3.0, 10.0),
                    min_distance: 0.25,
                    ..StrokeStyle::signature()
                };
                let (w, h) = session.viewport();
                let x0 = rng.f32_range(2.0, w - 2.0);
                let y0 = rng.f32_range(2.0, h - 2.0);
                assert!(session.begin(1, PointerKind::Mouse, InkPoint::new(x0, y0, ts, None), Some(style)));
                ts += 8_000;
                let extra = rng.usize(4);
                for _ in 0..extra {
                    let x = rng.f32_range(2.0, w - 2.0);
                    let y = rng.f32_range(2.0, h - 2.0);
                    let _ = session.extend(1, PointerKind::Mouse, InkPoint::new(x, y, ts, None));
                    ts += 8_000;
                }
                let branch = rng.usize(5);
                if branch == 0 || branch == 1 {
                    // Mid-stroke resize: either cancel (must not affect committed history) or
                    // continue extending in the new viewport and commit.
                    let nw = rng.f32_range(80.0, 420.0);
                    let nh = rng.f32_range(80.0, 320.0);
                    let policy = match rng.usize(3) {
                        0 => ResizePolicy::KeepCoordinates,
                        1 => ResizePolicy::ScaleUniform,
                        _ => ResizePolicy::ScaleStretch,
                    };
                    session.resize(nw, nh, policy);
                    model.resize(nw, nh, policy);
                    if branch == 0 {
                        assert!(session.cancel());
                    } else {
                        let x = rng.f32_range(2.0, nw - 2.0);
                        let y = rng.f32_range(2.0, nh - 2.0);
                        let _ = session.extend(1, PointerKind::Mouse, InkPoint::new(x, y, ts, None));
                        ts += 8_000;
                        assert!(session.end(1));
                        let committed = session.strokes().last().expect("committed stroke").clone();
                        model.push_stroke(committed);
                    }
                } else {
                    assert!(session.end(1));
                    let committed = session.strokes().last().expect("committed stroke").clone();
                    model.push_stroke(committed);
                }
            }
            2 => {
                let nw = rng.f32_range(80.0, 420.0);
                let nh = rng.f32_range(80.0, 320.0);
                let policy = match rng.usize(3) {
                    0 => ResizePolicy::KeepCoordinates,
                    1 => ResizePolicy::ScaleUniform,
                    _ => ResizePolicy::ScaleStretch,
                };
                session.resize(nw, nh, policy);
                model.resize(nw, nh, policy);
            }
            3 => {
                assert_eq!(session.undo(), model.undo(), "step {step} undo");
            }
            4 => {
                assert_eq!(session.redo(), model.redo(), "step {step} redo");
            }
            _ => {
                assert_eq!(session.clear(), model.clear(), "step {step} clear");
            }
        }

        assert_eq!(session.viewport(), (model.width, model.height), "step {step} viewport");
        assert_eq!(session.can_undo(), !model.undo_snaps.is_empty(), "step {step} can_undo");
        assert_eq!(session.can_redo(), !model.redo_snaps.is_empty(), "step {step} can_redo");
        assert_eq!(session.strokes(), model.strokes.as_slice(), "step {step} strokes mismatch");
    }
}
#[test]
fn rejected_stationary_sample_does_not_shift_speed_or_change_width_on_commit() {
    // Exact Finding I repro: mouse samples (20,0), (20,99000), (30,100000).
    let mut session = InkSession::new(200.0, 200.0);
    assert!(session.begin(1, PointerKind::Mouse, InkPoint::new(20.0, 20.0, 0, None), None));
    let _ = session.extend(1, PointerKind::Mouse, InkPoint::new(20.0, 20.0, 99_000, None));
    let _ = session.extend(1, PointerKind::Mouse, InkPoint::new(30.0, 20.0, 100_000, None));

    let live = session.active_outline().expect("live outline").clone();
    assert!(session.end(1));
    let stored = session.strokes()[0].outline();

    assert_eq!(live.spine(), stored.spine(), "live vs stored spine mismatch");
    assert_eq!(live.left_edge(), stored.left_edge());
    assert_eq!(live.right_edge(), stored.right_edge());
    assert_eq!(live.bounds(), stored.bounds());
}

#[test]
fn random_strokes_live_outline_matches_stored_outline_exactly() {
    let mut rng = Rng64(0x51A7_E012_3456_789A);

    for trial in 0..120 {
        let style = StrokeStyle {
            min_width: rng.f32_range(0.5, 3.0),
            max_width: rng.f32_range(3.5, 14.0),
            pressure_gamma: rng.f32_range(0.5, 2.0),
            smoothing: rng.f32_range(0.0, 0.9),
            velocity_sensitivity: rng.f32_range(0.0, 1.0),
            velocity_max_px_per_s: rng.f32_range(400.0, 3_000.0),
            min_distance: if trial % 10 == 0 { 0.0 } else { rng.f32_range(0.1, 2.5) },
            ..StrokeStyle::signature()
        };
        let kind = match rng.usize(3) {
            0 => PointerKind::Mouse,
            1 => PointerKind::Pen,
            _ => PointerKind::Touch,
        };
        let mut session = InkSession::new(320.0, 240.0).with_style(style);
        let mut x = rng.f32_range(20.0, 300.0);
        let mut y = rng.f32_range(20.0, 220.0);
        let mut t = 10_000u64;
        let p0 = (kind != PointerKind::Mouse && rng.usize(3) != 0).then(|| rng.f32_range(0.0, 1.0));
        assert!(session.begin(1, kind, InkPoint::new(x, y, t, p0), None));

        let sample_count = rng.usize(40);
        for _ in 0..sample_count {
            let mode = rng.usize(8);
            let (nx, ny, nt, np) = match mode {
                // Exact stationary sample (same place, later time — triggers Finding I).
                0 => {
                    t += 500 + (rng.next_u64() % 120_000);
                    let p = (kind != PointerKind::Mouse && rng.usize(2) == 0)
                        .then(|| rng.f32_range(0.0, 1.0));
                    (x, y, t, p)
                }
                // Sub-min_distance micro jitter.
                1 => {
                    t += rng.next_u64() % 40_000;
                    let jx = x + rng.f32_range(-0.08, 0.08);
                    let jy = y + rng.f32_range(-0.08, 0.08);
                    let p = (kind != PointerKind::Mouse && rng.usize(2) == 0)
                        .then(|| rng.f32_range(0.0, 1.0));
                    (jx, jy, t, p)
                }
                // Out-of-order timestamp (must be inert).
                2 => (x + 15.0, y + 10.0, t.saturating_sub(1_000), None),
                // NaN coordinate (must be inert).
                3 => (f32::NAN, y, t + 1_000, Some(0.5)),
                // Same timestamp (dt == 0), different position.
                4 => {
                    x = (x + rng.f32_range(-30.0, 30.0)).clamp(0.0, 320.0);
                    y = (y + rng.f32_range(-30.0, 30.0)).clamp(0.0, 240.0);
                    let p = (kind != PointerKind::Mouse && rng.usize(3) != 0)
                        .then(|| rng.f32_range(0.0, 1.0));
                    (x, y, t, p)
                }
                // Ordinary or fast move (including hairpins).
                _ => {
                    t += 100 + (rng.next_u64() % 40_000);
                    x = (x + rng.f32_range(-90.0, 90.0)).clamp(0.0, 320.0);
                    y = (y + rng.f32_range(-90.0, 90.0)).clamp(0.0, 240.0);
                    let p = (kind != PointerKind::Mouse && rng.usize(4) != 0)
                        .then(|| rng.f32_range(0.0, 1.0));
                    (x, y, t, p)
                }
            };
            let _ = session.extend(1, kind, InkPoint { x: nx, y: ny, time_us: nt, pressure: np });
        }

        let live = session.active_outline().expect("live outline").clone();
        assert!(session.end(1));
        let stored = session.strokes().last().expect("stored stroke").outline();

        assert_eq!(live.spine(), stored.spine(), "trial {trial} spine mismatch");
        assert_eq!(live.left_edge(), stored.left_edge(), "trial {trial} left_edge mismatch");
        assert_eq!(live.right_edge(), stored.right_edge(), "trial {trial} right_edge mismatch");
        assert_eq!(live.bounds(), stored.bounds(), "trial {trial} bounds mismatch");
        assert_eq!(
            live.to_path_commands(),
            stored.to_path_commands(),
            "trial {trial} path commands mismatch"
        );
    }
}
#[test]
fn coalesced_main_sample_with_same_timestamp_keeps_distinct_position_or_pressure() {
    use nativeview_abi::{
        EventBatchBuf, InteractionEvent, NodeId, NvEvent, NvPointerExt, NvPointerSample,
        PointerEventInput, SurfaceId, TimestampUs, NV_POINTER_TYPE_PEN,
    };
    use nativeview_ink::InkEventOutcome;

    // Case 1: coalesced pen sample at x=10 and main sample at x=20 sharing ts=5000 must reach x=20.
    let mut session = InkSession::new(200.0, 100.0);
    let mut batch = EventBatchBuf::new();
    let down = NvEvent::pointer(PointerEventInput {
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_PEN,
        primary: true,
        ..PointerEventInput::at(
            SurfaceId::ROOT,
            NodeId::ROOT,
            TimestampUs(1_000),
            InteractionEvent::PointerDown,
            5.0,
            20.0,
        )
    });
    batch
        .try_push_pointer(down, Some(NvPointerExt { pressure: 0.4, ..Default::default() }), &[])
        .expect("push down");

    let mv_pos = NvEvent::pointer(PointerEventInput {
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_PEN,
        primary: true,
        ..PointerEventInput::at(
            SurfaceId::ROOT,
            NodeId::ROOT,
            TimestampUs(5_000),
            InteractionEvent::PointerMove,
            20.0,
            20.0,
        )
    });
    let samples_pos = [NvPointerSample {
        timestamp: TimestampUs(5_000),
        x: 10.0,
        y: 20.0,
        pressure: 0.4,
        _pad: 0,
    }];
    batch
        .try_push_pointer(
            mv_pos,
            Some(NvPointerExt { pressure: 0.4, ..Default::default() }),
            &samples_pos,
        )
        .expect("push move pos");

    // Case 2: exact W3C duplicate (same x, y, ts, pressure) is still deduplicated cleanly.
    let mv_dup = NvEvent::pointer(PointerEventInput {
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_PEN,
        primary: true,
        ..PointerEventInput::at(
            SurfaceId::ROOT,
            NodeId::ROOT,
            TimestampUs(9_000),
            InteractionEvent::PointerMove,
            30.0,
            20.0,
        )
    });
    let samples_dup = [NvPointerSample {
        timestamp: TimestampUs(9_000),
        x: 30.0,
        y: 20.0,
        pressure: 0.6,
        _pad: 0,
    }];
    batch
        .try_push_pointer(
            mv_dup,
            Some(NvPointerExt { pressure: 0.6, ..Default::default() }),
            &samples_dup,
        )
        .expect("push move dup");

    let validated = batch.as_validated();
    assert_eq!(session.handle_event(&validated.get(0).expect("down")), InkEventOutcome::Began);
    match session.handle_event(&validated.get(1).expect("mv_pos")) {
        InkEventOutcome::Extended(d) => assert_eq!(d.accepted_samples, 2),
        other => panic!("expected Extended(2), got {other:?}"),
    }
    let tip = session.active_outline().expect("outline").spine().last().expect("tip");
    assert!((tip.x - 20.0).abs() < 1e-4, "main sample at x=20 was lost; tip.x={}", tip.x);
    assert_eq!(session.active_points().expect("pts").len(), 3);

    match session.handle_event(&validated.get(2).expect("mv_dup")) {
        InkEventOutcome::Extended(d) => assert_eq!(d.accepted_samples, 1),
        other => panic!("expected Extended(1) for exact duplicate, got {other:?}"),
    }
    assert_eq!(session.active_points().expect("pts").len(), 4);

    // Case 3: equal timestamp & position with higher pressure on a tap dot must widen the dot.
    let mut dot_session = InkSession::new(200.0, 100.0);
    let mut dot_batch = EventBatchBuf::new();
    let dot_down = NvEvent::pointer(PointerEventInput {
        pointer_id: 2,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_PEN,
        primary: true,
        ..PointerEventInput::at(
            SurfaceId::ROOT,
            NodeId::ROOT,
            TimestampUs(1_000),
            InteractionEvent::PointerDown,
            50.0,
            50.0,
        )
    });
    dot_batch
        .try_push_pointer(dot_down, Some(NvPointerExt { pressure: 0.2, ..Default::default() }), &[])
        .expect("push dot down");
    let dot_move = NvEvent::pointer(PointerEventInput {
        pointer_id: 2,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_PEN,
        primary: true,
        ..PointerEventInput::at(
            SurfaceId::ROOT,
            NodeId::ROOT,
            TimestampUs(2_000),
            InteractionEvent::PointerMove,
            50.0,
            50.0,
        )
    });
    let dot_samples = [NvPointerSample {
        timestamp: TimestampUs(2_000),
        x: 50.0,
        y: 50.0,
        pressure: 0.2,
        _pad: 0,
    }];
    dot_batch
        .try_push_pointer(
            dot_move,
            Some(NvPointerExt { pressure: 0.95, ..Default::default() }),
            &dot_samples,
        )
        .expect("push dot move");

    let dv = dot_batch.as_validated();
    assert_eq!(dot_session.handle_event(&dv.get(0).expect("dot down")), InkEventOutcome::Began);
    let r_before = dot_session.active_outline().expect("dot").spine()[0].radius;
    let _ = dot_session.handle_event(&dv.get(1).expect("dot move"));
    let r_after = dot_session.active_outline().expect("dot").spine()[0].radius;
    assert!(
        r_after > r_before * 1.5,
        "main sample with higher pressure at same ts/pos was lost: before={r_before} after={r_after}"
    );
}
