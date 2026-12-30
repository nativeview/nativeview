//! App-facing W3C pointer capture (`setPointerCapture` / `releasePointerCapture` /
//! `hasPointerCapture`) on [`EventCx`]: listeners queue requests the runtime applies as the
//! pointer's pending capture before its next sample (`GotPointerCapture` / `LostPointerCapture`
//! follow from the core pointer-resolution stage).
//!
//! `hasPointerCapture` answers from [`CaptureMirror`]: the pending capture target of every pointer
//! as the app last learnt it, from the routing of the events it receives (a captured sample
//! carries `CAPTURE | NO_BUBBLE`, a capturing `PointerDown` carries `CAPTURE` and captures to its
//! target's capture owner, `Got/LostPointerCapture` name their node) and from its own requests,
//! so it holds inside an implicitly captured touch `pointerdown` and inside `GotPointerCapture`.

use nativeview_abi::{
    EventFlags, InteractionEvent, NV_POINTER_ID_ALL, ValidatedEvent, is_pointer_kind,
};
use nativeview_engine::ext::input::capture_owner;
use nativeview_engine::tracker::{
    MAX_ACTIVE_POINTERS, PointerCaptureRequest, PointerCaptureRequests, PointerKey, PointerType,
};
use nativeview_store::{NodeId, NodeStore};

use super::{EventCx, EventRegistry};

const CAPTURED: EventFlags = EventFlags::CAPTURE.union(EventFlags::NO_BUBBLE);

/// The pointer of pointer event `ev` (`None` for non-pointer events).
fn pointer_key_of(ev: &ValidatedEvent<'_>) -> Option<PointerKey> {
    ev.interaction()
        .filter(|&k| is_pointer_kind(k))
        .and_then(|_| PointerType::try_from_u8(ev.pointer_type()))
        .map(|kind| PointerKey::new(kind, ev.pointer_id()))
}

#[derive(Debug, Clone, Copy, Default)]
struct Capture {
    key: PointerKey,
    node: NodeId,
    explicit: bool,
}

/// The pending target of each pointer, bounded by the core pointer table.
/// Evict the oldest entry when a surface receives more than it can track.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct CaptureMirror {
    entries: [Capture; MAX_ACTIVE_POINTERS],
    len: u8,
    // Down and its initial Got are resolved together, before Down handlers
    // can release or transfer capture. That Got acknowledges the old owner.
    down_owner: Option<(PointerKey, NodeId)>,
}

impl CaptureMirror {
    fn slice(&self) -> &[Capture] {
        &self.entries[..self.len as usize]
    }

    fn get(&self, key: PointerKey) -> Option<Capture> {
        self.slice().iter().find(|c| c.key == key).copied()
    }

    fn set(&mut self, key: PointerKey, node: NodeId, explicit: bool) {
        let len = self.len as usize;
        if let Some(i) = self.slice().iter().position(|c| c.key == key) {
            if self.entries[i].node == node {
                // A control can explicitly claim its own implicit touch capture.
                self.entries[i].explicit = explicit;
                return;
            }
            self.entries.copy_within(i + 1..len, i);
        } else if len == MAX_ACTIVE_POINTERS {
            self.entries.copy_within(1..len, 0);
        } else {
            self.len += 1;
        }
        self.entries[self.len as usize - 1] = Capture {
            key,
            node,
            explicit,
        };
    }

    fn clear(&mut self, key: PointerKey) {
        if let Some(i) = self.slice().iter().position(|c| c.key == key) {
            self.entries.copy_within(i + 1..self.len as usize, i);
            self.len -= 1;
        }
    }

    /// The down event names the hit. A declarative owner may be an ancestor.
    fn begin(&mut self, store: &NodeStore, key: PointerKey, hit: NodeId) {
        let owner = capture_owner(store, hit);
        let node = owner.unwrap_or(hit);
        self.down_owner = Some((key, node));
        self.set(
            key,
            node,
            owner.is_some() || !key.kind.captures_implicitly(),
        );
    }

