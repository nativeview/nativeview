//! Who hears that a node has lost a pointer, when another one around it has it from then on.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH,
    PointerEventInput, SurfaceId, TimestampUs,
};
use nativeview_tables::TestIdExt;
use nativeview_view::{Node, ReactiveSurface};

use InteractionEvent::{LostPointerCapture as Lost, PointerCancel, PointerDown, PointerMove};

type Log = Rc<RefCell<Vec<&'static str>>>;

/// Three nodes in each other. `who` takes the pointer when it moves, and everybody who hears of a loss says so.
fn nested(who: &'static str) -> (ReactiveSurface, Log) {
    let log = Log::default();
    let out = Rc::clone(&log);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let node = |id: &'static str| {
            let (moved, lost) = (id == who, Rc::clone(&out));
            Node::new()
                .test_id(id)
                .on_pointer(PointerMove, move |cx| {
                    if moved {
                        cx.set_pointer_capture(cx.current_target());
                    }
                })
                .on_pointer(Lost, move |_| lost.borrow_mut().push(id))
        };
        node("outer").child(node("middle").child(node("inner")))
    });
    surface.reconcile(FrameId(1));
    (surface, log)
}

fn send(surface: &mut ReactiveSurface, event: InteractionEvent, on: &str, pointer_type: u8, id: u32) {
    let node = surface.store().find_by_test_id(on).expect("a node");
    let is_kept = pointer_type != NV_POINTER_TYPE_MOUSE && matches!(event, PointerDown | PointerMove);
    let mut batch = EventBatchBuf::new();
    batch.push_pointer(PointerEventInput {
        pointer_id: id,
        pointer_type,
        primary: true,
        buttons: 1,
        flags: if is_kept { EventFlags::CAPTURE } else { EventFlags::EMPTY },
        ..PointerEventInput::at(SurfaceId::ROOT, node, TimestampUs(10), event, 10.0, 20.0)
    });
    surface.dispatch_events(batch.as_validated());
    // The host takes the requests over.
    surface.drain_pointer_capture_requests(&mut |_| ());
}

#[test]
fn a_node_that_takes_the_pointer_from_one_inside_it_has_lost_nothing() {
    for pointer in [NV_POINTER_TYPE_TOUCH, NV_POINTER_TYPE_PEN] {
        for (who, hear) in [
            ("middle", vec!["inner", "outer"]),
            ("outer", vec!["inner", "middle"]),
            // It keeps what the host gave it, so a loss is a real one.
            ("inner", vec!["inner", "middle", "outer"]),
            ("nobody", vec!["inner", "middle", "outer"]),
        ] {
            let (mut surface, log) = nested(who);
            send(&mut surface, PointerDown, "inner", pointer, 1);
            send(&mut surface, PointerMove, "inner", pointer, 1);
            send(&mut surface, Lost, "inner", pointer, 1);
            assert_eq!(*log.borrow(), hear, "{who} takes it, device {pointer}");
        }
    }
}

#[test]
fn a_node_hears_when_it_loses_the_pointer_itself() {
    let (mut surface, log) = nested("middle");
    send(&mut surface, PointerDown, "inner", NV_POINTER_TYPE_TOUCH, 1);
    send(&mut surface, PointerMove, "inner", NV_POINTER_TYPE_TOUCH, 1);
    send(&mut surface, Lost, "inner", NV_POINTER_TYPE_TOUCH, 1);
    log.borrow_mut().clear();
    send(&mut surface, Lost, "middle", NV_POINTER_TYPE_TOUCH, 1);
    assert_eq!(*log.borrow(), ["middle", "outer"]);
}

/// Every finger and every pen is one of its own, also if two have the same number.
#[test]
fn another_pointer_that_is_lost_is_lost_for_all() {
    let (mut surface, log) = nested("middle");
    for (pointer, id) in [(NV_POINTER_TYPE_TOUCH, 1), (NV_POINTER_TYPE_TOUCH, 2), (NV_POINTER_TYPE_PEN, 1)] {
        send(&mut surface, PointerDown, "inner", pointer, id);
    }
    send(&mut surface, PointerMove, "inner", NV_POINTER_TYPE_TOUCH, 1);
    for (pointer, id) in [(NV_POINTER_TYPE_TOUCH, 2), (NV_POINTER_TYPE_PEN, 1)] {
        send(&mut surface, Lost, "inner", pointer, id);
        assert_eq!(std::mem::take(&mut *log.borrow_mut()), ["inner", "middle", "outer"], "{pointer} {id}");
    }
    // One that is over has no owner any more.
    send(&mut surface, PointerCancel, "middle", NV_POINTER_TYPE_TOUCH, 1);
    send(&mut surface, Lost, "inner", NV_POINTER_TYPE_TOUCH, 1);
    assert_eq!(*log.borrow(), ["inner", "middle", "outer"]);
}
