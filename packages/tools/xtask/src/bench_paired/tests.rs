//! Comprehensive unit tests for alternating A/B/B/A scheduling, thermal drift cancellation,
//! exact Hodges-Lehmann / Bonferroni bootstrap statistics, `perf_event_open` ABI & fallbacks,
//! frame-deadline jank parsing, and report rendering.

use super::metrics::{
    DEFAULT_JANK_60HZ_MS, DEFAULT_JANK_120HZ_MS, TrialSample, compute_frame_jank,
    extract_frame_times_ns, normalize_maxrss_to_bytes, parse_frame_times_ns_from_json,
};
use super::perf::{
    PERF_ATTR_FLAG_DISABLED, PERF_ATTR_FLAG_ENABLE_ON_EXEC, PERF_ATTR_FLAG_EXCLUDE_HV,
    PERF_ATTR_FLAG_EXCLUDE_KERNEL, PERF_ATTR_FLAG_INHERIT, PERF_COUNT_HW_CPU_CYCLES,
    PERF_COUNT_HW_INSTRUCTIONS, PERF_FORMAT_TOTAL_TIME_ENABLED, PERF_FORMAT_TOTAL_TIME_RUNNING,
    PERF_TYPE_HARDWARE, PerfCounterStatus, PerfEventAttr, classify_perf_errno,
    probe_perf_availability, scale_multiplexed_counter,
};
use super::report::{
    PAIRED_REPORT_SCHEMA_VERSION, PairedBenchConfigSummary, PairedBenchReport,
    format_unix_secs_utc, render_console, render_markdown,
};
use super::schedule::{
    BlockOrientation, CommandSpec, SplitMix64, BenchSide, build_schedule, split_shell_words,
};
use super::stats::{
    MAX_BLOCKS, MetricDirection, MetricUnit, PairedMetricInput, StatsConfig, Verdict,
    analyze_paired_metric, hodges_lehmann_1sample, median_in_place, min_bootstrap_resamples,
    overall_verdict, paired_median_ratio,
};
use super::{aggregate_measured_blocks, parse_env_pairs, validate_metric_completeness};

use nativeview_bench_schema::MachineInfo;

fn wall_input(pairs: &[(f64, f64)]) -> PairedMetricInput<'_> {
    PairedMetricInput {
        id: "wall_time_ns",
        label: "Wall Time",
        unit: MetricUnit::Ns,
        direction: MetricDirection::LowerIsBetter,
        pairs,
    }
}

#[test]
fn schedule_enforces_exact_abba_ordering_and_deterministic_randomization() {
    let fixed = build_schedule(1, 3, false, 42);
    assert_eq!(fixed.len(), 16);

    // Warmup block 0: A, B, B, A
    let warmup: Vec<BenchSide> = fixed
        .iter()
        .filter(|t| t.is_warmup)
        .map(|t| t.variant)
        .collect();
    assert_eq!(warmup, vec![BenchSide::A, BenchSide::B, BenchSide::B, BenchSide::A]);

    // Every measured block is strictly A, B, B, A with balanced slot time averages (0+3 == 1+2).
    for block in 0..3 {
        let slots: Vec<BenchSide> = fixed
            .iter()
            .filter(|t| !t.is_warmup && t.block_index == block)
            .map(|t| t.variant)
            .collect();
        assert_eq!(slots, vec![BenchSide::A, BenchSide::B, BenchSide::B, BenchSide::A]);
    }

    // Randomized orientation is deterministic for a fixed seed and always counterbalanced per block.
    let rand1 = build_schedule(2, 12, true, 1337);
    let rand2 = build_schedule(2, 12, true, 1337);
    assert_eq!(rand1, rand2);

    let mut saw_abba = false;
    let mut saw_baab = false;
    for chunk in rand1.as_chunks::<4>().0 {
        let seq: Vec<BenchSide> = chunk.iter().map(|t| t.variant).collect();
        match chunk[0].orientation {
            BlockOrientation::Abba => {
                saw_abba = true;
                assert_eq!(seq, vec![BenchSide::A, BenchSide::B, BenchSide::B, BenchSide::A]);
            }
            BlockOrientation::Baab => {
                saw_baab = true;
                assert_eq!(seq, vec![BenchSide::B, BenchSide::A, BenchSide::A, BenchSide::B]);
            }
        }
    }
    assert!(saw_abba && saw_baab, "randomized schedule must include both ABBA and BAAB");
}

