use criterion::{criterion_group, criterion_main, Criterion};
use std::hint::black_box;
use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{CpuSkiaSurface, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_glass::GlassSpec;
use nativeview_glass_skia::GlassSkiaSystem;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{register_core_tables, Layout, Position, Visual};

fn bench_glass_skia(c: &mut Criterion) {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut backend = SkiaBackend::new();
    backend.register_table_system(GlassSkiaSystem::new());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 240.0,
            height: 140.0,
            scale_factor: 1.0,
        },
    );
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(240.0))
        .height(Length::points(140.0));
    tx.edit::<Visual>(NodeId::ROOT)
        .background(Rgba::rgb(30, 80, 160));
    let g = tx.create();
    tx.edit::<Layout>(g)
        .position(Position::Absolute)
        .inset_left(Length::points(30.0))
        .inset_top(Length::points(30.0))
        .width(Length::points(180.0))
        .height(Length::points(80.0));
    tx.edit::<Visual>(g).border_radius(24.0);
    GlassSpec::regular().interactive(true).apply_to(&mut tx, g);
    tx.set_children(NodeId::ROOT, &[g]);
    let mut cs = ChangeSet::default();
    tx.commit_into(&mut cs);
    backend.commit(&store, &cs).expect("benchmark setup");

    let mut surface = CpuSkiaSurface::new_with_scale(240, 140, 1.0).expect("benchmark setup");
    let (scene, reg) = backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
        .expect("benchmark setup");

    c.bench_function("glass_skia_warm_frame", |b| {
        b.iter(|| {
            let (scene, reg) = backend.scene_paint_parts();
            surface
                .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
                .expect("benchmark setup");
            black_box(());
        });
    });
}

criterion_group!(benches, bench_glass_skia);
criterion_main!(benches);
