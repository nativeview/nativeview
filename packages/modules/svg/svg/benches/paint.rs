//! Benchmark for `nativeview-svg-export` embedding `SvgPicture` nodes into `SvgBackend`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::SurfaceId;
    use nativeview_backend_svg::SvgBackend;
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
    use nativeview_svg::{Svg, SvgPicture};
    use nativeview_tables::tables::Layout;

    fn bench_svg_export_plugin(c: &mut Criterion) {
        let icon = SvgPicture::from_stroked_paths(24.0, 24.0, 2.0, &["M4 12 L10 18 L20 6"]);
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(256.0))
                .height(Length::points(64.0));
            let mut ids = Vec::new();
            for _ in 0..8 {
                let mut n = tx.spawn();
                n.edit::<Layout>()
                    .width(Length::points(24.0))
                    .height(Length::points(24.0));
                n.edit::<Svg>()
                    .picture(Some(&icon))
                    .tint(Some(Rgba::rgb(255, 180, 0)));
                ids.push(n.id());
            }
            tx.set_children(NodeId::ROOT, &ids);
            tx.commit_into(&mut changes);
        }
        let mut backend = SvgBackend::new();
        nativeview_svg_export::register_on(&mut backend);
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 256.0,
                height: 64.0,
                scale_factor: 1.0,
            },
        );
        backend.commit(&store, &changes).expect("commit");
        let mut out = String::with_capacity(8192);
        backend.export_svg_into(&store, &mut out);

        c.bench_function("svg_export_embed_8_icons", |b| {
            b.iter(|| {
                backend.export_svg_into(black_box(&store), &mut out);
                black_box(out.len())
            });
        });
    }

    criterion_group!(benches, bench_svg_export_plugin);
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native::benches);
