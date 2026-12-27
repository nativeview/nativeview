//! `CountingAlloc` guard: steady-state `MotionClock` ticks and lookups allocate nothing.


use nativeview_abi::NodeId;
use nativeview_engine::{FrameTickHook, TickDemand};
use nativeview_motion::{
    MotionClock, MotionKey, MotionRuntimeTickHook, SpringSpec, TransitionProperty, TransitionSpec,
};
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{register_core_tables, Layout as NvLayout, Visual};

use nativeview_test_support::count_allocs;

#[test]
fn steady_state_ticks_and_retargets_allocate_nothing() {
    let (_, probe) = count_allocs(|| std::hint::black_box(Vec::<u8>::with_capacity(8)));
    assert!(probe >= 1, "the counting allocator observes allocations");

    let mut clock = MotionClock::new();
    for i in 1..=64u32 {
        let node = NodeId::new(i, 0);
        clock.animate_spring((node, TransitionProperty::Opacity), SpringSpec::snappy(), 0.0, 1.0);
        clock.animate_transition((node, TransitionProperty::Transform), TransitionSpec::all(10_000), 0.0, 1.0);
    }
    let key = MotionKey::from((NodeId::new(7, 0), TransitionProperty::Opacity));
    let (completions, allocs) = count_allocs(|| {
        let mut completions = 0;
        for _ in 0..120 {
            clock.tick_with(1.0 / 120.0, |_| completions += 1);
            // Retargeting an existing key reuses its slot.
            clock.animate_spring(key, SpringSpec::snappy(), 0.0, 0.5);
            std::hint::black_box(clock.value(&key));
        }
        completions
    });
    assert!(completions > 0, "springs settled during the measured ticks");
    assert_eq!(allocs, 0, "steady-state MotionClock ticks, lookups and retargets allocate");
}

#[test]
fn motion_runtime_tick_hook_idle_and_active_are_zero_alloc() {
    register_core_tables();
    let (_, probe) = count_allocs(|| std::hint::black_box(Vec::<u8>::with_capacity(8)));
    assert!(probe >= 1, "CountingAlloc must observe allocations");

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Visual>(n).opacity(0.0).border_radius(0.0);
        tx.edit::<NvLayout>(n)
            .width(Length::points(50.0))
            .height(Length::points(40.0))
            .padding_top(Length::points(4.0))
            .padding_right(Length::points(4.0))
            .padding_bottom(Length::points(4.0))
            .padding_left(Length::points(4.0))
            .row_gap(Length::points(2.0))
            .column_gap(Length::points(2.0));
        tx.commit_into(&mut changes);
        n
    };

    let mut hook = MotionRuntimeTickHook::new();
    let clock = hook.clock();

    // Warm one empty transaction so `ChangeSet` and `NodeStore` scratch vectors have steady capacity.
    {
        let mut tx = store.tx();
        assert_eq!(hook.tick(&mut tx, 1.0 / 60.0, 100), TickDemand::Idle);
        tx.commit_into(&mut changes);
    }

    // 1. Idle `MotionRuntimeTickHook` = 0 allocs.
    let (_, idle_allocs) = count_allocs(|| {
        for i in 0u64..32 {
            let mut tx = store.tx();
            assert_eq!(hook.tick(&mut tx, 1.0 / 60.0, 116 + i * 16), TickDemand::Idle);
            tx.commit_into(&mut changes);
            assert!(changes.is_empty());
        }
    });
    assert_eq!(idle_allocs, 0, "idle MotionRuntimeTickHook must perform 0 heap allocations");

    // 2. Active `MotionRuntimeTickHook` driving all 6 supported properties = 0 allocs!
    {
        let mut c = clock.lock().expect("clock lock");
        c.animate_spring((node, TransitionProperty::Opacity), SpringSpec::snappy(), 0.0, 1.0);
        c.animate_spring((node, TransitionProperty::BorderRadius), SpringSpec::snappy(), 0.0, 16.0);
        c.animate_spring((node, TransitionProperty::Width), SpringSpec::snappy(), 50.0, 200.0);
        c.animate_spring((node, TransitionProperty::Height), SpringSpec::snappy(), 40.0, 120.0);
        c.animate_spring((node, TransitionProperty::Padding), SpringSpec::snappy(), 4.0, 16.0);
        c.animate_spring((node, TransitionProperty::Gap), SpringSpec::snappy(), 2.0, 12.0);
    }
    // Warm one active commit so `ChangeSet` dirty buffers reach steady capacity.
    {
        let mut tx = store.tx();
        assert_eq!(hook.tick(&mut tx, 1.0 / 60.0, 1000), TickDemand::NextFrame);
        tx.commit_into(&mut changes);
        assert!(!changes.is_empty());
    }

    let (steps, active_allocs) = count_allocs(|| {
        let mut steps = 0usize;
        for i in 0u64..32 {
            let mut tx = store.tx();
            if hook.tick(&mut tx, 1.0 / 60.0, 1016 + i * 16) == TickDemand::NextFrame {
                steps += 1;
            }
            tx.commit_into(&mut changes);
        }
        steps
    });
    assert!(steps > 0, "active MotionRuntimeTickHook must advance live tracks");
    assert_eq!(active_allocs, 0, "active MotionRuntimeTickHook must perform 0 heap allocations");
}

