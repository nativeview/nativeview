//! Unit & deterministic property-fuzz tests for `compute_flyout_placement`, `compute_flyout_rect`,
//! `snap_rect_to_scale`, and `ToggleDebounce` (`[INV:popover-dismiss-deterministic]`).

use nativeview_interop::{
    compute_flyout_placement, compute_flyout_rect, snap_rect_to_scale, BarEdge, FlyoutEdge,
    ToggleDebounce, WindowRect, DEFAULT_FLYOUT_ANCHOR_GAP_PX, DEFAULT_FLYOUT_SCREEN_MARGIN_PX,
    DEFAULT_TRAY_TOGGLE_DEBOUNCE_MS,
};

struct XorShift64(u64);

impl XorShift64 {
    const fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn range_f32(&mut self, lo: f32, hi: f32) -> f32 {
        let frac = ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32);
        lo + (hi - lo) * frac
    }

    fn pick_edge(&mut self) -> FlyoutEdge {
        match self.next_u64() % 5 {
            0 => FlyoutEdge::Auto,
            1 => FlyoutEdge::Top,
            2 => FlyoutEdge::Bottom,
            3 => FlyoutEdge::Left,
            _ => FlyoutEdge::Right,
        }
    }

    fn pick_bar_edge(&mut self) -> BarEdge {
        match self.next_u64() % 5 {
            0 => BarEdge::Unknown,
            1 => BarEdge::Top,
            2 => BarEdge::Bottom,
            3 => BarEdge::Left,
            _ => BarEdge::Right,
        }
    }
}

#[test]
fn top_menubar_auto_places_below_and_clamps_right_edge() {
    let work = WindowRect::new(0.0, 25.0, 1440.0, 875.0);
    let anchor = WindowRect::new(1380.0, 0.0, 28.0, 25.0);
    let placed = compute_flyout_placement(
        anchor,
        340.0,
        480.0,
        work,
        FlyoutEdge::Auto,
        BarEdge::Top,
        DEFAULT_FLYOUT_ANCHOR_GAP_PX,
        DEFAULT_FLYOUT_SCREEN_MARGIN_PX,
    );
    assert_eq!(placed.resolved_edge, FlyoutEdge::Bottom);
    assert!(!placed.flipped);
    assert_eq!(placed.rect.y, 25.0 + DEFAULT_FLYOUT_ANCHOR_GAP_PX);
    assert_eq!(
        placed.rect.x,
        1440.0 - DEFAULT_FLYOUT_SCREEN_MARGIN_PX - 340.0
    );
    assert_eq!(placed.rect.width, 340.0);
    assert_eq!(placed.rect.height, 480.0);
}

#[test]
fn bottom_taskbar_auto_places_above_anchor() {
    let work = WindowRect::new(0.0, 0.0, 1920.0, 1032.0);
    let anchor = WindowRect::new(1780.0, 1032.0, 32.0, 48.0);
    let placed = compute_flyout_placement(
        anchor,
        360.0,
        420.0,
        work,
        FlyoutEdge::Auto,
        BarEdge::Bottom,
        6.0,
        8.0,
    );
    assert_eq!(placed.resolved_edge, FlyoutEdge::Top);
    assert!(!placed.flipped);
    assert_eq!(placed.rect.y, 1032.0 - 6.0 - 420.0);
    assert!(placed.rect.x + placed.rect.width <= work.x + work.width - 8.0 + 1e-3);
}

#[test]
fn negative_origin_secondary_monitor_flips_and_clamps_cleanly() {
    // Secondary display directly left of primary (`x in [-1920, 0)`), vertical taskbar on left.
    let work = WindowRect::new(-1860.0, -200.0, 1860.0, 1080.0);
    // Anchor near bottom of left monitor asking for Bottom -> must flip to Top.
    let anchor = WindowRect::new(-1000.0, 820.0, 32.0, 32.0);
    let placed = compute_flyout_placement(
        anchor,
        320.0,
        400.0,
        work,
        FlyoutEdge::Bottom,
        BarEdge::Unknown,
        6.0,
        8.0,
    );
    assert_eq!(placed.resolved_edge, FlyoutEdge::Top);
    assert!(placed.flipped);
    assert!(placed.rect.x >= work.x + 8.0 - 1e-3);
    assert!(placed.rect.x + placed.rect.width <= work.x + work.width - 8.0 + 1e-3);
    assert!(placed.rect.y >= work.y + 8.0 - 1e-3);
    assert!(placed.rect.y + placed.rect.height <= work.y + work.height - 8.0 + 1e-3);
}

