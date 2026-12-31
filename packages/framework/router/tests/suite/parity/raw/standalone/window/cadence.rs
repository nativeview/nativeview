//! Display/sensor cadence mismatch, single-frame jitter, ProMotion refresh
//! transitions, 2-frame touch-dwell/eviction bursts, lift continuity, and
//! high-rate post-pause flicks.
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
fn two_frame_bursts_survive_touch_dwell_eviction_and_mid_frame_phase() {
    for rtl in [false, true] {
        // P1-1a: 20-75 ms touch-down dwell before 2-frame burst (2+2 and 1+2).
        for &dwell in &[20_000u64, 45_000, 75_000] {
            for &speed in &[700.0f64, 800.0, 1000.0] {
                let dp2 = (speed / 120.0) as f32;
                let moves_2_2 = [
                    (dp2, dwell), (2. * dp2, dwell + 30),
                    (3. * dp2, dwell + 16_667), (4. * dp2, dwell + 16_697),
                ];
                let (mv, lv) = release_speed(rtl, &moves_2_2, (4. * dp2, dwell + 17_697));
                assert!(
                    (mv - speed as f32).abs() <= 35.0 && lv >= 500.0,
                    "dwell={dwell} speed={speed} 2+2 (rtl={rtl}): move={mv}, lift={lv}"
                );

                let dp90 = (speed / 90.0) as f32;
                let moves_1_2_90 = [
                    (dp90, dwell),
                    (2. * dp90, dwell + 16_667), (3. * dp90, dwell + 16_697),
                ];
                let (mv, lv) = release_speed(rtl, &moves_1_2_90, (3. * dp90, dwell + 17_697));
                assert!(
                    (mv - speed as f32).abs() <= 35.0 && lv >= 500.0,
                    "dwell={dwell} speed={speed} 90Hz 1+2 (rtl={rtl}): move={mv}, lift={lv}"
                );

                let moves_1_2_120 = [
                    (dp2, dwell),
                    (2. * dp2, dwell + 16_667), (3. * dp2, dwell + 16_697),
                ];
                let (mv, lv) = release_speed(rtl, &moves_1_2_120, (3. * dp2, dwell + 17_697));
                assert!(
                    mv >= 500.0 && lv >= 500.0,
                    "dwell={dwell} speed={speed} 120Hz 1+2 (rtl={rtl}): move={mv}, lift={lv}"
                );
            }
        }

        // P1-1b: eviction across an 85 ms gap leaves 2 fresh 800 dp/s burst frames.
        let dp = (800.0 / 120.0) as f32;
        let evicted = [
            (2.0, 15_000),
            (2.0 + dp, 100_000), (2.0 + 2. * dp, 100_030),
            (2.0 + 3. * dp, 116_667), (2.0 + 4. * dp, 116_697),
        ];
        let (mv, lv) = release_speed(rtl, &evicted, (2.0 + 4. * dp, 117_697));
        assert!(
            (mv - 800.0).abs() <= 35.0 && lv >= 500.0,
            "eviction 85ms 800 dp/s (rtl={rtl}): move={mv}, lift={lv}"
        );

        // P1-1c: mid-frame touch-down phase (first_us = 8.5 ms) on 120 Hz 400 dp/s slow drag must cancel.
        let dp120 = (400.0 / 120.0) as f32;
        let mid_1_2 = [(dp120, 8_500), (2. * dp120, 25_167), (3. * dp120, 25_197)];
        let (mv, lv) = release_speed(rtl, &mid_1_2, (3. * dp120, 26_197));
        assert!(
            (mv - 400.0).abs() <= 35.0 && lv < 500.0,
            "mid-frame 8.5ms 400 dp/s 1+2 (rtl={rtl}): move={mv}, lift={lv}"
        );

        let mid_2_2 = [
            (dp120, 8_500), (2. * dp120, 8_530),
            (3. * dp120, 25_167), (4. * dp120, 25_197),
        ];
        let (mv, lv) = release_speed(rtl, &mid_2_2, (4. * dp120, 26_197));
        assert!(
            (mv - 400.0).abs() <= 35.0 && lv < 500.0,
            "mid-frame 8.5ms 400 dp/s 2+2 (rtl={rtl}): move={mv}, lift={lv}"
        );
    }
}

