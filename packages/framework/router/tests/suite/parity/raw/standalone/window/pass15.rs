//! Pass 15 regressions: `eval_raw` `origin_tail` `pause_stay` C1 blending
//! across `7_999 -> 8_000 us`, `pref_s0` restricted to long steady start-stamped
//! drags (`m >= 5`, `n_last < min_prev_n`), `ot_w`/`ot_end_w` age + gap gating
//! and `tick_slice` isolation for partial initial buckets, `m >= 4` `n0 < max_int`
//! partial-origin drop, and interior-gap `tick_conf` pause rejection.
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
fn eval_raw_origin_tail_pause_stay_blending_eliminates_min_us_cliffs() {
    for rtl in [false, true] {
        // P1-1 Repro A: Single-sample trace must not cliff -775.5 dp/s across 7_999 -> 8_000.
        let (a0, _) = release_speed(rtl, &[(7.0, 7_999), (35.0, 18_364), (37.0, 37_006)], (37.0, 38_006));
        let (a1, _) = release_speed(rtl, &[(7.0, 8_000), (35.0, 18_364), (37.0, 37_006)], (37.0, 38_006));
        assert!((a1 - a0).abs() <= 2.0, "P1-1A single-sample 7999->8000 (rtl={rtl}): {a0} -> {a1}");

        // P1-1 Repro B: Burst-fallback trace must not cliff -1,013.9 dp/s across 7_999 -> 8_000.
        let burst = |t1: u64| -> Vec<(f32, u64)> {
            vec![
                (6.966, t1),
                (15.268, 19_255), (26.800, 19_255), (39.356, 19_255), (53.393, 19_255),
                (59.675, 42_122),
            ]
        };
        let (b0, _) = release_speed(rtl, &burst(7_999), (59.675, 43_122));
        let (b1, _) = release_speed(rtl, &burst(8_000), (59.675, 43_122));
        assert!((b1 - b0).abs() <= 2.0, "P1-1B burst-fallback 7999->8000 (rtl={rtl}): {b0} -> {b1}");
    }

    // 2,000 random 3-move single-sample traces across t1 = 7_999 -> 8_000 must have 0 jumps > 5 dp/s.
    let mut rng = 0x5EED_CAFE_BABE_1515u64;
    let mut next_u = || -> f64 {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        ((rng >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    };
    let mut max_jump = 0.0f32;
    let mut big = 0usize;
    for trial in 0..2000usize {
        let rtl = trial % 2 == 1;
        let p1 = (0.5 + 19.5 * next_u()) as f32;
        let p2 = p1 + (0.5 + 39.5 * next_u()) as f32;
        let p3 = p2 + (0.5 + 39.5 * next_u()) as f32;
        let t2 = 16_000 + (next_u() * 29_000.0) as u64;
        let t3 = t2 + 8_000 + (next_u() * 37_000.0) as u64;
        let mut g0 = gesture_at(rtl, 500.0);
        for &(p, u) in &[(p1, 7_999), (p2, t2), (p3, t3)] { g0.pointer_move(1, edge_x(rtl, p), 100., u); }
        let mut g1 = gesture_at(rtl, 500.0);
        for &(p, u) in &[(p1, 8_000), (p2, t2), (p3, t3)] { g1.pointer_move(1, edge_x(rtl, p), 100., u); }
        let d = (g1.velocity_dp_s() - g0.velocity_dp_s()).abs();
        max_jump = max_jump.max(d);
        if d > 5.0 { big += 1; }
    }
    assert_eq!(big, 0, "P1-1 2000-trace 7999->8000 fuzz: {big} jumps > 5 dp/s (max={max_jump})");
}

#[test]
fn short_fractional_rate_t0_drags_do_not_overshoot_via_pref_s0() {
    for rtl in [false, true] {
        // P1-2 Repro A: 350 dp/s 70 Hz 1+2+1 on 15.625 ms must cancel (< 500, was 640.0).
        let (ma, la) = release_speed(
            rtl,
            &[(5.0, 15_625), (10.0, 31_250), (15.0, 31_250), (20.0, 46_875)],
            (20.0, 47_875),
        );
        assert!(ma < 500.0 && la < 500.0, "P1-2A 70Hz 1+2+1 @350 (rtl={rtl}): {ma}/{la}");

        // P1-2 Repro B: 136.6 Hz 2+3+1 on 15.625 ms must stay <= 1.30x true speed (~1592.7 dp/s).
        let true_speed = 11.66f32 * 136.6;
        let (mb, lb) = release_speed(
            rtl,
            &[(11.66, 15_625), (23.32, 15_625), (34.98, 31_250), (46.64, 31_250), (58.30, 31_250), (69.96, 46_875)],
            (69.96, 47_875),
        );
        assert!(
            mb <= 1.30 * true_speed && lb <= 1.30 * true_speed,
            "P1-2B 136.6Hz 2+3+1 overshoot (rtl={rtl}): {mb}/{lb} vs true={true_speed}"
        );
    }

    // Sweep 70 Hz @ 350 dp/s across 16 phases and 3..=6 ticks on 15.625 ms: 0 false commits.
    let step = 1e6 / 70.0;
    let mut fc = 0usize;
    for ph in 0..16u32 {
        let ph_us = f64::from(ph) * 15_625.0 / 16.0;
        for n_samp in 4..=8u32 {
            let mut g = gesture_at(false, 500.0);
            let mut last = (0.0f32, 0u64);
            for i in 1..=n_samp {
                let t = f64::from(i) * step;
                let st = (((t + ph_us) / 15_625.0).floor() * 15_625.0) as u64;
                last = ((350.0 * t / 1e6) as f32, st);
                g.pointer_move(1, edge_x(false, last.0), 100., last.1);
            }
            if committed(&mut g, edge_x(false, last.0), last.1 + 1_000) {
                fc += 1;
            }
        }
    }
    assert_eq!(fc, 0, "P1-2 70Hz @350 15.625ms sweep: {fc} false commits");
}

#[test]
fn origin_tail_eviction_steady_m_ge_3_and_origin_n_ge_3_stay_continuous() {
    let dp520 = (520.0 / 180.0) as f32;
    let build_r1 = |t_end: u64| -> (Vec<(f32, u64)>, (f32, u64)) {
        let mut moves = vec![(dp520, 7_900)];
        let mut idx = 1usize;
        for f in 1..=5u32 {
            let ft = (f64::from(f) * 1e6 / 60.0).round() as u64;
            for _ in 0..3 {
                idx += 1;
                moves.push((dp520 * idx as f32, ft));
            }
        }
        idx += 1;
        let last = (dp520 * idx as f32, t_end);
        moves.push(last);
        (moves, (last.0, last.1 + 1_000))
    };

    let dp550 = (550.0 / 180.0) as f32;
    let build_r2a = |t1: u64| -> (Vec<(f32, u64)>, (f32, u64)) {
        let mut moves = vec![(dp550, t1)];
        let mut idx = 1usize;
        for f in 1..=3u32 {
            let ft = (f64::from(f) * 1e6 / 60.0).round() as u64;
            for _ in 0..3 {
                idx += 1;
                moves.push((dp550 * idx as f32, ft));
            }
        }
        idx += 1;
        let last = (dp550 * idx as f32, 66_667);
        moves.push(last);
        (moves, (last.0, last.1 + 1_000))
    };

    let dp600 = (600.0 / 240.0) as f32;
    let build_r2b = |t1: u64| -> (Vec<(f32, u64)>, (f32, u64)) {
        let mut moves = vec![(dp600, t1)];
        let mut idx = 1usize;
        for f in 1..=2u32 {
            let ft = (f64::from(f) * 1e6 / 60.0).round() as u64;
            for _ in 0..4 {
                idx += 1;
                moves.push((dp600 * idx as f32, ft));
            }
        }
        idx += 1;
        let last = (dp600 * idx as f32, 50_000);
        moves.push(last);
        (moves, (last.0, last.1 + 1_000))
    };

    let build_r3a = |t2: u64| -> Vec<(f32, u64)> {
        vec![
            (2.5, 7_500), (5.0, t2),
            (7.5, 24_667), (10.0, 24_667), (12.5, 24_667), (15.0, 24_667),
            (17.5, 41_334), (20.0, 41_334), (22.5, 41_334), (25.0, 41_334),
            (27.5, 58_000),
        ]
    };

    let build_r3b = |t2: u64| -> Vec<(f32, u64)> {
        vec![
            (2.5, 0), (5.0, t2),
            (7.5, 24_667), (10.0, 24_667), (12.5, 24_667), (15.0, 24_667),
            (17.5, 41_334),
        ]
    };

    for rtl in [false, true] {
        // P1-3 #1: Eviction across 100_000 -> 100_001 with o_span = 7_900 must stay ~520 & smooth.
        let (m0, l0) = build_r1(100_000);
        let (m1, l1) = build_r1(100_001);
        let (v0, lv0) = release_speed(rtl, &m0, l0);
        let (v1, lv1) = release_speed(rtl, &m1, l1);
        assert!(
            (v1 - v0).abs() <= 2.0 && lv0 >= 500.0 && lv1 >= 500.0,
            "P1-3 #1 eviction 100000->100001 (rtl={rtl}): {v0}/{lv0} -> {v1}/{lv1}"
        );

        // P1-3 #2a: 180 Hz @ 550 m=4 across t1 = 7_000 / 7_999 / 8_000 stays ~550 & continuous.
        let (ma0, lma0) = build_r2a(7_000);
        let (ma1, lma1) = build_r2a(7_999);
        let (ma2, lma2) = build_r2a(8_000);
        let (va0, lva0) = release_speed(rtl, &ma0, lma0);
        let (va1, lva1) = release_speed(rtl, &ma1, lma1);
        let (va2, lva2) = release_speed(rtl, &ma2, lma2);
        assert!(
            lva0 >= 500.0 && lva1 >= 500.0 && lva2 >= 500.0 && (va2 - va1).abs() <= 2.0,
            "P1-3 #2a 180Hz@550 m=4 (rtl={rtl}): 7k={va0}, 7999={va1}, 8000={va2}"
        );

        // P1-3 #2b: 240 Hz @ 600 m=3 across t1 = 7_999 -> 8_000 stays ~600 & continuous.
        let (mb1, lmb1) = build_r2b(7_999);
        let (mb2, lmb2) = build_r2b(8_000);
        let (vb1, lvb1) = release_speed(rtl, &mb1, lmb1);
        let (vb2, lvb2) = release_speed(rtl, &mb2, lmb2);
        assert!(
            lvb1 >= 500.0 && lvb2 >= 500.0 && (vb2 - vb1).abs() <= 2.0,
            "P1-3 #2b 240Hz@600 m=3 (rtl={rtl}): 7999={vb1}, 8000={vb2}"
        );

        // P1-3 #3a: origin_n >= 3 with t1 = 7_500 across t2 = 7_999 -> 8_000 stays ~600 & smooth.
        let (c0, lc0) = release_speed(rtl, &build_r3a(7_999), (27.5, 59_000));
        let (c1, lc1) = release_speed(rtl, &build_r3a(8_000), (27.5, 59_000));
        assert!(
            (c1 - c0).abs() <= 2.0 && lc0 >= 500.0 && lc1 >= 500.0,
            "P1-3 #3a origin_n>=3 t1=7500 (rtl={rtl}): {c0}/{lc0} -> {c1}/{lc1}"
        );

        // P1-3 #3b: origin_n >= 3 with t1 = 0 across t2 = 7_999 -> 8_000 stays ~600 & smooth.
        let (d0, ld0) = release_speed(rtl, &build_r3b(7_999), (17.5, 42_334));
        let (d1, ld1) = release_speed(rtl, &build_r3b(8_000), (17.5, 42_334));
        assert!(
            (d1 - d0).abs() <= 2.0 && ld0 >= 500.0 && ld1 >= 500.0,
            "P1-3 #3b origin_n>=3 t1=0 (rtl={rtl}): {d0}/{ld0} -> {d1}/{ld1}"
        );
    }
}

#[test]
fn start_stamped_drops_partial_origin_bucket_when_below_interior_max() {
    // P2-1: 180 Hz x 15.625 ms @ 600, ph = 19/32, n = 7 (buckets: 2@0, 2@15_625, 3@31_250, 1@46_875).
    let step = 1e6 / 180.0;
    let ph_us = 19.0 * 15_625.0 / 32.0;
    let moves: Vec<(f32, u64)> = (1..=7u32)
        .map(|i| {
            let t = f64::from(i) * step;
            let st = (((t + ph_us) / 15_625.0).floor() * 15_625.0) as u64;
            ((600.0 * t / 1e6) as f32, st)
        })
        .collect();
    let last = *moves.last().expect("non-empty");
    for rtl in [false, true] {
        let (mv, lv) = release_speed(rtl, &moves, (last.0, last.1 + 1_000));
        assert!(
            mv >= 530.0 && lv >= 500.0,
            "P2-1 180Hz 2+2+3+1 @600 ph=19/32 (rtl={rtl}): {mv}/{lv}"
        );
    }
}

#[test]
fn repeated_interior_pauses_with_short_final_step_cancel_and_zero_alloc() {
    let moves = [
        (7.5, 0), (15.0, 0),
        (22.5, 40_000), (30.0, 40_000), (37.5, 40_000),
        (45.0, 80_000), (52.5, 80_000), (60.0, 80_000),
        (67.5, 99_000),
    ];
    for rtl in [false, true] {
        // P2-2: Two 40 ms interior pauses ending in a 19 ms step must cancel (< 500, was 562.5).
        let (mv, lv) = release_speed(rtl, &moves, (67.5, 100_000));
        assert!(
            mv < 500.0 && lv < 500.0,
            "P2-2 repeated 40ms interior pauses + 19ms end (rtl={rtl}): {mv}/{lv}"
        );
    }

    // Smooth taper across interior gap = 33_900..=36_100 us (no cliff at 34k or 36k).
    let mut prev: Option<f32> = None;
    for g in (33_900..=36_100u64).step_by(100) {
        let tr = [
            (7.5, 0), (15.0, 0),
            (22.5, g), (30.0, g), (37.5, g),
            (45.0, 2 * g), (52.5, 2 * g), (60.0, 2 * g),
            (67.5, 2 * g + 19_000),
        ];
        let (mv, _) = release_speed(false, &tr, (67.5, 2 * g + 20_000));
        if let Some(p) = prev {
            assert!((mv - p).abs() <= 25.0, "P2-2 interior pause taper g={g}: {p} -> {mv}");
        }
        prev = Some(mv);
    }

    // Zero heap allocations across Pass 15 origin_tail pause_stay blending and tick_conf guards.
    let (outcome, allocs) = nativeview_test_support::count_allocs(|| {
        let mut g = gesture_at(false, 500.0);
        for &(p, us) in &[(7.0f32, 7_999u64), (35.0, 18_364), (37.0, 37_006)] {
            std::hint::black_box(g.pointer_move(1, edge_x(false, p), 100., us));
        }
        g.pointer_up(1, edge_x(false, 37.0), 100., 38_006)
    });
    assert_eq!((outcome, allocs), (EdgeSwipeOutcome::Cancelled, 0));
}
