//! Pass 16 regressions: lossless raw-sample ring buffer eliminating MIN_US
//! (`7_999 -> 8_000`) & `o_span` (`500 -> 501`) & bucket-coalescing cliffs,
//! C1 burst-clustering continuity (`3_499 -> 3_500`), exact C1 eviction
//! tapering (`100_000 -> 100_001`) across raw/burst/`frame_beat` streams,
//! non-degenerate `pref_s0` (`m_eff >= 3`), 20k monotonic positivity,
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

fn move_speed(rtl: bool, moves: &[(f32, u64)]) -> f32 {
    let mut g = gesture_at(rtl, 500.0);
    for &(p, us) in moves {
        g.pointer_move(1, edge_x(rtl, p), 100., us);
    }
    g.velocity_dp_s()
}

struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn unit(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    }

    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + (self.next_u64() % (hi - lo + 1))
    }
}

#[test]
fn burst_boundaries_across_min_us_and_cluster_cut_are_continuous() {
    for rtl in [false, true] {
        // P1-1a: Near-window-edge burst (`t_last = 99_000`) across `t1 = 7_999 -> 8_000` must not flip cancel->commit.
        let near_edge = |t1: u64| -> Vec<(f32, u64)> {
            vec![
                (1.5, t1),
                (8.0, 49_000), (14.5, 49_030),
                (21.0, 65_667), (27.5, 65_697),
                (34.0, 82_333), (40.5, 82_363),
                (47.0, 99_000),
            ]
        };
        let (a0, _) = release_speed(rtl, &near_edge(7_999), (47.0, 100_000));
        let (a1, _) = release_speed(rtl, &near_edge(8_000), (47.0, 100_000));
        assert!((a1 - a0).abs() <= 2.0, "P1-1a t_last=99k 7999->8000 (rtl={rtl}): {a0} -> {a1}");

        // P1-1b: Wide-intra (`2_000 us`) burst across `t1 = 7_999 -> 8_000`.
        let wide_intra = |t1: u64| -> Vec<(f32, u64)> {
            vec![
                (3.0, t1),
                (9.0, 24_000), (15.0, 26_000),
                (21.0, 40_667), (27.0, 42_667),
                (33.0, 57_333),
            ]
        };
        let (b0, _) = release_speed(rtl, &wide_intra(7_999), (33.0, 58_333));
        let (b1, _) = release_speed(rtl, &wide_intra(8_000), (33.0, 58_333));
        assert!((b1 - b0).abs() <= 2.0, "P1-1b intra=2k 7999->8000 (rtl={rtl}): {b0} -> {b1}");

        // P1-2a: `t_last = 77_000` commit->cancel across `t1 = 7_999 -> 8_000`.
        let t77 = |t1: u64| -> Vec<(f32, u64)> {
            vec![
                (3.5, t1),
                (7.0, 27_000), (10.5, 27_000), (14.0, 27_000),
                (17.5, 43_667), (21.0, 43_667), (24.5, 43_667),
                (28.0, 60_333), (31.5, 60_333), (35.0, 60_333),
                (38.5, 77_000),
            ]
        };
        let (c0, lc0) = release_speed(rtl, &t77(7_999), (38.5, 78_000));
        let (c1, lc1) = release_speed(rtl, &t77(8_000), (38.5, 78_000));
        assert!(
            (c1 - c0).abs() <= 2.0 && lc0 >= 500.0 && lc1 >= 500.0,
            "P1-2a t_last=77k 7999->8000 (rtl={rtl}): {c0}/{lc0} -> {c1}/{lc1}"
        );

        // P1-2b: `3+3+1` burst across `t1 = 7_999 -> 8_000`.
        let b331 = |t1: u64| -> Vec<(f32, u64)> {
            vec![
                (3.2, t1),
                (6.4, 24_667), (9.6, 24_667), (12.8, 24_667),
                (16.0, 41_334), (19.2, 41_334), (22.4, 41_334),
                (25.6, 58_000),
            ]
        };
        let (d0, ld0) = release_speed(rtl, &b331(7_999), (25.6, 59_000));
        let (d1, ld1) = release_speed(rtl, &b331(8_000), (25.6, 59_000));
        assert!(
            (d1 - d0).abs() <= 2.0 && ld0 >= 500.0 && ld1 >= 500.0,
            "P1-2b 3+3+1 7999->8000 (rtl={rtl}): {d0}/{ld0} -> {d1}/{ld1}"
        );

        // P1-5: `o_span = 500 -> 501` continuous bucket continuity.
        let ospan = |t1: u64| -> Vec<(f32, u64)> {
            vec![(1.5, t1), (7.5, 16_667), (13.5, 33_333), (19.5, 50_000), (25.5, 66_667)]
        };
        let (e0, _) = release_speed(rtl, &ospan(500), (25.5, 67_667));
        let (e1, _) = release_speed(rtl, &ospan(501), (25.5, 67_667));
        assert!((e1 - e0).abs() <= 2.0, "P1-5 o_span=500->501 (rtl={rtl}): {e0} -> {e1}");
    }

    // 2,000-trace random burst `7_999 -> 8_000` fuzz sweep (max jump <= 5 dp/s).
    let mut rng = Rng(0xA160_7999_8000_1234);
    let intras = [0u64, 30, 400, 1_000, 2_000];
    let mut max_j = 0.0f32;
    for trial in 0..2_000usize {
        let rtl = trial % 2 == 1;
        let t2 = rng.range(18_000, 35_000);
        let t3 = t2 + rng.range(12_000, 30_000);
        let t4 = t3 + rng.range(12_000, 30_000);
        let intra = intras[rng.next_u64() as usize % intras.len()];
        let dp = (1.0 + 14.0 * rng.unit()) as f32;
        let counts = [1 + (rng.next_u64() % 4), 2 + (rng.next_u64() % 3), 1 + (rng.next_u64() % 3)];
        let mut m0 = vec![(dp, 7_999u64)];
        let mut p = dp;
        for (&ft, &cnt) in [t2, t3, t4].iter().zip(&counts) {
            for j in 0..cnt {
                p += dp * (0.5 + rng.unit()) as f32;
                m0.push((p, ft + j * intra));
            }
        }
        let mut m1 = m0.clone();
        m1[0].1 = 8_000;
        let d = (move_speed(rtl, &m1) - move_speed(rtl, &m0)).abs();
        max_j = max_j.max(d);
    }
    assert!(max_j <= 5.0, "P1-1 2000-trace burst 7999->8000 max_jump={max_j}");

    // 2,000-trace random burst cluster-cut fuzz sweeps (`1_799 -> 1_800` and `3_499 -> 3_500`, max <= 5 dp/s).
    for &cut in &[1_800u64, 3_500u64] {
        let mut max_cut = 0.0f32;
        for trial in 0..2_000usize {
            let rtl = trial % 2 == 1;
            let t1 = rng.range(8_000, 25_000);
            let t3 = t1 + rng.range(14_000, 30_000);
            let t4 = t3 + rng.range(12_000, 25_000);
            let p1 = (2.0 + 13.0 * rng.unit()) as f32;
            let p2 = p1 + (1.0 + 14.0 * rng.unit()) as f32;
            let p3 = p2 + (2.0 + 13.0 * rng.unit()) as f32;
            let p4 = p3 + (2.0 + 13.0 * rng.unit()) as f32;
            let p5 = p4 + (2.0 + 13.0 * rng.unit()) as f32;
            let m0 = [(p1, t1), (p2, t1 + cut - 1), (p3, t3), (p4, t3 + 30), (p5, t4)];
            let m1 = [(p1, t1), (p2, t1 + cut), (p3, t3), (p4, t3 + 30), (p5, t4)];
            let d = (move_speed(rtl, &m1) - move_speed(rtl, &m0)).abs();
            max_cut = max_cut.max(d);
        }
        assert!(max_cut <= 5.0, "P1-1 2000-trace {}->{cut} max_jump={max_cut}", cut - 1);
    }
}

