use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_particles::{ParticlePool, ParticleSpec};

fn bench_particles(c: &mut Criterion) {
    for count in [256u16, 512u16] {
        let cfg = ParticleSpec::confetti()
            .count(count)
            .lifetime_ms(10_000)
            .burst_seq(1)
            .to_config();
        let mut pool = ParticlePool::with_salt(13);
        pool.sync_config(&cfg, 640.0, 480.0);

        c.bench_function(&format!("particle_pool_step_{count}"), |b| {
            b.iter(|| {
                if pool.active_count() < usize::from(count) {
                    pool.spawn_burst(&cfg, 640.0, 480.0);
                }
                let demand = pool.step(black_box(&cfg), black_box(1.0 / 60.0), 640.0, 480.0);
                black_box((demand, pool.active_count()))
            });
        });
    }
}

criterion_group!(benches, bench_particles);
criterion_main!(benches);
