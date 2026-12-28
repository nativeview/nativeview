//! Motion values at 120 Hz: a 100-source derived graph, drag updates, and timeline starts.

use std::hint::black_box;

use criterion::Criterion;
use nativeview_abi::ColorRgba;
use nativeview_motion::value::{
    with_repeat, with_spring, with_timing, ColorMapping, Extrapolation, Repeat, ScalarMapping,
};
use nativeview_motion::{
    DragAxis, DragConfig, DragController, EasingCurve, MotionValues, SpringSpec, StaggerFrom, Timeline,
};

/// Active nodes per scaling benchmark.
const NODES: usize = 100;

/// 100 sources ping-ponging forever, each followed by a spring, a mapped scalar, and a color:
/// one tick advances 400 values in topological order.
fn derived_graph(c: &mut Criterion) {
    let values = MotionValues::new();
    let scale = ScalarMapping::interpolate(&[0.0, 100.0], &[0.8, 1.2], Extrapolation::Clamp);
    let tint = ColorMapping::interpolate(&[0.0, 100.0], &[ColorRgba::BLACK, ColorRgba::WHITE], Extrapolation::Clamp);
    let mut followers = Vec::with_capacity(NODES);
    for i in 0..NODES {
        let x = values.create(0.0);
        x.animate(with_repeat(with_timing(100.0, 400 + i as u32, EasingCurve::EaseInOut), Repeat::Infinite, true));
        let follower = values.spring(x, SpringSpec::snappy());
        followers.push(follower.id());
        let _ = values.derived(follower, scale);
        let _ = values.derived_color(follower, tint);
    }
    c.bench_function("motion_value_graph_tick_100_sources", |b| {
        b.iter(|| black_box(values.tick(black_box(1.0 / 120.0))));
    });
    // Same graph with the duration requested for every moving follower. This measures
    // the cost avoided when a native frame needs only position and velocity.
    c.bench_function("motion_value_graph_tick_100_sources_forced_settle_queries", |b| {
        b.iter(|| {
            values.tick(black_box(1.0 / 120.0));
            values.with_arena_ref(|arena| {
                for &id in &followers {
                    if let Some(active) = arena.animation(id) {
                        black_box(active.duration_s());
                    }
                }
            });
        });
    });
    values.close();
}

/// One pointer sample of an active drag with rubber-banded bounds on both axes.
fn drag_update(c: &mut Criterion) {
    let values = MotionValues::new();
    let (x, y) = (values.create(0.0), values.create(0.0));
    let config = DragConfig::new().axis(DragAxis::Both).bounds_x(0.0, 300.0).bounds_y(0.0, 300.0);
    let mut drag = DragController::new(config, x, y);
    drag.begin();
    let mut t = 0.0f32;
    c.bench_function("motion_drag_update", |b| {
        b.iter(|| {
            // Sweeps through the bounds and both overscroll bands.
            t = if t > 600.0 { -300.0 } else { t + 3.0 };
            drag.update(black_box(t), black_box(-t));
        });
    });
}

/// Starting a 100-value staggered timeline (three steps per value, folded per value).
fn timeline_play(c: &mut Criterion) {
    let values = MotionValues::new();
    let items: Vec<_> = (0..NODES).map(|_| values.create(0.0)).collect();
    let tl = Timeline::new()
        .stagger_to(&items, 12, StaggerFrom::Center, |i| with_timing(1.0, 200 + i as u32, EasingCurve::EaseOut))
        .wait(40)
        .stagger_to(&items, 6, StaggerFrom::First, |_| with_spring(0.0, SpringSpec::bouncy()))
        .stagger_to(&items, 6, StaggerFrom::Last, |_| with_timing(0.5, 120, EasingCurve::Linear));
    c.bench_function("motion_timeline_play_100_values", |b| {
        b.iter(|| {
            tl.play();
            black_box(&tl);
        });
    });
    tl.stop();
}

/// Registers the motion value benchmarks.
pub fn bench(c: &mut Criterion) {
    derived_graph(c);
    drag_update(c);
    timeline_play(c);
}