#[test]
fn windows_coarse_clock_and_sub_display_rate_sensors_keep_steady_speed() {
    // P1-2a: Windows GetMessageTime (15.625 ms tick) + 60 Hz sensor across the first skipped tick.
    for rtl in [false, true] {
        for &(speed, expected) in &[(400.0f64, false), (700.0, true), (800.0, true), (900.0, true)] {
            for count in 5..=24u64 {
                let mut g = gesture_at(rtl, 500.0);
                let mut last = (0.0f32, 0u64);
                for i in 1..=count {
                    let t = i * 16_667;
                    let stamp = (t / 15_625) * 15_625;
                    last = ((speed * t as f64 / 1e6) as f32, stamp);
                    g.pointer_move(1, edge_x(rtl, last.0), 100., last.1);
                }
                let ok = committed(&mut g, edge_x(rtl, last.0), last.1);
                assert_eq!(
                    ok, expected,
                    "Win 15.625ms + 60Hz speed={speed} count={count} (rtl={rtl})"
                );
            }
        }
    }

    // P1-2b: Sub-display-rate sensors (50-59.94/60, 80-89/90, 110-119/120 Hz) crossing their first 2x skip.
    let pairs: &[(f64, &[f64])] = &[
        (60., &[50., 55., 58., 59.94]),
        (90., &[80., 85., 89.]),
        (120., &[110., 115., 119.]),
    ];
    for &(disp, sensors) in pairs {
        let frame = 1e6 / disp;
        for &sens in sensors {
            let sample = 1e6 / sens;
            for &(speed, expected) in &[(400.0f64, false), (700.0, true)] {
                let mut moves = Vec::new();
                let mut prev_f = 0u64;
                for i in 1..=80u32 {
                    let t = sample * f64::from(i);
                    let fr = ((t / frame).ceil() * frame) as u64;
                    moves.push(((speed * t / 1e6) as f32, fr));
                    if moves.len() >= 5 && (fr - prev_f) as f64 > 1.5 * frame {
                        for rtl in [false, true] {
                            let mut g = gesture_at(rtl, 500.0);
                            for &(p, us) in &moves {
                                g.pointer_move(1, edge_x(rtl, p), 100., us);
                            }
                            let &(ep, et) = moves.last().expect("non-empty");
                            let v = g.velocity_dp_s();
                            let ok = committed(&mut g, edge_x(rtl, ep), et + 1000);
                            assert_eq!(
                                ok, expected,
                                "sub-rate {sens}/{disp} Hz speed={speed} (rtl={rtl}): v={v}"
                            );
                        }
                        break;
                    }
                    prev_f = fr;
                }
            }
        }
    }
}

#[test]
fn single_frame_jitter_at_60hz_preserves_steady_decision() {
    for rtl in [false, true] {
        // P1-3a: Steady 450 dp/s with frame 5 late +3 ms must cancel (<= 450 dp/s).
        let late5_450 = [
            (7.5, 16_667), (15.0, 33_333), (22.5, 50_000),
            (30.0, 66_667), (37.5, 86_333), (45.0, 100_000),
        ];
        let (mv, lv) = release_speed(rtl, &late5_450, (45.0, 101_000));
        assert!(mv <= 455.0 && lv < 500.0, "450 +3ms jitter (rtl={rtl}): move={mv}, lift={lv}");

        // P1-3b: Steady 400 dp/s with frame 5 late +3.5..4 ms must cancel.
        for &jitter in &[3_500u64, 4_000] {
            let late5_400 = [
                (6.667, 16_667), (13.333, 33_333), (20.0, 50_000),
                (26.667, 66_667), (33.333, 83_333 + jitter), (40.0, 100_000),
            ];
            let (mv, lv) = release_speed(rtl, &late5_400, (40.0, 101_000));
            assert!(mv <= 410.0 && lv < 500.0, "400 +{jitter}us jitter (rtl={rtl}): move={mv}, lift={lv}");
        }

        // P1-3c: Steady 600 dp/s with final frame late +4 ms must commit.
        let late_end_600 = [
            (10.0, 16_667), (20.0, 33_333), (30.0, 50_000),
            (40.0, 66_667), (50.0, 83_333), (60.0, 104_000),
        ];
        let (mv, lv) = release_speed(rtl, &late_end_600, (60.0, 105_000));
        assert!(mv >= 500.0 && lv >= 500.0, "600 +4ms final jitter (rtl={rtl}): move={mv}, lift={lv}");
    }
}

