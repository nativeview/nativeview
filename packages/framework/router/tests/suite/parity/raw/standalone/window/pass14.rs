//! Pass 14 regressions: start-stamped burst-silence bucket indexing (`k - 1`),
//! `eval_raw` & `v_s0` `origin_tail` continuity across `MIN_US` (`7_999 -> 8_000`),
//! `start_stamped` `tick <= FRAME_BEAT_MAX_US` pause taper, continuous `origin_w`
//! eviction across `100_000 -> 100_001 us` on `t+0` partial-end drags, `n0 < n1`
//! `start_stamped` baseline preservation, and harmonic-blended post-pause
//! `b_span = 504 -> 505 us` smoothness.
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
fn start_stamped_burst_silence_guard_uses_previous_bucket_count() {
    let dp240 = (550.0 / 240.0) as f32;
    let p11_moves: Vec<(f32, u64)> = [
        (1, 0), (2, 0), (3, 0),
        (4, 15_000), (5, 15_000), (6, 15_000), (7, 15_000),
        (8, 32_000), (9, 32_000), (10, 32_000), (11, 32_000),
        (12, 49_200),
    ]
    .into_iter()
    .map(|(i, t)| (dp240 * i as f32, t))
    .collect();
    let p11_last = *p11_moves.last().expect("non-empty");

    // P3-1: Equal-count `n0 == n1` start-stamped `m == 3` (`3@0, 3@15_625, 2@33_625`
    // and late-first-tick `3@15_625, 3@31_250, 2@48_000 @ 540 dp/s`) both keep bucket 0 & commit.
    let dp180 = (515.0 / 180.0) as f32;
    let p31_moves: Vec<(f32, u64)> = [
        (1, 0), (2, 0),
        (3, 15_625), (4, 15_625), (5, 15_625),
        (6, 33_625), (7, 33_625),
    ]
    .into_iter()
    .map(|(i, t)| (dp180 * i as f32, t))
    .collect();
    let p31_last = *p31_moves.last().expect("non-empty");

    let dp540 = (540.0 / 180.0) as f32;
    let p31_late: Vec<(f32, u64)> = [
        (1, 15_625), (2, 15_625), (3, 15_625),
        (4, 31_250), (5, 31_250), (6, 31_250),
        (7, 48_000), (8, 48_000),
    ]
    .into_iter()
    .map(|(i, t)| (dp540 * i as f32, t))
    .collect();
    let p31_late_last = *p31_late.last().expect("non-empty");

    // Late-start 1+4+4+1 with Windows +-1 ms integer-ms tick jitter (17/15/16 ms).
    let p11_late: Vec<(f32, u64)> = [
        (1, 15_000),
        (2, 32_000), (3, 32_000), (4, 32_000), (5, 32_000),
        (6, 47_000), (7, 47_000), (8, 47_000), (9, 47_000),
        (10, 63_000),
    ]
    .into_iter()
    .map(|(i, t)| (dp240 * i as f32, t))
    .collect();
    let p11_late_last = *p11_late.last().expect("non-empty");

    for rtl in [false, true] {
        // P1-1: 240 Hz @ 550 dp/s with 1 sample in the final tick (nk = buckets[k-1] == 4, not 1).
        let (mv, lv) = release_speed(rtl, &p11_moves, (p11_last.0, p11_last.1 + 1_000));
        assert!(
            (mv - 550.0).abs() <= 20.0 && lv >= 500.0,
            "P1-1 start-stamped silence nk=buckets[k-1] (rtl={rtl}): {mv}/{lv}"
        );

        // Jittered late-start 1+4+4+1 preserves start-stamped period on k == 1 (`n0 < n1`).
        let (mvl, lvl) = release_speed(rtl, &p11_late, (p11_late_last.0, p11_late_last.1 + 1_000));
        assert!(
            (mvl - 550.0).abs() <= 45.0 && lvl >= 500.0,
            "P1-1 jittered late-start 1+4+4+1 (rtl={rtl}): {mvl}/{lvl}"
        );

        // P3-1: 3+3+2 start-stamped (`n0 == n1 == 3`) commits both from t=0 and from 15_625.
        let (mv31, lv31) = release_speed(rtl, &p31_moves, (p31_last.0, p31_last.1 + 1_000));
        assert!(
            (mv31 - 515.0).abs() <= 20.0 && lv31 >= 500.0,
            "P3-1 start-stamped n0==n1 baseline (rtl={rtl}): {mv31}/{lv31}"
        );
        let (mv31_l, lv31_l) = release_speed(rtl, &p31_late, (p31_late_last.0, p31_late_last.1 + 1_000));
        assert!(
            (mv31_l - 540.0).abs() <= 30.0 && lv31_l >= 500.0,
            "P3-1 start-stamped 3+3+2 @540 15625/31250/48000 (rtl={rtl}): {mv31_l}/{lv31_l}"
        );
    }
}

