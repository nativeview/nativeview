//! Pass 20 regressions: burst sub-point base-leak elimination across `65..100 ms`
//! pauses (`P1-1`), smooth `has_large_gap` & decoupled curvature across gaps and
//! sample counts (`P1-2`), `800..1,000 Hz` dropped-packet rejection on `buckets[0]`
//! (`P1-3`), continuous pre-pause vs dwell/asymmetric burst separation (`P2-1`),
//! division-free `lift()` `d0 -> 0+` continuity & monotonic `d1` sweep (`P2-2`),
//! and invariance / zero-allocation verification.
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
fn post_pause_long_span_burst_subpoints_never_overtake_pre_pause_anchor() {
    // P1-1 Repro A: 4-frame `60 Hz` slow bursts (`pf = 4..8, gap = 600..1500, pause = 65..100 ms`)
    // including `span > 4_000 us` must produce 0 false commits (`< 500 dp/s`).
    let mut fc = 0usize;
    let mut worst = 0.0f32;
    let mut first = String::new();
    for &spd in &[200.0f64, 300.0, 400.0] {
        for pf in 4..=8usize {
            for &gap in &[600u64, 1_000, 1_400, 1_500] {
                let dp = spd * 16_667e-6 / (pf as f64);
                for &pause in &[65_000u64, 75_000, 85_000, 95_000, 100_000] {
                    let mut moves = Vec::with_capacity(4 * pf);
                    let mut p = 0.0f64;
                    for f in 1..=3u64 {
                        for j in 0..pf {
                            p += dp;
                            moves.push((p as f32, f * 16_667 + (j as u64) * gap));
                        }
                    }
                    for j in 0..pf {
                        p += dp;
                        moves.push((p as f32, 3 * 16_667 + pause + (j as u64) * gap));
                    }
                    let &(lp, lt) = moves.last().expect("non-empty");
                    let (mv, lv) = release_speed(false, &moves, (lp, lt + 1_000));
                    let v = mv.max(lv);
                    worst = worst.max(v);
                    if v >= 500.0 {
                        fc += 1;
                        if first.is_empty() {
                            first = format!("spd={spd} pf={pf} gap={gap} pause={pause} m={mv} l={lv}");
                        }
                    }
                }
            }
        }
    }
    assert_eq!(fc, 0, "P1-1 4-frame long-span slow burst FCs={fc}, worst={worst} ({first})");

    // P1-1 Repro B & C: 2-frame `400 dp/s pf=5 gap=1000 pause=95_000` sweeping final burst span
    // across `4_050..=4_250` (including `4_178 -> 4_179` and `t_end = 102_568 -> 102_569`).
    for rtl in [false, true] {
        let make_2f = |span: u64| -> Vec<(f32, u64)> {
            let dp = 400.0 * 16_667e-6 / 5.0;
            let mut m = Vec::with_capacity(10);
            for j in 0..5usize {
                m.push((((j + 1) as f64 * dp) as f32, 16_667 + (j as u64) * 1_000));
            }
            for j in 0..5usize {
                m.push((((j + 6) as f64 * dp) as f32, 16_667 + 95_000 + (j as u64) * span / 4));
            }
            m
        };
        let mut prev = move_speed(rtl, &make_2f(4_050));
        let mut max_j = 0.0f32;
        for span in 4_051..=4_250 {
            let cur = move_speed(rtl, &make_2f(span));
            assert!(cur < 450.0, "P1-1 2f span={span} (rtl={rtl}): {cur}");
            max_j = max_j.max((cur - prev).abs());
            prev = cur;
        }
        assert!(max_j <= 2.5, "P1-1 2f span sweep (rtl={rtl}): max_1us={max_j}");

        let make_4f_t = |t_last: u64| -> Vec<(f32, u64)> {
            let dp = 400.0 * 16_667e-6 / 5.0;
            let mut m = Vec::with_capacity(20);
            let mut p = 0.0f64;
            for f in 1..=3u64 {
                for j in 0..5u64 {
                    p += dp;
                    m.push((p as f32, f * 16_667 + j * 1_000));
                }
            }
            let base = 98_500u64;
            for j in 0..4u64 {
                p += dp;
                m.push((p as f32, base + j * 1_000));
            }
            p += dp;
            m.push((p as f32, t_last));
            m
        };
        let mut prev_t = move_speed(rtl, &make_4f_t(102_540));
        let mut max_jt = 0.0f32;
        for t_last in 102_541..=102_620 {
            let cur = move_speed(rtl, &make_4f_t(t_last));
            max_jt = max_jt.max((cur - prev_t).abs());
            prev_t = cur;
        }
        assert!(max_jt <= 2.5, "P1-1 102568->102569 cliff (rtl={rtl}): max_1us={max_jt}");
    }
}

