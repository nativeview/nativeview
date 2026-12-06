//! Tier-1 `view!` hot-reload differ benchmarks (`nativeview-cli` `view_diff`): Criterion latency
//! plus `CountingAlloc` allocation reporting per diff on the real studio `ui/chrome.rs` and a
//! synthetic 5,000-line `view!` file, for both paths:
//! - `cold`: [`diff_view_source`] lexes and indexes both texts (one-shot tools and tests).
//! - `warm`: the `nv dev` watch loop's steady state, diffing the new text against a cached
//!   [`ViewSource`] baseline and indexing it in recycled [`ViewIndex`] buffers.
//!
//! Guards (the bench aborts otherwise): every scenario classifies as expected, every cold 5k-line
//! median stays `< 10 ms`, and every warm 5k-line median `< 2 ms`.

use std::hint::black_box;
use std::path::Path;
use std::time::{Duration, Instant};

use criterion::{Criterion, criterion_group, criterion_main};
use nativeview_cli::view_diff::{ViewDiffOutcome, ViewIndex, ViewSource, diff_view_source};
use nativeview_test_support::measure_process_allocs;
use nativeview_test_support::view_fixtures::{replace_last, synthetic_view_source};

nativeview_test_support::install_counting_allocator!();

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Expect {
    NoOp,
    Tier1,
    Tier2,
}

struct Scenario {
    name: &'static str,
    old: String,
    new: String,
    expect: Expect,
}

fn classify(outcome: &ViewDiffOutcome) -> Expect {
    match outcome {
        ViewDiffOutcome::NoOp => Expect::NoOp,
        ViewDiffOutcome::Tier1Patch { .. } => Expect::Tier1,
        ViewDiffOutcome::NeedsRebuild { .. } => Expect::Tier2,
    }
}

fn scenarios() -> Vec<Scenario> {
    let ui_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../examples/studio-workspace/src/ui/chrome.rs");
    let ui =
        std::fs::read_to_string(&ui_path).expect("read examples/studio-workspace ui/chrome.rs");
    let big = synthetic_view_source(5_000);
    let s = |name, old: &String, new: String, expect| Scenario {
        name,
        old: old.clone(),
        new,
        expect,
    };
    vec![
        s(
            "ui_chrome/text_edit",
            &ui,
            ui.replacen("\"LOCAL-FIRST | NV\"", "\"LOCAL-FIRST | LIVE\"", 1),
            Expect::Tier1,
        ),
        s(
            "ui_chrome/comment_noop",
            &ui,
            ui.replacen("view! {", "view! { // probe\n", 1),
            Expect::NoOp,
        ),
        s(
            "synthetic_5k/text_edit_last",
            &big,
            replace_last(&big, "\"Press ", "\"Tap "),
            Expect::Tier1,
        ),
        s(
            "synthetic_5k/style_edit_last",
            &big,
            replace_last(&big, "padding(8.0)", "padding(12.5)"),
            Expect::Tier1,
        ),
        s(
            "synthetic_5k/comment_noop",
            &big,
            replace_last(&big, "opacity: 0.5)", "opacity: 0.5) // probe"),
            Expect::NoOp,
        ),
        s(
            "synthetic_5k/logic_edit_last",
            &big,
            replace_last(&big, "count.get() * 2", "count.get() + 2"),
            Expect::Tier2,
        ),
    ]
}

fn diff(s: &Scenario) -> ViewDiffOutcome {
    diff_view_source(
        black_box("src/bench.rs"),
        black_box(&s.old),
        black_box(&s.new),
        black_box(1),
    )
}

/// Warm watch-loop state of one scenario: the cached baseline plus recycled index buffers.
struct Warm {
    base: ViewSource,
    spare: ViewIndex,
}

impl Warm {
    fn new(s: &Scenario) -> Self {
        let mut warm = Self {
            base: ViewSource::lexed(s.old.clone(), ViewIndex::default()),
            spare: ViewIndex::default(),
        };
        // Sizes the recycled tables and parses the baseline's edited body once.
        warm.save(s);
        warm
    }

    /// One save: copy the new text (the watch loop reads it from disk), lex, diff, recycle.
    fn save(&mut self, s: &Scenario) -> ViewDiffOutcome {
        let new = ViewSource::lexed(black_box(s.new.clone()), std::mem::take(&mut self.spare));
        let outcome = self.base.diff(black_box("src/bench.rs"), &new, black_box(1));
        self.spare = new.into_index().unwrap_or_default();
        outcome
    }
}

fn median(mut run: impl FnMut() -> Duration) -> Duration {
    let mut samples: Vec<Duration> = (0..30).map(|_| run()).collect();
    samples.sort_unstable();
    samples[samples.len() / 2]
}

/// Classification and latency guards plus allocation report, printed as a summary table.
fn verify_and_report(scenarios: &[Scenario]) {
    let ((), sanity) = measure_process_allocs(|| {
        let probe = black_box(vec![1u8; 64]);
        black_box(probe.as_ptr());
    });
    assert!(
        sanity.allocs > 0,
        "CountingAlloc did not observe heap allocation"
    );

    println!(
        "{:<34} {:>5} {:>6} {:>10} {:>12} {:>10}",
        "scenario", "path", "class", "allocs", "bytes", "median"
    );
    let row = |s: &Scenario, path: &str, outcome: ViewDiffOutcome, used: nativeview_test_support::AllocStats, med: Duration, limit: Duration| {
        assert_eq!(classify(&outcome), s.expect, "{} ({path}): {outcome:?}", s.name);
        println!(
            "{:<34} {:>5} {:>6} {:>10} {:>12} {:>10.1?}",
            s.name,
            path,
            format!("{:?}", s.expect),
            used.allocs,
            used.bytes,
            med
        );
        if s.name.starts_with("synthetic_5k") {
            assert!(med < limit, "{} ({path}): median {med:?} >= {limit:?}", s.name);
        }
    };
    for s in scenarios {
        let (outcome, used) = measure_process_allocs(|| diff(s));
        let med = median(|| {
            let t = Instant::now();
            black_box(diff(s));
            t.elapsed()
        });
        row(s, "cold", outcome, used, med, Duration::from_millis(10));

        let mut warm = Warm::new(s);
        let (outcome, used) = measure_process_allocs(|| warm.save(s));
        let med = median(|| {
            let t = Instant::now();
            black_box(warm.save(s));
            t.elapsed()
        });
        row(s, "warm", outcome, used, med, Duration::from_millis(2));
    }
}

fn bench_view_diff(c: &mut Criterion) {
    let scenarios = scenarios();
    verify_and_report(&scenarios);
    let mut group = c.benchmark_group("view_diff");
    for s in &scenarios {
        group.bench_function(format!("cold/{}", s.name), |b| b.iter(|| black_box(diff(s))));
        let mut warm = Warm::new(s);
        group.bench_function(format!("warm/{}", s.name), |b| {
            b.iter(|| black_box(warm.save(s)))
        });
    }
    group.finish();
}

criterion_group!(benches, bench_view_diff);
criterion_main!(benches);