#[test]
fn eval_raw_and_start_stamped_stay_c1_continuous_at_min_us_boundary() {
    for rtl in [false, true] {
        // P1-2a: S-curve across t1 = 7_999 -> 8_000 must not drop -442.5 dp/s.
        let (s0, _) = release_speed(rtl, &[(3.0, 7_999), (12.0, 24_000), (36.0, 40_000), (42.0, 56_000)], (42.0, 57_000));
        let (s1, _) = release_speed(rtl, &[(3.0, 8_000), (12.0, 24_000), (36.0, 40_000), (42.0, 56_000)], (42.0, 57_000));
        assert!((s1 - s0).abs() <= 2.0, "P1-2a S-curve 7999->8000 (rtl={rtl}): {s0} -> {s1}");

        // P1-2b: Cosine-bell across t1 = 7_999 -> 8_000 must not drop -438.4 dp/s.
        let (c0, _) = release_speed(rtl, &[(2.0, 7_999), (14.0, 24_000), (34.0, 40_000), (38.0, 56_000)], (38.0, 57_000));
        let (c1, _) = release_speed(rtl, &[(2.0, 8_000), (14.0, 24_000), (34.0, 40_000), (38.0, 56_000)], (38.0, 57_000));
        assert!((c1 - c0).abs() <= 2.0, "P1-2b cosine-bell 7999->8000 (rtl={rtl}): {c0} -> {c1}");

        // P1-3a: 240/60 @600 across t1 = 7_999 -> 8_000 must not cliff +266.5 dp/s.
        let b240 = |t1: u64| -> Vec<(f32, u64)> {
            vec![
                (2.5, t1),
                (5.0, 24_667), (7.5, 24_667), (10.0, 24_667), (12.5, 24_667),
                (15.0, 41_334),
            ]
        };
        let (a0, la0) = release_speed(rtl, &b240(7_999), (15.0, 42_334));
        let (a1, la1) = release_speed(rtl, &b240(8_000), (15.0, 42_334));
        assert!(
            (a1 - a0).abs() <= 2.0 && la0 >= 500.0 && la1 >= 500.0,
            "P1-3a 240/60 @600 7999->8000 (rtl={rtl}): {a0}/{la0} -> {a1}/{la1}"
        );
        // Smoothness at the 500 -> 501 us fade-in start too.
        let (af0, _) = release_speed(rtl, &b240(500), (15.0, 42_334));
        let (af1, _) = release_speed(rtl, &b240(501), (15.0, 42_334));
        assert!((af1 - af0).abs() <= 2.0, "P1-3a 500->501 fade-in (rtl={rtl}): {af0} -> {af1}");

        // P1-3b: 500/120 @960 across t1 = 7_999 -> 8_000 must not cliff +466.1 dp/s.
        let b500 = |t1: u64| -> Vec<(f32, u64)> {
            vec![
                (2.0, t1),
                (4.0, 16_333), (6.0, 16_333), (8.0, 16_333), (10.0, 16_333),
                (12.0, 24_667),
            ]
        };
        let (f0, lf0) = release_speed(rtl, &b500(7_999), (12.0, 25_667));
        let (f1, lf1) = release_speed(rtl, &b500(8_000), (12.0, 25_667));
        assert!(
            (f1 - f0).abs() <= 2.0 && lf0 >= 500.0 && lf1 >= 500.0,
            "P1-3b 500/120 @960 7999->8000 (rtl={rtl}): {f0}/{lf0} -> {f1}/{lf1}"
        );

        // P1-3c: Also verify m == 3 -> 4 transition across t1 = 7_999 -> 8_000 stays continuous.
        let b240_m3 = |t1: u64| -> Vec<(f32, u64)> {
            vec![
                (2.5, t1),
                (5.0, 24_667), (7.5, 24_667), (10.0, 24_667), (12.5, 24_667),
                (13.5, 41_334), (14.5, 41_334), (15.5, 41_334), (16.5, 41_334),
                (17.5, 58_000),
            ]
        };
        let (m0, _) = release_speed(rtl, &b240_m3(7_999), (17.5, 59_000));
        let (m1, _) = release_speed(rtl, &b240_m3(8_000), (17.5, 59_000));
        assert!((m1 - m0).abs() <= 2.0, "P1-3c m=3->4 7999->8000 (rtl={rtl}): {m0} -> {m1}");
    }
}