#[test]
fn promotion_refresh_rate_drop_does_not_inflate_slow_drag() {
    for rtl in [false, true] {
        // P1-4: ProMotion 120 -> 60 Hz step-change ([8.33, 8.33, 8.33, 16.67, 16.67 ms]) @ 400 dp/s.
        let drop_120_60 = [
            (3.333, 8_333), (6.667, 16_667), (10.0, 25_000),
            (16.667, 41_667), (23.333, 58_333),
        ];
        let (mv, lv) = release_speed(rtl, &drop_120_60, (23.333, 59_333));
        assert!(
            (mv - 400.0).abs() <= 10.0 && lv < 500.0,
            "ProMotion 120->60 @ 400 (rtl={rtl}): move={mv}, lift={lv}"
        );

        // 90 -> 45 Hz drop ([11.11, 11.11, 22.22, 22.22 ms]) @ 400 dp/s.
        let drop_90_45 = [
            (4.444, 11_111), (8.889, 22_222),
            (17.778, 44_444), (26.667, 66_667),
        ];
        let (mv, lv) = release_speed(rtl, &drop_90_45, (26.667, 67_667));
        assert!(
            (mv - 400.0).abs() <= 10.0 && lv < 500.0,
            "LTPO 90->45 @ 400 (rtl={rtl}): move={mv}, lift={lv}"
        );
    }
}

#[test]
fn single_bucket_lift_is_continuous_across_microsecond_boundaries() {
    for rtl in [false, true] {
        // P2-1 Case A: quantized tick lift at 15_625 vs 15_626 (1 us later) must not jump.
        let coarse = [(3.2, 0), (6.4, 15_625), (9.6, 15_625)];
        let (_, v_a0) = release_speed(rtl, &coarse, (12.4, 15_625));
        let (_, v_a1) = release_speed(rtl, &coarse, (12.4, 15_626));
        let (_, v_a2) = release_speed(rtl, &coarse, (12.4, 23_625));
        assert!(
            (v_a1 - v_a0).abs() < 1.0 && (v_a2 - v_a0).abs() < 1.0 && v_a1 < 500.0,
            "P2-1 Case A jump (rtl={rtl}): 15625={v_a0}, 15626={v_a1}, 23625={v_a2}"
        );

        // P2-1 Case B: short flick lift at 15_999 vs 16_000 (1 us across MIN_US) must not cliff-drop.
        let short = [(0.4, 2_000), (0.8, 4_000), (1.4, 7_000), (1.6, 8_000), (7.2, 15_000)];
        let (_, v_b0) = release_speed(rtl, &short, (7.2, 15_999));
        let (_, v_b1) = release_speed(rtl, &short, (7.2, 16_000));
        assert!(
            (v_b1 - v_b0).abs() < 1.0 && v_b0 >= 640.0 && v_b1 >= 640.0,
            "P2-1 Case B cliff (rtl={rtl}): 15999={v_b0}, 16000={v_b1}"
        );
    }
}

#[test]
fn burst_mid_drag_pauses_of_26_to_27_ms_cancel_near_post_pause_speed() {
    for rtl in [false, true] {
        for &(pause_us, dp_each) in &[(26_000u64, 2.6f32), (27_000, 2.7)] {
            let t3 = 50_030 + pause_us;
            let moves = [
                (12.5, 16_667), (25.0, 16_697),
                (37.5, 33_333), (50.0, 33_363),
                (62.5, 50_000), (75.0, 50_030),
                (75.0 + dp_each, t3), (75.0 + 2.0 * dp_each, t3 + 30),
            ];
            let (mv, lv) = release_speed(rtl, &moves, (75.0 + 2.0 * dp_each, t3 + 1_030));
            assert!(
                (mv - 200.0).abs() <= 25.0 && lv < 500.0,
                "P2-2 {pause_us}us burst pause (rtl={rtl}): move={mv}, lift={lv}"
            );
        }
    }
}

