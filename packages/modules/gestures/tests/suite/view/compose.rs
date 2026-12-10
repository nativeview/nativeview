//! Composed gestures and several gesture modifiers on one node merge into one `nv.gesture` row;
//! with the Stage 2 engine installed every callback fires exactly once.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{GestureEventKind, NodeId};
use nativeview_gestures::view::{Gesture, NodeGestureExt};
use nativeview_gestures::{GestureEvent, GestureGraphRes, GestureNodeFlags, GestureTable};
use nativeview_tables::tables::TouchAction;
use nativeview_view::Node;

use super::fixture::{BOTH, Down, Log, Move, Stage, Up, ViewFx, id_slot, log, place, push, take};

fn canvas(stage: Stage) -> (ViewFx, Log, NodeId) {
    let log = log();
    let id = id_slot();
    let (l, slot) = (log.clone(), Rc::clone(&id));
    let f = ViewFx::new(stage, move || {
        let (a, b, c, d, e) = (l.clone(), l.clone(), l.clone(), l.clone(), l);
        let double_tap = Gesture::double_tap().on_end(move |_| push(&a, "double"));
        let single_tap = Gesture::tap().on_end(move |_| push(&b, "single"));
        let transform = Gesture::simultaneous3(
            Gesture::pinch().on_start(move |_| push(&c, "pinch")),
            Gesture::rotate().on_start(move |_| push(&d, "rotate")),
            Gesture::pan()
                .min_pointers(1)
                .on_update(move |ev| push(&e, format!("pan {:.0}", ev.translation_x))),
        );
        Node::new().child(
            Node::new()
                .with(place(&slot, 0.0, 0.0, 400.0, 400.0))
                .gesture(Gesture::exclusive(double_tap, single_tap))
                .simultaneous_gesture(transform),
        )
    });
    let node = id.get();
    (f, log, node)
}

#[test]
fn modifiers_merge_into_one_graph() {
    let (f, _, node) = canvas(Stage::Two);
    let row = f.surface.store().try_row::<GestureTable>(node).expect("gesture row");
    let flags = row.flags();
    for bit in [
        GestureNodeFlags::HAS_TAP,
        GestureNodeFlags::HAS_MULTI_TAP,
        GestureNodeFlags::HAS_PINCH,
        GestureNodeFlags::HAS_ROTATE,
        GestureNodeFlags::SIMULTANEOUS_TREE,
        GestureNodeFlags::AUTO_TOUCH_ACTION,
    ] {
        assert!(flags.contains(bit), "{bit:?} in {flags:?}");
    }
    let graph = f.surface.store().resource::<GestureGraphRes>(row.graph()).expect("graph");
    assert_eq!(graph.leaf_count(), 5);
    assert_eq!(f.touch_action(node), TouchAction::NONE, "a free pan claims every direction");
}

#[test]
fn exclusive_taps_and_simultaneous_transform_on_one_node() {
    for stage in BOTH {
        let (mut f, log, _) = canvas(stage);
        // Double tap: the single tap fails.
        f.touch(Down, 1, 0, 100.0, 100.0);
        f.touch(Up, 1, 40, 100.0, 100.0);
        f.touch(Down, 1, 120, 100.0, 100.0);
        f.touch(Up, 1, 160, 100.0, 100.0);
        f.idle(800, [100.0, 100.0]);
        assert_eq!(take(&log), ["double"], "{stage:?}");
        // Single tap: fires once the double-tap window closed.
        f.touch(Down, 1, 2_000, 100.0, 100.0);
        f.touch(Up, 1, 2_040, 100.0, 100.0);
        assert!(take(&log).is_empty(), "{stage:?}: waits for the window");
        f.idle(2_600, [100.0, 100.0]);
        assert_eq!(take(&log), ["single"], "{stage:?}");
        // One-finger drag: the pan runs, the taps fail.
        f.touch(Down, 1, 4_000, 100.0, 100.0);
        let t = f.drag(1, 4_000, [100.0, 100.0], [180.0, 100.0], 4);
        f.touch(Up, 1, t + 16, 180.0, 100.0);
        f.idle(t + 600, [180.0, 100.0]);
        // The move that activates the pan is `on_start`, the rest `on_update`.
        assert_eq!(take(&log), ["pan 40", "pan 60", "pan 80"], "{stage:?}");
        // Two fingers: pinch, rotation and pan together.
        f.touch(Down, 1, 6_000, 100.0, 200.0);
        f.touch(Down, 2, 6_001, 300.0, 200.0);
        for i in 1..=5u64 {
            let d = i as f32 * 8.0;
            f.touch(Move, 1, 6_000 + i * 16, 100.0 - d, 200.0 - d * 0.5);
            f.touch(Move, 2, 6_001 + i * 16, 300.0 + d, 200.0 + d * 0.5);
        }
        f.touch(Up, 1, 6_200, 60.0, 180.0);
        f.touch(Up, 2, 6_201, 340.0, 220.0);
        let got = take(&log);
        assert!(got.contains(&"pinch".into()) && got.contains(&"rotate".into()), "{stage:?}: {got:?}");
        assert_eq!(got.iter().filter(|s| *s == "pinch").count(), 1, "{stage:?}: {got:?}");
    }
}

