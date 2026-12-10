//! `CountingAlloc` guards: dispatching warm gesture batches through `ReactiveSurface` and its
//! frames allocate nothing, whether the scene's engine recognized them (Stage 2
//! `NV_TABLE_GESTURE` events) or the surface does (Stage 3 pointer samples and frame-clock
//! deadlines, reading the viewport from the root trait store).

use std::cell::Cell;
use std::rc::Rc;

use nativeview_gestures::view::{Gesture, NodeGestureExt};
use nativeview_interop::traits::{ReactiveTraitStore, TraitStore, provide_root_trait_store};
use nativeview_reactive::current_scope_id;
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};
use nativeview_view::Node;

use super::fixture::{BOTH, Down, Move, Up, ViewFx, id_slot, place};

#[test]
fn warm_gesture_dispatch_does_not_allocate() {
    for stage in BOTH {
        let calls = Rc::new(Cell::new(0u32));
        let taps = Rc::new(Cell::new(0u32));
        let (c, tapped) = (Rc::clone(&calls), Rc::clone(&taps));
        let mut f = ViewFx::new(stage, move || {
            let traits = ReactiveTraitStore::new_in_scope(TraitStore::new(), current_scope_id());
            let _ = traits.update_viewport(800.0, 600.0);
            provide_root_trait_store(traits);
            let (a, b, d, e) = (c.clone(), c.clone(), c.clone(), c);
            Node::new().child(
                Node::new()
                    .with(place(&id_slot(), 0.0, 0.0, 400.0, 400.0))
                    .gesture(Gesture::exclusive(
                        Gesture::double_tap().on_end(move |_| a.set(a.get() + 1)),
                        Gesture::tap().on_end(move |_| {
                            b.set(b.get() + 1);
                            tapped.set(tapped.get() + 1);
                        }),
                    ))
                    .simultaneous_gesture(
                        Gesture::pan()
                            .on_update(move |_| d.set(d.get() + 1))
                            .on_finalize(move |_| e.set(e.get() + 1)),
                    ),
            )
        });
        let cycle = |f: &mut ViewFx, t: u64, measure: bool| -> usize {
            let mut allocs = 0;
            let mut step = |f: &mut ViewFx, kind, ms, x: f32| {
                f.resolve_touch(kind, 1, ms, x, 100.0);
                if measure {
                    allocs += count_allocs(|| f.dispatch()).1;
                } else {
                    f.dispatch();
                }
                f.frame_if_due(ms);
            };
            step(f, Down, t, 100.0);
            for i in 1..=12u64 {
                step(f, Move, t + i * 8, 100.0 + i as f32 * 6.0);
            }
            step(f, Up, t + 120, 172.0);
            // A single tap: its frame after the double-tap window runs the tap's `on_end`.
            step(f, Down, t + 400, 100.0);
            step(f, Up, t + 440, 100.0);
            let mut frame = |f: &mut ViewFx| {
                let _ = f.surface.tick_demand(t + 900);
                let _ = f.surface.tick(t + 900);
            };
            if measure {
                allocs += count_allocs(|| frame(f)).1;
            } else {
                frame(f);
            }
            f.tick(t + 900);
            allocs
        };
        for i in 0..3 {
            cycle(&mut f, i * 1_000, false);
        }
        let (before, taps_before) = (calls.get(), taps.get());
        let allocs: usize = (3..8).map(|i| cycle(&mut f, i * 1_000, true)).sum();
        assert_counts_only_this_thread();
        assert_eq!(allocs, 0, "{stage:?}: warm dispatch allocates");
        assert_eq!(taps.get() - taps_before, 5, "{stage:?}: a tap per cycle");
        assert!(calls.get() - before >= 5 * 11, "{stage:?}: the callbacks ran ({})", calls.get() - before);
    }
}