    fn confirm(&mut self, store: &NodeStore, key: PointerKey, node: NodeId) {
        // Got and captured samples describe the existing owner. Do not lose
        // a same-hit explicit claim when its notification arrives.
        if self.get(key).is_none_or(|c| c.node != node) {
            let explicit = !key.kind.captures_implicitly() || capture_owner(store, node).is_some();
            self.set(key, node, explicit);
        }
    }

    /// Learns from pointer event `ev` before its listeners run.
    pub(crate) fn observe(&mut self, store: &NodeStore, ev: &ValidatedEvent<'_>) {
        let (Some(kind), Some(key)) = (ev.interaction(), pointer_key_of(ev)) else {
            return;
        };
        let target = ev.node();
        let down_owner = self.down_owner.take();
        match kind {
            InteractionEvent::GotPointerCapture if down_owner == Some((key, target)) => {}
            InteractionEvent::LostPointerCapture => {
                if self.get(key).is_some_and(|c| c.node == target) {
                    self.clear(key);
                }
            }
            InteractionEvent::PointerDown if ev.pointer_button() == 0 => {
                if ev.is_capture() {
                    self.begin(store, key, target);
                } else {
                    self.clear(key);
                }
            }
            InteractionEvent::GotPointerCapture => self.confirm(store, key, target),
            _ if ev.flags().contains(CAPTURED) => self.confirm(store, key, target),
            InteractionEvent::PointerDown
            | InteractionEvent::PointerMove
            | InteractionEvent::PointerUp => self.clear(key),
            _ => {}
        }
    }

    /// A chorded mouse up does not release the primary pointer. Cancellation always does.
    pub(crate) fn observe_end(&mut self, ev: &ValidatedEvent<'_>) {
        let cancelled = ev.interaction() == Some(InteractionEvent::PointerCancel);
        if cancelled && ev.pointer_id() == NV_POINTER_ID_ALL {
            self.len = 0;
        } else if (cancelled
            || (ev.interaction() == Some(InteractionEvent::PointerUp) && ev.pointer_button() == 0))
            && let Some(key) = pointer_key_of(ev)
        {
            self.clear(key);
        }
    }
}

/// Shared W3C sequential pointer-capture request helper for both [`EventCx`] and [`super::ViewInputCtx`].
pub(crate) fn request_capture_for(
    captures: &mut CaptureMirror,
    capture_requests: &mut PointerCaptureRequests,
    ev: &ValidatedEvent<'_>,
    node: NodeId,
    capture: bool,
) -> bool {
    let Some(key) = pointer_key_of(ev) else {
        return false;
    };
    if capture {
        // Forward even a same-target claim so the host marks its slot claimed too.
        captures.set(key, node, true);
    } else if captures.get(key).is_some_and(|c| c.node == node) {
        captures.clear(key);
    } else {
        return true;
    }
    capture_requests.push(PointerCaptureRequest {
        key,
        node: if capture { node } else { NodeId::NULL },
        capture,
    });
    true
}

impl EventCx<'_, ValidatedEvent<'_>> {
    /// The pointer of the current event (`None` for non-pointer events).
    pub fn pointer_key(&self) -> Option<PointerKey> {
        pointer_key_of(&self.event)
    }

    /// Applies a request to the mirror (W3C sequential semantics against the pending target) and
    /// queues the pointer's resulting pending capture for the core.
    fn request_capture(&mut self, node: NodeId, capture: bool) -> bool {
        request_capture_for(
            self.captures,
            self.capture_requests,
            &self.event,
            node,
            capture,
        )
    }

    /// W3C `setPointerCapture`: routes the current event's pointer to `node` from its next
    /// sample on (`false` when the current event is not a pointer event). The core refuses a
    /// pointer that is no longer active or a disabled / disconnected `node`.
    pub fn set_pointer_capture(&mut self, node: NodeId) -> bool {
        self.request_capture(node, true)
    }

