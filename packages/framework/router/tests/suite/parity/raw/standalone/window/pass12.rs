//! Pass 12 regressions: b_span 500->501 us continuity, smooth frame_beat 1x
//! mean & Windows 31 ms integer-ms skips, no end-stamped t+0 fallthrough to
//! start-stamped LP, 60 Hz cubic S-curve/cosine-bell sensitivity, extended
//! initial-dwell pause guards, and 120 Hz elongated deceleration detection.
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
fn eval_raw_500_to_501_us_and_frame_beat_1x_mean_have_no_cliffs() {
    for rtl in [false, true] {
        // P1-1a: Mid-drag pause split across b_span = 500 -> 501 us (must stay within <= 2 dp/s).
        let (a0, _) = release_speed(
            rtl,
            &[(10., 10_000), (20., 20_000), (30., 80_000), (40., 80_500), (50., 88_500), (60., 88_530), (70., 88_560)],
            (70., 89_560),
        );
        let (a1, _) = release_speed(
            rtl,
            &[(10., 10_000), (20., 20_000), (30., 80_000), (40., 80_501), (50., 88_500), (60., 88_530), (70., 88_560)],
            (70., 89_560),
        );
        assert!((a1 - a0).abs() <= 2.0, "P1-1a mid-drag pause 500->501 (rtl={rtl}): {a0} -> {a1}");

        // P1-1b: Initial-dwell unif_w split across b_span = 500 -> 501 us.
        let (b0, _) = release_speed(
            rtl,
            &[(5., 35_000), (10., 43_000), (15., 58_000), (20., 58_100), (25., 58_200), (30., 58_300), (35., 58_500)],
            (35., 59_500),
        );
        let (b1, _) = release_speed(
            rtl,
            &[(5., 35_000), (10., 43_000), (15., 58_000), (20., 58_100), (25., 58_200), (30., 58_300), (35., 58_501)],
            (35., 59_501),
        );
        assert!((b1 - b0).abs() <= 2.0, "P1-1b init-dwell unif_w 500->501 (rtl={rtl}): {b0} -> {b1}");

        // P1-1c: Evicted len == 2 with full_span < MIN_US across b_span = 500 -> 501 us.
        let mut c0: Vec<(f32, u64)> = (1..=35u64)
            .map(|i| (0.1 * i as f32, 95_000 + if i == 1 { 0 } else if i == 35 { 500 } else { i * 10 }))
            .collect();
        c0.push((11.5, 103_000));
        let mut c1 = c0.clone();
        c1[34].1 = 95_501;
        let (vc0, _) = release_speed(rtl, &c0, (11.5, 104_000));
        let (vc1, _) = release_speed(rtl, &c1, (11.5, 104_000));
        assert!((vc1 - vc0).abs() <= 2.0, "P1-1c len==2 span<MIN_US 500->501 (rtl={rtl}): {vc0} -> {vc1}");

        // P1-2: Smooth frame_beat 1x mean across g0 = 13_333 -> 13_334 and p0 = 20_000 -> 20_001.
        let (g0, _) = release_speed(
            rtl,
            &[(8., 15_000), (16., 28_333), (24., 43_333), (32., 60_000), (40., 90_000), (48., 105_000)],
            (48., 106_000),
        );
        let (g1, _) = release_speed(
            rtl,
            &[(8., 15_000), (16., 28_334), (24., 43_334), (32., 60_001), (40., 90_001), (48., 105_001)],
            (48., 106_001),
        );
        assert!((g1 - g0).abs() <= 2.0, "P1-2a g0=13333->13334 cliff (rtl={rtl}): {g0} -> {g1}");

        let (p0, _) = release_speed(
            rtl,
            &[(8., 10_000), (16., 26_000), (24., 43_500), (32., 63_500), (40., 98_500)],
            (40., 99_500),
        );
        let (p1, _) = release_speed(
            rtl,
            &[(8., 10_000), (16., 26_000), (24., 43_500), (32., 63_501), (40., 98_501)],
            (40., 99_501),
        );
        assert!((p1 - p0).abs() <= 2.0, "P1-2b p0=20000->20001 cliff (rtl={rtl}): {p0} -> {p1}");
    }
}