#[test]
fn abba_block_aggregation_cancels_linear_thermal_drift_exactly() {
    // Inject a huge +50,000 ns/run linear thermal ramp on two identical (zero-effect) programs.
    let schedule = build_schedule(1, 10, true, 99);
    let trials: Vec<TrialSample> = schedule
        .iter()
        .map(|&s| {
            let drift_ns = (s.run_index as u64) * 50_000;
            TrialSample {
                run_index: s.run_index,
                block_index: s.block_index,
                slot_in_block: s.slot_in_block,
                is_warmup: s.is_warmup,
                orientation: s.orientation,
                variant: s.variant,
                wall_time_ns: 1_000_000 + drift_ns,
                cpu_time_ns: Some(900_000 + drift_ns),
                peak_rss_bytes: Some(4_096_000),
                hw_instructions: Some(50_000_000),
                hw_cycles: Some(25_000_000),
                ipc: Some(2.0),
                frame_jank: None,
            }
        })
        .collect();

    let blocks = aggregate_measured_blocks(&trials, 10).expect("aggregate blocks");
    assert_eq!(blocks.len(), 10);
    for b in &blocks {
        assert_eq!(
            b.wall_time_ns_b - b.wall_time_ns_a,
            0.0,
            "ABBA/BAAB counterbalancing must cancel linear drift identically in every block"
        );
    }

    let pairs: Vec<(f64, f64)> = blocks
        .iter()
        .map(|b| (b.wall_time_ns_a, b.wall_time_ns_b))
        .collect();
    let analysis =
        analyze_paired_metric(&wall_input(&pairs), &StatsConfig::default()).expect("drift metric");

    assert_eq!(analysis.hodges_lehmann_diff, 0.0);
    assert_eq!(analysis.verdict, Verdict::Inconclusive);
}

#[test]
fn synthetic_shifted_distributions_detect_improved_and_regressed_deterministically() {
    let mut rng = SplitMix64::new(777);
    let mut improved_pairs = Vec::new();
    let mut regressed_pairs = Vec::new();
    for _ in 0..16 {
        let base = 10_000.0 + (rng.next_usize(400) as f64) - 200.0;
        let noise = (rng.next_usize(120) as f64) - 60.0;
        improved_pairs.push((base, base - 1_200.0 + noise));
        regressed_pairs.push((base, base + 1_500.0 + noise));
    }

    let cfg = StatsConfig {
        alpha: 0.05,
        family_size: 4,
        bootstrap_resamples: 4_000,
        seed: 2026,
        min_blocks: 3,
        min_effect_pct: 0.0,
    };

    let imp1 = analyze_paired_metric(
        &PairedMetricInput {
            id: "hw_instructions",
            label: "HW Instructions",
            unit: MetricUnit::Instructions,
            direction: MetricDirection::LowerIsBetter,
            pairs: &improved_pairs,
        },
        &cfg,
    )
    .expect("improved analysis");
    let imp2 = analyze_paired_metric(
        &PairedMetricInput {
            id: "hw_instructions",
            label: "HW Instructions",
            unit: MetricUnit::Instructions,
            direction: MetricDirection::LowerIsBetter,
            pairs: &improved_pairs,
        },
        &cfg,
    )
    .expect("deterministic repeat");

    // Bit-for-bit reproducibility for identical seed.
    assert_eq!(imp1, imp2);
    assert_eq!(imp1.verdict, Verdict::Improved);
    assert!(imp1.hodges_lehmann_diff < -1_000.0);
    assert!(imp1.bonferroni_diff_ci.high < 0.0);
    let ratio = imp1.paired_median_ratio.expect("finite ratio");
    assert!(ratio > 0.85 && ratio < 0.91);

    let reg = analyze_paired_metric(&wall_input(&regressed_pairs), &cfg).expect("regressed");
    assert_eq!(reg.verdict, Verdict::Regressed);
    assert!(reg.hodges_lehmann_diff > 1_300.0);
    assert!(reg.bonferroni_diff_ci.low > 0.0);

    assert_eq!(overall_verdict(std::slice::from_ref(&imp1)), Verdict::Improved);
    assert_eq!(overall_verdict(&[imp1, reg]), Verdict::Regressed);
}

