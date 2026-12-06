//! `diff_rgba` over a 1280x720 frame: the identical-row fast path and the YIQ + anti-aliasing
//! path with two masks.

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use nativeview_golden::{GoldenDiffConfig, MaskRegion, RgbaImage, diff_rgba};

fn split_frame() -> RgbaImage {
    let mut img = RgbaImage::new(1280, 720, [15, 23, 42, 255]);
    img.fill_rect(640, 0, 1280, 720, [241, 245, 249, 255]);
    img
}

fn bench_diff_720p(c: &mut Criterion) {
    let expected = split_frame();
    let identical = expected.clone();
    let strict = GoldenDiffConfig::strict();
    c.bench_function("golden_diff_720p_strict_identical", |b| {
        b.iter(|| diff_rgba(black_box(expected.view()), black_box(identical.view()), &strict, None).expect("diff"))
    });

    let mut aa = expected.clone();
    aa.fill_rect(640, 0, 641, 720, [128, 134, 146, 255]);
    aa.fill_rect(16, 16, 176, 48, [255, 120, 40, 200]);
    aa.fill_rect(1100, 660, 1260, 704, [56, 189, 248, 180]);
    let yiq = GoldenDiffConfig::cross_os_perceptual()
        .with_mask(MaskRegion::new(16, 16, 160, 32))
        .with_mask(MaskRegion::new(1100, 660, 160, 44));
    c.bench_function("golden_diff_720p_yiq_aa_2_masks", |b| {
        b.iter(|| diff_rgba(black_box(expected.view()), black_box(aa.view()), &yiq, None).expect("diff"))
    });
    let mut diff_out = RgbaImage::new(1280, 720, [0; 4]);
    c.bench_function("golden_diff_720p_yiq_aa_2_masks_with_diff_image", |b| {
        b.iter(|| diff_rgba(expected.view(), aa.view(), &yiq, Some(&mut diff_out)).expect("diff"))
    });
}

criterion_group!(benches, bench_diff_720p);
criterion_main!(benches);
