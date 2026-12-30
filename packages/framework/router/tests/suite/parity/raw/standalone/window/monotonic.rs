//! Monotonic non-overshooting transitions, mid-drag pause preservation,
//! continuous lift handoff, short single-bucket flicks, and 2-frame uneven beats.
use super::*;

const WIDE_VIEWPORT: f32 = 8192.;

fn edge_x(rtl: bool, width: f32, travel: f32) -> f32 {
    if rtl { width - 4. - travel } else { 4. + travel }
}

fn gesture_at(rtl: bool, threshold: f32) -> InteractiveBackGesture {
    let mut g = InteractiveBackGesture::new(
        EdgeSwipeConfig::new()
            .rtl(rtl)
            .commit_velocity(threshold),
    );
    g.pointer_down(1, edge_x(rtl, WIDE_VIEWPORT, 0.), 100., WIDE_VIEWPORT, 0, true);
    g
}

/// Binary-searches the exact public release speed through `commit_velocity`.
fn release_speed(rtl: bool, moves: &[(f32, u64)], lift: (f32, u64)) -> (f32, f32) {
    let commits_at = |threshold: f32| -> (f32, bool) {
        let mut g = InteractiveBackGesture::new(
            EdgeSwipeConfig::new()
                .rtl(rtl)
                .drag_slop(0.0)
                .commit_progress(1.0)
                .commit_velocity(threshold),
        );
        g.pointer_down(1, edge_x(rtl, WIDE_VIEWPORT, 0.), 100., WIDE_VIEWPORT, 0, true);
        for &(p, us) in moves {
            g.pointer_move(1, edge_x(rtl, WIDE_VIEWPORT, p), 100., us);
        }
        let move_v = g.velocity_dp_s();
        let ok = g.pointer_up(1, edge_x(rtl, WIDE_VIEWPORT, lift.0), 100., lift.1)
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
        if commits_at(mid).1 { lo = mid; } else { hi = mid; }
    }
    (move_v, 0.5 * (lo + hi))
}

fn play_piecewise(
    hz: f64,
    per_frame: u32,
    gap: u64,
    before: f64,
    turn: f64,
    after: f64,
    tail: f64,
) -> (Vec<(f32, u64)>, (f32, u64)) {
    let end = turn + tail;
    let frame = 1e6 / hz;
    let sample = frame / f64::from(per_frame);
    let at = |us: f64| -> f32 {
        let us = us.clamp(0., end);
        ((before * us.min(turn) + after * (us - turn).max(0.)) / 1e6) as f32
    };
    let mut moves = Vec::new();
    let mut last = (0.0f32, 0u64);
    let mut samples = (1..)
        .map(|i| sample * f64::from(i))
        .take_while(|us| *us <= end + 0.5)
        .peekable();
    for i in 1.. {
        let f = (frame * f64::from(i)).min(end);
        let mut stamp = f as u64;
        while let Some(us) = samples.next_if(|us| *us <= f + 0.5) {
            last = (at(us), stamp.max(last.1));
            moves.push(last);
            stamp += gap;
        }
        if f >= end {
            break;
        }
    }
    (moves, last)
}

#[test]
fn piecewise_transitions_never_overshoot_or_undershoot_across_rates_and_coarse_ticks() {
    let mut decisions = Decisions::default();
    // P1-1: accelerating sub-threshold transitions must never overshoot into commit,
    // and decelerating super-threshold transitions must never undershoot into cancel.
    for &(threshold, before, after, expected) in &[
        (500.0f32, 100.0f64, 400.0f64, false),
        (500.0, 50.0, 380.0, false),
        (250.0, 50.0, 200.0, false),
        (1000.0, 200.0, 800.0, false),
        (500.0, 1500.0, 600.0, true),
        (500.0, 2000.0, 600.0, true),
        (500.0, 3000.0, 800.0, true),
    ] {
        for &hz in &[60., 90., 120., 240., 500., 1000.] {
            let groups: &[(u32, u64)] = if hz <= 120. { &[(1, 0), (2, 30), (4, 30)] } else { &[(1, 0)] };
            for &(per_frame, gap) in groups {
                for &tail in &[30e3, 33e3, 35e3, 40e3] {
                    let (moves, last) = play_piecewise(hz, per_frame, gap, before, 100e3, after, tail);
                    for rtl in [false, true] {
                        let mut g = gesture_at(rtl, threshold);
                        for &(p, us) in &moves {
                            g.pointer_move(1, edge_x(rtl, WIDE_VIEWPORT, p), 100., us);
                        }
                        let v = g.velocity_dp_s();
                        assert!(v >= 0.0, "negative velocity {v} on {before}->{after} @ {hz}Hz x{per_frame}");
                        decisions.check(
                            committed(&mut g, edge_x(rtl, WIDE_VIEWPORT, last.0), last.1 + 1000),
                            expected,
                        );
                    }
                }
            }
        }
    }

    // Coarse 15.625 ms GetMessageTime ticks on 100->400 (30-40 ms tail) must never commit.
    let tick = 15_625u64;
    for phase in 0..8u64 {
        let stamp = |t: u64| (t + phase * tick / 8) / tick * tick;
        for &step in &[1000u64, 2000, 4000, 8000, 8333, 16_667] {
            for &tail in &[30_000u64, 33_000, 40_000] {
                let end = 100_000 + tail;
                for rtl in [false, true] {
                    let mut g = gesture_at(rtl, 500.0);
                    let mut last = (0.0f32, 0u64);
                    let mut t = step;
                    while t <= end {
                        let p = (100. * t.min(100_000) as f64 + 400. * t.saturating_sub(100_000) as f64) / 1e6;
                        last = (p as f32, stamp(t));
                        g.pointer_move(1, edge_x(rtl, WIDE_VIEWPORT, last.0), 100., last.1);
                        t += step;
                    }
                    decisions.check(
                        committed(&mut g, edge_x(rtl, WIDE_VIEWPORT, last.0), last.1),
                        false,
                    );
                }
            }
        }
    }
    decisions.verify();
}