#[test]
fn zero_effect_noise_distribution_is_inconclusive() {
    let mut rng = SplitMix64::new(314159);
    let mut pairs = Vec::new();
    for i in 0..20 {
        let base = 50_000.0 + (rng.next_usize(1_000) as f64);
        // Symmetric zero-centered noise alternating sign so empirical shift stays near 0.
        let mag = (rng.next_usize(500) as f64) + 10.0;
        let noise = if i % 2 == 0 { mag } else { -mag };
        pairs.push((base, base + noise));
    }

    let analysis = analyze_paired_metric(
        &wall_input(&pairs),
        &StatsConfig {
            alpha: 0.05,
            family_size: 2,
            bootstrap_resamples: 4_000,
            seed: 999,
            min_blocks: 3,
            min_effect_pct: 0.0,
        },
    )
    .expect("noise analysis");

    assert_eq!(analysis.verdict, Verdict::Inconclusive);
    assert!(analysis.bonferroni_diff_ci.low <= 0.0 && analysis.bonferroni_diff_ci.high >= 0.0);
}

#[test]
fn bonferroni_family_wise_ci_widens_monotonically_with_family_size() {
    let pairs = vec![
        (1000.0, 960.0),
        (1020.0, 1050.0),
        (980.0, 910.0),
        (1050.0, 990.0),
        (1010.0, 1030.0),
        (995.0, 920.0),
        (1040.0, 985.0),
        (1005.0, 1025.0),
        (1030.0, 940.0),
        (990.0, 975.0),
        (1015.0, 930.0),
        (1000.0, 1040.0),
    ];

    let run = |family_size: usize| {
        analyze_paired_metric(
            &wall_input(&pairs),
            &StatsConfig {
                alpha: 0.05,
                family_size,
                bootstrap_resamples: 8_000,
                seed: 4242,
                min_blocks: 3,
                min_effect_pct: 0.0,
            },
        )
        .expect("bonferroni analysis")
    };

    let m1 = run(1);
    let m4 = run(4);
    let m8 = run(8);

    // At m = 1, Bonferroni equals nominal CI exactly.
    assert!((m1.bonferroni_diff_ci.level - 0.95).abs() < 1e-12);
    assert_eq!(m1.bonferroni_diff_ci.low, m1.nominal_diff_ci.low);
    assert_eq!(m1.bonferroni_diff_ci.high, m1.nominal_diff_ci.high);

    // Exact Bonferroni confidence levels.
    assert!((m4.bonferroni_diff_ci.level - (1.0 - 0.05 / 4.0)).abs() < 1e-12);
    assert!((m8.bonferroni_diff_ci.level - (1.0 - 0.05 / 8.0)).abs() < 1e-12);

    let w1 = m1.bonferroni_diff_ci.high - m1.bonferroni_diff_ci.low;
    let w4 = m4.bonferroni_diff_ci.high - m4.bonferroni_diff_ci.low;
    let w8 = m8.bonferroni_diff_ci.high - m8.bonferroni_diff_ci.low;
    assert!(w4 > w1, "m=4 width ({w4}) must strictly exceed m=1 width ({w1})");
    assert!(w8 >= w4, "m=8 width ({w8}) must be >= m=4 width ({w4})");
    assert!(m8.bonferroni_diff_ci.low <= m4.bonferroni_diff_ci.low);
    assert!(m8.bonferroni_diff_ci.high >= m4.bonferroni_diff_ci.high);
}

