//! Argument-validation unit tests for paired benchmarking (`--timeout-secs` bounds).

use super::{BenchPairedArgs, run_paired_bench};

fn dry_run_args(timeout_secs: f64) -> BenchPairedArgs {
    BenchPairedArgs {
        cmd_a: "./a".to_owned(),
        cmd_b: "./b".to_owned(),
        args_a: Vec::new(),
        args_b: Vec::new(),
        label_a: "baseline".to_owned(),
        label_b: "candidate".to_owned(),
        cwd: None,
        env_vars: Vec::new(),
        blocks: 1,
        warmup_blocks: 0,
        randomize_blocks: false,
        seed: 1,
        alpha: 0.05,
        bootstrap_resamples: 100,
        min_blocks: 1,
        min_effect_pct: 0.0,
        timeout_secs,
        jank_60hz_ms: 16.67,
        jank_120hz_ms: 8.33,
        treat_trial_as_frame: false,
        no_perf: true,
        json: None,
        markdown: None,
        dry_run: true,
        no_fail_on_regression: false,
    }
}

#[test]
fn huge_timeout_secs_is_rejected_without_duration_panic() {
    let err = run_paired_bench(&dry_run_args(1e300)).expect_err("1e300 must fail validation");
    assert!(
        err.contains("--timeout-secs must be finite"),
        "unexpected error: {err}"
    );

    let over_cap =
        run_paired_bench(&dry_run_args(86_400.1)).expect_err("timeout above 24h must fail");
    assert!(
        over_cap.contains("--timeout-secs must be finite"),
        "unexpected error: {over_cap}"
    );

    run_paired_bench(&dry_run_args(0.0)).expect("0 disables timeout");
    run_paired_bench(&dry_run_args(86_400.0)).expect("24h cap is allowed");
}