#[test]
fn end_stamped_burst_lp_failure_never_falls_through_to_start_stamped() {
    for rtl in [false, true] {
        // P1-3a: 2+1 t+0 across t1 = 56_681 -> 56_682 must stay smooth near ~125 dp/s (no +125 snap).
        let (a0, _) = release_speed(rtl, &[(5., 16_667), (10., 16_667), (15., 56_681)], (15., 57_681));
        let (a1, _) = release_speed(rtl, &[(5., 16_667), (10., 16_667), (15., 56_682)], (15., 57_682));
        assert!((a1 - a0).abs() <= 2.0, "P1-3a 2+1 t+0 56681->56682 (rtl={rtl}): {a0} -> {a1}");

        // P1-3b: 3+3+1 t+0 across t2 = 49_338 -> 49_339 must stay smooth decreasing (no +208 snap).
        let (b0, _) = release_speed(
            rtl,
            &[(4., 16_667), (8., 16_667), (12., 16_667), (16., 33_333), (20., 33_333), (24., 33_333), (28., 49_338)],
            (28., 50_338),
        );
        let (b1, _) = release_speed(
            rtl,
            &[(4., 16_667), (8., 16_667), (12., 16_667), (16., 33_333), (20., 33_333), (24., 33_333), (28., 49_339)],
            (28., 50_339),
        );
        assert!(b1 <= b0 + 0.5 && (b1 - b0).abs() <= 2.0, "P1-3b 3+3+1 t+0 49338->49339 (rtl={rtl}): {b0} -> {b1}");

        // P1-3c: 3+1 40 ms pause must match at dt = 0 and dt = 1 us (~250 dp/s, cancel).
        let (c0, lc0) = release_speed(rtl, &[(5., 16_667), (10., 16_667), (15., 16_667), (25., 56_667)], (25., 57_667));
        let (c1, lc1) = release_speed(rtl, &[(5., 16_667), (10., 16_668), (15., 16_669), (25., 56_667)], (25., 57_667));
        assert!(
            (c1 - c0).abs() <= 2.0 && lc0 < 500.0 && lc1 < 500.0,
            "P1-3c 3+1 40ms pause dt=0->1 (rtl={rtl}): {c0}/{lc0} vs {c1}/{lc1}"
        );
    }
}

