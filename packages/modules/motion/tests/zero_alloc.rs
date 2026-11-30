//! `CountingAlloc` guard: steady-state `MotionClock` ticks and lookups allocate nothing.

use nve_abi::NodeId;
use nve_motion::{MotionClock, MotionKey, SpringSpec, TransitionProperty, TransitionSpec};

use nve_test_support::count_allocs;
nve_test_support::install_counting_allocator!();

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
