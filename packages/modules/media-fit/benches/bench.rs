//! Criterion micro-benchmarks for `nativeview-media-fit`: pure media placement (`compute_placement`,
//! `compute_placement_scaled`) and transform-matrix sampling classification
//! (`compute_matrix_sampling_flags`).

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_media_fit::{
    compute_matrix_sampling_flags, compute_placement, compute_placement_scaled, ImageFit,
};

fn bench_media_fit_placement(c: &mut Criterion) {
    let fits = [
        ImageFit::Cover,
        ImageFit::Contain,
        ImageFit::Fill,
        ImageFit::None,
        ImageFit::ScaleDown,
    ];

    c.bench_function("media_fit_compute_placement_all_fits", |b| {
        b.iter(|| {
            let mut acc = 0.0f32;
            for &fit in &fits {
                if let Some(p) = compute_placement(
                    black_box(12.0),
                    black_box(24.0),
                    black_box(320.0),
                    black_box(180.0),
                    black_box(1920),
                    black_box(1080),
                    black_box(fit),
                ) {
                    acc += p.dst_w + p.src_h;
                }
            }
            black_box(acc)
        });
    });

    c.bench_function("media_fit_compute_placement_scaled_all_fits", |b| {
        b.iter(|| {
            let mut acc = 0.0f32;
            for &fit in &fits {
                if let Some(p) = compute_placement_scaled(
                    black_box(0.0),
                    black_box(0.0),
                    black_box(400.0),
                    black_box(300.0),
                    black_box(3840),
                    black_box(2160),
                    black_box(960),
                    black_box(540),
                    black_box(fit),
                ) {
                    acc += p.dst_x + p.src_w;
                }
            }
            black_box(acc)
        });
    });

    c.bench_function("media_fit_matrix_sampling_flags", |b| {
        b.iter(|| {
            black_box(compute_matrix_sampling_flags(
                black_box(2.0),
                black_box(0.0),
                black_box(0.0),
                black_box(2.0),
                black_box(0.0),
                black_box(0.0),
                black_box(1.0),
                black_box(320.0),
                black_box(180.0),
                black_box(1280.0),
                black_box(720.0),
                black_box(true),
            ))
        });
    });
}

criterion_group!(benches, bench_media_fit_placement);
criterion_main!(benches);