#[test]
fn sixty_hz_cubic_curvature_handles_s_curves_gentle_waves_and_cosine_bells() {
    let dt = 1e6 / 60.0;
    // P1-4a: 60 Hz piecewise S-curves (200->800->200 / 800->200->800) <= 8/160 (was 20-22/160).
    let mut s_errs = 0usize;
    for &(v1, v2, v3, expected) in &[(200.0f64, 800.0f64, 200.0f64, false), (800.0, 200.0, 800.0, true)] {
        for &d1 in &[20.0f64, 30.0, 40.0, 50.0] {
            for &d2 in &[20.0f64, 30.0, 40.0, 50.0] {
                for &d3 in &[20.0f64, 25.0, 30.0, 35.0, 40.0] {
                    let (u1, u2, tot) = (d1 * 1000.0, (d1 + d2) * 1000.0, (d1 + d2 + d3) * 1000.0);
                    let mut moves = Vec::new();
                    let mut k = 1u32;
                    while f64::from(k) * dt <= tot {
                        let u = f64::from(k) * dt;
                        let p = if u <= u1 {
                            v1 * u
                        } else if u <= u2 {
                            v1 * u1 + v2 * (u - u1)
                        } else {
                            v1 * u1 + v2 * (u2 - u1) + v3 * (u - u2)
                        } / 1e6;
                        moves.push((p as f32, u.round() as u64));
                        k += 1;
                    }
                    let &(lp, lt) = moves.last().expect("non-empty");
                    let (_, lv) = release_speed(false, &moves, (lp, lt + 1000));
                    if (lv >= 500.0) != expected { s_errs += 1; }
                }
            }
        }
    }
    assert!(s_errs <= 8, "P1-4a 60Hz S-curves: {s_errs}/160 errs (max 8)");

    // P1-4b: 60 Hz gentle S-curves (300->700->300 / 700->300->700) -> 0/72 errs.
    let mut g_errs = 0usize;
    for &(v1, v2, v3, expected) in &[(300.0f64, 700.0f64, 300.0f64, false), (700.0, 300.0, 700.0, true)] {
        for &d1 in &[30.0f64, 40.0, 50.0] {
            for &d2 in &[20.0f64, 30.0, 40.0] {
                for &d3 in &[25.0f64, 30.0, 35.0, 40.0] {
                    let (u1, u2, tot) = (d1 * 1000.0, (d1 + d2) * 1000.0, (d1 + d2 + d3) * 1000.0);
                    let mut moves = Vec::new();
                    let mut k = 1u32;
                    while f64::from(k) * dt <= tot {
                        let u = f64::from(k) * dt;
                        let p = if u <= u1 {
                            v1 * u
                        } else if u <= u2 {
                            v1 * u1 + v2 * (u - u1)
                        } else {
                            v1 * u1 + v2 * (u2 - u1) + v3 * (u - u2)
                        } / 1e6;
                        moves.push((p as f32, u.round() as u64));
                        k += 1;
                    }
                    let &(lp, lt) = moves.last().expect("non-empty");
                    let (_, lv) = release_speed(false, &moves, (lp, lt + 1000));
                    if (lv >= 500.0) != expected { g_errs += 1; }
                }
            }
        }
    }
    assert_eq!(g_errs, 0, "P1-4b 60Hz gentle S-curves: {g_errs}/72 errs");

    // P1-4c: 60 Hz smooth cosine bells across 10 durations x 5 phases <= 10/50 (was 20/50).
    let mut cos_errs = 0usize;
    for &dur_ms in &[60.0f64, 70.0, 80.0, 90.0, 100.0, 110.0, 120.0, 130.0, 140.0, 150.0] {
        for &ph_f in &[0.0f64, 0.2, 0.4, 0.6, 0.8] {
            let tot = dur_ms * 1000.0;
            let mut moves = Vec::new();
            let mut k = 1u32;
            while f64::from(k) * dt - ph_f * dt <= tot + 1.0 {
                let u = (f64::from(k) * dt - ph_f * dt).min(tot);
                if u > 0.0 {
                    let p = (500.0 * u - 300.0 * tot / std::f64::consts::TAU * (std::f64::consts::TAU * u / tot).sin()) / 1e6;
                    moves.push((p as f32, u.round() as u64));
                }
                k += 1;
            }
            let &(lp, lt) = moves.last().expect("non-empty");
            let (_, lv) = release_speed(false, &moves, (lp, lt + 1000));
            if lv >= 500.0 { cos_errs += 1; }
        }
    }
    assert!(cos_errs <= 10, "P1-4c 60Hz cosine bells: {cos_errs}/50 false commits (max 10)");
}

#[test]
fn long_initial_dwells_and_elongated_120hz_decelerations_match_true_speed() {
    for rtl in [false, true] {
        // P2-1: Universal pause guard active on i == 0 + extended initial-dwell guard for after_dt = 32..34 ms.
        for &(hz, dwell, n_mv, speed) in &[
            (125.0f64, 45_000u64, 5u32, 550.0f64),
            (120.0, 45_000, 5, 550.0),
            (120.0, 50_000, 5, 550.0),
            (90.0, 30_000, 4, 550.0),
            (90.0, 35_000, 4, 550.0),
            (120.0, 30_000, 5, 550.0),
            (120.0, 35_000, 5, 550.0),
            (125.0, 30_000, 5, 550.0),
            (125.0, 35_000, 5, 550.0),
        ] {
            let step = 1e6 / hz;
            let dp = (speed / hz) as f32;
            let moves: Vec<(f32, u64)> = (1..=n_mv)
                .map(|i| (dp * i as f32, (dwell as f64 + f64::from(i - 1) * step).round() as u64))
                .collect();
            let &(lp, lt) = moves.last().expect("non-empty");
            let (mv, lv) = release_speed(rtl, &moves, (lp, lt + 1000));
            assert!(
                (mv - speed as f32).abs() <= 25.0 && lv >= 500.0,
                "P2-1 {hz}Hz d={dwell} n={n_mv} @{speed} (rtl={rtl}): move={mv}, lift={lv}"
            );
        }

        // P2-2: 120 Hz decelerations (900->380, 1000->400, 1000->390) with dt_last = 18..18.5 ms cancel.
        for &(v1, v2, dt_last) in &[(900.0f64, 380.0f64, 18_000u64), (1000.0, 400.0, 18_000), (1000.0, 390.0, 18_500)] {
            let step = 1e6 / 120.0;
            let mut moves: Vec<(f32, u64)> = (1..=4u32)
                .map(|i| ((v1 * f64::from(i) / 120.0) as f32, (f64::from(i) * step).round() as u64))
                .collect();
            let &(p4, t4) = moves.last().expect("non-empty");
            let p_end = p4 + (v2 * dt_last as f64 / 1e6) as f32;
            let t_end = t4 + dt_last;
            moves.push((p_end, t_end));
            let (mv, lv) = release_speed(rtl, &moves, (p_end, t_end + 1000));
            assert!(lv < 500.0, "P2-2 120Hz {v1}->{v2} dt={dt_last} (rtl={rtl}): move={mv}, lift={lv}");
        }
    }
}

