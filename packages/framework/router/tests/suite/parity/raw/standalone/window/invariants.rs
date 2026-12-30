//! Scale invariance, custom velocity thresholds, and non-uniform host physics.
use super::*;

const WIDE_VIEWPORT: f32 = 8192.;

fn edge_x(rtl: bool, width: f32, travel: f32) -> f32 {
    if rtl { width - 4. - travel } else { 4. + travel }
}

fn gesture_with(rtl: bool, threshold: f32) -> InteractiveBackGesture {
    let mut g = InteractiveBackGesture::new(
        EdgeSwipeConfig::new()
            .rtl(rtl)
            .commit_velocity(threshold),
    );
    g.pointer_down(1, edge_x(rtl, WIDE_VIEWPORT, 0.), 100., WIDE_VIEWPORT, 0, true);
    g
}

fn pager_with(rtl: bool, threshold: f32) -> PageSwipe {
    let mut p = PageSwipe::new(
        3,
        1,
        EdgeSwipeConfig::new()
            .rtl(rtl)
            .commit_velocity(threshold),
    );
    assert!(p.begin(1, edge_x(rtl, WIDE_VIEWPORT, 0.), 100., WIDE_VIEWPORT, 0));
    p
}

#[derive(Clone, Copy)]
enum Trace {
    Steady { speed: f64, end: f64 },
    Change { before: f64, turn: f64, after: f64, end: f64 },
    Ease { travel: f64, power: i32, end: f64 },
}

impl Trace {
    fn end(self) -> f64 {
        match self {
            Self::Steady { end, .. } | Self::Change { end, .. } | Self::Ease { end, .. } => end,
        }
    }

    fn at(self, us: f64) -> f32 {
        let us = us.clamp(0., self.end());
        (match self {
            Self::Steady { speed, .. } => speed * us / 1e6,
            Self::Change { before, turn, after, .. } => {
                (before * us.min(turn) + after * (us - turn).max(0.)) / 1e6
            }
            Self::Ease { travel, power, end } => travel * (1. - (1. - us / end).powi(power)),
        }) as f32
    }
}

fn play(
    frame: f64,
    sample: f64,
    phase: (f64, f64),
    gap: u64,
    trace: Trace,
    mut deliver: impl FnMut(f32, u64),
) -> (f32, u64) {
    let mut last = (0., 0);
    let mut samples = (1..)
        .map(|i| sample * f64::from(i) - phase.1)
        .take_while(|us| *us <= trace.end() + 0.5)
        .peekable();
    for i in 1.. {
        let f = (frame * f64::from(i) - phase.0).min(trace.end());
        let mut stamp = f as u64;
        while let Some(us) = samples.next_if(|us| *us <= f + 0.5) {
            last = (trace.at(us), stamp.max(last.1));
            deliver(last.0, last.1);
            stamp += gap;
        }
        if f >= trace.end() {
            break;
        }
    }
    last
}