#[test]
fn has_large_gap_onset_and_poly23_are_smooth_across_gaps_and_counts() {
    let check_prefix = |label: &str, prefix: &[(f32, u64)], t_last: u64| {
        let mut base = gesture_at(false, 500.0);
        for &(p, us) in prefix {
            base.pointer_move(1, edge_x(false, p), 100., us);
        }
        let eval_dl = |dl: u64| -> f32 {
            let mut g = base;
            g.pointer_move(1, edge_x(false, 15.0), 100., t_last + dl);
            g.velocity_dp_s()
        };
        let mut peak_dl = 1_000u64;
        let mut max_coarse = 0.0f32;
        let mut prev = eval_dl(1_000);
        for dl in (1_020..=4_600).step_by(20) {
            let cur = eval_dl(dl);
            let s = (cur - prev).abs() / 20.0;
            if s > max_coarse {
                max_coarse = s;
                peak_dl = dl;
            }
            prev = cur;
        }
        let lo = peak_dl.saturating_sub(30).max(1_000);
        let hi = (peak_dl + 30).min(4_600);
        let mut max_1us = 0.0f32;
        let mut prev1 = eval_dl(lo);
        for dl in (lo + 1)..=hi {
            let cur = eval_dl(dl);
            max_1us = max_1us.max((cur - prev1).abs());
            prev1 = cur;
        }
        assert!(
            max_coarse <= 2.5 && max_1us <= 2.5,
            "P1-2 {label}: max_coarse={max_coarse}, max_1us={max_1us} near dl={peak_dl}"
        );
    };

    // P1-2 Repro A: `gap@i` across `i = 3, 8, 9, 14, 15, 25` (`gap = 5_000` & `10_000`),
    // both `origin_in_window = true` (`254` prior) and `false` (`259` prior).
    for &(n_prev, gi, gap, name) in &[
        (254u64, 3u64, 5_000u64, "gap@3 5k"),
        (254, 8, 5_000, "gap@8 5k"),
        (254, 9, 10_000, "gap@9 10k"),
        (254, 14, 5_000, "gap@14 5k"),
        (259, 15, 5_000, "evicted gap@15 5k"),
        (254, 25, 10_000, "gap@25 10k"),
    ] {
        let mut prefix = Vec::with_capacity(n_prev as usize);
        let mut t = 0u64;
        for i in 1..=n_prev {
            t += if i == gi { gap } else { 15 };
            let extra = i.saturating_sub(200) as f64 * 0.08;
            prefix.push(((0.02 * (i as f64) + extra) as f32, t));
        }
        check_prefix(name, &prefix, t);
    }

    // P1-2 Repro B: ungapped `n = 16, 64, 223, 257` across `dt_last = 1_000..=4_600`.
    for &n_prev in &[14u64, 62, 221, 255] {
        let label = format!("ungapped n={}", n_prev + 2);
        let mut prefix = Vec::with_capacity(n_prev as usize);
        let knee = if n_prev > 200 { 200 } else { n_prev * 3 / 4 };
        for i in 1..=n_prev {
            let extra = i.saturating_sub(knee) as f64 * 0.08;
            prefix.push(((0.02 * (i as f64) + extra) as f32, 15 * i));
        }
        check_prefix(&label, &prefix, 15 * n_prev);
    }
}

