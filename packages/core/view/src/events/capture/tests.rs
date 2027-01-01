use super::*;
use crate::{Node, ReactiveSurface, table_fn};
use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent::*, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN,
    NV_POINTER_TYPE_TOUCH, PointerEventInput, SurfaceId, TimestampUs,
};
use nativeview_tables::tables::{Interaction, PointerCaptureMode};
use std::{cell::RefCell, rc::Rc};

const SID: SurfaceId = SurfaceId::ROOT;
const CAPTURED: EventFlags = EventFlags::CAPTURE.union(EventFlags::NO_BUBBLE);

fn sample(
    batch: &mut EventBatchBuf,
    node: NodeId,
    kind: InteractionEvent,
    device: u8,
    id: u32,
    flags: EventFlags,
) {
    batch.push_pointer(PointerEventInput {
        pointer_id: id,
        pointer_type: device,
        primary: true,
        flags,
        buttons: 1,
        ..PointerEventInput::at(SID, node, TimestampUs(10), kind, 10., 20.)
    });
}

#[test]
fn capture_provenance_survives_got_move_and_same_hit_recapture() {
    for (device, recapture, expected) in [
        (NV_POINTER_TYPE_TOUCH, false, false),
        (NV_POINTER_TYPE_PEN, false, false),
        (NV_POINTER_TYPE_MOUSE, false, true),
        (NV_POINTER_TYPE_TOUCH, true, true),
        (NV_POINTER_TYPE_PEN, true, true),
    ] {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let output = seen.clone();
        let mut surface = ReactiveSurface::new(SID, move || {
            let mut leaf = Node::new();
            for kind in [
                PointerDown,
                GotPointerCapture,
                PointerMove,
                PointerUp,
                LostPointerCapture,
            ] {
                let output = output.clone();
                leaf = leaf.on_pointer(kind, move |cx| {
                    let id = cx.current_target();
                    if kind == PointerDown {
                        assert!(cx.has_pointer_capture(id));
                        assert_eq!(
                            cx.explicit_pointer_capture_target() == Some(id),
                            device == NV_POINTER_TYPE_MOUSE
                        );
                        if recapture {
                            assert!(cx.set_pointer_capture(id));
                        }
                    }
                    output.borrow_mut().push((
                        kind,
                        cx.has_pointer_capture(id),
                        cx.explicit_pointer_capture_target() == Some(id),
                    ));
                });
            }
            leaf
        });
        surface.reconcile(FrameId(1));
        let leaf = surface.store().children(NodeId::ROOT)[0];
        let mut b = EventBatchBuf::new();
        let captured = if expected { CAPTURED } else { EventFlags::CAPTURE };
        for (kind, flags) in [
            (PointerDown, EventFlags::CAPTURE),
            (GotPointerCapture, EventFlags::EMPTY),
            (PointerMove, captured),
            (PointerUp, captured),
            (LostPointerCapture, EventFlags::EMPTY),
        ] {
            sample(&mut b, leaf, kind, device, 2, flags);
        }
        surface.dispatch_events(b.as_validated());
        assert_eq!(
            seen.borrow().as_slice(),
            [
                (PointerDown, true, expected),
                (GotPointerCapture, true, expected),
                (PointerMove, true, expected),
                (PointerUp, true, expected),
                (LostPointerCapture, false, false),
            ]
        );
        let mut requests = Vec::new();
        surface.drain_pointer_capture_requests(&mut |r| requests.push(r));
        assert_eq!(requests.len(), usize::from(recapture));
        if recapture {
            assert!(requests[0].capture && requests[0].node == leaf);
        }
    }
}