#[test]
fn oversized_content_shrinks_to_available_work_area() {
    let work = WindowRect::new(100.0, 50.0, 300.0, 200.0);
    let anchor = WindowRect::new(240.0, 20.0, 24.0, 24.0);
    let r = compute_flyout_rect(
        anchor,
        800.0,
        600.0,
        work,
        FlyoutEdge::Bottom,
        BarEdge::Top,
        6.0,
        8.0,
    );
    assert!(r.width <= work.width - 16.0 + 1e-3);
    assert!(r.height <= work.height - 16.0 + 1e-3);
    assert!(r.x >= work.x + 8.0 - 1e-3);
    assert!(r.y >= work.y - 1e-3 && r.y + r.height <= work.y + work.height - 8.0 + 1e-3);
}

#[test]
fn nan_and_infinite_inputs_sanitize_to_finite_non_negative_rect() {
    let work = WindowRect::new(0.0, 0.0, 1280.0, 720.0);
    let anchor = WindowRect::new(f32::NAN, f32::INFINITY, -10.0, f32::NEG_INFINITY);
    let r = compute_flyout_rect(
        anchor,
        f32::NAN,
        f32::INFINITY,
        work,
        FlyoutEdge::Auto,
        BarEdge::Unknown,
        f32::NAN,
        -5.0,
    );
    assert!(r.x.is_finite() && r.y.is_finite() && r.width.is_finite() && r.height.is_finite());
    assert!(r.width >= 1.0 && r.height >= 1.0);
    assert!(r.x >= work.x && r.x + r.width <= work.x + work.width + 1e-3);
    assert!(r.y >= work.y && r.y + r.height <= work.y + work.height + 1e-3);
}

#[test]
fn property_fuzz_10k_multi_monitor_negative_origin_and_mixed_dpi() {
    let mut rng = XorShift64::new(0x5EED_F100_0001_CAFE);
    let scales = [1.0f32, 1.25, 1.5, 1.75, 2.0, 3.0];

    for i in 0..10_000usize {
        let wx = rng.range_f32(-3840.0, 3840.0).round();
        let wy = rng.range_f32(-2160.0, 2160.0).round();
        let ww = rng.range_f32(120.0, 3840.0).round();
        let wh = rng.range_f32(120.0, 2160.0).round();
        let work = WindowRect::new(wx, wy, ww, wh);

        // Anchor may sit inside work area OR in a menu bar / taskbar strip just outside work area.
        let ax = rng.range_f32(wx - 80.0, wx + ww + 80.0);
        let ay = rng.range_f32(wy - 80.0, wy + wh + 80.0);
        let aw = rng.range_f32(0.0, 160.0);
        let ah = rng.range_f32(0.0, 80.0);
        let anchor = WindowRect::new(ax, ay, aw, ah);

        let cw = rng.range_f32(1.0, 1200.0);
        let ch = rng.range_f32(1.0, 1200.0);
        let gap = rng.range_f32(0.0, 24.0);
        let margin = rng.range_f32(0.0, 32.0);
        let pref = rng.pick_edge();
        let bar = rng.pick_bar_edge();

        let placed = compute_flyout_placement(anchor, cw, ch, work, pref, bar, gap, margin);
        let r = placed.rect;

        assert!(
            r.x.is_finite() && r.y.is_finite() && r.width.is_finite() && r.height.is_finite(),
            "case {i}: non-finite output {r:?}"
        );
        assert!(r.width >= 1.0 && r.height >= 1.0, "case {i}: zero size {r:?}");
        assert!(
            placed.resolved_edge != FlyoutEdge::Auto,
            "case {i}: resolved edge must be concrete"
        );

        let eps = 0.05;
        assert!(
            r.x >= wx - eps && r.x + r.width <= wx + ww + eps,
            "case {i}: horizontal out-of-bounds rect={r:?} work={work:?} margin={margin}"
        );
        assert!(
            r.y >= wy - eps && r.y + r.height <= wy + wh + eps,
            "case {i}: vertical out-of-bounds rect={r:?} work={work:?} margin={margin}"
        );

        // Mixed-DPI pixel snapping preserves finiteness and positive size and lands on exact pixels.
        let scale = scales[i % scales.len()];
        let snapped = snap_rect_to_scale(r, work, scale);
        assert!(
            snapped.x.is_finite()
                && snapped.y.is_finite()
                && snapped.width >= 1.0 / scale - 1e-4
                && snapped.height >= 1.0 / scale - 1e-4,
            "case {i}: invalid snapped rect {snapped:?} at scale {scale}"
        );
        for v in [snapped.x, snapped.y, snapped.width, snapped.height] {
            let px = v * scale;
            assert!(
                (px - px.round()).abs() < 1e-2,
                "case {i}: snapped value {v} at scale {scale} not pixel aligned ({px})"
            );
        }

        // Translation invariance across integer monitor shifts.
        if i % 10 == 0 {
            let dx = -1920.0;
            let dy = -1080.0;
            let shifted_anchor = WindowRect::new(ax + dx, ay + dy, aw, ah);
            let shifted_work = WindowRect::new(wx + dx, wy + dy, ww, wh);
            let shifted = compute_flyout_placement(
                shifted_anchor,
                cw,
                ch,
                shifted_work,
                pref,
                bar,
                gap,
                margin,
            );
            assert_eq!(shifted.resolved_edge, placed.resolved_edge);
            assert_eq!(shifted.flipped, placed.flipped);
            assert!((shifted.rect.x - (r.x + dx)).abs() < 0.05);
            assert!((shifted.rect.y - (r.y + dy)).abs() < 0.05);
            assert!((shifted.rect.width - r.width).abs() < 0.05);
            assert!((shifted.rect.height - r.height).abs() < 0.05);
        }
    }
}

