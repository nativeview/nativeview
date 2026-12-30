//! Criterion benchmark for `nativeview-backend-svg`: warm SVG export latency.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
#[path = "../tests/border_support/mod.rs"]
mod border_support;
#[cfg(not(target_arch = "wasm32"))]
#[path = "../tests/parity_support.rs"]
mod parity_support;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::{ColorRgba, SurfaceId};
    use nativeview_backend_svg::{SvgBackend, SvgExportOptions};
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
    use nativeview_tables::paint::{BackgroundFill, GradientStop};
    use nativeview_tables::tables::{
        BackgroundFillRes, BoxShadow, BoxShadows, CornerCurve, FlexDirection, Layout, Overflow,
        Visual,
    };

    fn bench_svg_export(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(960.0))
                .height(Length::points(540.0))
                .flex_direction(FlexDirection::Row);
            tx.edit::<Visual>(NodeId::ROOT)
                .background(Rgba::rgb(12, 14, 20));
            let grad = BackgroundFillRes(BackgroundFill::linear(
                180.0,
                vec![
                    GradientStop::new(0.0, ColorRgba::rgb(30, 34, 46)),
                    GradientStop::new(1.0, ColorRgba::rgb(16, 18, 26)),
                ],
            ));
            let shadows = BoxShadows(Arc::from([
                BoxShadow::new(0.0, 8.0, 18.0, Rgba::new(0, 0, 0, 96)),
                BoxShadow::new(0.0, 1.0, 0.0, Rgba::new(255, 255, 255, 20)).inset(),
            ]));
            let mut ids = Vec::new();
            for _ in 0..12 {
                let mut card = tx.spawn();
                card.edit::<Layout>()
                    .width(Length::points(72.0))
                    .height(Length::points(240.0));
                card.edit::<Visual>()
                    .background_fill(Some(&grad))
                    .border_radius(20.0)
                    .corner_curve(CornerCurve::Continuous)
                    .border_width(1.0)
                    .border_color(Rgba::new(255, 255, 255, 28))
                    .overflow_x(Overflow::Clip)
                    .overflow_y(Overflow::Clip)
                    .box_shadows(Some(&shadows));
                ids.push(card.id());
            }
            tx.set_children(NodeId::ROOT, &ids);
            tx.commit_into(&mut changes);
        }

        let mut backend = SvgBackend::new();
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 960.0,
                height: 540.0,
                scale_factor: 1.0,
            },
        );
        backend.commit(&store, &changes).expect("commit");

        let opts = SvgExportOptions::with_clear_color(ColorRgba::rgb(8, 10, 14));
        let mut out = String::with_capacity(64 * 1024);
        backend.export_svg_into_with_options(&store, opts, &mut out);

        c.bench_function("svg_warm_reexport_12_squircle_cards", |b| {
            b.iter(|| {
                backend.export_svg_into_with_options(black_box(&store), opts, &mut out);
                black_box(out.len())
            });
        });
    }

    fn bench_polygon_pens(c: &mut Criterion) {
        let mut group = c.benchmark_group("svg_warm_polygon_pens");
        for count in [65, 256, 1024, 4096] {
            let (mut backend, store) = super::border_support::Case::polygon(count, 0., true).prepare(1.);
            let mut out = backend.export_svg(&store);
            group.throughput(criterion::Throughput::Elements(count as u64));
            group.bench_function(count.to_string(), |b| {
                b.iter(|| {
                    backend.export_svg_into(black_box(&store), &mut out);
                    black_box(out.len())
                });
            });
        }
        group.finish();
    }

    fn bench_path_pens(c: &mut Criterion) {
        use super::border_support::{Case, cubic_ring, dense_pens, nested_rings};
        let mut group = c.benchmark_group("svg_path_pens");
        let single = [256, 1024, 4094].map(|n| (n, n.to_string(), 160., cubic_ring(n, 0.5)));
        let nested = [128, 256, 512].map(|n| (4 * n, format!("nested/{n}"), 1000., nested_rings(n, true)));
        let cubics = single.into_iter().chain(nested).map(|(count, name, size, shape)| {
            (count, name, Case::shape(size, size, shape, [1., 1., 12., 1.]))
        });
        let dense = dense_pens().map(|(count, name, case)| (count, name.to_string(), case));
        for (count, name, case) in cubics.chain(dense) {
            let (mut backend, store) = case.prepare(1.);
            let mut out = backend.export_svg(&store);
            group.throughput(criterion::Throughput::Elements(count as u64));
            group.bench_function(format!("warm/{name}"), |b| {
                b.iter(|| {
                    backend.export_svg_into(black_box(&store), &mut out);
                    black_box(out.len())
                });
            });
            group.bench_function(format!("cold/{name}"), |b| {
                b.iter_batched(|| case.prepare(1.), |(mut backend, store)| backend.export_svg(&store), criterion::BatchSize::SmallInput);
            });
        }
        group.finish();
    }

    criterion_group!(benches, bench_svg_export, bench_polygon_pens, bench_path_pens);
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native::benches);
