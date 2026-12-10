//! `CountingAlloc` guards: dispatching warm gesture batches through `ReactiveSurface` allocates
//! nothing, whether the scene's engine recognized them (Stage 2 `NV_TABLE_GESTURE` events) or
//! the surface does (Stage 3 pointer samples).

use std::cell::Cell;
use std::rc::Rc;

use nativeview_gestures::view::{Gesture, NodeGestureExt};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};
use nativeview_view::Node;

use super::fixture::{BOTH, Down, Move, Up, ViewFx, id_slot, place};

#[test]
fn warm_gesture_dispatch_does_not_allocate() {
    for stage in BOTH {
        let calls = Rc::new(Cell::new(0u32));
        let c = Rc::clone(&calls);
        let mut f = ViewFx::new(stage, move || {
            let (a, b, d, e) = (c.clone(), c.clone(), c.clone(), c);
            Node::new().child(
                Node::new()
                    .with(place(&id_slot(), 0.0, 0.0, 400.0, 400.0))
                    .gesture(Gesture::exclusive(
                        Gesture::double_tap().on_end(move |_| a.set(a.get() + 1)),
                        Gesture::tap().on_end(move |_| b.set(b.get() + 1)),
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
            allocs
        };
        for i in 0..3 {
            cycle(&mut f, i * 1_000, false);
        }
        let before = calls.get();
        let allocs: usize = (3..8).map(|i| cycle(&mut f, i * 1_000, true)).sum();
        assert_counts_only_this_thread();
        assert_eq!(allocs, 0, "{stage:?}: warm dispatch allocates");
        assert!(calls.get() - before >= 5 * 10, "{stage:?}: the callbacks ran ({})", calls.get() - before);
    }
}
