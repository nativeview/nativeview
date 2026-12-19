//! Zero-allocation guards (`CountingAlloc == 0`) for [`ParticlePool`] burst spawning, stepping
//! 256/512 particles per frame, and returning to `TickDemand::Idle` at rest.

use nativeview_particles::{EmissionMode, ParticlePool, ParticleSpec, TickDemand};
use nativeview_test_support::measure_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn burst_and_step_512_particles_zero_alloc() {
    let cfg = ParticleSpec::confetti()
        .count(512)
        .lifetime_ms(800)
        .burst_seq(1)
        .to_config();
    let mut pool = ParticlePool::with_salt(7);

    let (peak, stats) = measure_allocs(|| {
        assert!(pool.sync_config(&cfg, 400.0, 300.0));
        let peak = pool.active_count();
        for _ in 0..90 {
            let _ = pool.step(&cfg, 1.0 / 60.0, 400.0, 300.0);
        }
        peak
    });

    assert_eq!(peak, 512);
    assert_eq!(pool.active_count(), 0);
    assert_eq!(pool.tick_demand(), TickDemand::Idle);
    assert_eq!(
        stats.allocs, 0,
        "burst + 90 frames of 512 particles must perform zero heap allocations, got {stats:?}"
    );
}

#[test]
fn continuous_stream_and_idle_transition_zero_alloc() {
    let mut cfg = ParticleSpec::sparkles()
        .mode(EmissionMode::Stream)
        .birth_rate(60.0)
        .lifetime_ms(500)
        .to_config();
    let mut pool = ParticlePool::with_salt(99);

    let (demand_end, stats) = measure_allocs(|| {
        pool.sync_config(&cfg, 360.0, 240.0);
        for _ in 0..45 {
            let _ = pool.step(&cfg, 1.0 / 60.0, 360.0, 240.0);
        }
        cfg.mode = EmissionMode::Burst;
        let mut demand = TickDemand::NextFrame;
        for _ in 0..60 {
            demand = pool.step(&cfg, 1.0 / 60.0, 360.0, 240.0);
        }
        demand
    });

    assert_eq!(demand_end, TickDemand::Idle);
    assert_eq!(pool.active_count(), 0);
    assert_eq!(
        stats.allocs, 0,
        "streaming + idle drain must perform zero heap allocations, got {stats:?}"
    );
}