#[test]
fn windows_integer_ms_31ms_skips_commit_without_breaking_1p5x_rejection() {
    for rtl in [false, true] {
        // P2-3: [16k, 31k, 16k] @600/@700 and [16k, 16k, 31k, 15k] @550/@600/@700 commit cleanly.
        for &sp in &[600.0f64, 700.0] {
            let dp = (sp / 60.0) as f32;
            let (mv, lv) = release_speed(rtl, &[(dp, 16_000), (2. * dp, 32_000), (3. * dp, 63_000), (4. * dp, 79_000)], (4. * dp, 80_000));
            assert!(lv >= 500.0, "P2-3 [16k,31k,16k] @{sp} (rtl={rtl}): {mv}/{lv}");
        }
        for &sp in &[550.0f64, 600.0, 700.0] {
            let dp = (sp / 60.0) as f32;
            let (mv, lv) = release_speed(
                rtl,
                &[(dp, 16_000), (2. * dp, 32_000), (3. * dp, 48_000), (4. * dp, 79_000), (5. * dp, 94_000)],
                (5. * dp, 95_000),
            );
            assert!(lv >= 500.0, "P2-3 [16k,16k,31k,15k] @{sp} (rtl={rtl}): {mv}/{lv}");
        }
        // 1.5x (24 ms) gap must remain rejected (never fake-beat inflated).
        let dp = (450.0 / 60.0) as f32;
        let (mv_15, lv_15) = release_speed(rtl, &[(dp, 16_000), (2. * dp, 32_000), (3. * dp, 56_000), (4. * dp, 72_000)], (4. * dp, 73_000));
        assert!(lv_15 < 500.0, "P2-3 1.5x gap rejection (rtl={rtl}): {mv_15}/{lv_15}");
    }

    // Full 64-phase x cnt 4..=20 Windows integer-ms sweep (1088 cases/speed):
    // 0/1088 at @400/@600/@700 and 0/1024 at @550 for cnt >= 5.
    for &(sp, expected, min_cnt) in &[(400.0f64, false, 4u64), (550.0, true, 5), (600.0, true, 4), (700.0, true, 4)] {
        let mut errs = 0usize;
        for ph in 0..64u64 {
            for cnt in min_cnt..=20u64 {
                let mut g = gesture_at(false, 500.0);
                let mut last = (0.0f32, 0u64);
                for i in 1..=cnt {
                    let t = i * 16_667;
                    let stamp = ((((t + ph * 15_625 / 64) / 15_625) * 15_625) / 1000) * 1000;
                    last = ((sp * t as f64 / 1e6) as f32, stamp);
                    g.pointer_move(1, edge_x(false, last.0), 100., last.1);
                }
                if committed(&mut g, edge_x(false, last.0), last.1 + 1000) != expected {
                    errs += 1;
                }
            }
        }
        assert_eq!(errs, 0, "P2-3 Windows int-ms sweep @{sp} (cnt>={min_cnt}): {errs} errs");
    }

    // Zero heap allocations across P1-1/P1-2/P2-2/P2-3 paths.
    let (outcome, allocs) = nativeview_test_support::count_allocs(|| {
        let mut g = gesture_at(false, 500.0);
        let dp = (550.0 / 60.0) as f32;
        for &(p, us) in &[(dp, 16_000), (2. * dp, 32_000), (3. * dp, 48_000), (4. * dp, 79_000), (5. * dp, 94_000)] {
            std::hint::black_box(g.pointer_move(1, edge_x(false, p), 100., us));
        }
        g.pointer_up(1, edge_x(false, 5. * dp), 100., 95_000)
    });
    assert_eq!((outcome, allocs), (EdgeSwipeOutcome::Committed, 0));
}
