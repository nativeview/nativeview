//! Criterion micro-benchmarks for `nativeview-motion` hot paths: closed-form spring steps, the
//! `MotionClock` slab tick, spring easing sampling, and 120 Hz frames with 100 active nodes
//! (declarative transitions, layout projection with shared elements, a motion value graph),
//! drag updates, and timeline starts.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
nativeview_test_support::install_counting_allocator!();

#[cfg(not(target_arch = "wasm32"))]
#[path = "bench/param_overrides.rs"]
mod param_overrides;
#[cfg(not(target_arch = "wasm32"))]
#[path = "bench/projection.rs"]
mod projection;
#[cfg(not(target_arch = "wasm32"))]
#[path = "bench/values.rs"]
mod values;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, BatchSize, Criterion};
    use nativeview_abi::NodeId;
    use nativeview_engine::Viewport;
    use nativeview_motion::{
        DeclarativeMotionTickHook, EasingCurve, Motion, MotionClock, SpringSpec, SpringState,
        TransitionProperty, TransitionSpec, Transitions,
    };
    use nativeview_store::wire::WireEncoder;
    use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
    use nativeview_tables::tables::{register_core_tables, Layout, Transform, Visual};
    use nv_runtime::{RuntimeBuilder, TickPriority};

    fn bench_motion(c: &mut Criterion) {
        let spec = SpringSpec::default();
        c.bench_function("motion_spring_60_steps", |b| {
            b.iter(|| {
                let mut state = SpringState::new(0.0, 1.0);
                for _ in 0..60 {
                    state.step(black_box(&spec), black_box(1.0 / 60.0));
                }
                black_box(state.value)
            });
        });

        let mut clock = MotionClock::new();
        for i in 1..=128u32 {
            let node = NodeId::new(i, 0);
            clock.animate_spring((node, TransitionProperty::Opacity), spec, 0.0, 1.0);
            clock.animate_transition(
                (node, TransitionProperty::BackgroundColor),
                TransitionSpec::all(10_000),
                0.0,
                1.0,
            );
        }
        // The clone is setup (not measured): each iteration ticks a fresh copy of 256 tracks.
        c.bench_function("motion_clock_tick_256_tracks", |b| {
            b.iter_batched_ref(
                || clock.clone(),
                |warm| {
                    warm.tick_with(black_box(1.0 / 120.0), |ev| {
                        black_box(ev);
                    });
                    black_box(warm.active_count())
                },
                BatchSize::SmallInput,
            );
        });

        let easing = EasingCurve::Spring(SpringSpec::bouncy());
        c.bench_function("motion_spring_easing_sample", |b| {
            b.iter(|| black_box(easing).sample(black_box(0.37)));
        });

        register_core_tables();
        let mut src = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut enc = WireEncoder::default();
        let mut buf = Vec::new();
        let mut nodes = Vec::with_capacity(100);
        {
            let mut tx = src.tx();
            for _ in 0..100 {
                let n = tx.create();
                tx.edit::<Layout>(n)
                    .width(Length::points(64.0))
                    .height(Length::points(32.0));
                tx.edit::<Visual>(n)
                    .opacity(0.1)
                    .background(Rgba::rgb(20, 40, 80));
                tx.edit::<Transform>(n).translate_x(0.0);
                tx.edit::<Motion>(n).transitions(Some(&Transitions::new([
                    TransitionSpec::all(60_000).easing(EasingCurve::EaseOut),
                ])));
                nodes.push(n);
            }
            tx.set_children(NodeId::ROOT, &nodes);
            tx.commit_into(&mut changes);
        }
        let mut rt = RuntimeBuilder::new()
            .viewport(Viewport {
                width: 800.0,
                height: 600.0,
                scale_factor: 2.0,
            })
            .build();
        let _ = rt
            .add_tick_hook_with_priority(
                TickPriority::MOTION,
                Box::new(DeclarativeMotionTickHook::new()),
            )
            .expect("add declarative motion hook");
        enc.encode(&src, &changes, &mut buf);
        rt.submit_nv02(&buf).expect("submit seed");
        {
            let mut tx = src.tx();
            for &n in &nodes {
                tx.edit::<Visual>(n)
                    .opacity(0.9)
                    .background(Rgba::rgb(220, 120, 60));
                tx.edit::<Transform>(n).translate_x(120.0);
            }
            tx.commit_into(&mut changes);
        }
        buf.clear();
        enc.encode(&src, &changes, &mut buf);
        rt.submit_nv02(&buf).expect("submit target");
        let _ = rt.tick_ex(1.0 / 120.0, 10).expect("warm");

        let mut now_ms = 20u64;
        c.bench_function("motion_declarative_runtime_tick_100_nodes", |b| {
            b.iter(|| {
                now_ms = now_ms.wrapping_add(1);
                let out = rt
                    .tick_ex(black_box(1.0 / 1000.0), black_box(now_ms))
                    .expect("tick");
                black_box(out)
            });
        });
    }

    criterion_group!(
        benches,
        bench_motion,
        crate::param_overrides::bench,
        crate::projection::bench,
        crate::values::bench
    );
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native::benches);
