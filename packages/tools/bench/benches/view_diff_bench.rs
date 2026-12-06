//! Tier-1 `view!` hot-reload differ benchmarks (`nativeview-cli` `view_diff`): Criterion latency
//! plus `CountingAlloc` allocation reporting per diff on the real studio `ui/chrome.rs` and a
//! synthetic 5,000-line `view!` file.
//!
//! Guards (the bench aborts otherwise): every scenario classifies as expected and every
//! 5k-line median stays `< 10 ms`.

use std::hint::black_box;
use std::path::Path;
use std::time::{Duration, Instant};

use criterion::{Criterion, criterion_group, criterion_main};
use nativeview_cli::view_diff::{ViewDiffOutcome, diff_view_source};
use nativeview_test_support::measure_process_allocs;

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

/// A `fn` per 10 lines, each a `view!` panel with typed style, text, and a press handler.
fn synthetic_view_source(lines: usize) -> String {
    let mut out = String::with_capacity(lines * 48);
    for i in 0..lines / 10 {
        out.push_str(&format!(
            "fn panel_{i}(count: Signal<i32>) -> impl View {{\n    view! {{\n        Column(style: TypedStyle::col().padding(8.0).gap(4.0).bg(ColorRgba::rgb(15, 23, 42))) {{\n            Text(\"Panel {i}\")\n            Node(test_id: \"panel-{i}\", opacity: 0.5)\n            Pressable(on_press: move |_| count.set(count.get() * 2)) {{\n                \"Press {i}\"\n            }}\n        }}\n    }}\n}}\n"
        ));
    }
    out
}

fn replace_last(src: &str, from: &str, to: &str) -> String {
    let at = src
        .rfind(from)
        .expect("replace_last pattern present in source");
    format!("{}{to}{}", &src[..at], &src[at + from.len()..])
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
        "{:<34} {:>6} {:>10} {:>12} {:>10}",
        "scenario", "class", "allocs", "bytes", "median"
    );
    for s in scenarios {
        let (outcome, used) = measure_process_allocs(|| diff(s));
        assert_eq!(classify(&outcome), s.expect, "{}: {outcome:?}", s.name);
        let med = median(|| {
            let t = Instant::now();
            black_box(diff(s));
            t.elapsed()
        });
        println!(
            "{:<34} {:>6} {:>10} {:>12} {:>10.1?}",
            s.name,
            format!("{:?}", s.expect),
            used.allocs,
            used.bytes,
            med
        );
        if s.name.starts_with("synthetic_5k") {
            assert!(
                med < Duration::from_millis(10),
                "{}: median {med:?} >= 10 ms",
                s.name
            );
        }
    }
}

fn bench_view_diff(c: &mut Criterion) {
    let scenarios = scenarios();
    verify_and_report(&scenarios);
    let mut group = c.benchmark_group("view_diff");
    for s in &scenarios {
        group.bench_function(s.name, |b| b.iter(|| black_box(diff(s))));
    }
    group.finish();
}

criterion_group!(benches, bench_view_diff);
criterion_main!(benches);
