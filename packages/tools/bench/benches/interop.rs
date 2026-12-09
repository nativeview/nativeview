use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion, Throughput};
use nativeview_interop::{
    ChannelPayload, FrameworkKind, InteropRuntime, IntrinsicSize, LayoutProposal,
    MeasurableSurface, NvChannelBus, PayloadEncoding, SizeConstraints, SurfaceEnvironment,
    SurfaceId,
};

struct BenchTextSurface {
    chars: usize,
    char_width: f32,
    line_height: f32,
}

impl MeasurableSurface for BenchTextSurface {
    fn measure(&self, constraints: SizeConstraints) -> IntrinsicSize {
        let single_line_w = self.chars as f32 * self.char_width;
        let width = if constraints.has_bounded_width() {
            single_line_w.min(constraints.max_w).max(constraints.min_w)
        } else {
            single_line_w.max(constraints.min_w)
        };
        let chars_per_line = (width / self.char_width).floor().max(1.0) as usize;
        let lines = self.chars.div_ceil(chars_per_line).max(1);
        IntrinsicSize::new(width, lines as f32 * self.line_height)
    }
}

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

fn bench_intrinsic_layout_negotiation(c: &mut Criterion) {
    let mut group = c.benchmark_group("interop/intrinsic_layout");

    let mut runtime = InteropRuntime::new();
    let surf = runtime
        .register_root(FrameworkKind::Nv, "TextCard", SurfaceEnvironment::default())
        .expect("register text card surface");
    let surface = BenchTextSurface {
        chars: 140,
        char_width: 8.5,
        line_height: 20.0,
    };

    let proposal = LayoutProposal::new(SizeConstraints::loose(320.0, 600.0), 3.0);
    // Warm cache entry
    runtime
        .layout
        .negotiate_surface(surf, &surface, proposal)
        .expect("warm layout cache");

    group.bench_function("cached_hit", |b| {
        b.iter(|| {
            black_box(
                runtime
                    .layout
                    .negotiate_surface(surf, &surface, black_box(proposal))
                    .expect("cached layout negotiate"),
            )
        });
    });

    group.bench_function("uncached_measure_and_snap", |b| {
        let mut width = 200.0f32;
        b.iter(|| {
            width = 200.0 + ((width - 199.0) % 240.0);
            runtime.layout.invalidate_surface(surf);
            let p = LayoutProposal::new(SizeConstraints::loose(width, 600.0), 3.0);
            black_box(
                runtime
                    .layout
                    .negotiate_surface(surf, &surface, p)
                    .expect("uncached layout negotiate"),
            )
        });
    });

    group.finish();
}

criterion_group!(
    interop_benches,
    bench_channel_bus,
    bench_intrinsic_layout_negotiation
);
criterion_main!(interop_benches);