#[test]
fn declarative_capture_belongs_to_the_owner_and_release_is_immediate() {
    let calls = Rc::new(std::cell::Cell::new(0));
    let out = calls.clone();
    let mut surface = ReactiveSurface::new(SID, move || {
        Node::new()
            .with(table_fn(|tx, id| {
                tx.edit::<Interaction>(id)
                    .capture_mode(PointerCaptureMode::OnPrimaryDown);
            }))
            .on_pointer(PointerDown, move |cx| {
                let (owner, hit) = (cx.current_target(), cx.target());
                assert_ne!(owner, hit);
                assert!(cx.explicit_pointer_capture_target() == Some(owner));
                assert!(!cx.has_pointer_capture(hit));
                assert!(cx.release_pointer_capture(hit));
                assert!(cx.explicit_pointer_capture_target() == Some(owner));
                assert!(cx.release_pointer_capture(owner));
                assert!(!cx.has_pointer_capture(owner));
                assert!(cx.explicit_pointer_capture_target() != Some(owner));
                out.set(out.get() + 1);
            })
            .child(Node::new())
    });
    surface.reconcile(FrameId(1));
    let owner = surface.store().children(NodeId::ROOT)[0];
    let hit = surface.store().children(owner)[0];
    let mut batch = EventBatchBuf::new();
    for device in [
        NV_POINTER_TYPE_MOUSE,
        NV_POINTER_TYPE_PEN,
        NV_POINTER_TYPE_TOUCH,
    ] {
        sample(&mut batch, hit, PointerDown, device, 1, EventFlags::CAPTURE);
    }
    surface.dispatch_events(batch.as_validated());
    assert_eq!(calls.get(), 3);
}

#[test]
fn capture_is_scoped_to_each_pointer_and_clears_on_termination_or_reuse() {
    let mut surface = ReactiveSurface::new(SID, Node::new);
    surface.reconcile(FrameId(1));
    let node = surface.store().children(NodeId::ROOT)[0];
    let mut registry = EventRegistry::new();
    let rects = crate::context::NodeRectRegistry::default();
    let active = PointerKey::new(PointerType::Touch, 1);
    let pen = PointerKey::new(PointerType::Pen, 1);
    for end in [PointerUp, PointerCancel, LostPointerCapture, PointerDown] {
        let mut batch = EventBatchBuf::new();
        sample(
            &mut batch,
            node,
            PointerDown,
            NV_POINTER_TYPE_TOUCH,
            1,
            EventFlags::CAPTURE,
        );
        sample(
            &mut batch,
            node,
            PointerDown,
            NV_POINTER_TYPE_PEN,
            1,
            EventFlags::CAPTURE,
        );
        sample(
            &mut batch,
            node,
            end,
            NV_POINTER_TYPE_TOUCH,
            1,
            if end == PointerUp {
                CAPTURED
            } else {
                EventFlags::EMPTY
            },
        );
        sample(
            &mut batch,
            node,
            PointerCancel,
            NV_POINTER_TYPE_PEN,
            NV_POINTER_ID_ALL,
            EventFlags::EMPTY,
        );
        for (index, ev) in batch.as_validated().iter().enumerate() {
            registry.pointer_captures.observe(surface.store(), &ev);
            if index < 2 {
                let mut cx = EventCx::new(ev, node, node, surface.store(), &rects, &mut registry);
                assert!(cx.explicit_pointer_capture_target() != Some(node));
                assert!(cx.set_pointer_capture(node));
            }
            registry.pointer_captures.observe_end(&ev);
            registry.drain_pointer_capture_requests(&mut |_| {});
            if index == 2 {
                assert!(registry.pointer_captures.get(active).is_none());
                assert!(registry.pointer_captures.get(pen).is_some());
            }
        }
        assert!(registry.pointer_captures.get(pen).is_none());
    }
}

