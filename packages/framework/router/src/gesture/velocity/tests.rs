//! Unit tests for `DragVelocity`, including exact algebraic invariance,
//! overflow/rebase safety, and Pass 22 mathematical-root invariants.

use super::causal::eval_causal_work;
use super::kernel::{RAW_CAP, RawSample, RingSlice};
use super::lsq::{eval_raw_samples, solve_lsq1};
use super::*;

type TraceCase<'a> = (&'a [(f32, u64)], (f32, u64));

fn replay(origin: (f32, u64), moves: &[(f32, u64)], lift: (f32, u64), flipped: bool) -> (f32, f32) {
    let mut v = DragVelocity::new(origin.0, origin.1);
    for &(p, us) in moves { v.sample(p, us, flipped); }
    let after_moves = v.speed;
    v.lift(lift.0, lift.1, flipped);
    (after_moves, v.speed)
}

fn move_only(moves: &[(f32, u64)]) -> f32 {
    let mut v = DragVelocity::new(0.0, 0);
    for &(p, us) in moves { v.sample(p, us, false); }
    v.speed
}

fn sweep_d1_d2(mut f: impl FnMut(u64) -> f32, lo: u64, hi: u64) -> (f32, f32) {
    let mut v_pp = f(lo);
    let mut v_p = f(lo + 1);
    let mut mx1 = (v_p - v_pp).abs();
    let mut mx2 = 0.0f32;
    for x in (lo + 2)..=hi {
        let v = f(x);
        mx1 = mx1.max((v - v_p).abs());
        mx2 = mx2.max((v - 2.0 * v_p + v_pp).abs());
        v_pp = v_p;
        v_p = v;
    }
    (mx1, mx2)
}

#[test]
fn exact_linear_scale_odd_and_translation_invariance() {
    let traces: &[TraceCase<'_>] = &[
        (&[(1.5, 16_667), (3.0, 16_697), (4.5, 33_333), (6.0, 33_363), (7.5, 50_000), (9.0, 50_030), (10.5, 66_667), (12.0, 66_697)], (13.5, 74_697)),
        (&[(1.0, 16_667), (2.0, 16_697), (3.0, 33_333), (4.0, 33_363), (5.0, 50_000), (6.0, 50_030), (11.0, 66_667), (16.0, 66_697), (21.0, 83_000)], (29.0, 91_000)),
        (&[(12.0, 16_667), (24.0, 33_333), (36.0, 50_000), (37.0, 66_667), (38.0, 83_333), (39.0, 100_000)], (39.0, 101_000)),
        (&[(1.0, 10_000), (2.0, 20_000), (3.0, 30_000), (8.0, 80_000), (14.0, 88_000), (20.0, 96_000)], (27.0, 104_000)),
        (&[(1.0, 0), (2.0, 0), (3.0, 0), (4.0, 16_000), (5.0, 16_000), (6.0, 16_000), (7.0, 16_000), (8.0, 32_000)], (8.5, 32_001)),
        (&[(10.0, 16_667), (20.0, 33_333), (30.0, 50_000), (40.0, 83_333), (50.0, 100_000)], (50.0, 101_000)),
        (&[(6.67, 16_667)], (13.33, 16_668)),
        (&[(0.25, 10_000), (0.5, 20_000), (0.75, 60_000), (3.25, 63_000)], (3.25, 64_000)),
    ];
    for &(moves, lift) in traces {
        let (base_m, base_l) = replay((0.0, 0), moves, lift, false);
        assert!(base_m.abs() > 0.0 && base_l.abs() > 0.0);
        for &k in &[0.25f32, 0.5, 1.0, 2.0, 4.0] {
            let scaled: Vec<(f32, u64)> = moves.iter().map(|&(p, u)| (p * k, u)).collect();
            let (sm, sl) = replay((0.0, 0), &scaled, (lift.0 * k, lift.1), false);
            let eps = 1e-3 * k.max(1.0);
            assert!((sm - k * base_m).abs() <= eps, "k={k}: {sm} vs {}", k * base_m);
            assert!((sl - k * base_l).abs() <= eps, "k={k}: {sl} vs {}", k * base_l);
        }
        let negated: Vec<(f32, u64)> = moves.iter().map(|&(p, u)| (-p, u)).collect();
        let (nm, nl) = replay((0.0, 0), &negated, (-lift.0, lift.1), false);
        assert!((nm + base_m).abs() <= 1e-3 && (nl + base_l).abs() <= 1e-3);
        let (fm, fl) = replay((0.0, 0), moves, lift, true);
        assert!((fm + base_m).abs() <= 1e-3 && (fl + base_l).abs() <= 1e-3);
        let shifted: Vec<(f32, u64)> = moves.iter().map(|&(p, u)| (p + 137.5, u)).collect();
        let (tm, tl) = replay((137.5, 0), &shifted, (lift.0 + 137.5, lift.1), false);
        assert!((tm - base_m).abs() <= 1e-2 && (tl - base_l).abs() <= 1e-2);
    }
}