#[test]
fn toggle_debounce_unit_and_property_fuzz() {
    let mut td = ToggleDebounce::new(DEFAULT_TRAY_TOGGLE_DEBOUNCE_MS);
    assert!(!td.should_suppress_reopen(1_000_000, None));

    let anchor = WindowRect::new(1380.0, 0.0, 28.0, 25.0);
    td.record_dismissal(1_000_000_000, Some(anchor));

    // Inside window & inside anchor -> suppress.
    assert!(td.should_suppress_reopen(1_150_000_000, Some((1390.0, 12.0))));
    // Inside window & outside anchor -> do not suppress.
    assert!(!td.should_suppress_reopen(1_150_000_000, Some((500.0, 12.0))));
    // Inside window & no pointer (Wayland/SNI fallback) -> suppress.
    assert!(td.should_suppress_reopen(1_199_999_999, None));
    // At exact boundary (200 ms elapsed) -> do not suppress.
    assert!(!td.should_suppress_reopen(1_200_000_000, Some((1390.0, 12.0))));
    // Non-monotonic timestamp -> do not suppress.
    assert!(!td.should_suppress_reopen(999_999_999, Some((1390.0, 12.0))));

    // Consume-once behavior.
    assert!(td.should_suppress_and_consume(1_100_000_000, Some((1390.0, 12.0))));
    assert!(!td.should_suppress_and_consume(1_100_000_001, Some((1390.0, 12.0))));

    // Property fuzz across 2,000 random windows/timestamps/points.
    let mut rng = XorShift64::new(0xDEBA_0CE5_1234_5678);
    for _ in 0..2_000 {
        let win_ms = 1 + (rng.next_u64() % 1_000);
        let win_ns = win_ms * 1_000_000;
        let t0 = rng.next_u64() % 1_000_000_000_000;
        let delta = rng.next_u64() % (win_ns * 2);
        let t1 = t0.saturating_add(delta);
        let ax = rng.range_f32(-1000.0, 1000.0);
        let ay = rng.range_f32(-1000.0, 1000.0);
        let aw = rng.range_f32(1.0, 100.0);
        let ah = rng.range_f32(1.0, 100.0);
        let rect = WindowRect::new(ax, ay, aw, ah);
        let mut d = ToggleDebounce::new(win_ms);
        d.record_dismissal(t0, Some(rect));

        let inside = (ax + aw * 0.5, ay + ah * 0.5);
        let outside = (ax - 5.0, ay - 5.0);
        assert_eq!(d.should_suppress_reopen(t1, Some(inside)), delta < win_ns);
        assert!(!d.should_suppress_reopen(t1, Some(outside)));
        assert_eq!(d.should_suppress_reopen(t1, None), delta < win_ns);
    }
}

