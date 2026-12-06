//! Criterion micro-benchmarks for `nativeview-physics` closed-form solvers.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_physics::{
        CubicBezier, DecaySpec, DecayState, EasingCurve, RubberBandSpec, SmoothWheelSpec,
        SpringSpec, SpringState, StepPosition, VelocityTracker, VelocityTrackerConfig,
    };

    fn bench_physics(c: &mut Criterion) {
        let under = SpringSpec::bouncy();
        let critical = SpringSpec::from_omega(18.0);
        let over = SpringSpec::from_damping_ratio(2.0, 0.35);

        c.bench_function("physics_spring_underdamped_60_steps", |b| {
            b.iter(|| {
                let mut st = SpringState::new(0.0, 100.0);
                for _ in 0..60 {
                    st.step(black_box(&under), black_box(1.0 / 60.0));
                }
                black_box(st.value)
            });
        });

        c.bench_function("physics_spring_critical_60_steps", |b| {
            b.iter(|| {
                let mut st = SpringState::with_velocity(80.0, -40.0, 0.0);
                for _ in 0..60 {
                    st.step(black_box(&critical), black_box(1.0 / 120.0));
                }
                black_box(st.value)
            });
        });

        c.bench_function("physics_spring_overdamped_60_steps", |b| {
            b.iter(|| {
                let mut st = SpringState::new(0.0, 100.0);
                for _ in 0..60 {
                    st.step(black_box(&over), black_box(1.0 / 60.0));
                }
                black_box(st.value)
            });
        });

        let decay = DecaySpec::apple();
        c.bench_function("physics_decay_60_steps", |b| {
            b.iter(|| {
                let mut st = DecayState::new(0.0, 2400.0);
                for _ in 0..60 {
                    st.step(black_box(&decay), black_box(1.0 / 120.0));
                }
                black_box((st.value, st.velocity))
            });
        });

        let rb = RubberBandSpec::APPLE;
        c.bench_function("physics_rubber_band_roundtrip", |b| {
            b.iter(|| {
                let vis = rb.forward(black_box(145.0), black_box(400.0));
                black_box(rb.inverse(vis, black_box(400.0)))
            });
        });

        let wheel = SmoothWheelSpec::apple();
        c.bench_function("physics_smooth_wheel_60_steps", |b| {
            b.iter(|| {
                let mut pos = 0.0_f32;
                for _ in 0..60 {
                    let (next, _) = wheel.step(pos, black_box(240.0), black_box(1.0 / 120.0));
                    pos = next;
                }
                black_box(pos)
            });
        });

        c.bench_function("physics_velocity_tracker_64_samples", |b| {
            b.iter(|| {
                let mut tracker = VelocityTracker::new(VelocityTrackerConfig::SCROLL);
                tracker.start(1000);
                for i in 1..=64u64 {
                    tracker.record_at(black_box(12.5), 1000 + i * 8);
                }
                black_box(tracker.velocity())
            });
        });

        let bezier = CubicBezier::new(0.34, 1.56, 0.64, 1.0);
        let step_curve = EasingCurve::steps(8, StepPosition::JumpEnd);
        c.bench_function("physics_easing_cubic_bezier_and_step", |b| {
            b.iter(|| {
                let a = black_box(bezier).evaluate(black_box(0.37));
                let c_val = black_box(step_curve).evaluate(black_box(0.37));
                black_box(a + c_val)
            });
        });
    }

    criterion_group!(benches, bench_physics);
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native::benches);
