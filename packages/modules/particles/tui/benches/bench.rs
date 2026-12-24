use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_tui::TuiBackend;
use nativeview_engine::StoreBackend;
use nativeview_particles::{EmissionMode, ParticleSpec};
use nativeview_particles_tui::ParticlesTuiSystem;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{register_core_tables, Layout};

fn bench_particles_tui(c: &mut Criterion) {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut backend = TuiBackend::new(40, 16);
    backend.register_table_system(ParticlesTuiSystem::with_fixed_dt(1.0 / 60.0));
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT).width(Length::points(320.0)).height(Length::points(256.0));
    let n = tx.create();
    tx.edit::<Layout>(n).width(Length::points(320.0)).height(Length::points(256.0));
    ParticleSpec::confetti().mode(EmissionMode::Stream).count(32).apply_to(&mut tx, n);
    tx.set_children(NodeId::ROOT, &[n]);
    let mut cs = ChangeSet::default();
    tx.commit_into(&mut cs);
    backend.commit(&store, &cs).expect("the TUI backend takes the scene");
    backend.paint_with_store(&store);

    c.bench_function("particles_tui_paint", |b| {
        b.iter(|| {
            backend.paint_with_store(&store);
            black_box(backend.grid().cell_bg_rgba(10, 5));
        });
    });
}

criterion_group!(benches, bench_particles_tui);
criterion_main!(benches);