#[test]
fn extreme_floats_nan_subpixel_and_fractional_scale_snap_never_panic_or_bleed() {
    // Extreme finite values (`3e38 + 3e38` would overflow `f32` to `inf`) must never panic or yield NaN.
    let extreme_cases = [
        (
            WindowRect::new(3e38, 3e38, 3e38, 3e38),
            WindowRect::new(3e38, 3e38, 3e38, 3e38),
            3e38_f32,
            3e38_f32,
            3e38_f32,
            3e38_f32,
        ),
        (
            WindowRect::new(-3e38, -3e38, 3e38, 3e38),
            WindowRect::new(-3e38, -3e38, 3e38, 3e38),
            3e38_f32,
            3e38_f32,
            10.0,
            10.0,
        ),
        (
            WindowRect::new(f32::NAN, f32::NEG_INFINITY, f32::INFINITY, -1.0),
            WindowRect::new(f32::INFINITY, f32::NAN, -5.0, 0.0),
            f32::NAN,
            -10.0,
            f32::INFINITY,
            f32::NAN,
        ),
    ];
    for (anchor, work, cw, ch, gap, margin) in extreme_cases {
        let placed = compute_flyout_placement(
            anchor,
            cw,
            ch,
            work,
            FlyoutEdge::Auto,
            BarEdge::Unknown,
            gap,
            margin,
        );
        let r = placed.rect;
        assert!(r.x.is_finite() && r.y.is_finite() && r.width.is_finite() && r.height.is_finite());
        let snapped = snap_rect_to_scale(r, work, 1.3);
        assert!(
            snapped.x.is_finite()
                && snapped.y.is_finite()
                && snapped.width.is_finite()
                && snapped.height.is_finite()
        );
    }

    // Sub-pixel work area (< 1 physical pixel): must stay strictly inside work area (never expand to 1.0).
    let tiny_work = WindowRect::new(10.2, 20.3, 0.25, 0.35);
    let snapped_tiny = snap_rect_to_scale(WindowRect::new(10.0, 20.0, 5.0, 5.0), tiny_work, 1.0);
    assert!(snapped_tiny.x >= tiny_work.x);
    assert!(snapped_tiny.y >= tiny_work.y);
    assert!(snapped_tiny.x + snapped_tiny.width <= tiny_work.x + tiny_work.width);
    assert!(snapped_tiny.y + snapped_tiny.height <= tiny_work.y + tiny_work.height);

    // Fuzz `snap_rect_to_scale` across 5,000 fractional work areas & fractional scales (zero 1-ULP bleed!).
    let mut rng = XorShift64::new(0x5A1E_F00D_9999_1337);
    let frac_scales = [1.0f32, 1.25, 1.3, 1.5, 1.75, 2.0, 2.333_333_3, 3.0];
    for i in 0..5_000usize {
        let wx = rng.range_f32(-2500.0, 2500.0);
        let wy = rng.range_f32(-1500.0, 1500.0);
        let ww = if i % 20 == 0 {
            rng.range_f32(0.05, 0.95)
        } else {
            rng.range_f32(1.5, 2400.0)
        };
        let wh = if i % 20 == 1 {
            rng.range_f32(0.05, 0.95)
        } else {
            rng.range_f32(1.5, 1600.0)
        };
        let work = WindowRect::new(wx, wy, ww, wh);
        let rect = WindowRect::new(
            rng.range_f32(wx - 200.0, wx + ww + 200.0),
            rng.range_f32(wy - 200.0, wy + wh + 200.0),
            rng.range_f32(0.1, ww + 200.0),
            rng.range_f32(0.1, wh + 200.0),
        );
        let scale = frac_scales[i % frac_scales.len()];
        let s = snap_rect_to_scale(rect, work, scale);
        assert!(
            s.x.is_finite() && s.y.is_finite() && s.width.is_finite() && s.height.is_finite(),
            "case {i}: non-finite snap {s:?}"
        );
        assert!(
            s.x >= work.x,
            "case {i}: left bleed s.x={} < work.x={} (scale={scale})",
            s.x,
            work.x
        );
        assert!(
            s.y >= work.y,
            "case {i}: top bleed s.y={} < work.y={} (scale={scale})",
            s.y,
            work.y
        );
        assert!(
            s.x + s.width <= work.x + work.width,
            "case {i}: right bleed {} > {} (scale={scale}, s={s:?}, work={work:?})",
            s.x + s.width,
            work.x + work.width
        );
        assert!(
            s.y + s.height <= work.y + work.height,
            "case {i}: bottom bleed {} > {} (scale={scale}, s={s:?}, work={work:?})",
            s.y + s.height,
            work.y + work.height
        );
    }
}