    /// W3C `releasePointerCapture`: releases the current event's pointer from `node`.
    pub fn release_pointer_capture(&mut self, node: NodeId) -> bool {
        self.request_capture(node, false)
    }

    /// W3C `hasPointerCapture`: `node` is the current event's pointer's pending capture target
    /// (see the module docs).
    pub fn has_pointer_capture(&self, node: NodeId) -> bool {
        !node.is_null()
            && self
                .pointer_key()
                .is_some_and(|key| self.captures.get(key).is_some_and(|c| c.node == node))
    }

    /// Whether this node holds capture through a control's declared capture mode
    /// or an explicit `set_pointer_capture` request. Implicit touch and pen
    /// capture alone leaves an ancestor free to recognize a swipe.
    pub fn has_explicit_pointer_capture(&self, node: NodeId) -> bool {
        !node.is_null()
            && self
                .pointer_key()
                .and_then(|key| self.captures.get(key))
                .is_some_and(|c| c.node == node && c.explicit)
    }
}

impl EventRegistry {
    /// Drains the capture requests of the last dispatch into `sink`.
    pub fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(PointerCaptureRequest)) {
        self.capture_requests.drain(sink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Node, ReactiveSurface, table_fn};
    use nativeview_abi::{
        EventBatchBuf, FrameId, InteractionEvent::*, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN,
        NV_POINTER_TYPE_TOUCH, PointerEventInput, SurfaceId, TimestampUs,
    };
    use nativeview_tables::tables::{Interaction, PointerCaptureMode};
    use std::{cell::RefCell, rc::Rc};

    const SID: SurfaceId = SurfaceId::ROOT;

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
                                cx.has_explicit_pointer_capture(id),
                                device == NV_POINTER_TYPE_MOUSE
                            );
                            if recapture {
                                assert!(cx.set_pointer_capture(id));
                            }
                        }
                        output.borrow_mut().push((
                            kind,
                            cx.has_pointer_capture(id),
                            cx.has_explicit_pointer_capture(id),
                        ));
                    });
                }
                leaf
            });
            surface.reconcile(FrameId(1));
            let leaf = surface.store().children(NodeId::ROOT)[0];
            let mut b = EventBatchBuf::new();
            for (kind, flags) in [
                (PointerDown, EventFlags::CAPTURE),
                (GotPointerCapture, EventFlags::EMPTY),
                (PointerMove, CAPTURED),
                (PointerUp, CAPTURED),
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
                    assert!(cx.has_explicit_pointer_capture(owner));
                    assert!(!cx.has_pointer_capture(hit));
                    assert!(cx.release_pointer_capture(hit));
                    assert!(cx.has_explicit_pointer_capture(owner));
                    assert!(cx.release_pointer_capture(owner));
                    assert!(!cx.has_pointer_capture(owner));
                    assert!(!cx.has_explicit_pointer_capture(owner));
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
                    let mut cx = EventCx::new(ev, node, node, surface.store(), &mut registry);
                    assert!(!cx.has_explicit_pointer_capture(node));
                    assert!(cx.set_pointer_capture(node));
                }
                registry.pointer_captures.observe_end(&ev);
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
                                cx.has_explicit_pointer_capture(parent),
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

    #[test]
    fn capture_eviction_does_not_move_explicit_state_to_another_pointer() {
        let mut mirror = CaptureMirror::default();
        for index in 0..=MAX_ACTIVE_POINTERS {
            let key = PointerKey::new(PointerType::Touch, index as u32);
            mirror.set(key, NodeId::ROOT, index % 2 == 0);
        }
        assert!(mirror.get(PointerKey::new(PointerType::Touch, 0)).is_none());
        for index in 1..=MAX_ACTIVE_POINTERS {
            let key = PointerKey::new(PointerType::Touch, index as u32);
            assert_eq!(mirror.get(key).map(|c| c.explicit), Some(index % 2 == 0));
        }
    }
}