#[test]
fn eviction_and_frame_beat_transitions_have_zero_cliffs() {
    for rtl in [false, true] {
        // P1-3 & P1-7: `!has_burst` raw eviction at `100_000 -> 100_001` (including `span < MIN_US` after eviction).
        let raw_ev = |t_end: u64| -> Vec<(f32, u64)> {
            vec![(2.0, 10_000), (20.0, 104_000), (24.0, 105_000), (30.0, t_end)]
        };
        let (r0, _) = release_speed(rtl, &raw_ev(110_000), (30.0, 111_000));
        let (r1, _) = release_speed(rtl, &raw_ev(110_001), (30.0, 111_001));
        assert!((r1 - r0).abs() <= 2.0, "P1-3 raw eviction 100k->100k+1 (rtl={rtl}): {r0} -> {r1}");

        // P1-7: `has_burst` with `b_span = 2_000` evicting first sample at `100_000 -> 100_001`.
        let burst_ev = |t_end: u64| -> Vec<(f32, u64)> {
            vec![
                (4.0, 10_000), (8.0, 12_000),
                (16.0, 26_667), (20.0, 26_697),
                (28.0, 43_333), (32.0, 43_363),
                (40.0, 60_000), (44.0, 60_030),
                (52.0, 76_667), (56.0, 76_697),
                (64.0, 93_333), (68.0, 93_363),
                (76.0, t_end),
            ]
        };
        let (be0, _) = release_speed(rtl, &burst_ev(110_000), (76.0, 111_000));
        let (be1, _) = release_speed(rtl, &burst_ev(110_001), (76.0, 111_001));
        assert!((be1 - be0).abs() <= 2.0, "P1-7 burst eviction 100k->100k+1 (rtl={rtl}): {be0} -> {be1}");

        // P1-6a: `!has_burst` `frame_beat` eviction at `100_000 -> 100_001`.
        let fb_ev = |t_end: u64| -> Vec<(f32, u64)> {
            vec![
                (9.0, 16_000), (18.0, 32_000), (27.0, 48_000),
                (36.0, 79_000), (45.0, 95_000), (54.0, t_end),
            ]
        };
        let (f0, _) = release_speed(rtl, &fb_ev(116_000), (54.0, 117_000));
        let (f1, _) = release_speed(rtl, &fb_ev(116_001), (54.0, 117_001));
        assert!((f1 - f0).abs() <= 2.0, "P1-6a frame_beat eviction (rtl={rtl}): {f0} -> {f1}");

        // P1-6b: `!has_burst` `frame_beat` `n = 4` / `60 Hz` across `t1 = 7_999 -> 8_000` (must not cliff -2208 dp/s).
        let fb_min = |t1: u64| -> Vec<(f32, u64)> {
            vec![(10.0, t1), (20.0, 24_667), (30.0, 41_334), (40.0, 74_667), (50.0, 91_334)]
        };
        let (fm0, _) = release_speed(rtl, &fb_min(7_999), (50.0, 92_334));
        let (fm1, _) = release_speed(rtl, &fb_min(8_000), (50.0, 92_334));
        assert!((fm1 - fm0).abs() <= 2.0, "P1-6b frame_beat 7999->8000 (rtl={rtl}): {fm0} -> {fm1}");
    }

    // 2,000-trace random `!has_burst` eviction sweep across BOTH `100_000->100_001` & `116_000->116_001` (max <= 5 dp/s).
    let mut rng = Rng(0xE71C_7100_1000_0001);
    for &ev_age in &[100_000u64, 116_000u64] {
        let mut max_raw = 0.0f32;
        for trial in 0..1_000usize {
            let rtl = trial % 2 == 1;
            let n = rng.range(4, 9) as usize;
            let t1 = rng.range(1_000, 25_000);
            let mut ts = vec![t1];
            for _ in 0..(n - 2) {
                ts.push(t1 + rng.range(5_000, ev_age - 5_000));
            }
            ts.sort_unstable();
            let mut p = 0.0f32;
            let mut m0 = Vec::with_capacity(ts.len() + 1);
            for &t in &ts {
                p += (0.5 + 19.5 * rng.unit()) as f32;
                m0.push((p, t));
            }
            p += (0.5 + 19.5 * rng.unit()) as f32;
            m0.push((p, t1 + ev_age));
            let mut m1 = m0.clone();
            m1.last_mut().expect("non-empty").1 = t1 + ev_age + 1;
            let d = (move_speed(rtl, &m1) - move_speed(rtl, &m0)).abs();
            max_raw = max_raw.max(d);
        }
        assert!(max_raw <= 5.0, "P1-3 !burst eviction @{ev_age} max_jump={max_raw}");
    }

    // 2,000-trace random `has_burst` eviction sweep across BOTH `100_000->100_001` & `116_000->116_001` (max <= 5 dp/s).
    let intras = [0u64, 30, 400, 1_500];
    let steps = [11_111u64, 15_625, 16_667];
    for &ev_age in &[100_000u64, 116_000u64] {
        let mut max_burst = 0.0f32;
        for trial in 0..1_000usize {
            let rtl = trial % 2 == 1;
            let t1 = rng.range(10_000, 20_000);
            let intra = intras[rng.next_u64() as usize % intras.len()];
            let step_f = steps[rng.next_u64() as usize % steps.len()];
            let mut m0 = Vec::new();
            let mut p = 0.0f32;
            let mut ft = t1;
            while ft < t1 + ev_age - 8_000 {
                let cnt = 1 + (rng.next_u64() % 4);
                for j in 0..cnt {
                    p += (1.0 + 9.0 * rng.unit()) as f32;
                    m0.push((p, ft + j * intra));
                }
                let jit = rng.range(0, 3_000);
                ft = ft + step_f + jit - 1_500;
            }
            p += (1.0 + 9.0 * rng.unit()) as f32;
            m0.push((p, t1 + ev_age));
            let mut m1 = m0.clone();
            m1.last_mut().expect("non-empty").1 = t1 + ev_age + 1;
            let d = (move_speed(rtl, &m1) - move_speed(rtl, &m0)).abs();
            max_burst = max_burst.max(d);
        }
        assert!(max_burst <= 5.0, "P1-7 burst eviction @{ev_age} max_jump={max_burst}");
    }
}

