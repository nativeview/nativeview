//! Cost of validating a close reason and selecting a retry window.
#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use criterion::{Criterion, Throughput};
    use nativeview_websocket::{Retry, valid_close};
    use std::hint::black_box;

    let mut criterion = Criterion::default().configure_from_args();
    let policy = Retry {
        initial_ms: 250,
        limit_ms: 30000,
        attempts: 12,
    };
    criterion.bench_function("socket/retry", |b| {
        b.iter(|| policy.delay(black_box(7), black_box(0x70000000)))
    });
    let mut group = criterion.benchmark_group("socket/close");
    for reason in ["done".to_owned(), "€".repeat(41), "😀".repeat(31)] {
        group.throughput(Throughput::Bytes(reason.len() as u64));
        group.bench_function(reason.len().to_string(), |b| {
            b.iter(|| valid_close(black_box(4000), black_box(&reason)))
        });
    }
    group.finish();
    criterion.final_summary();
}
#[cfg(target_arch = "wasm32")]
fn main() {}
