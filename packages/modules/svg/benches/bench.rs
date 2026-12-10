//! Criterion micro-benchmarks for `nativeview-svg`: SVG path parsing, `FlatResource` flat-word
//! encoding/validation/view iteration, and inline SVG emission.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use nativeview_store::{FlatResource, ResourceStore, ValidatedWords};
    use nativeview_svg::{
        compute_svg_content_hash, parse_svg_path_data, ColorRgba, FillRule, Paint, SvgPicture,
        VectorShape,
    };

    const ICON_PATH: &str = "M12 2 L15.09 8.26 L22 9.27 L17 14.14 L18.18 21.02 L12 17.77 L5.82 21.02 L7 14.14 L2 9.27 L8.91 8.26 Z M6 10 C8 6 16 6 18 10 Q12 16 6 10 Z";

    fn bench_svg_hot_paths(c: &mut Criterion) {
        c.bench_function("svg_parse_path_data", |b| {
            b.iter(|| {
                let cmds = parse_svg_path_data(black_box(ICON_PATH));
                black_box(cmds.len())
            });
        });

        let cmds = Arc::from(parse_svg_path_data(ICON_PATH));
        let pic = SvgPicture::new(
            (0.0, 0.0, 24.0, 24.0),
            vec![
                VectorShape {
                    path: Arc::clone(&cmds),
                    fill: Some(Paint::CURRENT_COLOR),
                    stroke: Some(Paint::Color(ColorRgba::rgb(12, 24, 48))),
                    stroke_width: 1.5,
                    stroke_cap: nativeview_svg::StrokeCap::Round,
                    stroke_join: nativeview_svg::StrokeJoin::Round,
                    fill_rule: FillRule::EvenOdd,
                    fill_gradient: None,
                    stroke_gradient: None,
                    stroke_dash: None,
                },
                VectorShape {
                    path: cmds,
                    fill: None,
                    stroke: Some(Paint::CurrentColor { alpha: 128 }),
                    stroke_width: 1.0,
                    stroke_cap: nativeview_svg::StrokeCap::Round,
                    stroke_join: nativeview_svg::StrokeJoin::Round,
                    fill_rule: FillRule::NonZero,
                    fill_gradient: None,
                    stroke_gradient: None,
                    stroke_dash: None,
                },
            ],
        );

        let mut words = Vec::with_capacity(256);
        assert!(pic.write_words(&mut words));
        let static_words: &'static [u32] = Box::leak(words.clone().into_boxed_slice());
        let baked_pic = SvgPicture::from_static_words_const(static_words);
        let mut svg_out = String::with_capacity(512);

        c.bench_function("svg_flat_resource_encode_validate_and_view", |b| {
            b.iter(|| {
                words.clear();
                let ok = black_box(&pic).write_words(&mut words);
                debug_assert!(ok);
                let vw = ValidatedWords::<SvgPicture>::try_new(&words).expect("valid SvgPicture");
                let view = SvgPicture::view(vw);
                svg_out.clear();
                view.write_svg_children_into(None, &mut svg_out);
                black_box((view.content_hash(), svg_out.len()))
            });
        });

        let shapes = pic.shapes();
        c.bench_function("svg_compute_content_hash", |b| {
            b.iter(|| {
                black_box(compute_svg_content_hash(
                    black_box(pic.view_box),
                    black_box(&shapes),
                ))
            });
        });

        let mut warm_baked = ResourceStore::default();
        let _ = warm_baked.intern(&baked_pic);
        c.bench_function("svg_intern_baked_static_warm", |b| {
            b.iter(|| {
                let id = warm_baked.intern(black_box(&baked_pic));
                warm_baked.release(id);
                black_box(id)
            });
        });

        let mut warm_dynamic = ResourceStore::default();
        let _ = warm_dynamic.intern(&pic);
        c.bench_function("svg_intern_dynamic_shapes_warm", |b| {
            b.iter(|| {
                let id = warm_dynamic.intern(black_box(&pic));
                warm_dynamic.release(id);
                black_box(id)
            });
        });

        c.bench_function("svg_intern_baked_static_cold", |b| {
            b.iter(|| {
                let mut rs = ResourceStore::default();
                black_box(rs.intern(black_box(&baked_pic)))
            });
        });

        c.bench_function("svg_intern_dynamic_shapes_cold", |b| {
            b.iter(|| {
                let mut rs = ResourceStore::default();
                black_box(rs.intern(black_box(&pic)))
            });
        });
    }

    criterion_group!(benches, bench_svg_hot_paths);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