#[test]
fn original_got_capture_does_not_overwrite_a_release_or_transfer_requested_on_down() {
    for transfer in [true, false] {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let out = seen.clone();
        let mut surface = ReactiveSurface::new(SID, move || {
            Node::new().child(
                Node::new()
                    .on_pointer(PointerDown, move |cx| {
                        let hit = cx.current_target();
                        if transfer {
                            let parent = cx.store().parent(hit).expect("parent");
                            assert!(cx.set_pointer_capture(parent));
                        } else {
                            assert!(cx.release_pointer_capture(hit));
                        }
                    })
                    .on_pointer(GotPointerCapture, move |cx| {
                        let hit = cx.current_target();
                        let parent = cx.store().parent(hit).expect("parent");
                        out.borrow_mut().push((
                            cx.has_pointer_capture(hit),
                            cx.explicit_pointer_capture_target() == Some(parent),
                        ));
                    }),
            )
        });
        surface.reconcile(FrameId(1));
        let parent = surface.store().children(NodeId::ROOT)[0];
        let hit = surface.store().children(parent)[0];
        let mut batch = EventBatchBuf::new();
        sample(
            &mut batch,
            hit,
            PointerDown,
            NV_POINTER_TYPE_TOUCH,
            4,
            EventFlags::CAPTURE,
        );
        sample(
            &mut batch,
            hit,
            GotPointerCapture,
            NV_POINTER_TYPE_TOUCH,
            4,
            EventFlags::EMPTY,
        );
        surface.dispatch_events(batch.as_validated());
        assert_eq!(seen.borrow().as_slice(), [(false, transfer)]);
    }
}

/// One sample can resolve to several events. What a listener of an early one asks for is
/// newer than the rest of them, and the host applies it only after the last.
#[test]
fn a_request_outlives_the_later_events_of_its_sample() {
    let plain = EventFlags::EMPTY;
    for device in [NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH, NV_POINTER_TYPE_MOUSE] {
        for (sample_events, capture) in [
            (vec![(PointerEnter, plain), (PointerMove, plain)], true),
            (vec![(PointerEnter, plain), (PointerUp, plain)], true),
            (
                vec![
                    (PointerEnter, plain),
                    (PointerDown, EventFlags::CAPTURE),
                    (GotPointerCapture, plain),
                ],
                true,
            ),
            (vec![(LostPointerCapture, plain), (PointerMove, plain)], true),
            (vec![(GotPointerCapture, plain), (PointerMove, CAPTURED)], false),
            (vec![(GotPointerCapture, plain), (PointerMove, CAPTURED)], true),
        ] {
            let mut surface = ReactiveSurface::new(SID, || Node::new().child(Node::new()));
            surface.reconcile(FrameId(1));
            let owner = surface.store().children(NodeId::ROOT)[0];
            let hit = surface.store().children(owner)[0];
            let mut registry = EventRegistry::new();
    let rects = crate::context::NodeRectRegistry::default();
            let mut batch = EventBatchBuf::new();
            for &(kind, flags) in &sample_events {
                sample(&mut batch, hit, kind, device, 1, flags);
            }
            let asked = if capture { owner } else { hit };
            for (index, ev) in batch.as_validated().iter().enumerate() {
                registry.pointer_captures.observe(surface.store(), &ev);
                let mut cx = EventCx::new(ev, hit, hit, surface.store(), &rects, &mut registry);
                if index == 0 {
                    assert!(cx.request_capture(asked, capture));
                }
                let case = format!("device {device}, {sample_events:?}, event {index}");
                assert_eq!(cx.has_pointer_capture(owner), capture, "{case}");
                assert_eq!(cx.explicit_pointer_capture_target() == Some(owner), capture, "{case}");
                assert!(!cx.has_pointer_capture(hit), "{case}");
                registry.pointer_captures.observe_end(&ev);
            }
            // Applied: from now on the samples tell where the pointer goes.
            registry.drain_pointer_capture_requests(&mut |r| assert_eq!(r.capture, capture));
            let mut next = EventBatchBuf::new();
            sample(&mut next, hit, PointerMove, device, 1, plain);
            for ev in next.as_validated().iter() {
                registry.pointer_captures.observe(surface.store(), &ev);
                let cx = EventCx::new(ev, hit, hit, surface.store(), &rects, &mut registry);
                assert!(!cx.has_pointer_capture(owner) && !cx.has_pointer_capture(hit));
            }
        }
    }
}

