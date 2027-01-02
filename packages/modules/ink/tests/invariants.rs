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
