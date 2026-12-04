//! End-to-end test proving off-tick [`MotionClock`] mutation wakes an idle `SurfaceRuntime`
//! through its bound [`SlotWaker`] with zero steady-state allocations.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use nativeview_engine::Viewport;
use nativeview_motion::{MotionRuntimeTickHook, SpringSpec, TransitionProperty};
use nv_runtime::{RuntimeBuilder, TickDemand, TickPriority};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{register_core_tables, Visual};

nativeview_test_support::install_counting_allocator!();

#[test]
fn off_tick_motion_clock_mutation_wakes_idle_surface_runtime_zero_alloc() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Visual>(n).opacity(0.0);
        tx.commit_into(&mut changes);
        n
    };
    let mut enc = WireEncoder::default();
    let mut bytes = Vec::new();
    enc.encode(&store, &changes, &mut bytes);

    let wakes = Arc::new(AtomicU32::new(0));
    let w = Arc::clone(&wakes);
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 300.0,
            height: 200.0,
            scale_factor: 1.0,
        })
        .build();
    rt.set_wake_callback(Arc::new(move || {
        w.fetch_add(1, Ordering::Relaxed);
    }));
    rt.submit_nv02(&bytes).expect("submit");

    let hook = MotionRuntimeTickHook::new();
    let clock = hook.clock();
    let (_id, slot_waker) = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook))
        .expect("add motion hook");
    clock.lock().expect("clock").bind_waker(slot_waker);

    // Runtime starts completely idle after initial tick.
    let o0 = rt.tick_ex(0.016, 100).expect("initial tick_ex");
    assert_eq!(o0.demand, TickDemand::Idle);
    assert_eq!(wakes.load(Ordering::Relaxed), 0);

    // Pre-allocate the track slot once, then verify off-tick retarget wakes with 0 allocations.
    clock
        .lock()
        .expect("clock")
        .set_immediate((node, TransitionProperty::Opacity), 0.0);
    assert_eq!(wakes.load(Ordering::Relaxed), 0, "set_immediate is settled and must not wake");

    let (_, wake_allocs) = nativeview_test_support::count_allocs(|| {
        clock.lock().expect("clock").animate_spring(
            (node, TransitionProperty::Opacity),
            SpringSpec::snappy(),
            0.0,
            1.0,
        );
    });
    assert_eq!(wake_allocs, 0, "off-tick retarget + SlotWaker::wake must be 0-alloc");
    assert_eq!(
        wakes.load(Ordering::Relaxed),
        1,
        "off-tick MotionClock mutation must wake idle SurfaceRuntime"
    );

    // Next tick_ex immediately steps the woken slot and reports NextFrame.
    let o1 = rt.tick_ex(1.0 / 60.0, 116).expect("active tick_ex");
    assert!(o1.changed, "motion step must publish new frame");
    assert_eq!(o1.demand, TickDemand::NextFrame);

    // Step until settled; demand transitions cleanly back to Idle.
    let mut settled = false;
    for i in 1u64..=300 {
        let o = rt.tick_ex(1.0 / 60.0, 116 + i * 16).expect("step");
        if o.demand == TickDemand::Idle {
            settled = true;
            break;
        }
    }
    assert!(settled, "spring must settle back to Idle");
}