#[test]
fn saturating_sample_counter_and_u32_timestamp_rebase_never_overflow() {
    for start_count in [u64::from(u32::MAX) - 1, u64::MAX - 1] {
        let mut v = DragVelocity::new(0.0, 0);
        v.first_idx = start_count;
        for &(p, us) in &[
            (4.0, 16_667), (8.0, 16_697), (12.0, 33_333),
            (16.0, 33_363), (20.0, 50_000), (24.0, 50_030),
        ] {
            v.sample(p, us, false);
            assert!(v.speed.is_finite() && v.speed >= 0.0);
        }
        v.lift(24.0, 51_000, false);
        assert!(v.speed.is_finite() && v.speed >= 0.0);
    }

    let base_t = u64::from(u32::MAX) - 50_000;
    let mut v = DragVelocity::new(0.0, 0);
    v.base_us = 0;
    v.last_us = base_t;
    v.samples[0] = RawSample { pos: 0.0, rel_us: base_t as u32 };
    let mut t = base_t;
    let mut p = 0.0f32;
    for _ in 0..12 {
        t += 16_667;
        p += 10.0;
        v.sample(p, t, false);
        assert!(v.speed.is_finite() && v.speed >= 0.0);
    }
    assert!((v.speed - 600.0).abs() <= 5.0, "post-rebase speed={}", v.speed);
}

#[test]
fn zero_move_lift_applies_single_sub_half_ms_taper() {
    for flipped in [false, true] {
        let mut v = DragVelocity::new(0.0, 0);
        v.lift(8.0, 250, flipped);
        let expected = if flipped { -500.0 } else { 500.0 };
        assert!(
            (v.speed - expected).abs() <= 0.5,
            "0-move lift at 250us (flipped={flipped}): got {}, expected {expected}",
            v.speed
        );
    }
}

#[test]
fn pass22_unit_p1_1_and_p1_2_lift_accelerating_unimodal_and_d1_zero_continuous() {
    for &b_span in &[0u64, 30, 400, 500, 700] {
        for &lift_p in &[9.167f32, 10.0] {
            let (_, lv) = replay((0.0, 0), &[(1.667, 8_333), (3.333, 8_333 + b_span)], (lift_p, 16_667), false);
            assert!(lv >= 650.0, "P1-1 b_span={b_span} lift={lift_p}: {lv}");
        }
    }

    let tuples: &[(u64, u64, f32, f32, u64, &str)] = &[
        (6_500, 500, 0.5, 8.5, 10_500, "double-zigzag"),
        (7_500, 1, 4.0, 12.0, 8_001, "extra_t-increasing"),
        (8_000, 500, 4.0, 12.0, 16_667, "d1-zero-500"),
        (8_000, 1_799, 4.0, 12.0, 16_667, "d1-zero-1799"),
        (2_000, 1_799, 4.0, 12.0, 4_299, "short-t0-1799"),
        (2_000, 1_800, 4.0, 12.0, 4_300, "short-t0-1800-cl2"),
    ];
    for &(t0, bs, d0, end_p, end_t, label) in tuples {
        let (_, lv0) = replay((0.0, 0), &[(d0, t0)], (end_p, end_t), false);
        let (_, lve) = replay((0.0, 0), &[(d0, t0), (d0 + 1e-4, t0 + bs)], (end_p, end_t), false);
        assert!((lve - lv0).abs() <= 2.0, "P1-2 {label} d1->0+: {lv0} vs {lve}");
        let mut prev = lv0;
        let mut rising = false;
        for &d1 in &[0.002f32, 0.01, 0.04, 0.08, 0.2, 0.5, 1.0, 2.0, 4.0, 6.0, 7.0] {
            if d0 + d1 >= end_p - 0.25 { continue; }
            let (mv, lv) = replay((0.0, 0), &[(d0, t0), (d0 + d1, t0 + bs)], (end_p, end_t), false);
            assert!(!(lv > mv + 1.0 && lv > prev + 1.0), "P1-2 {label} vlift rebound at d1={d1}: {prev}->{lv} (mv={mv})");
            if lv > prev + 1.0 { rising = true; }
            else if rising { assert!(lv >= prev - 1.0, "P1-2 {label} double-zigzag at d1={d1}: {prev}->{lv}"); }
            prev = lv;
        }
    }
}

