//! Pass 17 regressions: harmonic tail C^inf base-weight continuity (`age = 5_999 -> 6_000`,
//! `dt = 3_999 -> 4_000`), smooth `origin_w` sub-slice confidence fallback, `lift()` `cl.len == 1 -> 2`
//! inter-cluster gating, zero-duration `lift()` tapering, `>= 2,000 Hz` hiccup + `RAW_CAP = 256`
//! capacity-eviction tapering, `pref_s0` fractional-beat rejection (`70/100 Hz @ 400`),
//! `MAX_BUCKETS = 68` headroom inside `EVICT_US`, 1-frame `120 Hz` burst `hold_cap`,
//! exact algebraic invariance, and zero heap allocations.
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

fn move_speed(rtl: bool, moves: &[(f32, u64)]) -> f32 {
    let mut g = gesture_at(rtl, 500.0);
    for &(p, us) in moves {
        g.pointer_move(1, edge_x(rtl, p), 100., us);
    }
    g.velocity_dp_s()
}

#[test]
fn harmonic_tail_sub_point_age_and_dt_transitions_are_continuous() {
    for rtl in [false, true] {
        // P1-1 Repro 1: post-pause multi-sub-point trace crossing `age = 5_999 -> 6_000` & `4_000`.
        let post_pause = |t_end: u64| -> Vec<(f32, u64)> {
            vec![
                (1.62, 15_548), (5.70, 16_052), (10.77, 26_356), (15.10, 26_860),
                (19.83, 37_105), (23.55, 45_749), (27.78, 46_253),
                (33.91, 97_870), (43.99, 99_870), (50.00, t_end - 1_000), (58.97, t_end),
            ]
        };
        let mut prev2 = move_speed(rtl, &post_pause(101_800));
        let mut prev = move_speed(rtl, &post_pause(101_801));
        let mut max_j1 = (prev - prev2).abs();
        let mut max_d2 = 0.0f32;
        for t_end in 101_802..=104_200 {
            let cur = move_speed(rtl, &post_pause(t_end));
            max_j1 = max_j1.max((cur - prev).abs());
            max_d2 = max_d2.max((cur - 2.0 * prev + prev2).abs());
            prev2 = prev;
            prev = cur;
        }
        assert!(
            max_j1 <= 2.0 && max_d2 <= 0.2,
            "P1-1 post-pause age sweep (rtl={rtl}): max_1us={max_j1}, max_d2={max_d2}"
        );

        // P1-1 Repro 2: 4-move trace with sub-point crossing `age = 5_999 -> 6_000`.
        let age_trace = |a: u64| [(2.0, 16_000), (4.0, 19_500), (12.0, 19_500 + a)];
        let v_a0 = move_speed(rtl, &age_trace(5_999));
        let v_a1 = move_speed(rtl, &age_trace(6_000));
        assert!((v_a1 - v_a0).abs() <= 2.0, "P1-1 age 5999->6000 (rtl={rtl}): {v_a0} -> {v_a1}");

        // P1-1 Repro 2b: 4-move trace with TWO sub-points where the older crosses `age = 5_999 -> 6_000`.
        let two_sub = |a: u64| [(2.0, 16_000), (3.0, 17_500), (6.0, 17_500 + a - 1_000), (12.0, 17_500 + a)];
        let mut max_j2 = 0.0f32;
        let mut p2 = move_speed(rtl, &two_sub(3_950));
        for a in 3_951..=6_050 {
            let c2 = move_speed(rtl, &two_sub(a));
            max_j2 = max_j2.max((c2 - p2).abs());
            p2 = c2;
        }
        assert!(max_j2 <= 2.0, "P1-1 two-sub age sweep (rtl={rtl}): max_1us={max_j2}");

        // P1-1 Repro 3: 4-move trace with sub-point crossing `dt = 3_999 -> 4_000`.
        let dt_trace = |d: u64| [(2.0, 16_000), (4.0, 16_000 + d), (12.0, 16_000 + d + 1_000)];
        let v_d0 = move_speed(rtl, &dt_trace(3_999));
        let v_d1 = move_speed(rtl, &dt_trace(4_000));
        assert!((v_d1 - v_d0).abs() <= 2.0, "P1-1 dt 3999->4000 (rtl={rtl}): {v_d0} -> {v_d1}");

        // Adversarial post-pause trace where `dt_8 = 3_000` crosses `age_8 = 3_999 -> 4_001`.
        let adv = |a: u64| [(2.0, 46_000), (3.0, 97_000), (6.0, 100_000), (14.0, 100_000 + a)];
        let mut max_adv = 0.0f32;
        let mut pa = move_speed(rtl, &adv(990));
        for a in 991..=3_100 {
            let ca = move_speed(rtl, &adv(a));
            max_adv = max_adv.max((ca - pa).abs());
            pa = ca;
        }
        assert!(max_adv <= 2.0, "P1-1 post-pause age=4000 sweep (rtl={rtl}): max_1us={max_adv}");
    }
}

