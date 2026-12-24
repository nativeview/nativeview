//! Skia plugin paint-path benchmarks (`[INV:bench-and-alloc-guards]`): canvas `DrawList` and SVG
//! nodes rendered through `SkiaCanvasRenderer` on a CPU raster `CpuSkiaSurface`.

#[path = "scenes.rs"]
mod scenes;

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_skia::CpuSkiaSurface;
use nativeview_svg::SvgPicture;
use scenes::{
    bench_case, canvas_fixture, complex_picture, record_chart, record_stress, svg_fixture,
    RecordContent, STAR,
};

nativeview_test_support::install_counting_allocator!();

fn make_cpu(w: u32, h: u32) -> CpuSkiaSurface {
    CpuSkiaSurface::new(w, h).expect("CpuSkiaSurface")
}

fn bench_canvas(c: &mut Criterion) {
    let contents: [(&str, RecordContent); 2] =
        [("chart", record_chart), ("stress5k", record_stress)];
    for (name, content) in contents {
        for size in [32.0f32, 256.0, 1024.0] {
            let id = format!("{name}_{size}");
            bench_case(
                c,
                "skia_plugin/canvas_recorded",
                &id,
                canvas_fixture(size, content, false, make_cpu),
            );
        }
    }
    bench_case(
        c,
        "skia_plugin/canvas_direct",
        "chart_256",
        canvas_fixture(256.0, record_chart, true, make_cpu),
    );
}

fn bench_svg(c: &mut Criterion) {
    let icon = SvgPicture::from_paths(24.0, 24.0, &[STAR]);
    for size in [16.0f32, 24.0, 48.0] {
        bench_case(
            c,
            "skia_plugin/svg_icons64",
            &format!("{size}"),
            svg_fixture(black_box(&icon), 64, size, make_cpu),
        );
    }
    let complex = complex_picture();
    for size in [64.0f32, 256.0, 1024.0] {
        bench_case(
            c,
            "skia_plugin/svg_complex",
            &format!("{size}"),
            svg_fixture(black_box(&complex), 1, size, make_cpu),
        );
    }
}

criterion_group!(benches, bench_canvas, bench_svg);
criterion_main!(benches);