#[test]
fn edge_cases_zero_variance_tiny_samples_zero_baseline_and_min_effect_pct() {
    let cfg = StatsConfig {
        alpha: 0.05,
        family_size: 2,
        bootstrap_resamples: 1_000,
        seed: 7,
        min_blocks: 3,
        min_effect_pct: 0.0,
    };

    // 1. All-zero jank counts (zero variance, zero baseline) -> Inconclusive, ratio 1.0, zero NaN.
    let all_zero = vec![(0.0, 0.0); 6];
    let z = analyze_paired_metric(
        &PairedMetricInput {
            id: "jank_60hz_count",
            label: "Jank (>16.67ms)",
            unit: MetricUnit::Count,
            direction: MetricDirection::LowerIsBetter,
            pairs: &all_zero,
        },
        &cfg,
    )
    .expect("zero variance zero");
    assert_eq!(z.verdict, Verdict::Inconclusive);
    assert_eq!(z.paired_median_ratio, Some(1.0));
    assert_eq!(z.hodges_lehmann_diff, 0.0);

    // 2. Zero baseline transitioning to non-zero jank -> ratio is None (never Infinity/NaN), Regressed.
    let zero_to_jank = vec![(0.0, 2.0); 5];
    let j = analyze_paired_metric(
        &PairedMetricInput {
            id: "jank_60hz_count",
            label: "Jank (>16.67ms)",
            unit: MetricUnit::Count,
            direction: MetricDirection::LowerIsBetter,
            pairs: &zero_to_jank,
        },
        &cfg,
    )
    .expect("zero baseline to jank");
    assert_eq!(j.paired_median_ratio, None);
    assert_eq!(j.verdict, Verdict::Regressed);

    // 3. Zero-variance constant improvement -> Improved without NaN.
    let const_imp = vec![(1000.0, 800.0); 5];
    let ci = analyze_paired_metric(
        &PairedMetricInput {
            id: "hw_instructions",
            label: "HW Instructions",
            unit: MetricUnit::Instructions,
            direction: MetricDirection::LowerIsBetter,
            pairs: &const_imp,
        },
        &cfg,
    )
    .expect("constant improvement");
    assert_eq!(ci.verdict, Verdict::Improved);
    assert_eq!(ci.hodges_lehmann_diff, -200.0);

    // 4. Tiny sample (n = 1 and n = 2 < min_blocks = 3) -> forced Inconclusive with note, never panics.
    for tiny in [vec![(1000.0, 500.0)], vec![(1000.0, 500.0), (1000.0, 500.0)]] {
        let res = analyze_paired_metric(&wall_input(&tiny), &cfg).expect("tiny sample");
        assert_eq!(res.verdict, Verdict::Inconclusive);
        assert!(res.note.as_deref().is_some_and(|n| n.contains("insufficient paired blocks")));
    }

    // 5. Practical effect floor (`min_effect_pct = 5.0`) suppresses a tiny 1% shift.
    let small_shift = vec![(1000.0, 990.0); 8];
    let suppressed = analyze_paired_metric(
        &wall_input(&small_shift),
        &StatsConfig {
            min_effect_pct: 5.0,
            ..cfg
        },
    )
    .expect("min_effect_pct suppression");
    assert_eq!(suppressed.verdict, Verdict::Inconclusive);
    assert!(suppressed.note.as_deref().is_some_and(|n| n.contains("--min-effect-pct")));

    // 6. Hodges-Lehmann exact check on small vector [1, 2, 10]: Walsh averages = [1, 1.5, 2, 5.5, 6, 10] -> median 3.75.
    let mut scratch = Vec::new();
    let hl = hodges_lehmann_1sample(&[1.0, 2.0, 10.0], &mut scratch).expect("exact HL");
    assert!((hl - 3.75).abs() < 1e-12);
    assert_eq!(paired_median_ratio(&[(10.0, 15.0), (20.0, 20.0), (40.0, 50.0)], &mut scratch), Some(1.25));
}

