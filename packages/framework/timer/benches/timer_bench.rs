//! `nativeview-timer` hot paths: arming a sleep on first poll and cancelling it by drop (a tooltip hover
//! in then out before the delay elapses), the `sleep_ms(0)` fast path, and a burst of 64 armed
//! sleeps cancelled together (pointer sweeping across a toolbar of tooltip triggers).

use std::future::Future;
use std::hint::black_box;
use std::pin::pin;
use std::task::{Context, Waker};

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_timer::sleep_ms;

fn bench_timer(c: &mut Criterion) {
    let mut cx = Context::from_waker(Waker::noop());
    let mut g = c.benchmark_group("nativeview_timer");

    g.bench_function("arm_then_cancel", |b| {
        b.iter(|| {
            let mut s = pin!(sleep_ms(black_box(60_000)));
            let _ = black_box(s.as_mut().poll(&mut cx));
        });
    });

    g.bench_function("zero_delay_ready", |b| {
        b.iter(|| {
            let mut s = pin!(sleep_ms(black_box(0)));
            let _ = black_box(s.as_mut().poll(&mut cx));
        });
    });

    g.bench_function("arm_64_then_cancel", |b| {
        b.iter(|| {
            let mut sleeps: Vec<_> = (0..64).map(|i| Box::pin(sleep_ms(60_000 + i))).collect();
            for s in &mut sleeps {
                let _ = black_box(s.as_mut().poll(&mut cx));
            }
            drop(sleeps);
        });
    });
    g.finish();
}

criterion_group!(benches, bench_timer);
criterion_main!(benches);
