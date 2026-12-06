//! `CountingAlloc` guard: steady-state `nv.native_component` row + props reads make zero heap allocations.

mod support;

use std::hint::black_box;

use nativeview_native_component::{NativeComponent, NativeComponentProps};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn native_component_steady_state_is_zero_alloc() {
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 allocation");

    let (store, node) = support::store_with_row("RNCSlider", &[1, 2, 3, 4, 5]);
    let (sum, allocs) = count_allocs(|| {
        (0..64u32)
            .map(|_| {
                let row = store.try_row::<NativeComponent>(black_box(node)).expect("row");
                let props = store.resource::<NativeComponentProps>(row.props()).expect("props");
                row.component().len() + props.len()
            })
            .sum::<usize>()
    });
    assert_eq!(sum, 64 * ("RNCSlider".len() + 5));
    assert_eq!(allocs, 0, "`NativeComponent` row + props reads must make 0 heap allocations");
}