#[test]
fn repeated_paused_t0_bursts_do_not_synthesize_low_hz_clock() {
    let moves = [
        (7.5, 16_667), (15.0, 16_667), (22.5, 16_667),
        (30.0, 56_667), (37.5, 56_667), (45.0, 56_667),
        (52.5, 96_667),
    ];
    for rtl in [false, true] {
        // P2-1: Repeated 40 ms pauses at 187.5 dp/s must cancel (< 250 dp/s, was 562.5 dp/s).
        let (mv, lv) = release_speed(rtl, &moves, (52.5, 97_667));
        assert!(
            mv < 250.0 && lv < 250.0,
            "P2-1 repeated 40ms paused t+0 bursts (rtl={rtl}): {mv}/{lv}"
        );
    }

    // Smooth taper across tick = 34_000..=36_000 us (no 1 us cliff at 34k or 36k).
    let mut prev: Option<f32> = None;
    for step in (33_900..=36_100u64).step_by(100) {
        let t1 = 16_667;
        let t2 = t1 + step;
        let t3 = t2 + step;
        let tr = [
            (7.5, t1), (15.0, t1), (22.5, t1),
            (30.0, t2), (37.5, t2), (45.0, t2),
            (52.5, t3),
        ];
        let (mv, _) = release_speed(false, &tr, (52.5, t3 + 1_000));
        if let Some(p) = prev {
            assert!((mv - p).abs() <= 45.0, "P2-1 tick={step} jump: {p} -> {mv}");
        }
        prev = Some(mv);
    }
}

#[test]
fn origin_eviction_at_window_boundary_is_continuous_for_start_stamped_drags() {
    let dp = (520.0 / 180.0) as f32;
    let build = |t_end: u64, intra: u64| -> (Vec<(f32, u64)>, (f32, u64)) {
        let mut moves = Vec::new();
        let mut idx = 0usize;
        let mut push_frame = |count: usize, t: u64| {
            for j in 0..count {
                idx += 1;
                moves.push((dp * idx as f32, t + j as u64 * intra));
            }
        };
        push_frame(2, 0);
        for &ft in &[16_667u64, 33_333, 50_000, 66_667, 83_333] {
            push_frame(3, ft);
        }
        push_frame(2, t_end);
        let last = *moves.last().expect("non-empty");
        (moves, (last.0, last.1 + 1_000))
    };

    for rtl in [false, true] {
        // P2-2: Steady 180 Hz @ 520 dp/s across 100_000 -> 100_001 us must stay >= 500 & smooth.
        let (m0, l0) = build(100_000, 0);
        let (m1, l1) = build(100_001, 0);
        let (v0, lv0) = release_speed(rtl, &m0, l0);
        let (v1, lv1) = release_speed(rtl, &m1, l1);
        assert!(
            (v1 - v0).abs() <= 1.0 && lv0 >= 500.0 && lv1 >= 500.0,
            "P2-2 180Hz @520 eviction 100000->100001 (rtl={rtl}): {v0}/{lv0} -> {v1}/{lv1}"
        );
    }

    // Verify zero cliff across `max_b_span` transition (intra = 0..=11 us) on evicted partial-end drag.
    let mut prev: Option<f32> = None;
    for intra in 0..=11u64 {
        let (m, l) = build(100_001, intra);
        let (v, _) = release_speed(false, &m, l);
        if let Some(p) = prev {
            assert!((v - p).abs() <= 10.0, "P2-2 intra={intra} jump: {p} -> {v}");
        }
        prev = Some(v);
    }
}