#[test]
fn monotonic_forward_drags_and_eases_never_produce_negative_velocity() {
    // Ease(p=3/4) and 1500->100 slow-down must remain non-negative at every sample.
    for power in [2, 3, 4] {
        for &hz in &[60., 90., 120.] {
            for &(per_frame, gap) in &[(1u32, 0u64), (2, 30), (4, 30)] {
                let frame = 1e6 / hz;
                let sample = frame / f64::from(per_frame);
                let end = 180e3;
                for rtl in [false, true] {
                    let mut g = gesture_at(rtl, 500.0);
                    let mut last_us = 0u64;
                    let mut samples = (1..)
                        .map(|i| sample * f64::from(i))
                        .take_while(|us| *us <= end + 0.5)
                        .peekable();
                    for i in 1.. {
                        let f = (frame * f64::from(i)).min(end);
                        let mut stamp = f as u64;
                        while let Some(us) = samples.next_if(|us| *us <= f + 0.5) {
                            let p = (100. * (1. - (1. - us / end).powi(power))) as f32;
                            last_us = stamp.max(last_us);
                            g.pointer_move(1, edge_x(rtl, WIDE_VIEWPORT, p), 100., last_us);
                            assert!(
                                g.velocity_dp_s() >= 0.0,
                                "negative ease velocity {} (p={power}, hz={hz}x{per_frame})",
                                g.velocity_dp_s()
                            );
                            stamp += gap;
                        }
                        if f >= end { break; }
                    }
                }
            }
        }
    }

    let (moves, _) = play_piecewise(60., 2, 30, 1500., 100e3, 100., 33e3);
    for rtl in [false, true] {
        let mut g = gesture_at(rtl, 500.0);
        for &(p, us) in &moves {
            g.pointer_move(1, edge_x(rtl, WIDE_VIEWPORT, p), 100., us);
            assert!(g.velocity_dp_s() >= 0.0, "1500->100 produced negative velocity {}", g.velocity_dp_s());
        }
    }

    // 2,500 deterministic random strictly monotonic forward traces -> 0 negative velocities.
    let mut rng = 0x5EED_CAFE_1234_5678u64;
    let next_u64 = |state: &mut u64| -> u64 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *state
    };
    let dts = [0u64, 30, 400, 1000, 4000, 8000, 8333, 11_111, 16_667, 25_000, 40_000];
    let mut neg_count = 0usize;
    for case in 0..2500usize {
        let rtl = case % 2 == 1;
        let mut g = gesture_at(rtl, 500.0);
        let n = 2 + (next_u64(&mut rng) as usize % 24);
        let (mut p, mut t) = (0.0f32, 0u64);
        for _ in 0..n {
            t += dts[next_u64(&mut rng) as usize % dts.len()];
            let dp = 0.05 + ((next_u64(&mut rng) % 3000) as f32) * 0.01;
            p += dp;
            g.pointer_move(1, edge_x(rtl, WIDE_VIEWPORT, p), 100., t);
            if g.velocity_dp_s() < 0.0 {
                neg_count += 1;
                break;
            }
        }
    }
    assert_eq!(neg_count, 0, "monotonic forward traces must never yield negative velocity");
}