#[test]
fn engine_node_and_rect_channels_step_and_retarget_allocate_nothing() {
    use nativeview_abi::ColorRgba;
    use nativeview_motion::engine::{
        rect_axis_specs, ChannelMask, ChannelValues, NodeChannels, RectChannels,
    };
    use nativeview_motion::MotionPreference;
    use nativeview_tables::transform::Transform2D;

    let spec = TransitionSpec::spring(TransitionProperty::All, SpringSpec::gentle());
    let a = ChannelValues::default();
    let b = ChannelValues {
        background: ColorRgba::rgb(200, 100, 50),
        border_color: ColorRgba::WHITE,
        border_radius: 12.0,
        opacity: 0.25,
        text_color: ColorRgba::rgb(9, 9, 200),
        transform: Transform2D { translate_x: 80.0, rotate_deg: 30.0, ..Transform2D::IDENTITY },
        corners: nativeview_motion::engine::CornerValue {
            shape: Some(nativeview_tables::shape::RectShape::uniform(16.0, nativeview_tables::shape::CornerKind::Scoop)),
            authored: true,
        },
        filter: [nativeview_tables::filter::Filter::Blur(12.0), nativeview_tables::filter::Filter::Saturate(2.0)].into(),
        backdrop_filter: [nativeview_tables::filter::Filter::Blur(20.0)].into(),
    };
    let mask = ChannelMask::differing(&a, &b);
    let specs = rect_axis_specs(|_| Some(spec));
    let mut nodes = [NodeChannels::default(); 64];
    let mut rects = [RectChannels::default(); 64];
    let pref = MotionPreference::Full;
    let (moved, allocs) = count_allocs(|| {
        let mut moved = 0usize;
        for (n, r) in nodes.iter_mut().zip(rects.iter_mut()) {
            n.retarget(mask, true, &a, &b, |_| Some(spec), pref);
            r.retarget([0.0; 4], [50.0, 20.0, 100.0, 40.0], &specs, pref);
            n.clear_just_started();
            r.clear_just_started();
        }
        for frame in 0..240u32 {
            for (n, r) in nodes.iter_mut().zip(rects.iter_mut()) {
                if frame == 30 {
                    let cur = n.overlay(b);
                    n.retarget(mask, true, &cur, &a, |_| Some(spec), pref);
                    r.retarget([50.0, 20.0, 100.0, 40.0], [10.0, 0.0, 60.0, 30.0], &specs, pref);
                    n.clear_just_started();
                    r.clear_just_started();
                    assert!(n.has_active() && r.is_active(), "frame-30 retarget keeps animating");
                }
                let late = usize::from(frame >= 30);
                moved += late * usize::from(n.step(1.0 / 120.0, pref).moved());
                moved += late * usize::from(r.step(1.0 / 120.0, pref).0);
                std::hint::black_box(n.overlay(a));
            }
        }
        moved
    });
    // After the frame-30 retarget, both channel sets of all 64 nodes keep advancing (>= 30 frames).
    assert!(moved >= 64 * 2 * 30, "retargeted channels kept advancing: {moved}");
    assert!(nodes.iter().all(|n| !n.has_active()), "node channels settle by frame 240");
    assert!(rects.iter().all(|r| !r.is_active()), "rect channels settle by frame 240");
    assert_eq!(nodes[0].overlay(a), a);
    assert_eq!(allocs, 0, "engine channel retarget/step/overlay must not allocate");
}

#[test]
fn target_flight_pool_launch_and_ticks_allocate_nothing() {
    use nativeview_motion::{FlightLaunch, FlightPoint, MotionValues, TargetFlightPool, TargetFlightSpec};

    let (_, probe) = count_allocs(|| std::hint::black_box(Vec::<u8>::with_capacity(8)));
    assert!(probe >= 1, "CountingAlloc must observe allocations");

    let values = MotionValues::new();
    let pool = TargetFlightPool::new(values, 8, TargetFlightSpec::pop_and_fly());

    // Warm one full launch + tick cycle so arena scratch buffers are at steady capacity.
    pool.launch(FlightLaunch::new(FlightPoint::new(100.0, 240.0), FlightPoint::new(340.0, 420.0)));
    for _ in 0..10 {
        values.tick(1.0 / 120.0);
    }

    let (launches, allocs) = count_allocs(|| {
        let mut count = 0u32;
        for i in 0..32u32 {
            // Exercise diagonal arcs, near-vertical bow, and reduced-motion launches across wraparounds.
            let target = match i % 3 {
                0 => FlightPoint::new(340.0, 420.0),
                1 => FlightPoint::new(104.0, 460.0), // near-vertical bow
                _ => FlightPoint::new(40.0, 80.0),   // up-left arc
            };
            let mut launch = FlightLaunch::new(FlightPoint::new(100.0, 240.0), target);
            if i % 7 == 0 {
                launch = launch.with_reduced_motion(true);
            }
            let id = pool.launch(launch);
            assert!(id > 0);
            count += 1;
            for _ in 0..4 {
                values.tick(1.0 / 120.0);
            }
        }
        while values.tick(1.0 / 120.0) {}
        count
    });
    assert_eq!(launches, 32);
    assert_eq!(allocs, 0, "steady-state TargetFlightPool::launch and MotionValues::tick must allocate 0 bytes");
}
