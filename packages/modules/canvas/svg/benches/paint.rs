//! Benchmark for `nativeview-canvas-svg` replaying `DrawList` nodes into `SvgBackend`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::{ColorRgba, SurfaceId};
    use nativeview_backend_svg::SvgBackend;
    use nativeview_canvas::{Canvas, DrawListRecorder};
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::Layout;

    fn bench_canvas_svg_plugin(c: &mut Criterion) {
        let mut rec = DrawListRecorder::new();
        rec.clear(ColorRgba::rgb(12, 16, 24));
        for i in 0..8 {
            let f = i as f32;
            rec.fill_rounded_rect(4.0 + f * 12.0, 6.0, 10.0, 28.0, 3.0, ColorRgba::rgb(245, 158, 11));
        }
        rec.stroke_polyline(
            &[(4.0, 44.0), (32.0, 20.0), (64.0, 38.0), (96.0, 14.0)],
            2.0,
            ColorRgba::WHITE,
        );
        let dl = rec.finish();

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(128.0))
                .height(Length::points(64.0));
            tx.edit::<Canvas>(NodeId::ROOT).draw_list(Some(&dl));
            tx.commit_into(&mut changes);
        }
        let mut backend = SvgBackend::new();
        nativeview_canvas_svg::register_on(&mut backend);
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 128.0,
                height: 64.0,
                scale_factor: 1.0,
            },
        );
        backend.commit(&store, &changes).expect("commit");
        let mut out = String::with_capacity(8192);
        backend.export_svg_into(&store, &mut out);

        c.bench_function("canvas_svg_replay_draw_list", |b| {
            b.iter(|| {
                backend.export_svg_into(black_box(&store), &mut out);
                black_box(out.len())
            });
        });
    }

    criterion_group!(benches, bench_canvas_svg_plugin);
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native::benches);