#[test]
fn stage_two_callbacks_fire_once_per_engine_event() {
    // Every `NV_TABLE_GESTURE` pan update the scene emits runs the callback exactly once: the
    // surface-local engine stays off although the node subscribes to its pointer samples.
    let count = Rc::new(Cell::new(0u32));
    let id = id_slot();
    let (c, slot) = (Rc::clone(&count), Rc::clone(&id));
    let mut f = ViewFx::new(Stage::Two, move || {
        Node::new().child(
            Node::new()
                .with(place(&slot, 0.0, 0.0, 400.0, 400.0))
                .gesture(Gesture::pan().on_update(move |_| c.set(c.get() + 1))),
        )
    });
    let mut emitted = 0;
    let mut sample = |f: &mut ViewFx, kind, ms, x| {
        f.resolve_touch(kind, 1, ms, x, 100.0);
        emitted += f
            .out
            .as_validated()
            .iter()
            .filter(|e| e.gesture_event() == Some(GestureEventKind::Pan))
            .filter_map(|e| GestureEvent::decode(&e))
            .filter(|e| e.common().phase == nativeview_abi::NvGesturePhase::Update)
            .count();
        f.dispatch();
        f.reconcile();
        f.frame_if_due(ms);
    };
    sample(&mut f, Down, 0, 100.0);
    for i in 1..=8u64 {
        sample(&mut f, Move, i * 16, 100.0 + i as f32 * 10.0);
    }
    sample(&mut f, Up, 200, 180.0);
    assert!(emitted >= 6, "the scene recognized ({emitted} updates)");
    assert_eq!(count.get() as usize, emitted, "one callback per engine event");
}

#[test]
fn handles_relate_gestures_across_nodes() {
    for stage in BOTH {
        for related in [false, true] {
            let log = log();
            let l = log.clone();
            let mut f = ViewFx::new(stage, move || {
                let (a, b) = (l.clone(), l);
                let inner_pan = nativeview_gestures::GestureHandle::new();
                let outer = Gesture::pan().on_start(move |_| push(&a, "outer"));
                let outer = if related { outer.simultaneous_with(inner_pan) } else { outer };
                Node::new().child(
                    Node::new()
                        .with(place(&id_slot(), 0.0, 0.0, 400.0, 400.0))
                        .gesture(outer)
                        .child(
                            Node::new()
                                .with(place(&id_slot(), 50.0, 50.0, 200.0, 200.0))
                                .gesture(
                                    Gesture::pan()
                                        .with_handle(inner_pan)
                                        .on_start(move |_| push(&b, "inner")),
                                ),
                        ),
                )
            });
            f.touch(Down, 1, 0, 100.0, 100.0);
            let t = f.drag(1, 0, [100.0, 100.0], [180.0, 100.0], 4);
            f.touch(Up, 1, t + 16, 180.0, 100.0);
            let want: &[&str] = if related { &["inner", "outer"] } else { &["inner"] };
            let mut got = take(&log);
            got.sort();
            assert_eq!(got, want, "{stage:?} related={related}");
        }
    }
}
