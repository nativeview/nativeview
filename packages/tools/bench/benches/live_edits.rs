//! What `nv dev` does with every save, and with every step of a value that somebody drags: compare the
//! source of the build with that of now (`nativeview_edit::live_edits`). Criterion latency plus
//! `CountingAlloc` allocation reporting on the real studio `ui/chrome.rs` and on a synthetic 5,000-line
//! `view!` file.
//!
//! Guards (the bench aborts otherwise): every scenario comes out as expected, and the median for 5,000
//! lines stays `< 10 ms`.

use std::hint::black_box;
use std::path::Path;
use std::time::{Duration, Instant};

use criterion::{Criterion, criterion_group, criterion_main};
use nativeview_edit::{LiveEdit, NeedsBuild, live_edits};
use nativeview_test_support::measure_process_allocs;
use nativeview_test_support::view_fixtures::{replace_last, synthetic_view_source};

nativeview_test_support::install_counting_allocator!();

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Expect {
    Nothing,
    Edit,
    Build,
}

struct Scenario {
    name: &'static str,
    old: String,
    new: String,
    expect: Expect,
}

type Outcome = Result<Vec<LiveEdit>, NeedsBuild>;

fn classify(outcome: &Outcome) -> Expect {
    match outcome {
        Ok(edits) if edits.is_empty() => Expect::Nothing,
        Ok(_) => Expect::Edit,
        Err(_) => Expect::Build,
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
            Expect::Edit,
        ),
        s(
            "ui_chrome/comment_noop",
            &ui,
            ui.replacen("view! {", "view! { // probe\n", 1),
            Expect::Nothing,
        ),
        s(
            "synthetic_5k/text_edit_last",
            &big,
            replace_last(&big, "\"Press ", "\"Tap "),
            Expect::Edit,
        ),
        s(
            "synthetic_5k/style_edit_last",
            &big,
            replace_last(&big, "padding(8.0)", "padding(12.5)"),
            Expect::Edit,
        ),
        s(
            "synthetic_5k/comment_noop",
            &big,
            replace_last(&big, "opacity: 0.5)", "opacity: 0.5) // probe"),
            Expect::Nothing,
        ),
        s(
            "synthetic_5k/logic_edit_last",
            &big,
            replace_last(&big, "count.get() * 2", "count.get() + 2"),
            Expect::Build,
        ),
    ]
}

fn diff(s: &Scenario) -> Outcome {
    live_edits(black_box(&s.old), black_box(&s.new))
}

fn median(mut run: impl FnMut() -> Duration) -> Duration {
    let mut samples: Vec<Duration> = (0..30).map(|_| run()).collect();
    samples.sort_unstable();
    samples[samples.len() / 2]
}

/// Checks the outcome and the latency of each scenario, and prints them with the allocations.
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
        "{:<34} {:>8} {:>10} {:>12} {:>10}",
        "scenario", "class", "allocs", "bytes", "median"
    );
    for s in scenarios {
        let (outcome, used) = measure_process_allocs(|| diff(s));
        assert_eq!(classify(&outcome), s.expect, "{}: {outcome:?}", s.name);
        let med = median(|| {
            let t = Instant::now();
            black_box(diff(s)).ok();
            t.elapsed()
        });
        println!(
            "{:<34} {:>8} {:>10} {:>12} {:>10.1?}",
            s.name,
            format!("{:?}", s.expect),
            used.allocs,
            used.bytes,
            med
        );
        let limit = Duration::from_millis(10);
        assert!(!s.name.starts_with("synthetic_5k") || med < limit, "{}: median {med:?} >= {limit:?}", s.name);
    }
}

fn bench_live_edits(c: &mut Criterion) {
    let scenarios = scenarios();
    verify_and_report(&scenarios);
    let mut group = c.benchmark_group("live_edits");
    for s in &scenarios {
        group.bench_function(s.name, |b| b.iter(|| black_box(diff(s)).ok()));
    }
    group.finish();
}

criterion_group!(benches, bench_live_edits);
criterion_main!(benches);
