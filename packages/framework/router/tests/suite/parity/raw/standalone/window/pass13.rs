//! Pass 13 regressions: evicted `origin_same_ts` isolation, late-start
//! coarse-clock burst recovery, `t1 = 0 -> 1 us` single/burst continuity,
//! 4-point cubic DOF gating, C1 burst-silence guard continuity, coalesced
//! accelerating tail velocity check, Windows cnt==4 ph=56..59 commit, and
//! `len == 0` lift continuity.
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
fn evicted_origin_same_ts_and_zero_to_one_us_continuity_never_inflate() {
    let build_p11 = |t_init: u64| -> (Vec<(f32, u64)>, (f32, u64)) {
        let mut moves = vec![(0.5f32, t_init)];
        let mut p = 0.5f32;
        let dp = (450.0 / 180.0) as f32;
        for f in 1..=8u32 {
            let ft = (f64::from(f) * 1e6 / 60.0).round() as u64 - if f == 7 { 1_500 } else { 0 };
            for j in 0..3u64 {
                p += dp;
                moves.push((p, ft + j * 30));
            }
        }
        let ft9 = (8.0f64 * 1e6 / 60.0 + 0.35 * 1e6 / 60.0).round() as u64;
        p += dp;
        moves.push((p, ft9));
        (moves, (p, ft9 + 1_000))
    };

    for rtl in [false, true] {
        // P1-1: Evicted `origin_same_ts` must never force start-stamped LP on `intra=30us` bursts.
        let (m0, l0) = build_p11(0);
        let (m1, l1) = build_p11(1);
        let (v0, lv0) = release_speed(rtl, &m0, l0);
        let (v1, lv1) = release_speed(rtl, &m1, l1);
        assert!(
            (v0 - v1).abs() <= 1.0 && lv0 < 500.0 && lv1 < 500.0,
            "P1-1 evicted intra=30 (rtl={rtl}): t0={v0}/{lv0}, t1={v1}/{lv1}"
        );

        // P2-1a: Single-sample stream with t1 = 0 -> 1 us must not jump -321 dp/s.
        let (s0, _) = release_speed(rtl, &[(0.5, 0), (10.0, 16_667), (20.0, 33_333)], (20.0, 34_333));
        let (s1, _) = release_speed(rtl, &[(0.5, 1), (10.0, 16_667), (20.0, 33_333)], (20.0, 34_333));
        assert!(
            (s0 - 600.0).abs() <= 5.0 && (s1 - s0).abs() <= 2.0,
            "P2-1a single t1=0->1 (rtl={rtl}): {s0} -> {s1}"
        );

        // P2-1b: Burst stream across t1 = 0 -> 1 -> 20 us and len==1 across t1 = 0 -> 1 us stay smooth.
        let mut prev_b: Option<f32> = None;
        for t1 in 0..=21u64 {
            let (vb, _) = release_speed(
                rtl,
                &[(3.0, t1), (6.0, 16_667), (9.0, 16_667), (12.0, 33_333), (15.0, 33_333)],
                (15.0, 34_333),
            );
            if let Some(p) = prev_b {
                assert!((vb - p).abs() <= 10.0, "P2-1b burst t1={t1} jump (rtl={rtl}): {p} -> {vb}");
            }
            prev_b = Some(vb);
        }
        let (_, l_len1_0) = release_speed(rtl, &[(3.2, 0), (6.4, 15_625), (9.6, 15_625)], (12.4, 15_625));
        let (_, l_len1_1) = release_speed(rtl, &[(3.2, 1), (6.4, 15_625), (9.6, 15_625)], (12.4, 15_625));
        assert!(
            (l_len1_1 - l_len1_0).abs() <= 5.0,
            "P2-1b len==1 t1=0->1 (rtl={rtl}): {l_len1_0} -> {l_len1_1}"
        );
    }
}