/// Measures the exact release velocity through the public `commit_velocity`
/// decision boundary (binary search to `< 0.01 dp/s`).
fn measure_release_speed(
    rtl: bool,
    moves: &[(f32, u64)],
    lift: (f32, u64),
    scale: f32,
) -> (f32, f32) {
    let width = 1024.0f32;
    let commits_at = |threshold: f32| -> (f32, bool) {
        let mut g = InteractiveBackGesture::new(
            EdgeSwipeConfig::new()
                .rtl(rtl)
                .drag_slop(0.0)
                .commit_progress(1.0)
                .commit_velocity(threshold),
        );
        g.pointer_down(1, edge_x(rtl, width, 0.), 100., width, 0, true);
        for &(p, us) in moves {
            g.pointer_move(1, edge_x(rtl, width, p * scale), 100., us);
        }
        let move_v = g.velocity_dp_s();
        let ok = g.pointer_up(1, edge_x(rtl, width, lift.0 * scale), 100., lift.1)
            == EdgeSwipeOutcome::Committed;
        (move_v, ok)
    };
    let (move_v, any) = commits_at(0.001);
    if !any {
        return (move_v, 0.0);
    }
    let (mut lo, mut hi) = (0.001f32, 6001.0f32);
    for _ in 0..24 {
        let mid = 0.5 * (lo + hi);
        if commits_at(mid).1 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (move_v, 0.5 * (lo + hi))
}

#[test]
fn gesture_velocity_is_linearly_scale_invariant_across_regimes() {
    let frames = [60., 90., 120.];
    let scales = [0.25f32, 0.5, 1.0, 2.0, 4.0];
    let scenarios = [
        Trace::Steady { speed: 400., end: 200e3 },
        Trace::Change { before: 1200., turn: 100e3, after: 80., end: 133_334. },
        Trace::Change { before: 120., turn: 100e3, after: 900., end: 133_000. },
        Trace::Change { before: 400., turn: 100e3, after: 550., end: 133_000. },
        Trace::Ease { travel: 100., power: 2, end: 180e3 },
    ];

    for hz in frames {
        for dig in [60., 90., 120., 240.] {
            let (f, s) = (1e6 / hz, 1e6 / dig);
            for trace in scenarios {
                let mut moves = Vec::new();
                let last = play(f, s, (f * 0.25, s * 0.5), 30, trace, |p, us| {
                    moves.push((p, us));
                });
                let (base_move, base_lift) =
                    measure_release_speed(false, &moves, (last.0, last.1 + 1000), 1.0);
                let (_, base_fwd_lift) =
                    measure_release_speed(false, &moves, (last.0 + 6.0, last.1 + 8000), 1.0);

                for k in scales {
                    let (sm, sl) = measure_release_speed(false, &moves, (last.0, last.1 + 1000), k);
                    let eps = 0.05 * k.max(1.0);
                    assert!(
                        (sm - k * base_move).abs() <= eps,
                        "hz={hz} dig={dig} k={k}: move {sm} vs {}",
                        k * base_move
                    );
                    assert!(
                        (sl - k * base_lift).abs() <= eps,
                        "hz={hz} dig={dig} k={k}: lift {sl} vs {}",
                        k * base_lift
                    );

                    let (_, sfl) =
                        measure_release_speed(false, &moves, (last.0 + 6.0, last.1 + 8000), k);
                    assert!(
                        (sfl - k * base_fwd_lift).abs() <= eps,
                        "hz={hz} dig={dig} k={k}: fwd lift {sfl} vs {}",
                        k * base_fwd_lift
                    );

                    let (rm, rl) = measure_release_speed(true, &moves, (last.0, last.1 + 1000), k);
                    assert!((rm - sm).abs() <= eps);
                    assert!((rl - sl).abs() <= eps);
                }
            }
        }
    }
}

#[test]
fn custom_velocity_thresholds_scale_cleanly_across_slow_down_flick_and_uneven_digitizers() {
    let mut decisions = Decisions::default();
    for threshold in [250.0f32, 500.0, 900.0] {
        let s = f64::from(threshold) / 500.0;
        for hz in [60., 90., 120.] {
            for (per_frame, gap) in [(1u32, 0u64), (2, 30), (4, 400)] {
                let frame = 1e6 / hz;
                let sample = frame / f64::from(per_frame);
                for (trace, expected) in [
                    (Trace::Change { before: 1500. * s, turn: 100e3, after: 60. * s, end: 133_334. }, false),
                    (Trace::Change { before: 100. * s, turn: 100e3, after: 800. * s, end: 133_000. }, true),
                    (Trace::Change { before: 400. * s, turn: 100e3, after: 550. * s, end: 133_000. }, true),
                    (Trace::Change { before: 700. * s, turn: 100e3, after: 450. * s, end: 133_000. }, false),
                ] {
                    for rtl in [false, true] {
                        let mut g = gesture_with(rtl, threshold);
                        let (end, us) = play(frame, sample, (0., 0.), gap, trace, |p, t| {
                            g.pointer_move(1, edge_x(rtl, WIDE_VIEWPORT, p), 100., t);
                        });
                        decisions.check(
                            committed(&mut g, edge_x(rtl, WIDE_VIEWPORT, end), us + 1000),
                            expected,
                        );

                        let mut p = pager_with(rtl, threshold);
                        let (end, us) = play(frame, sample, (0., 0.), gap, trace, |pos, t| {
                            p.drag(1, edge_x(rtl, WIDE_VIEWPORT, pos), 100., t);
                        });
                        assert!(p.dragging());
                        decisions.check(
                            p.release(1, edge_x(rtl, WIDE_VIEWPORT, end), 100., us + 1000) == Some(0),
                            expected,
                        );
                    }
                }
            }
        }
        for hz in [60., 90., 120.] {
            for dig in [90., 100., 120., 125., 240.] {
                for phase in 0..8 {
                    let (f, smp) = (1e6 / hz, 1e6 / dig);
                    let ph = (f * f64::from(phase / 4) / 4., smp * f64::from(phase % 4) / 4.);
                    for (trace, expected) in [
                        (Trace::Steady { speed: 400. * s, end: 233e3 }, false),
                        (Trace::Steady { speed: 700. * s, end: 233e3 }, true),
                        (Trace::Change { before: 150. * s, turn: 100e3, after: 850. * s, end: 133_000. }, true),
                        (Trace::Change { before: 1600. * s, turn: 100e3, after: 60. * s, end: 133_000. }, false),
                    ] {
                        let mut g = gesture_with(false, threshold);
                        let (end, us) = play(f, smp, ph, 30, trace, |pos, t| {
                            g.pointer_move(1, edge_x(false, WIDE_VIEWPORT, pos), 100., t);
                        });
                        decisions.check(
                            committed(&mut g, edge_x(false, WIDE_VIEWPORT, end), us + 1000),
                            expected,
                        );
                    }
                }
            }
        }
    }
    decisions.verify();
}

#[test]
fn variable_rate_pauses_and_dropped_frames_preserve_physical_velocity() {
    for rtl in [false, true] {
        // Fast drag -> 50 ms mid-drag pause (< 100 ms reset) -> slow 300 dp/s move cancels.
        let mut g = gesture(rtl);
        for &(p, us) in &[(32., 16_000), (64., 32_000), (96., 48_000), (111., 98_000)] {
            g.pointer_move(1, x(rtl, p), 100., us);
        }
        assert!((g.velocity_dp_s() - 300.).abs() < 1e-2, "got {}", g.velocity_dp_s());
        assert!(!committed(&mut g, x(rtl, 111.), 99_000));

        // Slow variable-rate mouse -> 50 ms pause -> fast 1250 dp/s flick commits.
        let mut g = gesture(rtl);
        for &(p, us) in &[
            (2., 10_000), (4., 20_000), (6., 30_000),
            (16., 80_000), (26., 88_000), (36., 96_000),
        ] {
            g.pointer_move(1, x(rtl, p), 100., us);
        }
        assert!(g.velocity_dp_s() >= 1000., "got {}", g.velocity_dp_s());
        assert!(committed(&mut g, x(rtl, 36.), 97_000));

        // Steady 400 dp/s 60 Hz drag with a dropped frame (4 samples drained at 100 ms) cancels.
        let mut g = gesture(rtl);
        for &(p, us) in &[
            (3.333, 16_667), (6.667, 16_697),
            (10.0, 33_333), (13.333, 33_363),
            (16.667, 50_000), (20.0, 50_030),
            (23.333, 66_667), (26.667, 66_697),
            (30.0, 100_000), (33.333, 100_030), (36.667, 100_060), (40.0, 100_090),
        ] {
            g.pointer_move(1, x(rtl, p), 100., us);
        }
        assert!((g.velocity_dp_s() - 400.).abs() < 10., "got {}", g.velocity_dp_s());
        assert!(!committed(&mut g, x(rtl, 40.0), 101_000));
    }
}
