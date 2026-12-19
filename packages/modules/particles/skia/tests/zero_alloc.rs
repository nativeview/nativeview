//! Zero-allocation steady-state guard (`CountingAlloc == 0`) for [`ParticlesSkiaSystem`]
//! warm particle stepping and painting.

use nativeview_backend_skia::SkiaBackend;
use nativeview_particles::{ParticleSpec, Particles};
use nativeview_particles_skia::{paint_pool_onto_canvas, ParticlesSkiaSystem};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{register_core_tables, Layout};
use nativeview_test_support::measure_allocs;
use skia_safe::surfaces;

nativeview_test_support::install_counting_allocator!();

#[test]
fn warm_particle_pool_step_and_skia_draw_zero_rust_alloc() {
    let cfg = ParticleSpec::confetti()
        .count(128)
        .lifetime_ms(2000)
        .burst_seq(1)
        .to_config();
    let mut pool = nativeview_particles::ParticlePool::with_salt(11);
    pool.sync_config(&cfg, 320.0, 240.0);

    let mut surface = surfaces::raster_n32_premul((320, 240)).expect("raster surface");
    // Warm up Skia internal caches once.
    pool.step(&cfg, 1.0 / 60.0, 320.0, 240.0);
    paint_pool_onto_canvas(surface.canvas(), &pool, &cfg, 320.0, 240.0);

    let (_, stats) = measure_allocs(|| {
        for _ in 0..30 {
            pool.step(&cfg, 1.0 / 60.0, 320.0, 240.0);
            paint_pool_onto_canvas(surface.canvas(), &pool, &cfg, 320.0, 240.0);
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "warm Skia confetti stepping & drawing must perform 0 Rust heap allocations, got {stats:?}"
    );
}

#[test]
fn skia_system_idle_node_not_time_varying() {
    register_core_tables();
    let sys = ParticlesSkiaSystem::new();
    let mut backend = SkiaBackend::new();
    backend.register_table_system(sys.clone());

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.edit::<Layout>(n)
        .width(Length::points(200.0))
        .height(Length::points(120.0));
    ParticleSpec::confetti().burst_seq(0).apply_to(&mut tx, n);
    tx.set_children(NodeId::ROOT, &[n]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    assert!(store.has::<Particles>(n));
    assert!(!nativeview_backend_skia::SkiaTableSystem::is_time_varying(
        &sys, &store, n
    ));
}