#[test]
fn late_start_coarse_clock_bursts_recover_true_speed_across_all_phases() {
    let dp240 = (700.0 / 240.0) as f32;
    let m_240 = [
        (dp240, 16_667),
        (2. * dp240, 33_333), (3. * dp240, 33_333), (4. * dp240, 33_333), (5. * dp240, 33_333),
        (6. * dp240, 50_000), (7. * dp240, 50_000), (8. * dp240, 50_000), (9. * dp240, 50_000),
        (10. * dp240, 66_667),
    ];
    let dp180 = (600.0 / 180.0) as f32;
    let m_180 = [
        (dp180, 16_667),
        (2. * dp180, 33_333), (3. * dp180, 33_333), (4. * dp180, 33_333),
        (5. * dp180, 50_000), (6. * dp180, 50_000), (7. * dp180, 50_000),
        (8. * dp180, 66_667),
    ];

    for rtl in [false, true] {
        // P1-2a: Late-start 240/60 1+4+4+1 @700 & 180/60 1+3+3+1 @600 recover exact speed.
        let (mv240, lv240) = release_speed(rtl, &m_240, (10. * dp240, 67_667));
        assert!(
            (mv240 - 700.0).abs() <= 20.0 && lv240 >= 500.0,
            "P1-2 240/60 1+4+4+1 @700 (rtl={rtl}): {mv240}/{lv240}"
        );
        let (mv180, lv180) = release_speed(rtl, &m_180, (8. * dp180, 67_667));
        assert!(
            (mv180 - 600.0).abs() <= 20.0 && lv180 >= 500.0,
            "P1-2 180/60 1+3+3+1 @600 (rtl={rtl}): {mv180}/{lv180}"
        );
    }

    // P1-2b: 32-phase 180/240 Hz x 15.625/16/16.667 ms coarse-clock sweep (5,760 cases; was 350 errs).
    let mut errs = 0usize;
    for &hz in &[180.0f64, 240.0] {
        let step = 1e6 / hz;
        for &tick in &[15_625.0f64, 16_000.0, 16_667.0] {
            for ph in 0..32u32 {
                let ph_us = f64::from(ph) * tick / 32.0;
                for n_samp in 7..=16u32 {
                    for &(sp, expected) in &[(400.0f64, false), (600.0, true), (700.0, true)] {
                        let mut g = gesture_at(false, 500.0);
                        let mut last = (0.0f32, 0u64);
                        for i in 1..=n_samp {
                            let t = f64::from(i) * step;
                            let st = (((t + ph_us) / tick).floor() * tick) as u64;
                            last = ((sp * t / 1e6) as f32, st);
                            g.pointer_move(1, edge_x(false, last.0), 100., last.1);
                        }
                        if committed(&mut g, edge_x(false, last.0), last.1 + 1_000) != expected {
                            errs += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(errs <= 50, "P1-2 32-phase 180/240Hz coarse-clock sweep: {errs}/5760 errs (max 50)");
}

#[test]
fn four_point_cubic_dof_gate_prevents_1x_dpr_inflation_and_min_us_cliff() {
    for rtl in [false, true] {
        // P1-3a: MIN_US n = 3 -> 4 boundary must not cliff-jump +186 dp/s.
        let (v0, _) = release_speed(
            rtl,
            &[(3.83505, 7_999), (12.882513, 24_996), (19.471033, 33_026)],
            (19.471033, 34_026),
        );
        let (v1, _) = release_speed(
            rtl,
            &[(3.83505, 8_000), (12.882513, 24_997), (19.471033, 33_027)],
            (19.471033, 34_027),
        );
        assert!((v1 - v0).abs() <= 5.0, "P1-3a MIN_US n=3->4 cliff (rtl={rtl}): {v0} -> {v1}");
    }

    // P1-3b: 60 Hz n == 4 1x-DPR steady MC must not overfit cubic on zero residual DOF.
    let mut rng = 0x1234_5678_9ABC_DEF0u64;
    let mut next_unit = || -> f64 {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        ((rng >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    };
    for &(label, sp, jit, expected, max_errs) in &[
        ("60Hz n==4 1xDPR @450 +-3ms", 450.0f64, 3_000.0f64, false, 45usize),
        ("60Hz n==4 1xDPR @400 +-3ms", 400.0, 3_000.0, false, 15),
        ("60Hz n==4 1xDPR @550 +-1.5ms", 550.0, 1_500.0, true, 0),
    ] {
        let mut errs = 0usize;
        for trial in 0..2000usize {
            let rtl = trial % 2 == 1;
            let mut g = gesture_at(rtl, 500.0);
            let mut last_t = 0u64;
            let mut last_p = 0.0f32;
            for i in 1..=3u32 {
                let tt = f64::from(i) * 1e6 / 60.0;
                let p = (sp * tt / 1e6).round() as f32;
                let to = (tt + (next_unit() * 2.0 - 1.0) * jit).round().max((last_t + 1) as f64) as u64;
                last_t = to;
                last_p = p;
                g.pointer_move(1, edge_x(rtl, p), 100., to);
            }
            if committed(&mut g, edge_x(rtl, last_p), last_t + 1_000) != expected {
                errs += 1;
            }
        }
        assert!(errs <= max_errs, "P1-3b {label}: {errs}/2000 errs (max {max_errs})");
    }
}

#[test]
fn burst_silence_guard_and_coalesced_accelerating_tail_are_c1_continuous() {
    for rtl in [false, true] {
        // P1-4a: 3+3+2 @600 across 50_440 -> 50_441 us (no commit->cancel flip cliff).
        let (a0, _) = release_speed(
            rtl,
            &[(3.33, 16_000), (6.67, 16_010), (10.0, 16_020), (13.33, 32_020), (16.67, 32_030), (20.0, 32_040), (23.33, 50_440), (26.67, 50_450)],
            (26.67, 51_450),
        );
        let (a1, _) = release_speed(
            rtl,
            &[(3.33, 16_000), (6.67, 16_010), (10.0, 16_020), (13.33, 32_020), (16.67, 32_030), (20.0, 32_040), (23.33, 50_441), (26.67, 50_451)],
            (26.67, 51_451),
        );
        assert!((a1 - a0).abs() <= 2.0, "P1-4a 3+3+2 50440->50441 (rtl={rtl}): {a0} -> {a1}");

        // P1-4b: 2+2+1 decel across 50_460 -> 50_461 us (no -147 dp/s cliff).
        let (b0, _) = release_speed(
            rtl,
            &[(10.0, 16_000), (20.0, 16_030), (25.0, 32_030), (30.0, 32_060), (33.0, 50_460)],
            (33.0, 51_460),
        );
        let (b1, _) = release_speed(
            rtl,
            &[(10.0, 16_000), (20.0, 16_030), (25.0, 32_030), (30.0, 32_060), (33.0, 50_461)],
            (33.0, 51_461),
        );
        assert!((b1 - b0).abs() <= 2.0, "P1-4b 2+2+1 50460->50461 (rtl={rtl}): {b0} -> {b1}");

        // P1-4c: Interior 22_198 -> 22_199 us (no +131 dp/s cliff).
        let (c0, _) = release_speed(
            rtl,
            &[(5.2737, 11_069), (10.2607, 11_099), (13.0619, 22_168), (15.4902, 22_198), (20.3375, 34_928)],
            (20.3375, 35_928),
        );
        let (c1, _) = release_speed(
            rtl,
            &[(5.2737, 11_069), (10.2607, 11_099), (13.0619, 22_168), (15.4902, 22_199), (20.3375, 34_928)],
            (20.3375, 35_928),
        );
        assert!((c1 - c0).abs() <= 2.0, "P1-4c 22198->22199 (rtl={rtl}): {c0} -> {c1}");

        // P2-2: Coalesced accelerating tail across 49_865 -> 49_866 must not false-commit at 574 dp/s.
        let (t0, lt0) = release_speed(
            rtl,
            &[(6.70055, 18_343), (15.30852, 30_150), (17.36112, 49_865), (25.28948, 57_865)],
            (25.28948, 69_528),
        );
        let (t1, lt1) = release_speed(
            rtl,
            &[(6.70055, 18_343), (15.30852, 30_150), (17.36112, 49_866), (25.28948, 57_865)],
            (25.28948, 69_528),
        );
        assert!(
            lt0 < 500.0 && lt1 < 500.0 && (t1 - t0).abs() <= 50.0,
            "P2-2 coalesced accelerating tail (rtl={rtl}): {t0}/{lt0} -> {t1}/{lt1}"
        );
    }
}

#[test]
fn windows_cnt4_ph56_to_59_and_empty_lift_continuity_with_zero_alloc() {
    let dp550 = (550.0 / 60.0) as f32;
    for rtl in [false, true] {
        // P3-1: Windows integer-ms cnt == 4 @550 ph = 56..=59 commits >= 500 dp/s.
        let (mv, lv) = release_speed(
            rtl,
            &[(dp550, 15_000), (2. * dp550, 46_000), (3. * dp550, 62_000), (4. * dp550, 78_000)],
            (4. * dp550, 79_000),
        );
        assert!(lv >= 500.0, "P3-1 Windows cnt==4 ph56..59 @550 (rtl={rtl}): {mv}/{lv}");

        // P3-2: Empty-bucket (`len == 0`) lift across dt = 0 -> 1 us must not jump 0 -> 625 dp/s.
        let (_, z0) = release_speed(rtl, &[], (5.0, 0));
        let (_, z1) = release_speed(rtl, &[], (5.0, 1));
        assert!((z1 - z0).abs() <= 2.0, "P3-2 len==0 dt=0->1 cliff (rtl={rtl}): {z0} -> {z1}");
    }

    // Zero heap allocations across dual end/start causal blending and smooth silence guards.
    let (outcome, allocs) = nativeview_test_support::count_allocs(|| {
        let mut g = gesture_at(false, 500.0);
        let dp = (700.0 / 240.0) as f32;
        for &(p, us) in &[
            (dp, 16_667), (2. * dp, 33_333), (3. * dp, 33_333), (4. * dp, 33_333), (5. * dp, 33_333),
            (6. * dp, 50_000), (7. * dp, 50_000), (8. * dp, 50_000), (9. * dp, 50_000), (10. * dp, 66_667),
        ] {
            std::hint::black_box(g.pointer_move(1, edge_x(false, p), 100., us));
        }
        g.pointer_up(1, edge_x(false, 10. * dp), 100., 67_667)
    });
    assert_eq!((outcome, allocs), (EdgeSwipeOutcome::Committed, 0));
}