#[test]
fn high_rate_slow_drag_with_dropped_final_packet_never_inflates() {
    for rtl in [false, true] {
        // P1-3 Repro A: steady `400 dp/s` `1,000 Hz` & `800 Hz` + 1 dropped final packet.
        for &(dt_us, n_pts, dt_drop) in &[
            (1_000u64, 60u64, 2_000u64),
            (1_000, 110, 2_000),
            (1_250, 50, 2_500),
            (1_250, 80, 2_500),
        ] {
            let mut moves = Vec::with_capacity((n_pts + 1) as usize);
            for i in 1..=n_pts {
                let t = i * dt_us;
                moves.push(((400.0 * (t as f64) * 1e-6) as f32, t));
            }
            let t_end = n_pts * dt_us + dt_drop;
            let p_end = (400.0 * (t_end as f64) * 1e-6) as f32;
            moves.push((p_end, t_end));
            let (mv, lv) = release_speed(rtl, &moves, (p_end, t_end + 1_000));
            assert!(
                (mv - 400.0).abs() <= 25.0 && lv < 450.0,
                "P1-3 dt={dt_us} n={n_pts} drop={dt_drop} (rtl={rtl}): m={mv} l={lv}"
            );
        }

        // P1-3 Repro B: `128`-sample `dt = 15 us` trace across `dl = 1_800..=3_500` (no `+73 dp/s/us` cliff).
        let make_128 = |dl: u64| -> Vec<(f32, u64)> {
            let mut m = Vec::with_capacity(128);
            for i in 1..=127u64 {
                m.push(((0.02 * (i as f64)) as f32, 15 * i));
            }
            m.push((15.0, 15 * 127 + dl));
            m
        };
        let mut prev = move_speed(rtl, &make_128(1_800));
        let mut max_s = 0.0f32;
        for dl in (1_810..=3_500).step_by(10) {
            let cur = move_speed(rtl, &make_128(dl));
            assert!(cur < 3_000.0, "P1-3 128-sample spike at dl={dl} (rtl={rtl}): {cur}");
            max_s = max_s.max((cur - prev).abs() * 0.1);
            prev = cur;
        }
        let mut prev1 = move_speed(rtl, &make_128(1_885));
        for dl in 1_886..=1_925 {
            let cur = move_speed(rtl, &make_128(dl));
            max_s = max_s.max((cur - prev1).abs());
            prev1 = cur;
        }
        assert!(max_s <= 2.5, "P1-3 128-sample dl sweep (rtl={rtl}): max_1us={max_s}");
    }
}

#[test]
fn post_pause_flick_detection_rejects_dwell_and_asymmetric_slow_bursts() {
    // P2-1 Repro A: 1-frame slow bursts after `>= 30 ms` dwell must produce 0 false commits.
    let mut fc_dwell = 0usize;
    for &spd in &[250.0f64, 300.0, 350.0, 400.0] {
        for n_sub in 6..=8usize {
            for &gap in &[900u64, 1_000, 1_200, 1_400] {
                let dp = spd * 16_667e-6 / (n_sub as f64);
                let moves: Vec<(f32, u64)> = (0..n_sub)
                    .map(|j| (((j + 1) as f64 * dp) as f32, 35_000 + (j as u64) * gap))
                    .collect();
                let &(lp, lt) = moves.last().expect("non-empty");
                let (mv, lv) = release_speed(false, &moves, (lp, lt + 1_000));
                if mv.max(lv) >= 500.0 { fc_dwell += 1; }
            }
        }
    }
    assert_eq!(fc_dwell, 0, "P2-1 1-frame dwell slow burst FCs={fc_dwell}");

    // Tiny `0.001 dp` pre-dwell jitter move before 1-frame slow burst must also cancel.
    let dp8 = 400.0 * 16_667e-6 / 8.0;
    let mut jit_dwell = vec![(0.001f32, 10_000u64)];
    for j in 0..8usize {
        jit_dwell.push(((0.001 + (j + 1) as f64 * dp8) as f32, 45_000 + (j as u64) * 1_000));
    }
    let &(jlp, jlt) = jit_dwell.last().expect("non-empty");
    let (jmv, jlv) = release_speed(false, &jit_dwell, (jlp, jlt + 1_000));
    assert!(jmv < 500.0 && jlv < 500.0, "P2-1 0.001dp jitter dwell burst: m={jmv} l={jlv}");

    // P2-1 Repro B: asymmetric 4-frame slow bursts (`pf1 = 1..3 -> pf2 = 6..8`) produce 0 FCs.
    let mut fc_asym = 0usize;
    for &spd in &[250.0f64, 300.0, 350.0, 400.0] {
        for pf1 in 1..=3usize {
            for pf2 in 6..=8usize {
                for &gap in &[1_000u64, 1_200] {
                    for &pause in &[35_000u64, 40_000] {
                        let mut moves = Vec::with_capacity(3 * pf1 + pf2);
                        let mut p = 0.0f64;
                        let dp1 = spd * 16_667e-6 / (pf1 as f64);
                        for f in 1..=3u64 {
                            for j in 0..pf1 {
                                p += dp1;
                                moves.push((p as f32, f * 16_667 + (j as u64) * 500));
                            }
                        }
                        let dp2 = spd * 16_667e-6 / (pf2 as f64);
                        for j in 0..pf2 {
                            p += dp2;
                            moves.push((p as f32, 3 * 16_667 + pause + (j as u64) * gap));
                        }
                        let &(lp, lt) = moves.last().expect("non-empty");
                        let (mv, lv) = release_speed(false, &moves, (lp, lt + 1_000));
                        if mv.max(lv) >= 500.0 { fc_asym += 1; }
                    }
                }
            }
        }
    }
    assert_eq!(fc_asym, 0, "P2-1 asymmetric 4-frame slow burst FCs={fc_asym}");

    // P2-1 Repro C: real continuous `1,000 Hz` and `500 Hz` pre-pause drags + `6–7 ms` flick @ `800` commit.
    for rtl in [false, true] {
        for &dur_ms in &[6u64, 7] {
            let mut m1k: Vec<(f32, u64)> = (1..=20u64).map(|i| (0.4 * i as f32, 1_000 * i)).collect();
            for i in 1..=dur_ms {
                m1k.push((8.0 + 0.8 * i as f32, 60_000 + 1_000 * i));
            }
            let &(lp, lt) = m1k.last().expect("non-empty");
            let (mv, lv) = release_speed(rtl, &m1k, (lp, lt + 1_000));
            assert!(mv >= 700.0 && lv >= 700.0, "P2-1 real 1000Hz pre-pause {dur_ms}ms (rtl={rtl}): m={mv} l={lv}");
        }
        let mut m500: Vec<(f32, u64)> = (1..=10u64).map(|i| (0.4 * i as f32, 2_000 * i)).collect();
        for i in 0..=3u64 {
            m500.push((4.2 + 1.6 * i as f32, 60_000 + 2_000 * i));
        }
        let &(lp, lt) = m500.last().expect("non-empty");
        let (mv, lv) = release_speed(rtl, &m500, (lp, lt + 1_000));
        assert!(mv >= 700.0 && lv >= 700.0, "P2-1 real 500Hz pre-pause 6ms (rtl={rtl}): m={mv} l={lv}");
    }

    // P2-1 Repro D: `run_i` sweep across `3_500..=16_000 us` stays smooth (`<= 2.5 dp/s/us`).
    let make_run = |dt_step: u64| -> Vec<(f32, u64)> {
        let mut m: Vec<(f32, u64)> = (1..=20u64).map(|i| (0.4 * i as f32, 1_000 * i)).collect();
        for i in 1..=7u64 {
            m.push((8.0 + 0.8 * i as f32, 60_000 + i * dt_step));
        }
        m
    };
    let mut prev_r = move_speed(false, &make_run(500));
    let mut max_r = 0.0f32;
    for dt_step in (505..=1_800).step_by(5) {
        let cur = move_speed(false, &make_run(dt_step));
        max_r = max_r.max((cur - prev_r).abs() / (7.0 * 5.0));
        prev_r = cur;
    }
    assert!(max_r <= 2.5, "P2-1 run_i Lipschitz sweep: max_slope={max_r}");
}