#[test]
fn perf_event_attr_abi_multiplexing_and_errno_classification() {
    assert_eq!(std::mem::size_of::<PerfEventAttr>(), 112);

    let instr = PerfEventAttr::hardware_counter(PERF_COUNT_HW_INSTRUCTIONS, true);
    assert_eq!(instr.type_, PERF_TYPE_HARDWARE);
    assert_eq!(instr.size, 112);
    assert_eq!(instr.config, PERF_COUNT_HW_INSTRUCTIONS);
    assert_eq!(
        instr.read_format,
        PERF_FORMAT_TOTAL_TIME_ENABLED | PERF_FORMAT_TOTAL_TIME_RUNNING
    );
    let expected_flags = PERF_ATTR_FLAG_DISABLED
        | PERF_ATTR_FLAG_INHERIT
        | PERF_ATTR_FLAG_EXCLUDE_KERNEL
        | PERF_ATTR_FLAG_EXCLUDE_HV
        | PERF_ATTR_FLAG_ENABLE_ON_EXEC;
    assert_eq!(instr.flags, expected_flags);

    let cyc = PerfEventAttr::hardware_counter(PERF_COUNT_HW_CPU_CYCLES, false);
    assert_eq!(cyc.config, PERF_COUNT_HW_CPU_CYCLES);
    assert_eq!(cyc.flags & PERF_ATTR_FLAG_ENABLE_ON_EXEC, 0);

    // Multiplexing scaling edge cases.
    assert_eq!(scale_multiplexed_counter(1_000, 500, 0), None);
    assert_eq!(scale_multiplexed_counter(1_000, 500, 500), Some((1_000, false)));
    assert_eq!(scale_multiplexed_counter(1_000, 1_000, 500), Some((2_000, true)));
    assert_eq!(scale_multiplexed_counter(u64::MAX, u64::MAX, 1), Some((u64::MAX, true)));

    // Errno classification never panics and never fabricates hardware counters.
    assert!(matches!(
        classify_perf_errno(13),
        PerfCounterStatus::PermissionDenied { errno: 13, .. }
    ));
    assert!(matches!(
        classify_perf_errno(1),
        PerfCounterStatus::PermissionDenied { errno: 1, .. }
    ));
    assert!(matches!(
        classify_perf_errno(38),
        PerfCounterStatus::Unavailable { errno: 38, .. }
    ));

    // Host probe always returns a well-formed non-panicking status.
    let host_status = probe_perf_availability();
    assert!(!host_status.summary().is_empty());
    #[cfg(target_os = "macos")]
    assert!(matches!(
        host_status,
        PerfCounterStatus::UnsupportedPlatform { .. }
    ));
}

#[test]
fn frame_jank_parsing_percentiles_and_shell_word_splitting() {
    let json_ms = r#"{"frame_times_ms": [4.0, 6.0, 8.0, 9.0, 12.0, 17.5, 22.0]}"#;
    let frames_ns = parse_frame_times_ns_from_json(json_ms).expect("parse ms");
    assert_eq!(frames_ns.len(), 7);
    let summary =
        compute_frame_jank(&frames_ns, DEFAULT_JANK_60HZ_MS, DEFAULT_JANK_120HZ_MS).expect("jank");
    assert_eq!(summary.frame_count, 7);
    assert_eq!(summary.jank_60hz_count, 2); // 17.5, 22.0 > 16.67
    assert_eq!(summary.jank_120hz_count, 4); // 9.0, 12.0, 17.5, 22.0 > 8.33
    assert!((summary.p50_ns - 9_000_000.0).abs() < 1.0);
    assert!(summary.p99_ns >= summary.p95_ns);

    // Fallback extraction from trailing JSON line in noisy stdout.
    let noisy = "warmup complete\n{\"frames_us\": [5000, 10000, 20000]}\n";
    let extracted = extract_frame_times_ns(None, noisy, 1_000, false).expect("extract stdout");
    assert_eq!(extracted, vec![5_000_000.0, 10_000_000.0, 20_000_000.0]);

    // RSS normalization.
    assert_eq!(normalize_maxrss_to_bytes(10_485_760, true), 10_485_760);
    assert_eq!(normalize_maxrss_to_bytes(10_240, false), 10_485_760);
    assert_eq!(normalize_maxrss_to_bytes(-1, false), 0);

    // POSIX shell-word splitting.
    let spec = CommandSpec::parse(
        "./my_bench --label \"hello world\" --tag 'a b' --esc foo\\ bar",
        &["--extra".to_owned()],
    )
    .expect("parse command");
    assert_eq!(spec.program, "./my_bench");
    assert_eq!(
        spec.args,
        vec![
            "--label",
            "hello world",
            "--tag",
            "a b",
            "--esc",
            "foo bar",
            "--extra"
        ]
    );
    assert!(split_shell_words("'unterminated").is_err());
    assert!(split_shell_words("\"unterminated").is_err());
    assert!(CommandSpec::parse("   ", &[]).is_err());
}