#[test]
fn high_rate_post_pause_short_flicks_preserve_bucket_start_sample() {
    for rtl in [false, true] {
        // P2-3a: 1000 Hz @ 2000 dp/s over 9 ms after a 40 ms pause. A real 1000 Hz digitizer
        // emits continuous pre-pause samples (a single isolated pre-pause move is scale-dual to
        // pre-dwell jitter + a slow 60 Hz burst under exact linear scale invariance).
        let mut m1000: Vec<(f32, u64)> = (1..=16u64).map(|i| (0.1 * i as f32, 1_000 * i)).collect();
        for i in 0..=8u64 {
            m1000.push((3.6 + 2.0 * i as f32, 56_000 + i * 1_000));
        }
        let &(lp, lt) = m1000.last().expect("non-empty");
        let (mv, lv) = release_speed(rtl, &m1000, (lp, lt + 500));
        assert!(
            mv >= 1500.0 && lv >= 1500.0,
            "P2-3 1000Hz 9ms post-pause flick (rtl={rtl}): move={mv}, lift={lv}"
        );

        // Also when t=56ms repeats pos=1.6 (only 57..64 ms moves -> single post-pause bucket).
        let mut m1000_single: Vec<(f32, u64)> = (1..=16u64).map(|i| (0.1 * i as f32, 1_000 * i)).collect();
        for i in 1..=8u64 {
            m1000_single.push((1.6 + 2.0 * i as f32, 56_000 + i * 1_000));
        }
        let (mv, lv) = release_speed(rtl, &m1000_single, (17.6, 64_500));
        assert!(
            mv >= 1500.0 && lv >= 1500.0,
            "P2-3 1000Hz single-bucket post-pause flick (rtl={rtl}): move={mv}, lift={lv}"
        );

        // P2-3b: 240 Hz @ 2000 dp/s over ~9 ms after a 40 ms pause.
        let m240 = [
            (1.0f32, 10_000u64),
            (3.0, 50_000),
            (3.0 + (2000. * 4_167. / 1e6) as f32, 54_167),
            (3.0 + (2000. * 8_333. / 1e6) as f32, 58_333),
        ];
        let &(lp, lt) = m240.last().expect("non-empty");
        let (mv, lv) = release_speed(rtl, &m240, (lp + 1.0, lt + 500));
        assert!(
            mv >= 1500.0 && lv >= 1500.0,
            "P2-3 240Hz 9ms post-pause flick (rtl={rtl}): move={mv}, lift={lv}"
        );
    }
}

#[test]
fn held_60hz_frame_at_480_dp_s_has_no_upward_bias_and_zero_alloc() {
    let moves: Vec<(f32, u64)> = (1..=12u32)
        .map(|i| ((480.0 * f64::from(i) / 60.0) as f32, (f64::from(i) * 1e6 / 60.0) as u64))
        .collect();
    let &(lp, lt) = moves.last().expect("non-empty");

    for rtl in [false, true] {
        // P3-3: 480 dp/s + held 60 Hz frame (8.0 dp / 8 ms) must stay <= 485 dp/s (cancel).
        let (_, lv) = release_speed(rtl, &moves, (lp + 8.0, lt + 8_000));
        assert!(lv <= 485.0, "P3-3 480 + 8dp/8ms upward bias (rtl={rtl}): got {lv}");
    }

    // Zero heap allocations across cadence + pause + high-rate fallback paths.
    let (outcome, allocations) = nativeview_test_support::count_allocs(|| {
        let mut g = gesture_at(false, 500.0);
        for &(p, us) in &[
            (3.333, 8_333), (6.667, 16_667), (10.0, 25_000),
            (16.667, 41_667), (23.333, 58_333),
        ] {
            std::hint::black_box(g.pointer_move(1, edge_x(false, p), 100., us));
        }
        g.pointer_up(1, edge_x(false, 23.333), 100., 59_333)
    });
    assert_eq!((outcome, allocations), (EdgeSwipeOutcome::Cancelled, 0));
}
