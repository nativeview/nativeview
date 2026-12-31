//! Pass 9 fidelity: scale-invariant beat validation, isolated-skip period accuracy,
//! smooth horizon-free recency weighting, 2-frame burst phase/drop invariance,
//! short post-pause flicks, single-bucket held-frame lifts, and 20k-trace monotonicity.
use super::*;

const WIDE: f32 = 8192.;

fn edge_x(rtl: bool, travel: f32) -> f32 {
    if rtl { WIDE - 4. - travel } else { 4. + travel }
}

fn gesture_at(rtl: bool, threshold: f32) -> InteractiveBackGesture {
    let mut g = InteractiveBackGesture::new(
        EdgeSwipeConfig::new()
            .rtl(rtl)
            .commit_velocity(threshold),
    );
    g.pointer_down(1, edge_x(rtl, 0.), 100., WIDE, 0, true);
    g
}

fn release_speed(rtl: bool, moves: &[(f32, u64)], lift: (f32, u64)) -> (f32, f32) {
    let commits_at = |threshold: f32| -> (f32, bool) {
        let mut g = InteractiveBackGesture::new(
            EdgeSwipeConfig::new()
                .rtl(rtl)
                .drag_slop(0.0)
                .commit_progress(1.0)
                .commit_velocity(threshold),
        );
        g.pointer_down(1, edge_x(rtl, 0.), 100., WIDE, 0, true);
        for &(p, us) in moves {
            g.pointer_move(1, edge_x(rtl, p), 100., us);
        }
        let move_v = g.velocity_dp_s();
        let ok = g.pointer_up(1, edge_x(rtl, lift.0), 100., lift.1) == EdgeSwipeOutcome::Committed;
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

#[test]
fn dropped_frames_and_single_sample_pauses_cancel_smoothly() {
    type Case<'a> = (&'a str, &'a [(f32, u64)], (f32, u64), Option<(f32, f32)>);
    let cases: &[Case<'_>] = &[
        // P1-1a: 60 Hz dropped final & interior frames (dp = 2x across 2x gap).
        (
            "60Hz 300 dropped final frame",
            &[(5., 16_667), (10., 33_333), (15., 50_000), (20., 66_667), (30., 100_000)],
            (30., 101_000),
            Some((280., 320.)),
        ),
        (
            "60Hz 400 dropped final frame",
            &[(6.667, 16_667), (13.333, 33_333), (20., 50_000), (26.667, 66_667), (40., 100_000)],
            (40., 101_000),
            Some((380., 420.)),
        ),
        (
            "60Hz 400 dropped interior frame",
            &[(6.667, 16_667), (13.333, 33_333), (26.667, 66_667), (33.333, 83_333), (40., 100_000)],
            (40., 101_000),
            Some((380., 420.)),
        ),
        // P1-1b: 90/120/60 Hz single-sample pauses spanning a 2x gap (dp << dp_prev).
        (
            "90Hz 1500->50 over 22.2ms",
            &[(16.667, 11_111), (33.333, 22_222), (50., 33_333), (66.667, 44_444), (67.778, 66_667)],
            (67.778, 67_667),
            None,
        ),
        (
            "120Hz 1500->50 over 16.67ms",
            &[(12.5, 8_333), (25., 16_667), (37.5, 25_000), (50., 33_333), (50.833, 50_000)],
            (50.833, 51_000),
            None,
        ),
        (
            "60Hz 1500->300 over 33.3ms",
            &[(25., 16_667), (50., 33_333), (75., 50_000), (100., 66_667), (110., 100_000)],
            (110., 101_000),
            None,
        ),
        // P3-1: skip-free stream ending on an arbitrary 1.5x (25 ms) gap must not fake-beat.
        (
            "60Hz skip-free + 25ms gap @ 400",
            &[(10., 16_667), (20., 33_333), (30., 50_000), (40., 75_000)],
            (40., 76_000),
            None,
        ),
    ];

    for rtl in [false, true] {
        for &(label, moves, lift, band) in cases {
            let (mv, lv) = release_speed(rtl, moves, lift);
            assert!(
                mv >= 0.0 && lv < 500.0,
                "P1-1/P3-1 {label} (rtl={rtl}): expected cancel, got move={mv}, lift={lv}"
            );
            if let Some((lo, hi)) = band {
                assert!(
                    (lo..=hi).contains(&mv),
                    "P1-1 {label} (rtl={rtl}): expected [{lo}, {hi}], got move={mv}"
                );
            }
        }
    }
}

#[test]
fn two_frame_bursts_handle_mid_frame_early_flush_and_dropped_frames() {
    for rtl in [false, true] {
        // P1-2a: 120 Hz mid-frame 1+2 @ 600 dp/s (f0 = 8.5 ms) must commit near 600.
        let mid_1_2 = [(5.0, 8_500), (10.0, 25_167), (15.0, 25_197)];
        let (mv, lv) = release_speed(rtl, &mid_1_2, (15.0, 26_197));
        assert!(
            (mv - 600.0).abs() <= 25.0 && lv >= 500.0,
            "P1-2 mid-frame 1+2 @ 600 (rtl={rtl}): move={mv}, lift={lv}"
        );

        // P1-2b: 120 Hz early final flush 2+1 @ 400 dp/s (df = 8.33 ms) must cancel (< 500);
        // timestamps match 180/120 2+1 @ 700 dp/s (ratio 7/6), so minimax period yields ~470 dp/s.
        let early_2_1 = [(3.333, 16_667), (6.667, 16_697), (10.0, 25_000)];
        let (mv, lv) = release_speed(rtl, &early_2_1, (10.0, 26_000));
        assert!(
            (mv - 400.0).abs() <= 75.0 && lv < 500.0,
            "P1-2 early flush 2+1 @ 400 (rtl={rtl}): move={mv}, lift={lv}"
        );

        // P1-2c: 120 Hz dropped frame 0 (4+2) @ 350 dp/s must cancel near 350.
        let dp350 = (350.0 / 120.0) as f32;
        let drop0_4_2 = [
            (dp350, 33_333), (2. * dp350, 33_363), (3. * dp350, 33_393), (4. * dp350, 33_423),
            (5. * dp350, 50_000), (6. * dp350, 50_030),
        ];
        let (mv, lv) = release_speed(rtl, &drop0_4_2, (6. * dp350, 51_030));
        assert!(
            (mv - 350.0).abs() <= 25.0 && lv < 500.0,
            "P1-2 drop0 4+2 @ 350 (rtl={rtl}): move={mv}, lift={lv}"
        );

        // P1-2d: 120 Hz dropped frame 1 (2+4) @ 600 dp/s must commit near 600.
        let drop1_2_4 = [
            (5.0, 16_667), (10.0, 16_697),
            (15.0, 50_000), (20.0, 50_030), (25.0, 50_060), (30.0, 50_090),
        ];
        let (mv, lv) = release_speed(rtl, &drop1_2_4, (30.0, 51_090));
        assert!(
            (mv - 600.0).abs() <= 25.0 && lv >= 500.0,
            "P1-2 drop1 2+4 @ 600 (rtl={rtl}): move={mv}, lift={lv}"
        );

        // Smooth continuity across f0 in [8_000..=25_000] us on 1+2 (no step cliff).
        let mut prev_v: Option<f32> = None;
        for step in 0..=85u64 {
            let f0 = 8_000 + step * 200;
            let m = [(5.0, f0), (10.0, f0 + 16_667), (15.0, f0 + 16_697)];
            let (v, _) = release_speed(rtl, &m, (15.0, f0 + 17_697));
            if let Some(p) = prev_v {
                assert!(
                    (v - p).abs() <= 30.0,
                    "P1-2 m==2 f0={f0} jump (rtl={rtl}): {p} -> {v}"
                );
            }
            prev_v = Some(v);
        }
    }
}

#[test]
fn horizon_free_smoothing_eliminates_pause_cliff_and_handles_burst_pauses() {
    for rtl in [false, true] {
        // P1-3a: 60 Hz 1500 -> dead stop over 19-22 ms cancels cleanly without a +658 dp/s cliff.
        for &dt_stop in &[19_000u64, 20_000, 21_000, 22_000] {
            let m = [
                (25., 16_667), (50., 33_333), (75., 50_000), (100., 66_667),
                (100.01, 66_667 + dt_stop),
            ];
            let (mv, lv) = release_speed(rtl, &m, (100.01, 67_667 + dt_stop));
            assert!(
                mv < 200.0 && lv < 200.0,
                "P1-3 60Hz stop {dt_stop}us (rtl={rtl}): move={mv}, lift={lv}"
            );
        }

        // Continuity sweep across r = 1.15 (16.67..30 ms in 250 us steps).
        let mut prev_v: Option<f32> = None;
        for step in 0..=53u64 {
            let dt = 16_667 + step * 250;
            let m = [(25., 16_667), (50., 33_333), (75., 50_000), (100., 66_667), (100.01, 66_667 + dt)];
            let (v, _) = release_speed(rtl, &m, (100.01, 67_667 + dt));
            if let Some(p) = prev_v {
                assert!((v - p).abs() <= 15.0, "P1-3 cliff at dt={dt} (rtl={rtl}): {p} -> {v}");
            }
            prev_v = Some(v);
        }

        // P1-3b: jittered 60 Hz 1500 -> 60 over 20 ms & 120 Hz x 2 21 ms pause cancel.
        let jit_slow = [(25., 16_667), (50., 33_333), (75., 50_000), (100., 66_667), (101.2, 86_667)];
        let (mv, lv) = release_speed(rtl, &jit_slow, (101.2, 87_667));
        assert!(mv < 250.0 && lv < 250.0, "P1-3 60Hz jit 1500->60 (rtl={rtl}): move={mv}, lift={lv}");

        let pause_120x2 = [
            (6.25, 8_333), (12.5, 8_363), (18.75, 16_667), (25., 16_697),
            (31.25, 25_000), (37.5, 25_030), (39.6, 46_030), (41.7, 46_060),
        ];
        let (mv, lv) = release_speed(rtl, &pause_120x2, (41.7, 47_060));
        assert!(mv < 400.0 && lv < 500.0, "P1-3 120Hz x2 21ms pause (rtl={rtl}): move={mv}, lift={lv}");

        // P2-3: 60 Hz x 2 and 60 Hz x 4 18-22 ms burst pauses at 200 dp/s cancel.
        for &p_us in &[18_000u64, 20_000, 22_000] {
            let dp2 = (200.0 * p_us as f64 / 2e6) as f32;
            let b2 = [
                (12.5, 16_667), (25., 16_697), (37.5, 33_333), (50., 33_363),
                (62.5, 50_000), (75., 50_030), (75. + dp2, 50_030 + p_us), (75. + 2. * dp2, 50_060 + p_us),
            ];
            let (mv, lv) = release_speed(rtl, &b2, (75. + 2. * dp2, 51_060 + p_us));
            assert!(lv < 500.0, "P2-3 60Hz x2 {p_us}us pause (rtl={rtl}): move={mv}, lift={lv}");

            let dp4 = (200.0 * p_us as f64 / 4e6) as f32;
            let b4 = [
                (6.25, 16_667), (12.5, 16_697), (18.75, 16_727), (25., 16_757),
                (31.25, 33_333), (37.5, 33_363), (43.75, 33_393), (50., 33_423),
                (50. + dp4, 33_423 + p_us), (50. + 2. * dp4, 33_453 + p_us),
                (50. + 3. * dp4, 33_483 + p_us), (50. + 4. * dp4, 33_513 + p_us),
            ];
            let (mv, lv) = release_speed(rtl, &b4, (50. + 4. * dp4, 34_513 + p_us));
            assert!(lv < 500.0, "P2-3 60Hz x4 {p_us}us pause (rtl={rtl}): move={mv}, lift={lv}");
        }

        // P3-2: 60 Hz 450 dp/s with frame 4 (idx=3) late +4..+5 ms cancels.
        for &jitter in &[4_000u64, 5_000] {
            let fr4 = [
                (7.5, 16_667), (15., 33_333), (22.5, 50_000),
                (30., 66_667 + jitter), (37.5, 83_333), (45., 100_000),
            ];
            let (mv, lv) = release_speed(rtl, &fr4, (45., 101_000));
            assert!(lv < 500.0, "P3-2 450 frame-4 +{jitter}us (rtl={rtl}): move={mv}, lift={lv}");
        }
    }
}

#[test]
fn windows_coarse_clock_and_sub_rate_isolated_skips_stay_accurate_across_all_phases() {
    // P1-4a: Windows 15.625 ms GetMessageTime + 60 Hz across ALL 8 phases, counts 4..=24.
    let mut decisions = Decisions::default();
    for rtl in [false, true] {
        for phase in 0..8u64 {
            for &(speed, expected) in &[
                (400.0f64, false), (550.0, true), (600.0, true),
                (700.0, true), (800.0, true), (900.0, true),
            ] {
                for count in 4..=24u64 {
                    let mut g = gesture_at(rtl, 500.0);
                    let mut last = (0.0f32, 0u64);
                    for i in 1..=count {
                        let t = i * 16_667;
                        let stamp = ((t + phase * 15_625 / 8) / 15_625) * 15_625;
                        last = ((speed * t as f64 / 1e6) as f32, stamp);
                        g.pointer_move(1, edge_x(rtl, last.0), 100., last.1);
                    }
                    decisions.check(committed(&mut g, edge_x(rtl, last.0), last.1), expected);
                }
            }
        }
    }
    decisions.verify();

    // P1-4b: 50-59.94/60, 80-89/90, 110-119/120 Hz across all 8 phases (incl. 58/60 Hz @ 550/600).
    let pairs: &[(f64, &[f64])] = &[
        (60., &[50., 55., 58., 59.94]),
        (90., &[80., 85., 89.]),
        (120., &[110., 115., 119.]),
    ];
    let mut sub_decisions = Decisions::default();
    for &(disp, sensors) in pairs {
        let frame = 1e6 / disp;
        for &sens in sensors {
            let sample = 1e6 / sens;
            for ph in 0..8u32 {
                let ph_us = f64::from(ph) * frame / 8.0;
                for &(speed, expected) in &[(400.0f64, false), (550.0, true), (600.0, true), (700.0, true)] {
                    let mut moves = Vec::new();
                    let mut prev_f = 0u64;
                    for i in 1..=80u32 {
                        let t = sample * f64::from(i);
                        let raw_fr = ((t + ph_us) / frame).ceil() * frame - ph_us;
                        let fr = if raw_fr <= 0.0 { frame as u64 } else { raw_fr as u64 };
                        moves.push(((speed * t / 1e6) as f32, fr));
                        if moves.len() >= 5 && (fr.saturating_sub(prev_f)) as f64 > 1.5 * frame {
                            for extra in 0..=2u32 {
                                if extra > 0 {
                                    let tj = sample * f64::from(i + extra);
                                    let rj = ((tj + ph_us) / frame).ceil() * frame - ph_us;
                                    moves.push(((speed * tj / 1e6) as f32, rj as u64));
                                }
                                for rtl in [false, true] {
                                    let mut g = gesture_at(rtl, 500.0);
                                    for &(p, us) in &moves {
                                        g.pointer_move(1, edge_x(rtl, p), 100., us);
                                    }
                                    let &(ep, et) = moves.last().expect("non-empty");
                                    sub_decisions.check(
                                        committed(&mut g, edge_x(rtl, ep), et + 1000),
                                        expected,
                                    );
                                }
                            }
                            break;
                        }
                        prev_f = fr;
                    }
                }
            }
        }
    }
    sub_decisions.verify();
}

#[test]
fn high_rate_short_post_pause_flicks_and_single_bucket_held_lift() {
    for rtl in [false, true] {
        // P2-1a: 1000 Hz 20 ms pause + 8 ms flick @ 2000 dp/s commits.
        let mut m1000 = vec![(1.0f32, 10_000u64)];
        for i in 1..=8u64 {
            m1000.push((1.0 + 2.0 * i as f32, 30_000 + i * 1_000));
        }
        let (mv, lv) = release_speed(rtl, &m1000, (19.0, 38_500));
        assert!(mv >= 800.0 && lv >= 800.0, "P2-1 1000Hz 20ms+8ms (rtl={rtl}): move={mv}, lift={lv}");

        // P2-1b: 240 Hz 30 ms pause + 8.33 ms flick @ 2000 dp/s commits.
        let m240 = [
            (1.0f32, 10_000u64),
            (3.0, 40_000),
            (3.0 + (2000. * 4_167. / 1e6) as f32, 44_167),
            (3.0 + (2000. * 8_333. / 1e6) as f32, 48_333),
        ];
        let &(lp, lt) = m240.last().expect("non-empty");
        let (mv, lv) = release_speed(rtl, &m240, (lp + 1.0, lt + 500));
        assert!(mv >= 1000.0 && lv >= 1000.0, "P2-1 240Hz 30ms+8.33ms (rtl={rtl}): move={mv}, lift={lv}");

        // P2-2: len == 1 held-back 60 Hz frame lift stays near 400 dp/s and continuous across dt.
        let mut prev_v: Option<f32> = None;
        for step in 0..=166u64 {
            let dt = step * 200;
            let (_, lv) = release_speed(rtl, &[(6.67, 16_667)], (13.33, 16_667 + dt));
            assert!(
                (lv - 400.0).abs() <= 10.0 && lv < 500.0,
                "P2-2 len==1 held 60Hz @ dt={dt} (rtl={rtl}): got {lv}"
            );
            if let Some(p) = prev_v {
                assert!((lv - p).abs() <= 1.0, "P2-2 len==1 jump @ dt={dt}: {p} -> {lv}");
            }
            prev_v = Some(lv);
        }

        // Also 85 ms long gap inside the 100 ms window must stay accurate without weight underflow.
        let long_gap = [(2.0, 10_000), (52.0, 95_000)];
        let (mv_lg, lv_lg) = release_speed(rtl, &long_gap, (52.0, 96_000));
        assert!(
            (mv_lg - 588.2).abs() <= 10.0 && lv_lg >= 500.0,
            "85ms gap weight underflow guard (rtl={rtl}): move={mv_lg}, lift={lv_lg}"
        );

        // Also 2-sample len == 1 burst + held 60 Hz lift cancels near 400 dp/s.
        let (_, lv_b) = release_speed(rtl, &[(3.33, 16_667), (6.67, 16_697)], (13.33, 16_698));
        assert!(
            (lv_b - 400.0).abs() <= 10.0 && lv_b < 500.0,
            "P2-2 len==1 burst held 60Hz (rtl={rtl}): got {lv_b}"
        );
    }
}

#[test]
fn pass9_twenty_thousand_monotonic_traces_invariance_and_zero_alloc() {
    // 20,000 random strictly monotonic forward traces -> 0 negative velocities.
    let mut rng = 0x9E37_79B9_7F4A_7C15u64;
    let next_u64 = |s: &mut u64| -> u64 {
        *s ^= *s << 13;
        *s ^= *s >> 7;
        *s ^= *s << 17;
        *s
    };
    let dts = [0u64, 30, 400, 1000, 4000, 8000, 8333, 11_111, 15_625, 16_667, 20_000, 25_000, 33_333, 40_000];
    let mut neg = 0usize;
    for case in 0..20_000usize {
        let rtl = case % 2 == 1;
        let mut g = gesture_at(rtl, 500.0);
        let n = 2 + (next_u64(&mut rng) as usize % 20);
        let (mut p, mut t) = (0.0f32, 0u64);
        for _ in 0..n {
            t += dts[next_u64(&mut rng) as usize % dts.len()];
            p += 0.05 + ((next_u64(&mut rng) % 3000) as f32) * 0.01;
            g.pointer_move(1, edge_x(rtl, p), 100., t);
            if g.velocity_dp_s() < 0.0 {
                neg += 1;
                break;
            }
        }
    }
    assert_eq!(neg, 0, "20,000 monotonic forward traces must produce 0 negative velocities");

    // Exact linear scale & odd (RTL) invariance across Pass 9 regimes.
    type Trace<'a> = (&'a [(f32, u64)], (f32, u64));
    let regimes: &[Trace<'_>] = &[
        (&[(5., 16_667), (10., 33_333), (15., 50_000), (20., 66_667), (30., 100_000)], (30., 101_000)),
        (&[(5., 8_500), (10., 25_167), (15., 25_197)], (15., 26_197)),
        (&[(7.5, 16_667), (15., 33_333), (22.5, 50_000), (30., 71_667), (37.5, 83_333), (45., 100_000)], (45., 101_000)),
        (&[(6.67, 16_667)], (13.33, 16_668)),
        (&[(0.25, 10_000), (0.75, 40_000), (2.83, 44_167), (4.92, 48_333)], (5.17, 48_833)),
        (&[(10., 16_667), (20., 33_333), (30., 50_000), (40., 83_333), (50., 100_000)], (50., 101_000)),
    ];
    for &(moves, lift) in regimes {
        let (bm, bl) = release_speed(false, moves, lift);
        for &k in &[0.25f32, 0.5, 2.0, 4.0] {
            let scaled: Vec<(f32, u64)> = moves.iter().map(|&(p, u)| (p * k, u)).collect();
            let (sm, sl) = release_speed(false, &scaled, (lift.0 * k, lift.1));
            let eps = 0.05 * k.max(1.0);
            assert!((sm - k * bm).abs() <= eps, "scale k={k}: move {sm} vs {}", k * bm);
            assert!((sl - k * bl).abs() <= eps, "scale k={k}: lift {sl} vs {}", k * bl);
            let (rm, rl) = release_speed(true, &scaled, (lift.0 * k, lift.1));
            assert!((rm - sm).abs() <= eps && (rl - sl).abs() <= eps, "RTL mismatch k={k}");
        }
    }

    // Zero heap allocations across beat blending, smooth LSQ1, and len == 1 held lift.
    let (outcome, allocs) = nativeview_test_support::count_allocs(|| {
        let mut g = gesture_at(false, 500.0);
        for &(p, us) in &[(10., 16_667), (20., 33_333), (30., 50_000), (40., 83_333), (50., 100_000)] {
            std::hint::black_box(g.pointer_move(1, edge_x(false, p), 100., us));
        }
        g.pointer_up(1, edge_x(false, 50.0), 100., 101_000)
    });
    assert_eq!((outcome, allocs), (EdgeSwipeOutcome::Committed, 0));
}
