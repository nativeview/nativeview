use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion, Throughput};
use nativeview_interop::{ChannelPayload, NvChannelBus, PayloadEncoding, SurfaceId};

fn bench_channel_bus(c: &mut Criterion) {
    let mut group = c.benchmark_group("interop/channel_bus");
    let payload = ChannelPayload::from_slice(&[0xAB; 64]);

    for &subs in &[1usize, 8, 64] {
        let mut bus = NvChannelBus::new();
        let ch_id = bus
            .ensure_channel("bench.telemetry")
            .expect("ensure bench channel");
        let counter = Arc::new(AtomicUsize::new(0));
        for i in 0..subs {
            let c_ref = Arc::clone(&counter);
            bus.subscribe_by_id(ch_id, Some(SurfaceId::new(i as u32 + 1, 0)), false, move |msg| {
                c_ref.fetch_add(msg.as_bytes().len(), Ordering::Relaxed);
            })
            .expect("subscribe bench channel");
        }

        group.throughput(Throughput::Elements(subs as u64));
        group.bench_with_input(BenchmarkId::new("publish_subscribers", subs), &subs, |b, _| {
            b.iter(|| {
                let delivered = bus
                    .publish_by_id(
                        ch_id,
                        Some(SurfaceId::ROOT),
                        PayloadEncoding::Binary,
                        payload.clone(),
                        false,
                    )
                    .expect("publish bench channel message");
                black_box(delivered)
            });
        });
    }

    group.finish();
}

criterion_group!(interop_benches, bench_channel_bus);
criterion_main!(interop_benches);