#[test]
fn non_degenerate_pref_s0_commits_start_stamped_flicks_and_rejects_slow_beats() {
    let dp525 = (525.0 / 120.0) as f32;
    let build_m5_4 = |t_end: u64| -> Vec<(f32, u64)> {
        let mut moves = Vec::new();
        let mut idx = 0usize;
        for &ft in &[16_667u64, 41_667, 66_667, 91_667] {
            for _ in 0..3 {
                idx += 1;
                moves.push((dp525 * idx as f32, ft));
            }
        }
        for _ in 0..2 {
            idx += 1;
            moves.push((dp525 * idx as f32, t_end));
        }
        moves
    };

    let dp540 = (540.0 / 180.0) as f32;
    let m_1_3x4_2: Vec<(f32, u64)> = [
        (1, 16_667),
        (2, 33_333), (3, 33_333), (4, 33_333),
        (5, 50_000), (6, 50_000), (7, 50_000),
        (8, 66_667), (9, 66_667), (10, 66_667),
        (11, 83_333), (12, 83_333), (13, 83_333),
        (14, 100_000), (15, 100_000),
    ]
    .into_iter()
    .map(|(i, t)| (dp540 * i as f32, t))
    .collect();

    let m_332: Vec<(f32, u64)> = [
        (1, 15_625), (2, 15_625), (3, 15_625),
        (4, 31_250), (5, 31_250), (6, 31_250),
        (7, 48_000), (8, 48_000),
    ]
    .into_iter()
    .map(|(i, t)| (dp540 * i as f32, t))
    .collect();

    let m_211 = [(10.0, 16_667), (20.0, 16_667), (30.0, 33_333), (40.0, 50_000)];
    let m_221 = [(6.25, 16_667), (12.5, 16_667), (18.75, 33_333), (25.0, 33_333), (31.25, 50_000)];

    for rtl in [false, true] {
        // P1-4a: `m = 5 -> 4` eviction at `525 dp/s` stays smooth and commits on both sides.
        let e0 = build_m5_4(116_667);
        let e1 = build_m5_4(116_668);
        let (v0, lv0) = release_speed(rtl, &e0, (e0.last().expect("ne").0, 117_667));
        let (v1, lv1) = release_speed(rtl, &e1, (e1.last().expect("ne").0, 117_668));
        assert!(
            (v1 - v0).abs() <= 2.0 && lv0 >= 500.0 && lv1 >= 500.0,
            "P1-4a m=5->4 @525 (rtl={rtl}): {v0}/{lv0} -> {v1}/{lv1}"
        );

        // P1-4b: `1+3+3+3+3+2 @ 540`, `2+1+1 @ 900`, `2+2+1 @ 750`, `3+3+2 @ 540` all commit.
        let (_, l1) = release_speed(rtl, &m_1_3x4_2, (m_1_3x4_2.last().expect("ne").0, 101_000));
        let (_, l2) = release_speed(rtl, &m_211, (40.0, 51_000));
        let (_, l3) = release_speed(rtl, &m_221, (31.25, 51_000));
        let (_, l4) = release_speed(rtl, &m_332, (m_332.last().expect("ne").0, 49_000));
        assert!(l1 >= 500.0, "P1-4b 1+3x4+2 @540 (rtl={rtl}): {l1}");
        assert!(l2 >= 500.0, "P1-4b 2+1+1 @900 (rtl={rtl}): {l2}");
        assert!(l3 >= 500.0, "P1-4b 2+2+1 @750 (rtl={rtl}): {l3}");
        assert!(l4 >= 500.0, "P1-4b 3+3+2 @540 (rtl={rtl}): {l4}");

        // P1-4c: Slow degenerate late-start `1+2+1 @ 350` cancels & `2+3+1 @ 136.6 Hz` stays <= 1.30x.
        let (_, ls1) = release_speed(
            rtl,
            &[(5.0, 15_625), (10.0, 31_250), (15.0, 31_250), (20.0, 46_875)],
            (20.0, 47_875),
        );
        assert!(ls1 < 500.0, "P1-4c 1+2+1 @350 (rtl={rtl}): {ls1}");
        let (_, ls2) = release_speed(
            rtl,
            &[(11.66, 15_625), (23.32, 15_625), (34.98, 31_250), (46.64, 31_250), (58.30, 31_250), (69.96, 46_875)],
            (69.96, 47_875),
        );
        assert!(ls2 <= 1.30 * (11.66 * 136.6), "P1-4c 2+3+1 @136.6Hz (rtl={rtl}): {ls2}");
    }
}