#[test]
fn origin_start_stamped_fallback_to_sub_slice_is_continuous() {
    for rtl in [false, true] {
        // P1-2 Repro A: `work1 = [2@0, 3@t1, 3@36k, 1@52k]` (`work1[0].count() = 2 < max_sub = 3`)
        // crossing the LP boundary where `fit_causal_period(work1)` flips `Some -> None`.
        let trace_a = |t1: u64| [
            (4.0, 0),
            (8.0, t1), (12.0, t1), (16.0, t1),
            (20.0, 36_000), (24.0, 36_000), (28.0, 36_000),
            (32.0, 52_000),
        ];
        let mut max_a = 0.0f32;
        let mut pa = move_speed(rtl, &trace_a(17_000));
        for t1 in 17_001..=22_000 {
            let ca = move_speed(rtl, &trace_a(t1));
            max_a = max_a.max((ca - pa).abs());
            pa = ca;
        }
        assert!(max_a <= 2.0, "P1-2 Repro A 2+3+3+1 t1 sweep (rtl={rtl}): max_1us={max_a}");

        // P1-2 Repro B: `work1 = [2@0, 2@16_667, 3@t2, 1@50_000]` (`work1[0].count() = 2 < max_sub = 3`)
        // crossing the LP boundary around `t2 = 34_687 -> 34_688`.
        let trace_b = |t2: u64| [
            (3.0, 0),
            (6.0, 16_667), (9.0, 16_667),
            (12.0, t2), (15.0, t2), (18.0, t2),
            (21.0, 50_000),
        ];
        let mut max_b = 0.0f32;
        let mut pb = move_speed(rtl, &trace_b(32_500));
        for t2 in 32_501..=37_500 {
            let cb = move_speed(rtl, &trace_b(t2));
            max_b = max_b.max((cb - pb).abs());
            pb = cb;
        }
        assert!(max_b <= 2.0, "P1-2 Repro B 2+2+3+1 t2 sweep (rtl={rtl}): max_1us={max_b}");
    }
}

#[test]
fn lift_cluster_count_one_to_two_transition_is_continuous() {
    for rtl in [false, true] {
        // P1-3 Repro A: 2 moves separating across `dt = 1_799 -> 1_800` (`cl.len == 1 -> 2`).
        let (_, l0a) = release_speed(rtl, &[(6.0, 0), (12.0, 1_799)], (18.0, 2_799));
        let (_, l1a) = release_speed(rtl, &[(6.0, 0), (12.0, 1_800)], (18.0, 2_800));
        assert!((l1a - l0a).abs() <= 2.0, "P1-3 Repro A 1799->1800 (rtl={rtl}): {l0a} -> {l1a}");

        // P1-3 Repro B: 2+2 start-stamped moves separating across `dt = 1_799 -> 1_800`.
        let (_, l0b) = release_speed(rtl, &[(3.0, 0), (6.0, 0), (12.0, 1_799), (18.0, 1_829)], (24.0, 2_829));
        let (_, l1b) = release_speed(rtl, &[(3.0, 0), (6.0, 0), (12.0, 1_800), (18.0, 1_830)], (24.0, 2_830));
        assert!((l1b - l0b).abs() <= 2.0, "P1-3 Repro B 1799->1800 (rtl={rtl}): {l0b} -> {l1b}");

        // Repro C: `lift` arrives immediately at `tail.us` (`dt_lift = 0`) across `dt = 1_799 -> 1_800`.
        let (_, l0c) = release_speed(rtl, &[(6.0, 0), (12.0, 1_799)], (20.0, 1_799));
        let (_, l1c) = release_speed(rtl, &[(6.0, 0), (12.0, 1_800)], (20.0, 1_800));
        assert!((l1c - l0c).abs() <= 2.0, "P1-3 Repro C 1799->1800 (rtl={rtl}): {l0c} -> {l1c}");
    }
}

