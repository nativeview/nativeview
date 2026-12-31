//! Pass 22 regressions:
//! - `P1-1`: `120 Hz` 1-frame accelerating burst flicks (`400 -> 700..800 dp/s`,
//!   `b_span = 0..700 us`) commit cleanly (`>= 650 dp/s`).
//! - `P1-2`: `lift()` unimodality, non-increasing `v_lift(d1)`, and zero
//!   `d1 -> 0+` C0 discontinuities across `(t0, b_span, d0, end)` tuples.
//! - `P1-3`: harmonic geometric interpolation eliminating `g -> 0` weight-collapse
//!   cliffs (`max_1us <= 2.5`, `max_d2 <= 0.05` at `1,500 dp/s`) across
//!   `c_post_cont`, `c_long`, and aging `prior_cont`.
//! - `P1-4`: `eval_clustered(m == 1)` invariance to sub-sample splitting
//!   (`count = 1, 2, 3, 4, 8`, `d0` sweep, spread `<= 5.0 dp/s`) without breaking
//!   `three_moves_at_the_first_stamp_use_the_whole_swipe_duration`.
//! - `P2-1`: `causal.rs` dropped-packet rejection across `600..4,000 Hz`,
//!   `m = 2, 3, 4`, lift delays `0..150 ms`.
//! - `P2-2`: continuous `360..400 Hz` post-pause flick commit (`>= 580 dp/s` on
//!   `400 Hz @ 700`) and burst-free `240..250 Hz` exact Gaussian parity.
//! - `P2-3`: `C2` smoothness (`max_d2 <= 0.05`) on `pf = 6, pause = 99_500..100_000`
//!   and `n = 254 / 260 / 512, dp_last = 0.05 / 2.0 / 10.0`.
//! - `P3-2`: exact LTR/RTL symmetry, scale invariance, non-negativity, and
//!   `CountingAlloc == 0`.
use super::*;

const WIDE: f32 = 8192.;

fn edge_x(rtl: bool, travel: f32) -> f32 {
    if rtl { WIDE - 4. - travel } else { 4. + travel }
}

fn gesture_at(rtl: bool, threshold: f32) -> InteractiveBackGesture {
    let mut g = InteractiveBackGesture::new(
        EdgeSwipeConfig::new()
            .rtl(rtl)
            .drag_slop(0.0)
            .commit_progress(1.0)
            .commit_velocity(threshold),
    );
    g.pointer_down(1, edge_x(rtl, 0.), 100., WIDE, 0, true);
    g
}

fn move_speed(rtl: bool, moves: &[(f32, u64)]) -> f32 {
    let mut g = gesture_at(rtl, 500.0);
    for &(p, us) in moves {
        g.pointer_move(1, edge_x(rtl, p), 100., us);
    }
    g.velocity_dp_s()
}

