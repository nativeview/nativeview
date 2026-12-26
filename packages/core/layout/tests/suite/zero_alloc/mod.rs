//! Steady-state zero-allocation guards (`CountingAlloc`) over the layout hot paths.

mod boundary_inherit;
mod flex1d;
mod inspector;
mod state_rules;
mod taffy_hoisted;

// All modules in this integration binary share one counting allocator.
#[test]
fn counting_alloc_probe_fires_on_this_thread_only() {
    nativeview_test_support::assert_counts_only_this_thread();
}