#[test]
fn report_json_roundtrip_markdown_and_utc_formatting() {
    assert_eq!(format_unix_secs_utc(0), "1970-01-01T00:00:00Z");
    assert_eq!(format_unix_secs_utc(1_700_000_000), "2023-11-14T22:13:20Z");

    let analysis = analyze_paired_metric(
        &wall_input(&[
            (1_000_000.0, 800_000.0),
            (1_020_000.0, 810_000.0),
            (990_000.0, 795_000.0),
            (1_010_000.0, 805_000.0),
        ]),
        &StatsConfig {
            alpha: 0.05,
            family_size: 1,
            bootstrap_resamples: 1_000,
            seed: 1,
            min_blocks: 3,
            min_effect_pct: 0.0,
        },
    )
    .expect("analysis");

    let report = PairedBenchReport {
        schema_version: PAIRED_REPORT_SCHEMA_VERSION,
        verdict: Verdict::Improved,
        generated_at: "2026-12-27T16:00:00Z".to_owned(),
        machine: MachineInfo::deterministic(),
        config: PairedBenchConfigSummary {
            label_a: "main".to_owned(),
            label_b: "pr".to_owned(),
            cmd_a: "./bin_a".to_owned(),
            cmd_b: "./bin_b".to_owned(),
            blocks: 4,
            warmup_blocks: 1,
            randomize_blocks: false,
            seed: 1,
            alpha: 0.05,
            bonferroni_alpha: 0.05,
            family_size: 1,
            bootstrap_resamples: 1_000,
            min_blocks: 3,
            min_effect_pct: 0.0,
            timeout_secs: 120.0,
            jank_60hz_ms: DEFAULT_JANK_60HZ_MS,
            jank_120hz_ms: DEFAULT_JANK_120HZ_MS,
        },
        perf_counters: PerfCounterStatus::UnsupportedPlatform {
            os: "macos".to_owned(),
        },
        metrics: vec![analysis],
        blocks: Vec::new(),
        trials: Vec::new(),
    };

    let json = serde_json::to_string_pretty(&report).expect("serialize report");
    let parsed: PairedBenchReport = serde_json::from_str(&json).expect("deserialize report");
    assert_eq!(parsed.schema_version, report.schema_version);
    assert_eq!(parsed.verdict, report.verdict);
    assert_eq!(parsed.generated_at, report.generated_at);
    assert_eq!(parsed.machine, report.machine);
    assert_eq!(parsed.config, report.config);
    assert_eq!(parsed.perf_counters, report.perf_counters);
    assert_eq!(parsed.metrics.len(), 1);
    assert_eq!(parsed.metrics[0].id, report.metrics[0].id);
    assert_eq!(parsed.metrics[0].verdict, report.metrics[0].verdict);
    assert!(
        (parsed.metrics[0].hodges_lehmann_diff - report.metrics[0].hodges_lehmann_diff).abs()
            < 1e-12
    );
    assert!(
        (parsed.metrics[0].pct_change.expect("parsed pct")
            - report.metrics[0].pct_change.expect("orig pct"))
        .abs()
            < 1e-12
    );
    let re_json = serde_json::to_string_pretty(&parsed).expect("re-serialize report");
    let re_parsed: PairedBenchReport = serde_json::from_str(&re_json).expect("re-parse report");
    assert_eq!(re_parsed, parsed);

    let md = render_markdown(&report);
    assert!(md.contains("## Paired Release Benchmark — `IMPROVED`"));
    assert!(md.contains("| Wall Time |"));
    assert!(md.contains("Bonferroni α/m=0.05000"));

    let console = render_console(&report);
    assert!(console.contains("Paired Release Benchmark [IMPROVED]"));
    assert!(console.contains("Wall Time"));

    // Markdown escaping handles `|` and backticks safely in labels and code spans.
    let mut escaped_report = report;
    escaped_report.config.label_a = "main|v1`tag".to_owned();
    escaped_report.config.label_b = "pr|v2".to_owned();
    let escaped_md = render_markdown(&escaped_report);
    assert!(escaped_md.contains("| main\\|v1\\`tag (A) | pr\\|v2 (B) |"));
    assert!(escaped_md.contains("``main|v1`tag``"));
}