#[test]
fn pass22_unit_p1_3_harmonic_p_one_smoothness() {
    // (a) c_post_cont @ 1,500 dp/s crossing p == 1.0 (both 5 ms and 6.8 ms) after a 70 ms pause.
    let mut pre_cpc = DragVelocity::new(0.0, 0);
    for i in 1..=20u64 { pre_cpc.sample(0.2 * i as f32, 1_000 * i, false); }
    pre_cpc.sample(4.2, 90_000, false);
    for &k_pre in &[4u64, 5] {
        let mut g0 = pre_cpc;
        for k in 1..=k_pre { g0.sample(4.2 + 1.5 * k as f32, 90_000 + 1_000 * k, false); }
        let (mx1, mx2) = sweep_d1_d2(|dl| {
            let mut v = g0;
            v.sample(4.2 + 1.5 * k_pre as f32 + 0.05, 90_000 + 1_000 * k_pre + dl, false);
            v.speed
        }, 100, 2_500);
        assert!(mx1 <= 2.5 && mx2 <= 0.05, "P1-3 c_post_cont k={k_pre}: mx1={mx1} mx2={mx2}");
    }

    // (b) c_long @ 1,500 dp/s crossing run_i == 16 ms (p == 1.0) after an 80 ms pause.
    let mut pre_cl = DragVelocity::new(0.0, 0);
    pre_cl.sample(2.0, 8_000, false);
    pre_cl.sample(2.5, 88_000, false);
    for k in 1..=15u64 { pre_cl.sample(2.5 + 1.5 * k as f32, 88_000 + 1_000 * k, false); }
    let (mx1_cl, mx2_cl) = sweep_d1_d2(|dl| {
        let mut v = pre_cl;
        v.sample(25.05, 103_000 + dl, false);
        v.speed
    }, 500, 1_800);
    assert!(mx1_cl <= 2.5 && mx2_cl <= 0.05, "P1-3 c_long 80ms: mx1={mx1_cl} mx2={mx2_cl}");

    // (c) Aging prior_cont @ 1,500 dp/s across 78..96 ms pause (run_i = 7 ms >= c_post_cont hi).
    let mut pre_ag = DragVelocity::new(0.0, 0);
    for i in 1..=20u64 { pre_ag.sample(0.2 * i as f32, 1_000 * i, false); }
    let eval_ag = |pause: u64| -> f32 {
        let mut v = pre_ag;
        let t0 = 20_000 + pause;
        v.sample(4.2, t0, false);
        for k in 1..=6u64 { v.sample(4.2 + 1.5 * k as f32, t0 + 1_000 * k, false); }
        v.sample(4.2 + 9.05, t0 + 7_000, false);
        v.speed
    };
    let (mut peak_p, mut best_c, mut prev_c) = (80_000u64, 0.0f32, eval_ag(78_000));
    for p in (78_020..=96_000u64).step_by(20) {
        let cur = eval_ag(p);
        let s = (cur - prev_c).abs() / 20.0;
        if s > best_c { best_c = s; peak_p = p; }
        prev_c = cur;
    }
    let (mx1_ag, mx2_ag) = sweep_d1_d2(eval_ag, peak_p.saturating_sub(250).max(78_000), (peak_p + 250).min(96_000));
    assert!(best_c <= 2.5 && mx1_ag <= 2.5 && mx2_ag <= 0.05, "P1-3 aging prior_cont: coarse={best_c} mx1={mx1_ag} mx2={mx2_ag} @{peak_p}");
}

#[test]
fn pass22_unit_p1_4_single_cluster_splitting_and_three_moves_parity() {
    for &gap in &[0u64, 30] {
        let (mut lo, mut hi) = (f32::INFINITY, 0.0f32);
        for &count in &[1usize, 2, 3, 4, 8] {
            let moves: Vec<(f32, u64)> = (1..=count)
                .map(|i| (6.67 * i as f32 / count as f32, 8_333 + ((i - 1) as u64) * gap))
                .collect();
            let (mv, lv) = replay((0.0, 0), &moves, (6.67, 16_667), false);
            assert!(mv >= 790.0 && lv >= 790.0, "P1-4 count={count} gap={gap}: mv={mv} lv={lv}");
            lo = lo.min(mv).min(lv);
            hi = hi.max(mv).max(lv);
        }
        assert!(hi - lo <= 5.0, "P1-4 spread gap={gap}: [{lo},{hi}]");
    }
    // Preserve `three_moves_at_the_first_stamp_use_the_whole_swipe_duration`.
    for &(spd, expect_commit) in &[(400u64, false), (500, true), (700, true)] {
        for &tick in &[8_000u64, 10_000, 16_000] {
            for &count in &[3u64, 4, 5] {
                let moves: Vec<(f32, u64)> = (1..=count)
                    .map(|i| ((spd * tick * i) as f32 / 1e6, tick))
                    .collect();
                let end = moves[moves.len() - 1].0;
                let (_, lv) = replay((0.0, 0), &moves, (end, tick * count), false);
                assert_eq!(lv >= 500.0, expect_commit, "three_moves spd={spd} tick={tick} count={count}: lv={lv}");
            }
        }
    }
}