#[test]
fn a_request_ends_with_its_contact() {
    for (end, flags) in [(PointerUp, CAPTURED), (PointerCancel, EventFlags::EMPTY)] {
        let mut surface = ReactiveSurface::new(SID, Node::new);
        surface.reconcile(FrameId(1));
        let node = surface.store().children(NodeId::ROOT)[0];
        let mut registry = EventRegistry::new();
    let rects = crate::context::NodeRectRegistry::default();
        let mut batch = EventBatchBuf::new();
        let touch = NV_POINTER_TYPE_TOUCH;
        sample(&mut batch, node, PointerDown, touch, 1, EventFlags::CAPTURE);
        sample(&mut batch, node, end, touch, 1, flags);
        sample(&mut batch, node, PointerDown, touch, 1, EventFlags::CAPTURE);
        for (index, ev) in batch.as_validated().iter().enumerate() {
            registry.pointer_captures.observe(surface.store(), &ev);
            let mut cx = EventCx::new(ev, node, node, surface.store(), &rects, &mut registry);
            match index {
                0 => assert!(cx.set_pointer_capture(node)),
                1 => assert!(cx.explicit_pointer_capture_target() == Some(node)),
                _ => {
                    assert!(cx.has_pointer_capture(node));
                    assert!(cx.explicit_pointer_capture_target() != Some(node), "{end:?}");
                }
            }
            registry.pointer_captures.observe_end(&ev);
        }
    }
}

#[test]
fn capture_eviction_does_not_move_explicit_state_to_another_pointer() {
    let mut mirror = CaptureMirror::default();
    for index in 0..=MAX_ACTIVE_POINTERS {
        let key = PointerKey::new(PointerType::Touch, index as u32);
        mirror.set(Capture {
            key,
            node: NodeId::ROOT,
            explicit: index % 2 == 0,
            requested: false,
            taken: false,
        });
    }
    assert!(mirror.get(PointerKey::new(PointerType::Touch, 0)).is_none());
    for index in 1..=MAX_ACTIVE_POINTERS {
        let key = PointerKey::new(PointerType::Touch, index as u32);
        assert_eq!(mirror.get(key).map(|c| c.explicit), Some(index % 2 == 0));
    }
}

/// A gesture on the handle of an item tells that it is active before the item, which it serves, claims the pointer.
#[test]
fn a_recognizer_gives_its_pointer_to_the_node_it_serves() {
    let mut store = NodeStore::new();
    let (mut page, mut item, mut handle, mut knob) = Default::default();
    let mut tx = store.tx();
    for node in [&mut page, &mut item, &mut handle, &mut knob] {
        *node = tx.create();
    }
    tx.set_children(NodeId::ROOT, &[page]);
    tx.set_children(page, &[item]);
    tx.set_children(item, &[handle]);
    tx.set_children(handle, &[knob]);
    tx.commit_into(&mut Default::default());
    for kind in [PointerType::Mouse, PointerType::Touch] {
        let key = PointerKey::new(kind, 1);
        let taken = |before| Taken { key, node: handle, before, after_down: true };
        let (mut captures, mut requests) = (CaptureMirror::default(), PointerCaptureRequests::default());
        assert!(claim(&store, &mut captures, &mut requests, taken(None)));
        assert!(claim_kept(&store, &mut captures, &mut requests, key, item), "{kind:?}");
        assert_eq!(captures.claimant(key), Some(item));
        assert!(!claim(&store, &mut captures, &mut requests, taken(None)), "{kind:?}: the item claimed it since");
        // The page had it before, and gives way.
        request(&mut captures, &mut requests, key, page, true, true);
        assert!(claim(&store, &mut captures, &mut requests, taken(Some(page))), "{kind:?}");
        // What the app claimed by itself stays, in the node and around it.
        for owner in [knob, handle, page] {
            request(&mut captures, &mut requests, key, owner, true, true);
            assert!(!claim_kept(&store, &mut captures, &mut requests, key, item), "{kind:?} {owner:?}");
        }
        request(&mut captures, &mut requests, key, knob, true, true);
        assert!(!claim(&store, &mut captures, &mut requests, taken(Some(knob))), "{kind:?}: a control in the node");
    }
}