#[test]
fn mid_drag_pauses_are_never_erased_on_single_or_burst_streams() {
    type PauseCase<'a> = (&'a str, &'a [(f32, u64)], f32);
    let cases: &[PauseCase<'_>] = &[
        ("3 fast + 40 ms @ 300", &[(32., 16_000), (64., 32_000), (96., 48_000), (108., 88_000)], 300.),
        ("3 fast + 45 ms @ 20", &[(32., 16_000), (64., 32_000), (96., 48_000), (96.9, 93_000)], 20.),
        ("2 fast + 60 ms @ 300", &[(32., 16_000), (64., 32_000), (82., 92_000)], 300.),
        ("5 fast + 35 ms @ 100", &[(16., 10_000), (32., 20_000), (48., 30_000), (64., 40_000), (80., 50_000), (83.5, 85_000)], 100.),
        ("5 fast + 38 ms @ 100", &[(16., 10_000), (32., 20_000), (48., 30_000), (64., 40_000), (80., 50_000), (83.8, 88_000)], 100.),
        ("5 fast + 40 ms @ 100", &[(16., 10_000), (32., 20_000), (48., 30_000), (64., 40_000), (80., 50_000), (84.0, 90_000)], 100.),
        ("5 fast + 45 ms @ 100", &[(16., 10_000), (32., 20_000), (48., 30_000), (64., 40_000), (80., 50_000), (84.5, 95_000)], 100.),
        (
            "60 Hz x2 burst + 40 ms @ 200",
            &[
                (12.5, 16_667), (25., 16_697),
                (37.5, 33_333), (50., 33_363),
                (62.5, 50_000), (75., 50_030),
                (83.0, 90_000),
            ],
            200.,
        ),
        (
            "60 Hz x2 burst + 25 ms @ 200",
            &[
                (12.5, 16_667), (25., 16_697),
                (37.5, 33_333), (50., 33_363),
                (62.5, 50_000), (75., 50_030),
                (80.0, 75_000),
            ],
            200.,
        ),
    ];

    for &(label, moves, expected_speed) in cases {
        for rtl in [false, true] {
            let mut g = gesture_at(rtl, 500.0);
            for &(p, us) in moves {
                g.pointer_move(1, edge_x(rtl, WIDE_VIEWPORT, p), 100., us);
            }
            let v = g.velocity_dp_s();
            assert!(
                (v - expected_speed).abs() <= 25.0,
                "{label} (rtl={rtl}): expected ~{expected_speed} dp/s, got {v}"
            );
            let &(end_p, end_us) = moves.last().expect("non-empty trace");
            assert!(
                !committed(&mut g, edge_x(rtl, WIDE_VIEWPORT, end_p), end_us + 1000),
                "{label} (rtl={rtl}) must cancel after pause (v={v})"
            );
        }
    }
}

#[test]
fn lift_is_smooth_without_jump_cliff_and_unpoisoned_after_mid_drag_pause() {
    let steady_60 = |speed: f64| -> Vec<(f32, u64)> {
        (1..=12)
            .map(|i| ((speed * f64::from(i) / 60.) as f32, (f64::from(i) * 1e6 / 60.) as u64))
            .collect()
    };

    for rtl in [false, true] {
        // P1-3: 100 + 5dp/8ms cancels, 200 + 4.5dp/8ms cancels, 400 + 8dp/8ms commits.
        for &(base, dx, expected) in &[
            (100., 5.0f32, false),
            (200., 4.5, false),
            (400., 8.0, true),
        ] {
            let moves = steady_60(base);
            let &(lp, lt) = moves.last().expect("steady trace");
            let (_, v) = release_speed(rtl, &moves, (lp + dx, lt + 8_000));
            assert_eq!(
                v >= 500.0,
                expected,
                "lift {base} + {dx}dp/8ms (rtl={rtl}): got {v} dp/s"
            );
        }

        // Smooth monotonic ramp from +6.5 dp to +10.0 dp over 8 ms (zero cliff at 8.3->8.4 dp).
        let moves = steady_60(400.);
        let &(lp, lt) = moves.last().expect("steady trace");
        let mut prev_v = 0.0f32;
        for step in 65..=100 {
            let dx = step as f32 * 0.1;
            let (_, v) = release_speed(rtl, &moves, (lp + dx, lt + 8_000));
            if step > 65 {
                assert!(v >= prev_v - 0.1, "non-monotonic lift at dx={dx}: {prev_v} -> {v}");
                assert!(
                    v - prev_v < 25.0,
                    "discontinuous lift cliff at dx={dx}: {prev_v} -> {v}"
                );
            }
            prev_v = v;
        }

        // P1-3 part 2: 3 fast + 50 ms pause + +10 dp / 0..4 ms lift must commit >= 625 dp/s.
        let paused = [(32., 16_000), (64., 32_000), (96., 48_000), (111., 98_000)];
        for &lift_dt in &[0u64, 1_000, 4_000] {
            let (_, v) = release_speed(rtl, &paused, (121., 98_000 + lift_dt));
            assert!(
                v >= 625.0,
                "post-pause +10dp/{lift_dt}us lift (rtl={rtl}) must commit >= 625 dp/s, got {v}"
            );
        }
    }
}