#[test]
fn multi_sample_origin_m1_to_m2_and_bucket_coalescing_stay_continuous() {
    for rtl in [false, true] {
        // P2-1a: `origin_n >= 3` across `t2 = 7_999 -> 8_000`.
        let on3 = |t2: u64| -> Vec<(f32, u64)> {
            vec![(2.0, 4_000), (5.0, t2), (12.0, 24_667), (19.0, 41_334)]
        };
        let (a0, _) = release_speed(rtl, &on3(7_999), (19.0, 42_334));
        let (a1, _) = release_speed(rtl, &on3(8_000), (19.0, 42_334));
        assert!((a1 - a0).abs() <= 2.0, "P2-1a origin_n>=3 7999->8000 (rtl={rtl}): {a0} -> {a1}");

        // P2-1b: 2-move `m = 1 -> 2` across `t1 = 7_999 -> 8_000` and `t2 - t1 = 7_999 -> 8_000`.
        let (b0, _) = release_speed(rtl, &[(3.0, 7_999), (11.0, 20_000)], (11.0, 21_000));
        let (b1, _) = release_speed(rtl, &[(3.0, 8_000), (11.0, 20_000)], (11.0, 21_000));
        assert!((b1 - b0).abs() <= 2.0, "P2-1b 2-move t1 7999->8000 (rtl={rtl}): {b0} -> {b1}");

        let (c0, _) = release_speed(rtl, &[(3.0, 10_000), (11.0, 17_999)], (11.0, 18_999));
        let (c1, _) = release_speed(rtl, &[(3.0, 10_000), (11.0, 18_000)], (11.0, 19_000));
        assert!((c1 - c0).abs() <= 2.0, "P2-1b 2-move dt 7999->8000 (rtl={rtl}): {c0} -> {c1}");

        // P2-2: `t2 in (8_000, 16_000)` bucket coalescing across `t2 - t1 = 7_999 -> 8_000`.
        let coal = |t2: u64| -> Vec<(f32, u64)> {
            vec![(4.0, 8_000), (8.0, t2), (16.0, 28_000), (24.0, 44_000)]
        };
        let (d0, _) = release_speed(rtl, &coal(15_999), (24.0, 45_000));
        let (d1, _) = release_speed(rtl, &coal(16_000), (24.0, 45_000));
        assert!((d1 - d0).abs() <= 2.0, "P2-2 coalescing 15999->16000 (rtl={rtl}): {d0} -> {d1}");
    }
}