#[test]
fn zero_duration_lift_returns_zero_and_ramps_smoothly() {
    let cases: &[&[(f32, u64)]] = &[
        &[(10.0, 0)],
        &[(0.01, 0)],
        &[(5.0, 0), (10.0, 0)],
    ];
    for rtl in [false, true] {
        for &moves in cases {
            let (mv, lv) = release_speed(rtl, moves, (20.0, 0));
            assert_eq!(mv, 0.0, "P1-4 zero-duration move speed (rtl={rtl}): {mv}");
            assert_eq!(lv, 0.0, "P1-4 zero-duration lift speed (rtl={rtl}): {lv}");
        }
        // Smooth ramp over `0..500 us` without a cliff at `0 -> 1` or `499 -> 500`.
        let mut prev = 0.0f32;
        for t in (1..=550).step_by(5) {
            let (_, lv) = release_speed(rtl, &[(5.0, 0), (10.0, 0)], (20.0, t));
            assert!(
                (lv - prev).abs() <= 60.0,
                "P1-4 zero-duration ramp jump at t={t} (rtl={rtl}): {prev} -> {lv}"
            );
            prev = lv;
        }
    }
}

#[test]
fn high_rate_streams_with_hiccups_and_capacity_saturation_stay_accurate_and_smooth() {
    for rtl in [false, true] {
        // P1-5 Repro 1: 101-sample `2,000 Hz` deceleration (`1000 -> 100 dp/s`) with a `1 ms` hiccup.
        let mut decel_2k = Vec::with_capacity(101);
        let (mut p, mut t) = (0.0f64, 0u64);
        for i in 1..=101 {
            let dt = if i == 80 { 1_000 } else { 500 };
            let v = if t < 30_000 { 1_000.0 } else { 100.0 };
            t += dt;
            p += v * (dt as f64) * 1e-6;
            decel_2k.push((p as f32, t));
        }
        let (mv_d, lv_d) = release_speed(rtl, &decel_2k, (p as f32, t + 500));
        assert!(
            (40.0..=300.0).contains(&mv_d) && lv_d < 350.0,
            "P1-5 2000Hz decel + 1ms hiccup (rtl={rtl}): move={mv_d}, lift={lv_d}"
        );

        // P1-5 Repro 2: `> 128`-sample (`150`-sample) `2,000 Hz` steady drag with a `1 ms` hiccup.
        for &(speed, expect_commit) in &[(300.0f64, false), (700.0f64, true)] {
            let mut m = Vec::with_capacity(150);
            let (mut sp, mut st) = (0.0f64, 0u64);
            for i in 1..=150 {
                let dt = if i == 135 { 1_000 } else { 500 };
                st += dt;
                sp += speed * (dt as f64) * 1e-6;
                m.push((sp as f32, st));
            }
            let (mv, lv) = release_speed(rtl, &m, (sp as f32, st + 500));
            assert!(
                (mv as f64 - speed).abs() <= 40.0 && (lv >= 500.0) == expect_commit,
                "P1-5 150-sample 2000Hz @{speed} + hiccup (rtl={rtl}): move={mv}, lift={lv}"
            );
        }

        // P1-5 Repro 3: `2,000 Hz` `@ 600 dp/s` after `30 ms` dwell across sample `#127 -> #128`.
        let mut g = gesture_at(rtl, 500.0);
        let (mut dp, mut dt) = (0.0f64, 30_000u64);
        let mut v_127 = 0.0f32;
        let mut v_128 = 0.0f32;
        for i in 1..=135 {
            if i > 1 { dt += 500; }
            dp += 600.0 * 500.0 * 1e-6;
            g.pointer_move(1, edge_x(rtl, dp as f32), 100., dt);
            if i == 127 { v_127 = g.velocity_dp_s(); }
            if i == 128 { v_128 = g.velocity_dp_s(); }
        }
        assert!(
            (v_128 - v_127).abs() <= 5.0 && v_127 >= 550.0 && v_128 >= 550.0,
            "P1-5 2000Hz dwell #127->#128 (rtl={rtl}): {v_127} -> {v_128}"
        );

        // P1-5 Repro 4: `4,000 Hz` (`dt = 250 us`) crossing `RAW_CAP = 256` (`#250..#270`) stays smooth & accurate.
        for &(speed, expect_commit) in &[(300.0f64, false), (700.0f64, true)] {
            let mut g4 = gesture_at(rtl, 500.0);
            let (mut p4, mut t4) = (0.0f64, 30_000u64);
            let mut prev_v = 0.0f32;
            let mut max_step = 0.0f32;
            for i in 1..=275 {
                if i > 1 { t4 += 250; }
                p4 += speed * 250.0 * 1e-6;
                g4.pointer_move(1, edge_x(rtl, p4 as f32), 100., t4);
                let cur_v = g4.velocity_dp_s();
                if i >= 245 {
                    max_step = max_step.max((cur_v - prev_v).abs());
                }
                prev_v = cur_v;
            }
            let ok = g4.pointer_up(1, edge_x(rtl, p4 as f32), 100., t4 + 250) == EdgeSwipeOutcome::Committed;
            assert!(
                max_step <= 5.0 && (prev_v as f64 - speed).abs() <= 50.0 && ok == expect_commit,
                "P1-5 4000Hz >256 @{speed} (rtl={rtl}): max_step={max_step}, end={prev_v}, commit={ok}"
            );
        }
    }
}