#[test]
fn single_bucket_short_flicks_and_lift_displacement_commit() {
    for rtl in [false, true] {
        // P2-2: origin=(0,0), move=(2.0, 16667), lift=(30.0, 20000) must include end.pos.
        let (_, v) = release_speed(rtl, &[(2.0, 16_667)], (30.0, 20_000));
        assert!(v >= 500.0, "single-move lift (rtl={rtl}) ignored end.pos: got {v}");

        // P2-1: 15 ms short flick must not mix origin_tail.pos with origin.us.
        let short_flick = [(1.0, 2_000), (2.0, 4_000), (3.5, 7_000), (3.6, 8_000), (10.5, 15_000)];
        let (_, v) = release_speed(rtl, &short_flick, (10.5, 15_000));
        assert!(v >= 648.0, "15 ms short flick (rtl={rtl}) got {v}");

        // P2-1: 240/500/1000 Hz 450->1000 over 15 ms must commit >= 648 dp/s.
        for &hz in &[240., 500., 1000.] {
            let step = 1e6 / hz;
            let mut moves = Vec::new();
            let mut last = (0.0f32, 0u64);
            let mut i = 1u32;
            while step * f64::from(i) <= 15_000.5 {
                let t = step * f64::from(i);
                let p = ((450. * t.min(8_000.) + 1000. * (t - 8_000.).max(0.)) / 1e6) as f32;
                last = (p, t as u64);
                moves.push(last);
                i += 1;
            }
            let (_, v) = release_speed(rtl, &moves, last);
            assert!(v >= 648.0, "{hz} Hz 15 ms flick (rtl={rtl}) got {v}");
        }
    }
}

#[test]
fn two_frame_uneven_digitizer_recovers_exact_speed() {
    for rtl in [false, true] {
        // P3-2: 90 Hz digitizer on 60 Hz display over 2 frames (33.3 ms):
        // 400 dp/s (2+1 samples) must cancel (~400 dp/s); 700 dp/s (1+2) must commit (~700 dp/s).
        let slow_2_1 = [
            ((400. * 5_555. / 1e6) as f32, 16_667),
            ((400. * 16_667. / 1e6) as f32, 16_697),
            ((400. * 27_778. / 1e6) as f32, 33_333),
        ];
        let (v_slow, lift_slow) = release_speed(rtl, &slow_2_1, (slow_2_1[2].0, 34_333));
        assert!(
            (v_slow - 400.).abs() <= 25.0 && lift_slow < 500.0,
            "m==2 400 dp/s 2+1 (rtl={rtl}): move={v_slow}, lift={lift_slow}"
        );

        let fast_1_2 = [
            ((700. * 11_111. / 1e6) as f32, 16_667),
            ((700. * 22_222. / 1e6) as f32, 33_333),
            ((700. * 33_333. / 1e6) as f32, 33_363),
        ];
        let (v_fast, lift_fast) = release_speed(rtl, &fast_1_2, (fast_1_2[2].0, 34_363));
        assert!(
            (v_fast - 700.).abs() <= 25.0 && lift_fast >= 500.0,
            "m==2 700 dp/s 1+2 (rtl={rtl}): move={v_fast}, lift={lift_fast}"
        );
    }
}

#[test]
fn monotonic_pause_and_lift_paths_allocate_nothing() {
    let (outcome, allocations) = nativeview_test_support::count_allocs(|| {
        let mut g = gesture_at(false, 500.0);
        for &(p, us) in &[
            (12.5, 16_667), (25., 16_697),
            (37.5, 33_333), (50., 33_363),
            (62.5, 50_000), (75., 50_030),
            (83.0, 90_000),
        ] {
            std::hint::black_box(g.pointer_move(1, edge_x(false, WIDE_VIEWPORT, p), 100., us));
        }
        g.pointer_up(1, edge_x(false, WIDE_VIEWPORT, 93.0), 100., 94_000)
    });
    assert_eq!((outcome, allocations), (EdgeSwipeOutcome::Committed, 0));
}