#[test]
fn exact_hl_above_64_bonferroni_tail_guard_perf_completeness_and_reserved_env() {
    // 1. Exact Hodges-Lehmann at n = 80 (> 64) never silently falls back to plain median.
    // 41 zeros + 39 tens: plain median is 0.0, whereas Walsh averages include 41*39 = 1599 pairs
    // of 5.0 and 39*40/2 = 780 pairs of 10.0 out of 3240 total -> exact HL is 5.0!
    let mut skewed = vec![0.0; 41];
    skewed.extend(std::iter::repeat_n(10.0, 39));
    let mut scratch = Vec::new();
    let hl = hodges_lehmann_1sample(&skewed, &mut scratch).expect("exact HL n=80");
    let plain_med = median_in_place(&mut skewed.clone()).expect("plain median");
    assert_eq!(plain_med, 0.0);
    assert!((hl - 5.0).abs() < 1e-12, "expected exact HL 5.0, got {hl}");

    // 2. MAX_BLOCKS and Bonferroni min_bootstrap_resamples guards reject under-resolved inputs.
    assert_eq!(min_bootstrap_resamples(0.05, 4), 160);
    let too_few = analyze_paired_metric(
        &wall_input(&[(100.0, 90.0), (105.0, 92.0), (98.0, 88.0), (102.0, 91.0)]),
        &StatsConfig {
            alpha: 0.05,
            family_size: 4,
            bootstrap_resamples: 100,
            ..StatsConfig::default()
        },
    )
    .expect_err("must reject bootstrap_resamples < 2*m/alpha");
    assert!(too_few.contains("must be >= 160"));

    let over_max = vec![(100.0, 90.0); MAX_BLOCKS + 1];
    assert!(analyze_paired_metric(&wall_input(&over_max), &StatsConfig::default()).is_err());

    // 3. Enabled perf counters with missing measured readings are never silently dropped.
    let mut sample_a = TrialSample {
        run_index: 0,
        block_index: 0,
        slot_in_block: 0,
        is_warmup: false,
        orientation: BlockOrientation::Abba,
        variant: BenchSide::A,
        wall_time_ns: 1_000,
        cpu_time_ns: Some(900),
        peak_rss_bytes: Some(4096),
        hw_instructions: None,
        hw_cycles: None,
        ipc: None,
        frame_jank: None,
    };
    let sample_b = TrialSample {
        run_index: 1,
        slot_in_block: 1,
        variant: BenchSide::B,
        ..sample_a.clone()
    };
    let err_empty = validate_metric_completeness(
        &[sample_a.clone(), sample_b.clone()],
        &PerfCounterStatus::Enabled { multiplexed: true },
    )
    .expect_err("enabled perf with zero readings must error");
    assert!(err_empty.contains("refusing to silently drop hardware counters"));

    sample_a.hw_instructions = Some(10_000);
    let err_partial = validate_metric_completeness(
        &[sample_a.clone(), sample_b.clone()],
        &PerfCounterStatus::Enabled { multiplexed: false },
    )
    .expect_err("partial hw_instructions dropout must error");
    assert!(err_partial.contains("hw_instructions") && err_partial.contains("refusing to silently drop"));

    // Enabled perf with instructions present but hw_cycles missing must also fail loudly.
    let mut sample_b_instr = sample_b;
    sample_b_instr.hw_instructions = Some(9_500);
    let err_cycles = validate_metric_completeness(
        &[sample_a, sample_b_instr],
        &PerfCounterStatus::Enabled { multiplexed: false },
    )
    .expect_err("missing hw_cycles when Enabled must error");
    assert!(err_cycles.contains("hw_cycles") && err_cycles.contains("refusing to silently drop"));

    // 4. Reserved `NV_BENCH_*` env vars are rejected cleanly.
    assert!(parse_env_pairs(&["FOO=bar".to_owned()]).is_ok());
    let env_err = parse_env_pairs(&["NV_BENCH_VARIANT=B".to_owned()]).expect_err("reserved env");
    assert!(env_err.contains("reserved"));
}
