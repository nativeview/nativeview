//! Criterion micro-benchmarks for `nativeview-svg-skia`: recording an SVG into a Skia picture, the warm
//! `SvgCache` lookup, and replaying the picture onto a CPU Skia raster.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_store::{FlatResource, ValidatedWords};
    use nativeview_svg::{ColorRgba, SvgPicture};
    use nativeview_svg_skia::{SvgCache, record_svg_picture};
    use skia_safe::surfaces;

    const STAR_PATH: &str = "M12 2 L15.09 8.26 L22 9.27 L17 14.14 L18.18 21.02 L12 17.77 L5.82 21.02 L7 14.14 L2 9.27 L8.91 8.26 Z";

    fn bench_svg_skia_hot_paths(c: &mut Criterion) {
        let pic = SvgPicture::from_paths(24.0, 24.0, &[STAR_PATH]);
        let mut words = Vec::new();
        assert!(pic.write_words(&mut words));
        let vw = ValidatedWords::<SvgPicture>::try_new(&words).expect("valid SvgPicture");
        let view = SvgPicture::view(vw);
        let tint = Some(ColorRgba::rgb(24, 144, 255));

        c.bench_function("svg_skia_record_picture", |b| {
            b.iter(|| black_box(record_svg_picture(black_box(view), black_box(tint))));
        });

        let cache = SvgCache::new(64, 1024 * 1024);
        let recorded = cache.get_or_record(view, tint).expect("recorded");
        c.bench_function("svg_skia_cache_warm_hit", |b| {
            b.iter(|| black_box(cache.get_or_record(black_box(view), black_box(tint))));
        });

        for size in [24i32, 64, 256] {
            let mut surface = surfaces::raster_n32_premul((size, size)).expect("raster surface");
            let scale = size as f32 / 24.0;
            c.bench_function(&format!("svg_skia_replay_{size}x{size}"), |b| {
                b.iter(|| {
                    let canvas = surface.canvas();
                    canvas.save();
                    canvas.scale((scale, scale));
                    canvas.draw_picture(black_box(&recorded), None, None);
                    canvas.restore();
                });
            });
        }
    }

    criterion_group!(benches, bench_svg_skia_hot_paths);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