fn release_speed(rtl: bool, moves: &[(f32, u64)], lift: (f32, u64)) -> (f32, f32) {
    let commits_at = |threshold: f32| -> (f32, bool) {
        let mut g = gesture_at(rtl, threshold);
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
fn p1_1_120hz_single_frame_accelerating_burst_flicks_commit() {
    for rtl in [false, true] {
        for &b_span in &[0u64, 30, 400, 500, 700] {
            for &(lift_p, label) in &[(9.167f32, "400->700"), (10.0f32, "400->800")] {
                let moves = [(1.667f32, 8_333u64), (3.333f32, 8_333 + b_span)];
                let (_, lv) = release_speed(rtl, &moves, (lift_p, 16_667));
                assert!(
                    lv >= 650.0,
                    "P1-1 120Hz 1-frame {label} b_span={b_span} (rtl={rtl}): lift={lv}"
                );
            }
        }
    }
}

#[test]
fn p1_2_lift_is_unimodal_non_increasing_in_vlift_and_c0_continuous_at_d1_zero() {
    let d1_grid: &[f32] = &[
        0.002, 0.005, 0.01, 0.02, 0.04, 0.08, 0.15, 0.3, 0.5, 1.0, 2.0, 3.5, 5.0, 6.5, 7.0,
    ];
    let tuples: &[(u64, u64, f32, f32, u64, &str)] = &[
        (6_500, 500, 0.5, 8.5, 10_500, "double-zigzag"),
        (7_500, 1, 4.0, 12.0, 8_001, "extra_t-increasing"),
        (8_000, 500, 4.0, 12.0, 16_667, "d1-zero-500"),
        (8_000, 1_799, 4.0, 12.0, 16_667, "d1-zero-1799"),
        (2_000, 1_799, 4.0, 12.0, 4_299, "short-t0-1799"),
        (2_000, 1_800, 4.0, 12.0, 4_300, "short-t0-1800-cl2"),
        (8_333, 30, 4.0, 12.0, 16_667, "120hz-30us"),
        (16_667, 500, 3.0, 12.0, 26_800, "60hz-500"),
    ];
    for rtl in [false, true] {
        // Use 0.002 in RTL so f32 at WIDE=8192 never rounds `4.0 + eps` back to `4.0`.
        let eps = if rtl { 0.002f32 } else { 0.0001f32 };
        for &(t0, b_span, d0, end_p, end_t, label) in tuples {
            let (_, lv_zero) = release_speed(rtl, &[(d0, t0)], (end_p, end_t));
            let (_, lv_eps) = release_speed(rtl, &[(d0, t0), (d0 + eps, t0 + b_span)], (end_p, end_t));
            assert!(
                (lv_eps - lv_zero).abs() <= 2.0,
                "P1-2 d1->0+ cliff on {label} (rtl={rtl}): d1=0 -> {lv_zero} vs eps={eps} -> {lv_eps}"
            );

            let mut prev_lv = lv_zero;
            let mut rising = false;
            let mut max_lift_reb = 0.0f32;
            let mut max_drop_after_rise = 0.0f32;
            for &d1 in d1_grid {
                if d0 + d1 >= end_p - 0.25 {
                    continue;
                }
                let (mv, lv) = release_speed(rtl, &[(d0, t0), (d0 + d1, t0 + b_span)], (end_p, end_t));
                if lv > mv + 1.0 && lv > prev_lv {
                    max_lift_reb = max_lift_reb.max(lv - prev_lv);
                }
                if lv > prev_lv + 1.0 {
                    rising = true;
                } else if rising && lv < prev_lv {
                    max_drop_after_rise = max_drop_after_rise.max(prev_lv - lv);
                }
                prev_lv = lv;
            }
            assert!(
                max_lift_reb <= 1.0 && max_drop_after_rise <= 1.0,
                "P1-2 non-unimodal on {label} (rtl={rtl}): lift_reb={max_lift_reb}, drop_after_rise={max_drop_after_rise}"
            );
        }
    }
}

#[test]
fn p1_3_harmonic_interpolation_has_no_p_one_collapse_cliff_at_1500_dp_s() {
    for rtl in [false, true] {
        // (a) c_post_cont transition @ 1,500 dp/s crossing p == 1.0 after a 70 ms pause.
        let mut g_base = gesture_at(rtl, 500.0);
        for i in 1..=20u64 {
            g_base.pointer_move(1, edge_x(rtl, 0.2 * (i as f32)), 100., 1_000 * i);
        }
        g_base.pointer_move(1, edge_x(rtl, 4.2), 100., 90_000);
        for &k_pre in &[4u64, 5] {
            let mut g_cpc = g_base;
            for k in 1..=k_pre {
                g_cpc.pointer_move(1, edge_x(rtl, 4.2 + 1.5 * (k as f32)), 100., 90_000 + 1_000 * k);
            }
            let (mx1, mx2) = sweep_d1_d2(
                |dt_last| {
                    let mut g = g_cpc;
                    g.pointer_move(
                        1,
                        edge_x(rtl, 4.2 + 1.5 * (k_pre as f32) + 0.05),
                        100.,
                        90_000 + 1_000 * k_pre + dt_last,
                    );
                    g.velocity_dp_s()
                },
                100,
                2_500,
            );
            assert!(
                mx1 <= 2.5 && mx2 <= 0.05,
                "P1-3 c_post_cont k={k_pre} @1500 (rtl={rtl}): max_1us={mx1}, max_d2={mx2}"
            );
        }

        // (b) c_long transition @ 1,500 dp/s crossing run_i == 16 ms after an 80 ms pause.
        let mut g_cl = gesture_at(rtl, 500.0);
        g_cl.pointer_move(1, edge_x(rtl, 2.0), 100., 8_000);
        g_cl.pointer_move(1, edge_x(rtl, 2.5), 100., 88_000);
        for k in 1..=15u64 {
            g_cl.pointer_move(1, edge_x(rtl, 2.5 + 1.5 * (k as f32)), 100., 88_000 + 1_000 * k);
        }
        let (mx1_cl, mx2_cl) = sweep_d1_d2(
            |dt_last| {
                let mut g = g_cl;
                g.pointer_move(1, edge_x(rtl, 25.05), 100., 103_000 + dt_last);
                g.velocity_dp_s()
            },
            500,
            1_800,
        );
        assert!(
            mx1_cl <= 2.5 && mx2_cl <= 0.05,
            "P1-3 c_long @1500 (rtl={rtl}): max_1us={mx1_cl}, max_d2={mx2_cl}"
        );

        // (c) Aging prior_cont transition @ 1,500 dp/s (20 ms @ 200 + pause P in 78..96 ms + 7x1 ms).
        let mut pre_ag = gesture_at(rtl, 500.0);
        for i in 1..=20u64 {
            pre_ag.pointer_move(1, edge_x(rtl, 0.2 * (i as f32)), 100., 1_000 * i);
        }
        let eval_ag = |pause: u64| -> f32 {
            let mut g = pre_ag;
            let t0 = 20_000 + pause;
            g.pointer_move(1, edge_x(rtl, 4.2), 100., t0);
            for k in 1..=6u64 {
                g.pointer_move(1, edge_x(rtl, 4.2 + 1.5 * (k as f32)), 100., t0 + 1_000 * k);
            }
            g.pointer_move(1, edge_x(rtl, 13.25), 100., t0 + 7_000);
            g.velocity_dp_s()
        };
        // Coarse scan across 78..96 ms to locate peak slope, then 1-us fine window around it.
        let mut peak_p = 80_000u64;
        let mut best_c = 0.0f32;
        let mut prev_c = eval_ag(78_000);
        for p in (78_020..=96_000u64).step_by(20) {
            let cur = eval_ag(p);
            let s = (cur - prev_c).abs() / 20.0;
            if s > best_c { best_c = s; peak_p = p; }
            prev_c = cur;
        }
        let (mx1_ag, mx2_ag) = sweep_d1_d2(eval_ag, peak_p.saturating_sub(250).max(78_000), (peak_p + 250).min(96_000));
        assert!(
            best_c <= 2.5 && mx1_ag <= 2.5 && mx2_ag <= 0.05,
            "P1-3 aging prior_cont @1500 (rtl={rtl}): coarse={best_c}, max_1us={mx1_ag}, max_d2={mx2_ag} near pause={peak_p}"
        );
    }
}

#[test]
fn p1_4_single_cluster_is_invariant_to_subsample_splitting_and_count_3_d0() {
    for rtl in [false, true] {
        // Equal-step splitting across count = 1, 2, 3, 4, 8 (gap = 0 and gap = 30 us) on a 120 Hz
        // 1-frame 800 dp/s held-lift flick (6.67 dp in 8_333 us, held lift at 16_667 us).
        for &gap in &[0u64, 30] {
            let (mut min_mv, mut max_mv) = (f32::INFINITY, 0.0f32);
            let (mut min_lv, mut max_lv) = (f32::INFINITY, 0.0f32);
            for &count in &[1usize, 2, 3, 4, 8] {
                let moves: Vec<(f32, u64)> = (1..=count)
                    .map(|i| (6.67 * (i as f32) / (count as f32), 8_333 + ((i - 1) as u64) * gap))
                    .collect();
                let (mv, lv) = release_speed(rtl, &moves, (6.67, 16_667));
                assert!(
                    mv >= 790.0 && lv >= 790.0,
                    "P1-4 count={count} gap={gap} (rtl={rtl}): mv={mv}, lv={lv}"
                );
                min_mv = min_mv.min(mv);
                max_mv = max_mv.max(mv);
                min_lv = min_lv.min(lv);
                max_lv = max_lv.max(lv);
            }
            assert!(
                max_mv - min_mv <= 5.0 && max_lv - min_lv <= 5.0,
                "P1-4 count=1..8 spread gap={gap} (rtl={rtl}): mv=[{min_mv},{max_mv}], lv=[{min_lv},{max_lv}]"
            );
        }

        // count = 3 d0 valley sweep (`797.6 -> 265.9 -> 797.6` before fix).
        let (mut min_v, mut max_v) = (f32::INFINITY, 0.0f32);
        for &d0 in &[0.002f32, 0.05, 0.20, 0.80, 2.22, 3.33, 5.0, 6.50] {
            let mid = 0.5 * (d0 + 6.67);
            let moves = [(d0, 8_333), (mid, 8_363), (6.67, 8_393)];
            let (mv, lv) = release_speed(rtl, &moves, (6.67, 16_667));
            assert!(mv >= 790.0 && lv >= 790.0, "P1-4 count=3 d0={d0} (rtl={rtl}): mv={mv}, lv={lv}");
            min_v = min_v.min(mv).min(lv);
            max_v = max_v.max(mv).max(lv);
        }
        assert!(max_v - min_v <= 5.0, "P1-4 count=3 d0 spread (rtl={rtl}): [{min_v},{max_v}]");

        // Adding a 0.8 dp 3rd sub-sample must not drop velocity by -397 dp/s.
        let (mv2, lv2) = release_speed(rtl, &[(3.335, 8_333), (6.67, 8_363)], (6.67, 16_667));
        let (mv3, lv3) = release_speed(rtl, &[(2.935, 8_333), (5.87, 8_363), (6.67, 8_393)], (6.67, 16_667));
        assert!(
            (mv3 - mv2).abs() <= 5.0 && (lv3 - lv2).abs() <= 5.0,
            "P1-4 2->3 subsample drop (rtl={rtl}): ({mv2},{lv2}) vs ({mv3},{lv3})"
        );
    }
}

#[test]
fn p2_1_dropped_packet_guard_covers_600_to_4000hz_across_m_2_3_4_and_lift_delays() {
    let lift_delays = [0u64, 1_000, 16_667, 50_000, 100_000, 150_000];
    let patterns: &[(&[usize], &str)] = &[
        (&[2, 2], "m=2 2+2"),
        (&[2, 3], "m=2 2+3"),
        (&[2, 1, 2], "m=3 2+1+2"),
        (&[2, 2, 2], "m=3 2+2+2"),
        (&[2, 1, 1, 2], "m=4 2+1+1+2"),
    ];
    for rtl in [false, true] {
        for &hz in &[600u64, 800, 1_000, 1_500, 2_000, 2_500, 3_000, 4_000] {
            let dt = (1_000_000.0 / (hz as f64)).round() as u64;
            let drop_steps = (2_100u64.div_ceil(dt)).max(2);
            for &(counts, pname) in patterns {
                let mut moves = Vec::new();
                let mut k = 1u64;
                for (bi, &c) in counts.iter().enumerate() {
                    if bi > 0 { k += drop_steps; }
                    for _ in 0..c {
                        let t = k * dt;
                        moves.push(((400.0 * (t as f64) * 1e-6) as f32, t));
                        k += 1;
                    }
                }
                let &(lp, lt) = moves.last().expect("non-empty");
                for &ld in &lift_delays {
                    let (mv, lv) = release_speed(rtl, &moves, (lp, lt + ld));
                    assert!(
                        mv < 450.0 && lv < 450.0,
                        "P2-1 {hz}Hz {pname} ld={ld} (rtl={rtl}): m={mv} l={lv}"
                    );
                }
            }
        }
    }
}

#[test]
fn p2_2_continuous_360_to_400hz_post_pause_flicks_commit_and_240_250hz_stay_exact() {
    for rtl in [false, true] {
        for &(hz, spd, min_v) in &[
            (360u64, 700.0f64, 550.0f32),
            (400, 700.0, 580.0),
            (400, 800.0, 650.0),
            (500, 700.0, 620.0),
            (1_000, 700.0, 650.0),
        ] {
            let dt = (1_000_000.0 / (hz as f64)).round() as u64;
            let mut moves = Vec::new();
            let (mut t, mut p) = (0u64, 0.0f64);
            while t + dt <= 20_000 {
                t += dt;
                p += 200.0 * (dt as f64) * 1e-6;
                moves.push((p as f32, t));
            }
            let t0 = t + 40_000;
            p += 0.2;
            moves.push((p as f32, t0));
            t = t0;
            while t + dt <= t0 + 7_000 {
                t += dt;
                p += spd * (dt as f64) * 1e-6;
                moves.push((p as f32, t));
            }
            let (mv, lv) = release_speed(rtl, &moves, (p as f32, t + dt));
            assert!(
                mv >= min_v && lv >= min_v,
                "P2-2 {hz}Hz @{spd} post-pause (rtl={rtl}): m={mv} l={lv} (min={min_v})"
            );
        }

        // Burst-free 240 / 250 Hz (dt = 4_167 / 4_000 us) after an 85 ms gap must match exact
        // Gaussian decay (`exp(-a^2)`), never softened by burst tempering (`sub_env == 0`).
        for &dt in &[4_000u64, 4_167] {
            let mut moves = vec![(0.5f32, dt), (1.0, 2 * dt)];
            let t0 = 2 * dt + 85_000;
            let mut p = 1.0f64;
            for k in 0..=4u64 {
                p += 800.0 * (dt as f64) * 1e-6;
                moves.push((p as f32, t0 + k * dt));
            }
            let mv = move_speed(rtl, &moves);
            assert!(
                (mv - 800.0).abs() <= 20.0,
                "P2-2 burst-free dt={dt}us exact Gaussian (rtl={rtl}): got {mv}"
            );
        }
    }
}

#[test]
fn p2_3_c2_smoothness_on_pf6_100ms_pause_and_high_dp_last_n254_to_512() {
    for rtl in [false, true] {
        // (a) pf=6, pause in 99_500..=100_000, sweeping gap=3_150..=3_250: max_d2 <= 0.05.
        let dp6 = (400.0 * 16_667e-6 / 6.0) as f32;
        for &pause in &[99_500u64, 99_800, 100_000] {
            let (mx1, mx2) = sweep_d1_d2(
                |gap| {
                    let mut m = Vec::with_capacity(12);
                    for j in 0..6u64 { m.push((dp6 * (j + 1) as f32, 16_667 + j * gap)); }
                    for j in 0..6u64 { m.push((dp6 * (j + 7) as f32, 16_667 + pause + j * gap)); }
                    move_speed(rtl, &m)
                },
                3_150,
                3_250,
            );
            assert!(
                mx1 <= 2.5 && mx2 <= 0.05,
                "P2-3 pf=6 pause={pause} (rtl={rtl}): max_1us={mx1}, max_d2={mx2}"
            );
        }

        // (b) n = 254, 260, 512 with dp_last = 0.05, 2.0, 10.0 across dl = 1_800..=4_000.
        for &(n_prev, knee) in &[(254usize, 200usize), (260, 205), (512, 450)] {
            let mut g_pre = gesture_at(rtl, 500.0);
            let (mut lp, mut lt) = (0.0f64, 0u64);
            for i in 1..=n_prev {
                lp = 0.02 * (i as f64) + 0.08 * (i.saturating_sub(knee) as f64);
                lt = 15 * (i as u64);
                g_pre.pointer_move(1, edge_x(rtl, lp as f32), 100., lt);
            }
            for &dp_last in &[0.05f64, 2.0, 10.0] {
                let (mx1, mx2) = sweep_d1_d2(
                    |dl| {
                        let mut g = g_pre;
                        g.pointer_move(1, edge_x(rtl, (lp + dp_last) as f32), 100., lt + dl);
                        g.velocity_dp_s()
                    },
                    1_800,
                    4_000,
                );
                assert!(
                    mx1 <= 2.5 && mx2 <= 0.05,
                    "P2-3 n_prev={n_prev} dp_last={dp_last} (rtl={rtl}): max_1us={mx1}, max_d2={mx2}"
                );
            }
        }
    }
}

#[test]
fn pass22_invariance_non_negativity_and_zero_heap_allocations() {
    type TraceCase<'a> = (&'a [(f32, u64)], (f32, u64));
    let traces: &[TraceCase<'_>] = &[
        (&[(1.667, 8_333), (3.333, 8_833)], (10.0, 16_667)),
        (&[(2.223, 8_333), (4.447, 8_363), (6.67, 8_393)], (6.67, 16_667)),
        (&[(0.2, 500), (0.4, 1_000), (1.4, 3_500), (1.6, 4_000)], (1.6, 5_000)),
    ];
    for &(moves, lift) in traces {
        let (bm, bl) = release_speed(false, moves, lift);
        assert!(bm >= 0.0 && bl >= 0.0 && bm.is_finite() && bl.is_finite());
        let (rm, rl) = release_speed(true, moves, lift);
        assert!((bm - rm).abs() <= 0.25 && (bl - rl).abs() <= 0.25);
        for &k in &[0.25f32, 0.7, 1.5, 3.0] {
            let scaled: Vec<(f32, u64)> = moves.iter().map(|&(p, u)| (p * k, u)).collect();
            let (sm, sl) = release_speed(false, &scaled, (lift.0 * k, lift.1));
            let tol = 0.25 * k.max(1.0);
            assert!(
                (sm - k * bm).abs() <= tol && (sl - k * bl).abs() <= tol,
                "scale k={k}: ({sm},{sl}) vs ({},{})", k * bm, k * bl
            );
        }
    }

    let mut g = gesture_at(false, 500.0);
    let (_, allocs) = nativeview_test_support::count_allocs(|| {
        for i in 1..=20u64 {
            std::hint::black_box(g.pointer_move(1, edge_x(false, 0.2 * (i as f32)), 100., 1_000 * i));
        }
        std::hint::black_box(g.pointer_move(1, edge_x(false, 4.2), 100., 60_000));
        for k in 1..=6u64 {
            std::hint::black_box(g.pointer_move(1, edge_x(false, 4.2 + 1.5 * (k as f32)), 100., 60_000 + 1_000 * k));
        }
        std::hint::black_box(g.pointer_up(1, edge_x(false, 13.2), 100., 67_000))
    });
    assert_eq!(allocs, 0, "Pass 22 velocity paths must remain 0-alloc, saw {allocs}");
}
