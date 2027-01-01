//! Integration test suite for Studio Slice 4B (live templates runtime, slot parking,
//! `OpenSlotNode`, control flow, atomic validation, Layer-B component literal prop remount,
//! 10k-node O(affected subtree) latency, and non-`origins` zero-overhead guard).
#![cfg(test)]

#[cfg(all(feature = "origins", feature = "macros"))]
mod advanced;
#[cfg(all(feature = "origins", feature = "macros"))]
mod harness;
#[cfg(all(feature = "origins", feature = "macros"))]
mod regressions;
#[cfg(all(feature = "origins", feature = "macros"))]
mod structural;

#[cfg(all(not(feature = "origins"), feature = "macros"))]
mod without_origins {
    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_reactive::Signal;
    use nativeview_test_support::count_allocs;
    use nativeview_view::{ReactiveSurface, View, component, view};

    nativeview_test_support::install_counting_allocator!();

    #[component]
    fn CounterLabel(value: Signal<u32>) -> impl View {
        view! {
            Node {
                Text(move || if value.get() % 2 == 0 { "even" } else { "odd" })
            }
        }
    }

    #[test]
    fn non_origins_steady_state_signal_update_allocates_zero_bytes() {
        let sig_slot = std::rc::Rc::new(std::cell::Cell::new(None));
        let sig_out = std::rc::Rc::clone(&sig_slot);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let sig = Signal::new(0u32);
            sig_out.set(Some(sig));
            CounterLabel::new(sig)
        });
        surface.reconcile(FrameId(1));
        let sig = sig_slot.get().unwrap();
        surface.run_in_runtime(|| sig.set(1));
        surface.reconcile(FrameId(2));

        let ((), allocs) = count_allocs(|| {
            surface.run_in_runtime(|| sig.set(2));
            surface.reconcile(FrameId(3));
        });
        assert_eq!(
            allocs, 0,
            "non-origins steady-state update must allocate zero times, got {allocs}"
        );
    }
}