#[test]
fn single_frame_lift_is_continuous_at_d0_zero_and_monotonic_across_d1() {
    for rtl in [false, true] {
        // P2-2 Repro A: `0-move vs len == 1` (after >100 ms hold resets `DragVelocity` while
        // `Dragging`) as `d0 -> 0+` on `400 dp/s` slow lift (no `+336/+747 dp/s` jitter FC).
        let d0_eps = if rtl { 0.002f32 } else { 0.0001f32 };
        let (_, v_zero) = release_speed(rtl, &[(2.0, 0), (2.5, 100_005)], (2.5 + 6.67, 100_005 + 16_667));
        let (_, v_eps1) = release_speed(
            rtl,
            &[(2.0, 0), (2.5, 100_005), (2.5 + d0_eps, 100_005 + 8_333)],
            (2.5 + 6.67, 100_005 + 16_667),
        );
        assert!(
            v_zero > 350.0 && (v_eps1 - v_zero).abs() <= 2.0 && v_eps1 < 450.0,
            "P2-2 0-move vs len=1 d0->0+ (rtl={rtl}): zero={v_zero} eps={v_eps1}"
        );

        // P2-2 Repro B: `len == 1 vs len == 2` as `d0 -> 0+` (both `b_span = 30` and `500`).
        let (_, v_len1) = release_speed(rtl, &[(6.67, 8_363)], (13.33, 16_697));
        let (_, v_len2) = release_speed(rtl, &[(d0_eps, 8_333), (6.67, 8_363)], (13.33, 16_697));
        assert!(
            (v_len2 - v_len1).abs() <= 2.0,
            "P2-2 len=1 vs len=2 d0->0+ 30us (rtl={rtl}): len1={v_len1} len2={v_len2}"
        );
        let (_, v_len1b) = release_speed(rtl, &[(6.67, 8_000)], (13.33, 16_667));
        let (_, v_len2b) = release_speed(rtl, &[(d0_eps, 7_500), (6.67, 8_000)], (13.33, 16_667));
        assert!(
            (v_len2b - v_len1b).abs() <= 2.0,
            "P2-2 len=1 vs len=2 d0->0+ 500us (rtl={rtl}): len1={v_len1b} len2={v_len2b}"
        );

        // P2-2 Repro C: `d1` sweep `0 -> 4.0` on `[(4.0, 8_333), (4.0 + d1, 8_363)]` is continuous
        // across `d1 = 0 -> 0.002` (`<= 2.0 dp/s`), strictly non-increasing while `v_lift >= v_move`
        // (`d1 <= 2.0`), and unimodal across `d1 = 0.002..4.0` matching `len == 1` `[(4 + d1, 8_363)]`.
        let (_, v_d0) = release_speed(rtl, &[(4.0, 8_333)], (12.0, 16_667));
        let mut prev_v: Option<f32> = None;
        let mut rising = false;
        for &d1 in &[0.002f32, 0.01, 0.04, 0.2, 0.5, 1.0, 2.0, 4.0] {
            let (_, lv) = release_speed(rtl, &[(4.0, 8_333), (4.0 + d1, 8_363)], (12.0, 16_667));
            let (_, lv_single) = release_speed(rtl, &[(4.0 + d1, 8_363)], (12.0, 16_667));
            assert!(
                (lv - lv_single).abs() <= 5.0,
                "P2-2 len=2 vs len=1 parity at d1={d1} (rtl={rtl}): {lv} vs {lv_single}"
            );
            if let Some(p) = prev_v {
                if d1 <= 2.0 {
                    assert!(lv <= p + 0.5, "P2-2 non-monotonic d1={d1} (rtl={rtl}): {p} -> {lv}");
                } else if lv > p + 0.5 {
                    rising = true;
                } else if rising {
                    assert!(lv >= p - 0.5, "P2-2 double-zigzag d1={d1} (rtl={rtl}): {p} -> {lv}");
                }
            } else {
                assert!((lv - v_d0).abs() <= 2.0, "P2-2 d1=0->0.002 cliff (rtl={rtl}): {v_d0} -> {lv}");
            }
            prev_v = Some(lv);
        }
    }
}

