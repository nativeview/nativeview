//! Criterion benchmarks for `nativeview-math`: parsing, spoken-text generation, 2D TeX box
//! layout, vector SVG rendering, and warm reusable-buffer speech/SVG emission.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_math::{
        MathDisplayMode, MathLayoutConfig, MathSvgConfig, layout_math, math_to_spoken_text,
        math_to_spoken_text_into, parse_math, render_math_box_svg_into, render_math_svg,
    };

    const QUADRATIC: &str = r"x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}";
    const SERIES: &str = r"\sum_{n=0}^{\infty} \frac{f^{(n)}(a)}{n!}(x - a)^n = \int_0^\infty e^{-t} \cos(\omega t)\,dt";
    const MATRIX: &str = r"\begin{pmatrix} \cos\theta & -\sin\theta \\ \sin\theta & \cos\theta \end{pmatrix} \begin{bmatrix} x \\ y \end{bmatrix}";

    pub fn bench_math(c: &mut Criterion) {
        c.bench_function("parse_quadratic", |b| {
            b.iter(|| black_box(parse_math(black_box(QUADRATIC))));
        });
        c.bench_function("parse_series", |b| {
            b.iter(|| black_box(parse_math(black_box(SERIES))));
        });
        c.bench_function("parse_matrix", |b| {
            b.iter(|| black_box(parse_math(black_box(MATRIX))));
        });

        let parsed_series = parse_math(SERIES);
        c.bench_function("speech_series_owned", |b| {
            b.iter(|| black_box(math_to_spoken_text(black_box(&parsed_series.ast))));
        });

        let mut speech_buf = String::with_capacity(512);
        math_to_spoken_text_into(&parsed_series.ast, &mut speech_buf);
        c.bench_function("speech_series_reuse_buf", |b| {
            b.iter(|| {
                math_to_spoken_text_into(black_box(&parsed_series.ast), &mut speech_buf);
                black_box(speech_buf.len())
            });
        });

        let layout_cfg = MathLayoutConfig {
            font_size: 18.0,
            display: MathDisplayMode::Display,
        };
        c.bench_function("layout_series", |b| {
            b.iter(|| black_box(layout_math(black_box(&parsed_series.ast), &layout_cfg)));
        });

        let svg_cfg = MathSvgConfig::default();
        c.bench_function("render_svg_series", |b| {
            b.iter(|| black_box(render_math_svg(black_box(&parsed_series.ast), &svg_cfg)));
        });

        let laid = layout_math(&parsed_series.ast, &layout_cfg);
        let spoken = math_to_spoken_text(&parsed_series.ast);
        let mut svg_buf = String::with_capacity(8192);
        render_math_box_svg_into(&laid, &spoken, &svg_cfg, &mut svg_buf);
        c.bench_function("render_svg_reuse_buf", |b| {
            b.iter(|| {
                render_math_box_svg_into(black_box(&laid), &spoken, &svg_cfg, &mut svg_buf);
                black_box(svg_buf.len())
            });
        });
    }

    criterion_group!(benches, bench_math);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
