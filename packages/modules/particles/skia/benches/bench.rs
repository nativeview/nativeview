use std::hint::black_box;
use std::time::Duration;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{CpuSkiaSurface, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_particles::{EmissionMode, ParticleSpec};
use nativeview_particles_skia::ParticlesSkiaSystem;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{register_core_tables, Layout};

fn bench_particles_skia(c: &mut Criterion) {
    register_core_tables();
    let sys = ParticlesSkiaSystem::new();
    let mut store = NodeStore::new();
    let mut backend = SkiaBackend::new();
    backend.register_table_system(sys.clone());
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 240.0, height: 180.0, scale_factor: 1.0 });
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT).width(Length::points(240.0)).height(Length::points(180.0));
    let n = tx.create();
    tx.edit::<Layout>(n).width(Length::points(240.0)).height(Length::points(180.0));
    ParticleSpec::confetti().mode(EmissionMode::Stream).count(48).apply_to(&mut tx, n);
    tx.set_children(NodeId::ROOT, &[n]);
    let mut cs = ChangeSet::default();
    tx.commit_into(&mut cs);
    backend.commit(&store, &cs).expect("benchmark setup");

    let mut surface = CpuSkiaSurface::new_with_scale(240, 180, 1.0).expect("benchmark setup");
    c.bench_function("particles_skia_warm_frame", |b| {
        b.iter(|| {
            sys.advance_test_clock(Duration::from_millis(16));
            let (scene, reg) = backend.scene_paint_parts();
            surface.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg))).expect("benchmark setup");
            black_box(sys.active_count(n));
        });
    });
}

criterion_group!(benches, bench_particles_skia);
criterion_main!(benches);