#[test]
fn pref_s0_rejects_slow_fractional_beats_and_commits_fast_flicks() {
    let mut false_commits = 0usize;
    let mut total = 0usize;
    for &hz in &[70u64, 100u64] {
        let step = 1_000_000.0 / (hz as f64);
        for &tick in &[15_625u64, 16_000, 16_667] {
            for phase in 0..16u64 {
                let off = (phase as f64) * (tick as f64) / 16.0;
                for &dur in &[45_000u64, 55_000, 65_000, 80_000, 95_000, 110_000] {
                    let count = ((dur as f64) / step) as u64;
                    let mut moves = Vec::with_capacity(count as usize);
                    let mut distinct = 0usize;
                    let mut prev_t = u64::MAX;
                    for i in 1..=count {
                        let t = (i as f64) * step;
                        let stamp = (((t + off) / (tick as f64)).floor() as u64 + 1) * tick;
                        if stamp != prev_t { distinct += 1; prev_t = stamp; }
                        let pos = (400.0 * t * 1e-6) as f32;
                        moves.push((pos, stamp));
                    }
                    let Some(&(last_p, last_t)) = moves.last() else { continue; };
                    if distinct < 3 { continue; }
                    for rtl in [false, true] {
                        total += 1;
                        let mut g = gesture_at(rtl, 500.0);
                        for &(p, us) in &moves {
                            g.pointer_move(1, edge_x(rtl, p), 100., us);
                        }
                        if g.pointer_up(1, edge_x(rtl, last_p), 100., last_t + 1_000) == EdgeSwipeOutcome::Committed {
                            false_commits += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(total > 0 && false_commits == 0, "P1-6 70/100Hz @400 false_commits={false_commits}/{total}");

    // Explicit canonical `2+2+1 @ 400`, `2+1+1 @ 400`, `1+1+2+1+1 @ 400` cancel; `3+3+2 @ 540` & `4+4+1 @ 600` commit.
    for rtl in [false, true] {
        let (_, v_221) = release_speed(
            rtl,
            &[(4.0, 15_625), (8.0, 15_625), (12.0, 31_250), (16.0, 31_250), (20.0, 46_875)],
            (20.0, 47_875),
        );
        let (_, v_211) = release_speed(
            rtl,
            &[(5.71, 16_667), (11.43, 16_667), (17.14, 33_333), (22.86, 50_000)],
            (22.86, 51_000),
        );
        let (_, v_11211) = release_speed(
            rtl,
            &[(5.71, 16_667), (11.43, 33_333), (17.14, 50_000), (22.86, 50_000), (28.57, 66_667), (34.29, 83_333)],
            (34.29, 84_333),
        );
        assert!(v_221 < 500.0 && v_211 < 500.0 && v_11211 < 500.0,
            "P1-6 slow cancels (rtl={rtl}): 2+2+1={v_221}, 2+1+1={v_211}, 1+1+2+1+1={v_11211}");

        let dp600 = (600.0 / 240.0) as f32;
        let m_441: Vec<(f32, u64)> = [
            (1, 16_667), (2, 16_667), (3, 16_667), (4, 16_667),
            (5, 33_333), (6, 33_333), (7, 33_333), (8, 33_333),
            (9, 50_000),
        ].into_iter().map(|(i, t)| (dp600 * i as f32, t)).collect();
        let (_, v_441) = release_speed(rtl, &m_441, (dp600 * 9.0, 51_000));
        assert!(v_441 >= 500.0, "P1-6 4+4+1 @600 commits (rtl={rtl}): {v_441}");
    }
}

#[test]
fn sixty_five_plus_buckets_inside_eviction_window_do_not_overflow() {
    for rtl in [false, true] {
        for &(speed, expect_commit) in &[(350.0f64, false), (700.0f64, true)] {
            // 65 clusters spaced `1_800 us` apart (`115_200 us` <= `EVICT_US = 116_000`),
            // preceded by a tight pair so `has_burst` is true and clustering is exercised.
            let mut moves = Vec::with_capacity(67);
            moves.push(((speed * 900.0 * 1e-6) as f32, 900));
            for i in 1..=65u64 {
                let t = i * 1_800;
                moves.push(((speed * (t as f64) * 1e-6) as f32, t));
            }
            let &(last_p, last_t) = moves.last().expect("non-empty");
            let (mv, lv) = release_speed(rtl, &moves, (last_p, last_t + 1_000));
            assert!(
                (mv as f64 - speed).abs() <= 40.0 && (lv >= 500.0) == expect_commit,
                "P2-1 65+ buckets @{speed} (rtl={rtl}): move={mv}, lift={lv}"
            );
        }
    }
}

#[test]
fn single_frame_120hz_burst_flicks_commit_continuously() {
    for rtl in [false, true] {
        for &speed in &[600.0f32, 650.0f32] {
            for &gap in &[0u64, 30, 400] {
                let p1 = speed / 240.0;
                let p2 = speed / 120.0;
                let p3 = speed / 80.0;
                let (_, lv_cont) = release_speed(rtl, &[(p1, 8_333), (p2, 8_333 + gap)], (p3, 12_500));
                assert!(
                    lv_cont >= 500.0,
                    "P2-2 120Hz 1-frame burst @{speed} gap={gap} (rtl={rtl}): {lv_cont}"
                );
            }
        }

        // Continuity across `b0.first_us = 7_500..8_400` (including `7_999 -> 8_000`) while
        // preserving the `robustness.rs` held 60 Hz slow-lift cancellation (`< 450 dp/s`).
        let (_, lv_held) = release_speed(rtl, &[(6.47, 16_167), (6.67, 16_667)], (13.33, 16_668));
        assert!(lv_held < 450.0, "P2-2 held 60Hz slow lift stays cancelled (rtl={rtl}): {lv_held}");

        let mut prev = release_speed(rtl, &[(2.5, 7_500), (5.0, 7_530)], (7.5, 11_700)).1;
        let mut max_j = 0.0f32;
        for t1 in 7_501..=8_400 {
            let cur = release_speed(rtl, &[(2.5, t1), (5.0, t1 + 30)], (7.5, t1 + 4_200)).1;
            max_j = max_j.max((cur - prev).abs());
            prev = cur;
        }
        assert!(max_j <= 2.0, "P2-2 hold_cap t1 sweep (rtl={rtl}): max_1us={max_j}");
    }
}

#[test]
fn pass17_invariance_monotonicity_and_zero_alloc() {
    let mut decel_2k = Vec::with_capacity(101);
    let (mut p, mut t) = (0.0f64, 0u64);
    for i in 1..=101 {
        let dt = if i == 80 { 1_000 } else { 500 };
        let v = if t < 30_000 { 1_000.0 } else { 100.0 };
        t += dt;
        p += v * (dt as f64) * 1e-6;
        decel_2k.push((p as f32, t));
    }

    type Trace<'a> = (&'a [(f32, u64)], (f32, u64));
    let burst_120 = [(2.5f32, 8_333u64), (5.0, 8_363)];
    let sub_age = [(2.0f32, 16_000u64), (4.0, 19_500), (12.0, 25_500)];
    let regimes: &[Trace<'_>] = &[
        (&decel_2k, (p as f32, t + 500)),
        (&burst_120, (7.5, 12_500)),
        (&sub_age, (12.0, 26_500)),
    ];
    for &(moves, lift) in regimes {
        let (bm, bl) = release_speed(false, moves, lift);
        assert!(bm >= 0.0 && bl >= 0.0);
        for &k in &[0.25f32, 0.5, 2.0, 4.0] {
            let scaled: Vec<(f32, u64)> = moves.iter().map(|&(pos, u)| (pos * k, u)).collect();
            let (sm, sl) = release_speed(false, &scaled, (lift.0 * k, lift.1));
            let eps = 0.1 * k.max(1.0);
            assert!((sm - k * bm).abs() <= eps, "scale k={k}: {sm} vs {}", k * bm);
            assert!((sl - k * bl).abs() <= eps, "scale k={k}: {sl} vs {}", k * bl);
            let (rm, rl) = release_speed(true, &scaled, (lift.0 * k, lift.1));
            assert!((rm - sm).abs() <= eps && (rl - sl).abs() <= eps, "RTL k={k}");
        }
    }

    // Zero heap allocations across 275-sample `4,000 Hz` capacity saturation & 66-bucket clustering.
    let (_, allocs) = nativeview_test_support::count_allocs(|| {
        let mut g = gesture_at(false, 500.0);
        for i in 1..=275u64 {
            std::hint::black_box(g.pointer_move(1, edge_x(false, (i as f32) * 0.175), 100., 30_000 + i * 250));
        }
        std::hint::black_box(g.pointer_up(1, edge_x(false, 275.0 * 0.175), 100., 30_000 + 276 * 250))
    });
    assert_eq!(allocs, 0);
}

#[test]
#[ignore = "manual latency microbenchmark for Pass 17 P0-1"]
fn bench_per_sample_latency() {
    use std::time::Instant;

    let run = |name: &str, samples: &[(f32, u64)], iters: usize| {
        let t0 = Instant::now();
        let mut sink = 0.0f32;
        for _ in 0..iters {
            let mut g = gesture_at(false, 500.0);
            for &(p, us) in samples {
                g.pointer_move(1, edge_x(false, p), 100., us);
            }
            sink += g.velocity_dp_s();
        }
        let elapsed_ns = t0.elapsed().as_nanos() as f64;
        let total_samples = (iters * samples.len()) as f64;
        eprintln!(
            "BENCH {name:22}: {:7.1} ns/sample  ({} samples x {} iters, sink={:.1})",
            elapsed_ns / total_samples,
            samples.len(),
            iters,
            std::hint::black_box(sink),
        );
    };

    let s_60: Vec<(f32, u64)> = (1..=30u64).map(|i| ((i as f32) * 6.0, i * 16_667)).collect();
    let mut s_60x4 = Vec::with_capacity(120);
    for f in 1..=30u64 {
        for j in 0..4u64 {
            let idx = (f - 1) * 4 + j + 1;
            s_60x4.push(((idx as f32) * 1.5, f * 16_667 + j * 30));
        }
    }
    let s_1k: Vec<(f32, u64)> = (1..=240u64).map(|i| ((i as f32) * 0.35, i * 1_000)).collect();
    let s_1k_15: Vec<(f32, u64)> = (1..=240u64)
        .map(|i| ((i as f32) * 0.35, ((i * 1_000) / 15_625) * 15_625))
        .collect();
    let s_500x2: Vec<(f32, u64)> = (1..=160u64)
        .map(|i| ((i as f32) * 0.35, (i.div_ceil(2) * 2) * 1_000))
        .collect();

    let iters = if cfg!(debug_assertions) { 50 } else { 2_000 };
    run("60 Hz steady", &s_60, iters * 4);
    run("60 Hz x 4 burst", &s_60x4, iters);
    run("1000 Hz steady", &s_1k, iters);
    run("1000 Hz @ 15.625 ms", &s_1k_15, iters);
    run("500 Hz x 2 (g=2)", &s_500x2, iters);
}