#[test]
fn pass22_unit_p2_1_dropped_packets_p2_2_360_400hz_bit_exact_and_p2_3_c2() {
    // P2-1: 1500..4000 Hz dropped packets cancel (< 450).
    for &hz in &[600u64, 1_500, 2_000, 3_000, 4_000] {
        let dt = (1e6 / hz as f64).round() as u64;
        let drops = (2_100u64.div_ceil(dt)).max(2);
        for counts in [&[2usize, 2][..], &[2, 1, 1, 2][..]] {
            let mut moves = Vec::new();
            let mut k = 1u64;
            for (bi, &c) in counts.iter().enumerate() {
                if bi > 0 { k += drops; }
                for _ in 0..c {
                    let t = k * dt;
                    moves.push(((400.0 * t as f64 * 1e-6) as f32, t));
                    k += 1;
                }
            }
            let mv = move_only(&moves);
            assert!(mv < 450.0, "P2-1 {hz}Hz counts={counts:?}: {mv}");
        }
    }

    // P2-2: 360 & 400 Hz post-pause flicks commit cleanly, and 240/250 Hz are bit-exact Gaussian (`sub_env == 0`).
    for &(hz, spd, min_v) in &[(360u64, 700.0f64, 550.0f32), (400, 700.0, 580.0)] {
        let dt = (1e6 / hz as f64).round() as u64;
        let mut moves = Vec::new();
        let (mut t, mut p) = (0u64, 0.0f64);
        while t + dt <= 20_000 { t += dt; p += 200.0 * dt as f64 * 1e-6; moves.push((p as f32, t)); }
        let t0 = t + 40_000; p += 0.2; moves.push((p as f32, t0)); t = t0;
        while t + dt <= t0 + 7_000 { t += dt; p += spd * dt as f64 * 1e-6; moves.push((p as f32, t)); }
        let mv = move_only(&moves);
        assert!(mv >= min_v, "P2-2 {hz}Hz @{spd}: {mv}");
    }
    for &dt in &[4_000u64, 4_167] {
        let mut ring = [RawSample::ZERO; RAW_CAP];
        let pts = [(0.0f32, 0u32), (0.5, dt as u32), (1.0, (2 * dt) as u32), (4.2, (2 * dt + 85_000) as u32), (7.5, (3 * dt + 85_000) as u32), (10.8, (4 * dt + 85_000) as u32)];
        let (mut ps, mut ts) = ([0.0f64; 6], [0.0f64; 6]);
        for (i, &(p, u)) in pts.iter().enumerate() {
            ring[i] = RawSample { pos: p, rel_us: u };
            (ps[i], ts[i]) = (f64::from(p), f64::from(u));
        }
        let v_raw = eval_raw_samples(RingSlice::new(&ring, 0, pts.len(), 0), true);
        let v_gauss = solve_lsq1(&ps, &ts, None, true, true, true, 0.0);
        assert_eq!(v_raw.to_bits(), v_gauss.to_bits(), "P2-2 dt={dt}us must be bit-exact Gaussian ({v_raw} vs {v_gauss})");
    }

    // P2-3: pf=6 pause=99_800 and n=254 dpl=2.0/10.0 have max_d2 <= 0.05.
    let dp6 = (400.0 * 16_667e-6 / 6.0) as f32;
    let (mx1_6, mx2_6) = sweep_d1_d2(|gap| {
        let mut m = Vec::with_capacity(12);
        for j in 0..6u64 { m.push((dp6 * (j + 1) as f32, 16_667 + j * gap)); }
        for j in 0..6u64 { m.push((dp6 * (j + 7) as f32, 16_667 + 99_800 + j * gap)); }
        move_only(&m)
    }, 3_150, 3_250);
    assert!(mx1_6 <= 2.5 && mx2_6 <= 0.05, "P2-3 pf=6 99800: mx1={mx1_6} mx2={mx2_6}");

    let mut pre254 = DragVelocity::new(0.0, 0);
    let (mut lp, mut lt) = (0.0f64, 0u64);
    for i in 1..=254usize {
        lp = 0.02 * i as f64 + 0.08 * i.saturating_sub(200) as f64;
        lt = 15 * i as u64;
        pre254.sample(lp as f32, lt, false);
    }
    for &dpl in &[2.0f64, 10.0] {
        let (mx1, mx2) = sweep_d1_d2(|dl| {
            let mut v = pre254;
            v.sample((lp + dpl) as f32, lt + dl, false);
            v.speed
        }, 1_800, 4_000);
        assert!(mx1 <= 2.5 && mx2 <= 0.05, "P2-3 n=254 dpl={dpl}: mx1={mx1} mx2={mx2}");
    }

    let _ = eval_causal_work;
}