#[test]
fn pass20_invariance_monotonicity_and_zero_alloc() {
    let real_1k: Vec<(f32, u64)> = (1..=20u64)
        .map(|i| (0.4 * i as f32, 1_000 * i))
        .chain((1..=6u64).map(|i| (8.0 + 0.8 * i as f32, 60_000 + 1_000 * i)))
        .collect();
    let (_, allocs) = nativeview_test_support::count_allocs(|| {
        let mut g = gesture_at(false, 500.0);
        for &(p, us) in &real_1k {
            std::hint::black_box(g.pointer_move(1, edge_x(false, p), 100., us));
        }
        std::hint::black_box(g.pointer_up(1, edge_x(false, 12.8), 100., 67_000))
    });
    assert_eq!(allocs, 0);

    let dropped_1k: Vec<(f32, u64)> = (1..=60u64)
        .map(|i| ((400.0 * (i * 1_000) as f64 * 1e-6) as f32, i * 1_000))
        .chain(std::iter::once((24.8f32, 62_000u64)))
        .collect();
    let lift_d0 = vec![(0.0001f32, 8_333u64), (6.67, 8_363)];
    for &(moves, lift) in &[
        (real_1k.as_slice(), (12.8f32, 67_000u64)),
        (dropped_1k.as_slice(), (24.8f32, 63_000u64)),
        (lift_d0.as_slice(), (13.33f32, 16_697u64)),
    ] {
        let (bm, bl) = release_speed(false, moves, lift);
        assert!(bm >= 0.0 && bl >= 0.0);
        for &k in &[0.25f32, 0.7, 1.5, 3.0] {
            let scaled: Vec<(f32, u64)> = moves.iter().map(|&(p, u)| (p * k, u)).collect();
            let (sm, sl) = release_speed(false, &scaled, (lift.0 * k, lift.1));
            let tol = 0.25 * k.max(1.0);
            assert!(
                (sm - k * bm).abs() <= tol && (sl - k * bl).abs() <= tol,
                "scale k={k}: ({sm},{sl}) vs ({},{})", k * bm, k * bl
            );
            let (rm, rl) = release_speed(true, &scaled, (lift.0 * k, lift.1));
            assert!((rm - sm).abs() <= tol && (rl - sl).abs() <= tol, "RTL k={k}");
        }
    }
}
