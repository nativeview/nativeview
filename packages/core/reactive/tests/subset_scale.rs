//! Regression tests for `InlineSubSet` spill-to-FxHashSet scaling and 0-alloc inline path.

nativeview_test_support::install_counting_allocator!();

use std::cell::Cell;
use std::rc::Rc;

use nativeview_reactive::{
    create_child_scope, create_effect, dispose_scope, in_scope, FlushMode, ReactiveRuntime,
    ScopeId, Signal,
};
use nativeview_test_support::count_allocs;

#[test]
fn inline_subset_zero_alloc_up_to_four_subscribers_on_re_subscribe() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let sig = Signal::new(0i32);
        let hits = Rc::new(Cell::new(0usize));
        for _ in 0..4 {
            let h = Rc::clone(&hits);
            create_effect(move || {
                let _ = sig.get();
                h.set(h.get() + 1);
            });
        }
        assert_eq!(hits.get(), 4);
        // Warm runtime notify scratch buffers once, then steady-state updates across 4 inline
        // subscribers must perform 0 heap allocations.
        sig.set(1);
        let ((), allocs) = count_allocs(|| {
            sig.set(2);
            sig.set(3);
        });
        assert_eq!(allocs, 0, "4 inline subscribers should not allocate on update");
        assert_eq!(hits.get(), 16);
    });
}

#[test]
fn inline_subset_spills_to_hashset_and_handles_3000_subscribers() {
    const N: usize = 3_000;
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let sig = Signal::new(1i32);
        let sum = Rc::new(Cell::new(0i64));
        let child = create_child_scope(ScopeId::ROOT).expect("child scope");
        in_scope(child, || {
            for _ in 0..N {
                let s = Rc::clone(&sum);
                create_effect(move || {
                    s.set(s.get() + i64::from(sig.get()));
                });
            }
        });
        assert_eq!(sum.get(), N as i64);

        // Update notifies all 3,000 subscribers (inline + FxHashSet overflow).
        sig.set(2);
        assert_eq!(sum.get(), (N as i64) * 3);

        // Dispose removes all 3,000 subscribers in O(N).
        dispose_scope(child);
        sig.set(10);
        assert_eq!(sum.get(), (N as i64) * 3);
    });
}
