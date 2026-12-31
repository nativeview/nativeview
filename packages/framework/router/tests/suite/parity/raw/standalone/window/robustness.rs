//! Pass 10 robustness: macro curvature stationarity under ±5 ms jitter & 1x DPR
//! rounding, smooth high-rate ramps, m==2 continuous/fractional/1us continuity,
//! sub-rate Sturmian skip accuracy, len==1 short flicks & origin anchoring,
//! origin expiry, and stationary touch-hold recovery.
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
fn macro_stationarity_suppresses_jitter_and_1x_dpr_rounding_false_commits() {
    // P1-1: Monte Carlo +-5 ms delivery jitter (60/90/120 Hz + 1x DPR 60 Hz) -> 0 false commits.
    let mut rng = 0xD1B5_4A32_D192_ED03u64;
    let mut next_unit = || -> f64 {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        ((rng >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    };

    for &(label, hz, speed, trials, dpr1) in &[
        ("60Hz 350 +-5ms", 60.0f64, 350.0f64, 1000usize, false),
        ("90Hz 400 +-5ms", 90.0, 400.0, 1000, false),
        ("120Hz 400 +-5ms", 120.0, 400.0, 1000, false),
        ("1xDPR 60Hz 400 +-5ms", 60.0, 400.0, 500, true),
    ] {
        let step = 1e6 / hz;
        let frames = (140_000.0 / step).round() as u32;
        let mut false_commits = 0usize;
        for trial in 0..trials {
            let rtl = trial % 2 == 1;
            let mut g = gesture_at(rtl, 500.0);
            let mut last_t = 0u64;
            let mut last_p = 0.0f32;
            for i in 1..=frames {
                let t_true = f64::from(i) * step;
                let p_raw = speed * t_true / 1e6;
                let p = if dpr1 { p_raw.round() as f32 } else { p_raw as f32 };
                let jitter = (next_unit() * 2.0 - 1.0) * 5_000.0;
                let t_obs = ((t_true + jitter).round().max((last_t + 1) as f64)) as u64;
                last_t = t_obs;
                last_p = p;
                g.pointer_move(1, edge_x(rtl, p), 100., t_obs);
            }
            if committed(&mut g, edge_x(rtl, last_p), last_t + 1000) {
                false_commits += 1;
            }
        }
        assert_eq!(false_commits, 0, "P1-1 {label}: {false_commits}/{trials} false commits");
    }

    // P1-1: 120 Hz 450 dp/s 1x DPR integer rounding with frame 6 early -3 ms must cancel.
    let dpr1_120: Vec<(f32, u64)> = (1..=6u32)
        .map(|i| {
            let p = (450.0 * f64::from(i) / 120.0).round() as f32;
            let t = (f64::from(i) * 1e6 / 120.0).round() as u64 - if i == 6 { 3_000 } else { 0 };
            (p, t)
        })
        .collect();
    let &(lp, lt) = dpr1_120.last().expect("non-empty");
    for rtl in [false, true] {
        let (mv, lv) = release_speed(rtl, &dpr1_120, (lp, lt + 1000));
        assert!(lv < 500.0, "P1-1 120Hz 450 1xDPR f6-3ms (rtl={rtl}): move={mv}, lift={lv}");
    }
}

#[test]
fn smooth_high_rate_ramps_follow_final_velocity_without_lag() {
    // P2-1: Smooth linear velocity ramps at 90/120/240/1000 Hz must not lag behind.
    for &(hz, v0, v1, dur_ms, expected) in &[
        (120.0f64, 800.0f64, 420.0f64, 100.0f64, false),
        (120.0, 800.0, 420.0, 80.0, false),
        (240.0, 1500.0, 300.0, 100.0, false),
        (240.0, 1500.0, 400.0, 100.0, false),
        (90.0, 200.0, 600.0, 100.0, true),
        (120.0, 200.0, 600.0, 100.0, true),
        (240.0, 200.0, 600.0, 100.0, true),
        (1000.0, 1500.0, 300.0, 100.0, false),
        (1000.0, 200.0, 600.0, 100.0, true),
    ] {
        let step = 1e6 / hz;
        let dur_us = dur_ms * 1000.0;
        let n = (dur_us / step) as u32;
        let moves: Vec<(f32, u64)> = (1..=n)
            .map(|i| {
                let t = f64::from(i) * step;
                let p = ((v0 * t + 0.5 * (v1 - v0) * t * t / dur_us) / 1e6) as f32;
                (p, t.round() as u64)
            })
            .collect();
        let &(lp, lt) = moves.last().expect("non-empty");
        for rtl in [false, true] {
            let (mv, lv) = release_speed(rtl, &moves, (lp, lt + 1000));
            assert_eq!(
                lv >= 500.0,
                expected,
                "P2-1 {hz}Hz {v0}->{v1} ({dur_ms}ms, rtl={rtl}): move={mv}, lift={lv}"
            );
        }
    }
}

#[test]
fn two_frame_continuous_buckets_fractional_beats_and_one_us_continuity() {
    for rtl in [false, true] {
        // P2-3a: Continuous-timestamp m==2 streams (125/144/240 Hz) use last_us directly.
        let m125 = [(350. * 8_000. / 1e6) as f32, (350. * 15_950. / 1e6) as f32, (350. * 24_000. / 1e6) as f32];
        let (mv, lv) = release_speed(rtl, &[(m125[0], 8_000), (m125[1], 15_950), (m125[2], 24_000)], (m125[2], 25_000));
        assert!((mv - 350.0).abs() <= 15.0 && lv < 500.0, "P2-3a 125Hz -50us (rtl={rtl}): {mv}/{lv}");

        let m240: Vec<(f32, u64)> = (1..=6u64)
            .map(|i| ((600. * (4_000 + 4_167 * i) as f64 / 1e6) as f32, 4_000 + 4_167 * i))
            .collect();
        let &(lp, lt) = m240.last().expect("non-empty");
        let (mv, lv) = release_speed(rtl, &m240, (lp, lt + 1000));
        assert!((mv - 600.0).abs() <= 15.0 && lv >= 500.0, "P2-3a 240Hz 4ms dwell (rtl={rtl}): {mv}/{lv}");

        let m144: Vec<(f32, u64)> = (1..=4u64)
            .map(|i| ((650. * (8_000 + 6_944 * i) as f64 / 1e6) as f32, 8_000 + 6_944 * i))
            .collect();
        let &(lp, lt) = m144.last().expect("non-empty");
        let (mv, lv) = release_speed(rtl, &m144, (lp, lt + 1000));
        assert!((mv - 650.0).abs() <= 15.0 && lv >= 500.0, "P2-3a 144Hz 8ms dwell (rtl={rtl}): {mv}/{lv}");

        // P1-2a: Fractional m==2 beats (90/60, 120/90, 180/120) with dwell (f0 > df) stay accurate.
        for &(label, df, sens, speed, expected) in &[
            ("90/60 2+1 dwell", 16_667u64, 90.0f64, 700.0f64, true),
            ("90/60 1+2 dwell", 16_667, 90.0, 400.0, false),
            ("120/90 2+1 dwell", 11_111, 120.0, 700.0, true),
            ("120/90 1+2 dwell", 11_111, 120.0, 400.0, false),
            ("180/120 2+1 dwell", 8_333, 180.0, 700.0, true),
            ("180/120 1+2 dwell", 8_333, 180.0, 400.0, false),
        ] {
            let dp = (speed / sens) as f32;
            let f0 = 25_000u64;
            let moves: Vec<(f32, u64)> = if label.contains("2+1") {
                vec![(dp, f0), (2. * dp, f0 + 30), (3. * dp, f0 + df)]
            } else {
                vec![(dp, f0), (2. * dp, f0 + df), (3. * dp, f0 + df + 30)]
            };
            let &(ep, et) = moves.last().expect("non-empty");
            let (mv, lv) = release_speed(rtl, &moves, (ep, et + 1000));
            assert_eq!(lv >= 500.0, expected, "P1-2a {label} (rtl={rtl}): move={mv}, lift={lv}");
        }

        // P1-2b: Zero 1 us cliff at f0 = 8282 -> 8283 on 2+1.
        let (v0, _) = release_speed(rtl, &[(5., 8_282), (10., 8_312), (15., 24_949)], (15., 25_949));
        let (v1, _) = release_speed(rtl, &[(5., 8_283), (10., 8_313), (15., 24_950)], (15., 25_950));
        assert!((v1 - v0).abs() <= 2.0, "P1-2b f0=8282->8283 cliff (rtl={rtl}): {v0} -> {v1}");

        // P2-3b: Zero 1 us cliff at df = 33436 -> 33437 on 2+1.
        let (u0, _) = release_speed(rtl, &[(5., 16_667), (10., 16_697), (15., 16_667 + 33_436)], (15., 16_667 + 34_436));
        let (u1, _) = release_speed(rtl, &[(5., 16_667), (10., 16_697), (15., 16_667 + 33_437)], (15., 16_667 + 34_437));
        assert!((u1 - u0).abs() <= 2.0, "P2-3b df=33436->33437 cliff (rtl={rtl}): {u0} -> {u1}");
    }
}

#[test]
fn sub_rate_sturmian_skips_and_p3_1_dropped_frame_guards() {
    // P1-3: Sub-display-rate sensors (40/60..119/120 Hz) across all 8 phases & counts 4..=16.
    let pairs: &[(f64, &[f64])] = &[
        (60., &[40., 45., 50., 55., 58., 59.94]),
        (90., &[65., 70., 75., 80., 85., 89.]),
        (120., &[85., 90., 100., 110., 115., 119.]),
    ];
    let mut d_wide = Decisions::default();
    for &(disp, sensors) in pairs {
        let frame = 1e6 / disp;
        for &sens in sensors {
            let sample = 1e6 / sens;
            for ph in 0..8u32 {
                let ph_us = f64::from(ph) * frame / 8.0;
                for cnt in 4..=16u32 {
                    for &(speed, expected) in &[(400.0f64, false), (700.0, true)] {
                        let mut g = gesture_at(false, 500.0);
                        let mut last = (0.0f32, 0u64);
                        for i in 1..=cnt {
                            let t = sample * f64::from(i);
                            let raw_fr = ((t + ph_us) / frame).ceil() * frame - ph_us;
                            let fr = if raw_fr <= 0.0 { frame as u64 } else { raw_fr as u64 };
                            last = ((speed * t / 1e6) as f32, fr);
                            g.pointer_move(1, edge_x(false, last.0), 100., last.1);
                        }
                        d_wide.check(committed(&mut g, edge_x(false, last.0), last.1 + 1000), expected);
                    }
                }
            }
        }
    }
    d_wide.verify();

    // P1-3 tight check: 45/60 Hz & 75/90 Hz & 90/120 Hz at 450 dp/s must have <= 8/104 errs (was 72/47/16).
    for &(disp, sens, max_errs) in &[(60.0f64, 45.0f64, 8usize), (90.0, 75.0, 16), (120.0, 90.0, 8)] {
        let (frame, sample) = (1e6 / disp, 1e6 / sens);
        let mut errs = 0usize;
        for ph in 0..8u32 {
            let ph_us = f64::from(ph) * frame / 8.0;
            for cnt in 4..=16u32 {
                let mut g = gesture_at(false, 500.0);
                let mut last = (0.0f32, 0u64);
                for i in 1..=cnt {
                    let t = sample * f64::from(i);
                    let raw_fr = ((t + ph_us) / frame).ceil() * frame - ph_us;
                    let fr = if raw_fr <= 0.0 { frame as u64 } else { raw_fr as u64 };
                    last = ((450.0 * t / 1e6) as f32, fr);
                    g.pointer_move(1, edge_x(false, last.0), 100., last.1);
                }
                if committed(&mut g, edge_x(false, last.0), last.1 + 1000) {
                    errs += 1;
                }
            }
        }
        assert!(errs <= max_errs, "P1-3 {sens}/{disp}Hz @ 450 dp/s: {errs}/104 errs (max {max_errs})");
    }

    // P3-1: 120 Hz 900 -> 450 across a 2x dropped frame must cancel cleanly near 450 dp/s.
    let drop_900_450 = [(7.5, 8_333), (15., 16_667), (22.5, 25_000), (26.25, 33_333), (33.75, 50_000)];
    for rtl in [false, true] {
        let (mv, lv) = release_speed(rtl, &drop_900_450, (33.75, 51_000));
        assert!((mv - 450.0).abs() <= 25.0 && lv < 500.0, "P3-1 120Hz 900->450 drop (rtl={rtl}): {mv}/{lv}");

        // P3-1: Compressed outlier first gap must not inflate via fake 2x frame beat (> 550 dp/s).
        let comp = [(6.667, 24_667), (13.333, 33_333), (20., 50_000), (26.667, 58_667)];
        let (mv_c, _) = release_speed(rtl, &comp, (26.667, 59_667));
        assert!(mv_c < 550.0, "P3-1 compressed first gap fake beat (rtl={rtl}): got {mv_c}");
    }
}

#[test]
fn single_bucket_short_flicks_origin_anchor_expiry_and_stationary_hold() {
    for rtl in [false, true] {
        // P2-2: 120 Hz & 90 Hz len==1 short flicks (400 -> 700..800) commit cleanly.
        for &(base_p, first_dt, lift_p, lift_dt) in &[
            (3.333f32, 8_333u64, 9.167f32, 16_667u64),
            (3.333, 8_333, 10.0, 16_667),
            (4.444, 11_111, 12.222, 22_222),
            (4.444, 11_111, 13.333, 22_222),
        ] {
            let (_, lv) = release_speed(rtl, &[(base_p, first_dt)], (lift_p, lift_dt));
            assert!(lv >= 550.0, "P2-2 len==1 short flick first_dt={first_dt} (rtl={rtl}): got {lv}");
        }

        // P2-4: origin_tail at 7.5 ms + move at 8.0 ms + held 60 Hz lift at 8.001 ms cancels near 400
        // and remains monotonically non-increasing across dt_lift in 0..=7.5 ms.
        let mut prev_v: Option<f32> = None;
        for step in 0..=75u64 {
            let dt = step * 100;
            let (_, lv) = release_speed(rtl, &[(3.0, 7_500), (3.2, 8_000)], (9.87, 8_000 + dt));
            assert!(lv < 450.0, "P2-4 held 60Hz len==1 dt={dt} (rtl={rtl}): got {lv}");
            if let Some(p) = prev_v {
                assert!(lv <= p + 0.1, "P2-4 non-monotonic dt={dt} (rtl={rtl}): {p} -> {lv}");
            }
            prev_v = Some(lv);
        }

        // P3-3: origin_in_window expires once `next.us - origin.us > WINDOW_US` (even without eviction).
        // Origin=(0,0), move 1=(2, 95_000), move 2=(12, 103_333): origin is >100 ms old so speed is
        // (12-2)/8.333 ms = 1200 dp/s, never diluted by origin at t=0.
        let (mv_exp, lv_exp) = release_speed(rtl, &[(2.0, 95_000), (12.0, 103_333)], (12.0, 104_333));
        assert!(
            (mv_exp - 1200.0).abs() <= 25.0 && lv_exp >= 500.0,
            "P3-3 stale origin_in_window (rtl={rtl}): move={mv_exp}, lift={lv_exp}"
        );

        // P3-2: Stationary touch-hold sample `[(1,10000),(1,60000),(11,68333)]` recovers ~1200 dp/s.
        let (mv_st, lv_st) = release_speed(rtl, &[(1.0, 10_000), (1.0, 60_000), (11.0, 68_333)], (11.0, 69_333));
        assert!(
            (mv_st - 1200.0).abs() <= 25.0 && lv_st >= 500.0,
            "P3-2 stationary hold -> 1-frame flick (rtl={rtl}): move={mv_st}, lift={lv_st}"
        );
    }

    // Zero heap allocations across macro curvature, LP blending, and stationary hold paths.
    let (outcome, allocs) = nativeview_test_support::count_allocs(|| {
        let mut g = gesture_at(false, 500.0);
        for &(p, us) in &[(1.0, 10_000), (1.0, 60_000), (11.0, 68_333)] {
            std::hint::black_box(g.pointer_move(1, edge_x(false, p), 100., us));
        }
        g.pointer_up(1, edge_x(false, 11.0), 100., 69_333)
    });
    assert_eq!((outcome, allocs), (EdgeSwipeOutcome::Committed, 0));
}
