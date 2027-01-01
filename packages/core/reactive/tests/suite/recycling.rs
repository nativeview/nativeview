//! What a runtime keeps after scopes are gone. Slots are reused, and reused slots must not hold
//! on to the memory of the largest scope they ever belonged to.

use nativeview_reactive::{
    create_child_scope, create_effect, current_scope_id, dispose_scope, flush, in_scope, on_cleanup,
    FlushMode, ReactiveRuntime, Signal,
};
use nativeview_test_support::measure_allocs;

/// A page: `small` scopes with next to nothing, and one with much of everything that a scope and a
/// signal can list.
fn page(small: u32) {
    let root = create_child_scope(current_scope_id()).expect("page scope");
    in_scope(root, || {
        for _ in 0..small {
            let small = create_child_scope(root).expect("small scope");
            in_scope(small, || on_cleanup(|| {}));
        }
        let big = create_child_scope(root).expect("large scope");
        in_scope(big, || {
            let read_by_all = Signal::new(0u32);
            for _ in 0..600 {
                on_cleanup(|| {});
                create_effect(move || {
                    let _ = read_by_all.get();
                });
            }
        });
    });
    flush();
    dispose_scope(root);
}

/// Slots are handed out in turn, so without a bound every slot becomes as large as the largest
/// scope, a little more with each page.
#[test]
fn pages_that_come_and_go_do_not_add_up() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    rt.run(|| {
        // The largest page first: from here on, there are free slots for every page.
        page(200);
        let (_, stats) = measure_allocs(|| {
            for round in 0..80 {
                page(40 + round % 7);
            }
        });
        let left = stats.live_bytes;
        assert!(left < 16 * 1024, "80 pages left {left} bytes behind");
    });
}

/// Rows of a list come and go all the time. Their lists are small, so they are used again.
#[test]
fn slots_of_small_scopes_keep_their_lists() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    rt.run(|| {
        let row = || {
            let scope = create_child_scope(current_scope_id()).expect("row scope");
            in_scope(scope, || {
                for _ in 0..4 {
                    // A closure that holds nothing needs no memory of its own.
                    on_cleanup(|| {});
                }
            });
            dispose_scope(scope);
        };
        for _ in 0..4 {
            row();
        }
        let (_, stats) = measure_allocs(|| {
            for _ in 0..64 {
                row();
            }
        });
        assert_eq!(stats.allocs, 0, "{stats:?}");
    });
}
