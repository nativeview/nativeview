use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_web::WebTableSystem;
use nativeview_particles::ParticleSpec;
use nativeview_particles_web::ParticlesWebSystem;
use nativeview_store::{ChangeSet, NodeStore};

fn bench_particles_web(c: &mut Criterion) {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    ParticleSpec::confetti().apply_to(&mut tx, n);
    tx.commit_into(&mut ChangeSet::default());

    let sys = ParticlesWebSystem::new();
    let mut css = String::with_capacity(128);
    c.bench_function("particles_web_inline_css", |b| {
        b.iter(|| {
            css.clear();
            sys.write_inline_css(&store, black_box(n), &mut css);
            black_box(css.len());
        });
    });
}

criterion_group!(benches, bench_particles_web);
criterion_main!(benches);
