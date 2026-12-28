//! Criterion benchmark for `nativeview-image-svg` registry setup and PNG inline encode path.

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use nativeview_backend_svg::SvgTableRegistry;
use nativeview_image::encode_rgba_png;
use nativeview_image_svg::register;

fn bench_image_svg(c: &mut Criterion) {
    let rgba = vec![0x88u8; 16 * 16 * 4];
    c.bench_function("image_svg/register_and_encode_png_16x16", |b| {
        b.iter(|| {
            let mut reg = SvgTableRegistry::default();
            register(black_box(&mut reg));
            black_box(encode_rgba_png(16, 16, black_box(&rgba)))
        })
    });
}

criterion_group!(benches, bench_image_svg);
criterion_main!(benches);