#[test]
fn post_pause_sub_bucket_ramp_is_smooth_and_zero_alloc() {
    let build = |b_span: u64| -> (Vec<(f32, u64)>, (f32, u64)) {
        let t0 = 97_870u64;
        let moves = vec![
            (1.62, 15_548), (5.70, 16_052),
            (10.77, 26_356), (15.10, 26_860),
            (19.83, 37_105),
            (23.55, 45_749), (27.78, 46_253),
            (33.91, t0),
            (43.99, t0 + b_span / 3),
            (48.57, t0 + (2 * b_span) / 3),
            (58.97, t0 + b_span),
        ];
        (moves, (58.97, t0 + b_span + 1_000))
    };

    for rtl in [false, true] {
        // P3-2: b_span = 504 -> 505 us after 51.6 ms pause must not spike +1,375 dp/s.
        let (m0, l0) = build(504);
        let (m1, l1) = build(505);
        let (v0, _) = release_speed(rtl, &m0, l0);
        let (v1, _) = release_speed(rtl, &m1, l1);
        assert!((v1 - v0).abs() <= 2.0, "P3-2 b_span=504->505 spike (rtl={rtl}): {v0} -> {v1}");

        // Right endpoint b_span = 3_999 -> 4_000 us must also stay smooth.
        let (e0, le0) = build(3_999);
        let (e1, le1) = build(4_000);
        let (ve0, _) = release_speed(rtl, &e0, le0);
        let (ve1, _) = release_speed(rtl, &e1, le1);
        assert!((ve1 - ve0).abs() <= 5.0, "P3-2 b_span=3999->4000 (rtl={rtl}): {ve0} -> {ve1}");
    }

    // Sweep full 500..=4_005 us ramp in 25 us steps (no hidden spike anywhere in the ramp).
    let mut prev: Option<f32> = None;
    for bs in (500..=4_005u64).step_by(25) {
        let (m, l) = build(bs);
        let (v, _) = release_speed(false, &m, l);
        if let Some(p) = prev {
            assert!((v - p).abs() <= 120.0, "P3-2 ramp jump at bs={bs}: {p} -> {v}");
        }
        prev = Some(v);
    }

    // Non-final post-pause bucket across 3_999 -> 4_000 us must stay smooth too.
    let build_mid = |b_span: u64| -> Vec<(f32, u64)> {
        vec![
            (5.70, 16_052), (15.10, 26_860), (19.83, 37_105), (27.78, 46_253),
            (33.91, 80_000), (45.0, 80_000 + b_span), (55.0, 96_000),
        ]
    };
    let (nm0, _) = release_speed(false, &build_mid(3_999), (55.0, 97_000));
    let (nm1, _) = release_speed(false, &build_mid(4_000), (55.0, 97_000));
    assert!((nm1 - nm0).abs() <= 2.0, "P3-2 non-final 3999->4000: {nm0} -> {nm1}");

    // Zero heap allocations across Pass 14 harmonic-blended LSQ1 and start-stamped paths.
    let (m_alloc, l_alloc) = build(1_500);
    let (_, allocs) = nativeview_test_support::count_allocs(|| {
        let mut g = gesture_at(false, 500.0);
        for &(p, us) in &m_alloc {
            std::hint::black_box(g.pointer_move(1, edge_x(false, p), 100., us));
        }
        g.pointer_up(1, edge_x(false, l_alloc.0), 100., l_alloc.1)
    });
    assert_eq!(allocs, 0);
}