#[test]
fn pass16_monotonic_positivity_invariance_and_zero_alloc() {
    // 20,000 random strictly monotonic forward traces -> 0 negative velocities.
    let mut rng = Rng(0x1616_C0DE_BEEF_9999);
    let dts = [0u64, 30, 400, 1_000, 2_500, 3_500, 5_000, 8_000, 11_111, 15_625, 16_667, 25_000, 40_000];
    let mut neg = 0usize;
    for case in 0..20_000usize {
        let rtl = case % 2 == 1;
        let mut g = gesture_at(rtl, 500.0);
        let n = 2 + (rng.next_u64() as usize % 24);
        let (mut p, mut t) = (0.0f32, 0u64);
        for _ in 0..n {
            t += dts[rng.next_u64() as usize % dts.len()];
            p += 0.05 + ((rng.next_u64() % 3000) as f32) * 0.01;
            g.pointer_move(1, edge_x(rtl, p), 100., t);
            if g.velocity_dp_s() < 0.0 {
                neg += 1;
                break;
            }
        }
    }
    assert_eq!(neg, 0, "20,000 monotonic forward traces must yield 0 negative velocities");

    // Exact linear scale & odd (RTL) invariance across Pass 16 peeling/clustering/pref_s0 regimes.
    type Trace<'a> = (&'a [(f32, u64)], (f32, u64));
    let regimes: &[Trace<'_>] = &[
        (&[(4., 10_000), (8., 12_000), (16., 26_667), (20., 26_697), (28., 43_333), (32., 43_363), (40., 60_000), (44., 60_030), (52., 76_667), (56., 76_697), (64., 93_333), (68., 93_363), (76., 110_000)], (76., 111_000)),
        (&[(9., 16_000), (18., 32_000), (27., 48_000), (36., 79_000), (45., 95_000), (54., 116_000)], (54., 117_000)),
        (&[(3., 15_625), (6., 15_625), (9., 15_625), (12., 31_250), (15., 31_250), (18., 31_250), (21., 48_000), (24., 48_000)], (24., 49_000)),
        (&[(0.4, 2_000), (0.8, 4_000), (1.4, 7_000), (1.6, 8_000), (7.2, 15_000)], (7.2, 16_000)),
    ];
    for &(moves, lift) in regimes {
        let (bm, bl) = release_speed(false, moves, lift);
        for &k in &[0.25f32, 0.5, 2.0, 4.0] {
            let scaled: Vec<(f32, u64)> = moves.iter().map(|&(p, u)| (p * k, u)).collect();
            let (sm, sl) = release_speed(false, &scaled, (lift.0 * k, lift.1));
            let eps = 0.05 * k.max(1.0);
            assert!((sm - k * bm).abs() <= eps, "scale k={k}: {sm} vs {}", k * bm);
            assert!((sl - k * bl).abs() <= eps, "scale k={k}: {sl} vs {}", k * bl);
            let (rm, rl) = release_speed(true, &scaled, (lift.0 * k, lift.1));
            assert!((rm - sm).abs() <= eps && (rl - sl).abs() <= eps, "RTL k={k}");
        }
    }

    // Zero heap allocations across raw ring buffer, burst clustering, eviction peeling, and frame_beat.
    let (_, allocs) = nativeview_test_support::count_allocs(|| {
        let mut g = gesture_at(false, 500.0);
        for &(p, us) in &[
            (4., 10_000), (8., 12_000), (16., 26_667), (20., 26_697),
            (28., 43_333), (32., 43_363), (40., 60_000), (44., 60_030),
            (52., 76_667), (56., 76_697), (64., 93_333), (68., 93_363),
            (76., 110_000),
        ] {
            std::hint::black_box(g.pointer_move(1, edge_x(false, p), 100., us));
        }
        std::hint::black_box(g.pointer_up(1, edge_x(false, 76.0), 100., 111_000))
    });
    assert_eq!(allocs, 0);
}
