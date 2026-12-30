//! `InteractionTracker` hover / press-drag-cancel / multi-pointer / W3C capture /
//! focus-modality / disabled / unmount transitions.

use nativeview_abi::{NodeId, TimestampUs};
use nativeview_engine::tracker::{CaptureError, CaptureTransition, PointerKey, PointerType, PointerOverflow, MAX_ACTIVE_POINTERS};
use nativeview_engine::InteractionTracker;
use nativeview_tables::interaction::{FocusModality, InteractionState};

const MOUSE: PointerKey = PointerKey::new(PointerType::Mouse, 1);
const fn touch(id: u32) -> PointerKey {
    PointerKey::new(PointerType::Touch, id)
}
const fn pen(id: u32) -> PointerKey {
    PointerKey::new(PointerType::Pen, id)
}
fn leaf(_: NodeId) -> Option<NodeId> {
    None
}
fn down(t: &mut InteractionTracker, key: PointerKey, n: NodeId) -> Result<bool, PointerOverflow> {
    t.pointer_down_with(key, [0.0, 0.0], TimestampUs(1), Some(n), leaf)
}

#[test]
fn hover_press_drag_off_focus_disabled_and_unmount() {
    let mut t = InteractionTracker::new();
    let n10 = NodeId::new(10, 0);
    let n20 = NodeId::new(20, 0);
    let n30 = NodeId::new(30, 0);

    // 1. Hover enter, repeat (no dirty), switch, and leave.
    assert_eq!(t.pointer_move_with(MOUSE, Some(n10), leaf), &[n10]);
    assert_eq!(t.state(n10), InteractionState::HOVER);
    assert!(t.pointer_move_with(MOUSE, Some(n10), leaf).is_empty());
    assert_eq!(t.pointer_move_with(MOUSE, Some(n20), leaf), &[n10, n20]);
    assert_eq!(t.state(n20), InteractionState::HOVER);

    // 2. Press + click completion on the same node.
    assert_eq!(down(&mut t, MOUSE, n20), Ok(true));
    assert_eq!(t.last_dirty(), &[n20]);
    assert_eq!(t.state(n20), InteractionState::HOVER | InteractionState::ACTIVE);
    assert_eq!(t.active_key(), Some(MOUSE));
    let end = t.pointer_up_with(MOUSE, Some(n20), leaf);
    assert_eq!(end.clicked, Some(n20));
    assert_eq!(end.slot.map(|s| s.key), Some(MOUSE));
    assert_eq!(t.last_dirty(), &[n20]);
    assert_eq!(t.state(n20), InteractionState::HOVER);
    assert!(t.pointers().is_empty());

    // 3. Press-cancel on drag-off: no click.
    let _ = down(&mut t, MOUSE, n20);
    assert_eq!(t.pointer_move_with(MOUSE, Some(n30), leaf), &[n20, n30]);
    assert_eq!(t.active(), None, "dragging off node 20 cancels the active press");
    let end = t.pointer_up_with(MOUSE, Some(n30), leaf);
    assert_eq!(end.clicked, None);
    assert!(t.last_dirty().is_empty());

    // 4. Focus modality: Pointer -> FOCUS | FOCUS_WITHIN; Keyboard -> FOCUS | FOCUS_VISIBLE | FOCUS_WITHIN.
    assert_eq!(t.set_focus(Some(n10), FocusModality::Pointer), &[n10]);
    assert_eq!(t.state(n10), InteractionState::FOCUS | InteractionState::FOCUS_WITHIN);
    assert_eq!(t.set_focus(Some(n10), FocusModality::Keyboard), &[n10]);
    assert_eq!(
        t.state(n10),
        InteractionState::FOCUS | InteractionState::FOCUS_VISIBLE | InteractionState::FOCUS_WITHIN
    );
    assert_eq!(t.set_focus(Some(n20), FocusModality::Keyboard), &[n10, n20]);
    assert_eq!(t.blur(), &[n20]);
    assert_eq!(t.set_focus(Some(n20), FocusModality::Keyboard), &[n20]);

    // 5. Disabled clears active, focus and capture; rejects new press / focus; suppresses hover.
    let _ = t.pointer_move_with(MOUSE, Some(n20), leaf);
    let _ = down(&mut t, MOUSE, n20);
    t.pointers_mut().capture_now(MOUSE, n20, true).unwrap();
    assert_eq!(t.set_disabled_slice(n20, true), &[n20]);
    assert_eq!((t.active(), t.focused(), t.captured()), (None, None, None));
    assert_eq!(t.state(n20), InteractionState::DISABLED);
    let _ = t.pointer_up_with(MOUSE, Some(n20), leaf);
    let _ = down(&mut t, MOUSE, n20);
    assert_eq!(t.active(), None, "a disabled node cannot become active");
    let _ = t.pointer_up_with(MOUSE, Some(n20), leaf);
    assert_eq!(t.set_focus(Some(n10), FocusModality::Keyboard), &[n10]);
    assert!(t.set_focus(Some(n20), FocusModality::Keyboard).is_empty());
    assert_eq!(t.focused(), Some(n10));

    // 6. Unmount clears hovered, active, focused, and disabled state.
    assert_eq!(t.remove_node_slice(n10), &[n10]);
    assert_eq!(t.focused(), None);
    assert_eq!(t.remove_node_slice(n20), &[n20]);
    assert_eq!(t.hovered(), None);
    assert!(!t.is_disabled(n20));
    assert!(t.remove_node_slice(NodeId::new(999, 0)).is_empty());
}

#[test]
fn secondary_pointers_never_steal_active_or_press() {
    let (a, b) = (NodeId::new(1, 0), NodeId::new(2, 0));
    let mut t = InteractionTracker::new();
    assert_eq!(down(&mut t, touch(7), a), Ok(true), "first touch is primary");
    assert_eq!(t.active(), Some(a));
    assert_eq!(t.hovered(), None, "touch never sets sticky :hover");
    assert_eq!(down(&mut t, touch(8), b), Ok(false), "second touch is secondary");
    assert!(t.last_dirty().is_empty());
    assert_eq!(t.active(), Some(a), "a second finger must not steal :active");
    let end = t.pointer_up_with(touch(8), Some(b), leaf);
    assert_eq!((end.clicked, end.slot.map(|s| s.primary)), (None, Some(false)));
    assert_eq!(t.active(), Some(a));
    // A new touch while the primary is still down stays secondary (W3C).
    assert_eq!(down(&mut t, touch(9), b), Ok(false));
    let end = t.pointer_up_with(touch(7), Some(a), leaf);
    assert_eq!(end.clicked, Some(a));
    assert_eq!(t.active(), None);
    let _ = t.pointer_up_with(touch(9), Some(b), leaf);
    // Mouse is primary even while touches are active; pens are primary per kind.
    let _ = down(&mut t, touch(1), a);
    assert_eq!(down(&mut t, MOUSE, b), Ok(true));
    assert_eq!(t.active(), Some(a), "a mouse press never steals the touch press owning :active");
    assert_eq!(t.active_key(), Some(touch(1)));
    assert_eq!(t.hovered(), Some(b), "the mouse still moves :hover");
    assert_eq!(t.pointer_up_with(MOUSE, Some(b), leaf).clicked, None, "and never presses");
    let _ = down(&mut t, MOUSE, b);
    assert_eq!(down(&mut t, pen(3), b), Ok(true));
    assert_eq!(down(&mut t, pen(4), b), Ok(false));
    assert_eq!(t.pointers().len(), 4);
}

#[test]
fn table_refuses_overflow_and_honours_settings_limit() {
    let n = NodeId::new(5, 0);
    let mut t = InteractionTracker::new();
    for id in 0..MAX_ACTIVE_POINTERS as u32 {
        assert!(down(&mut t, touch(id), n).is_ok());
    }
    assert_eq!(down(&mut t, touch(99), n), Err(PointerOverflow));
    assert!(t.pointers().get(touch(99)).is_none());
    assert!(t.pointers().is_refused(touch(99)), "the refusal is remembered until the contact ends");
    assert_eq!(t.pointers().len(), MAX_ACTIVE_POINTERS);
    // More refusals than the refused set holds forget the oldest, never spill.
    for id in 100..100 + MAX_ACTIVE_POINTERS as u32 {
        assert_eq!(down(&mut t, touch(id), n), Err(PointerOverflow));
    }
    assert!(!t.pointers().is_refused(touch(99)), "the oldest refusal was forgotten");
    assert!(t.pointers().is_refused(touch(100 + MAX_ACTIVE_POINTERS as u32 - 1)));
    assert!(t.pointers_mut().end_refused(touch(100)));
    assert!(!t.pointers_mut().end_refused(touch(100)));
    // Ending one frees a slot; re-pressing a live key starts a new press on it.
    let _ = t.pointer_cancel(touch(3));
    assert!(down(&mut t, touch(99), n).is_ok());
    assert!(down(&mut t, touch(99), n).is_ok());
    assert_eq!(t.pointers().len(), MAX_ACTIVE_POINTERS);
    let _ = t.pointer_cancel_all();
    assert!(!t.pointers().is_refused(touch(101)), "cancel-all forgets every refusal");
    t.pointers_mut().set_limit(2);
    assert!(down(&mut t, touch(1), n).is_ok() && down(&mut t, touch(2), n).is_ok());
    assert_eq!(down(&mut t, touch(3), n), Err(PointerOverflow));
}

#[test]
fn w3c_capture_pending_override_got_lost_and_per_pointer_release() {
    let (a, b, c) = (NodeId::new(1, 0), NodeId::new(2, 0), NodeId::new(3, 0));
    let mut t = InteractionTracker::new();
    let p = t.pointers_mut();
    assert_eq!(p.set_capture(touch(1), a), Err(CaptureError::InvalidPointer), "inactive pointer");
    let _ = down(&mut t, touch(1), a);
    let _ = down(&mut t, touch(2), b);
    let p = t.pointers_mut();
    p.capture_now(touch(1), a, false).unwrap();
    p.capture_now(touch(2), b, true).unwrap();
    assert_eq!(p.set_capture(touch(1), NodeId::NULL), Err(CaptureError::InvalidTarget));
    // Pending override: hasPointerCapture sees it at once, the switch happens at the next event.
    p.set_capture(touch(1), c).unwrap();
    assert!(p.has_capture(touch(1), c) && !p.has_capture(touch(1), a));
    assert_eq!(p.capture_of(touch(1)), Some(a));
    assert_eq!(p.process_pending_capture(touch(1)), CaptureTransition { lost: a, got: c });
    assert!(p.get(touch(1)).unwrap().claimed, "an app request is a claim");
    assert!(p.process_pending_capture(touch(1)).is_empty());
    // Releasing a node that does not hold the capture is a no-op; releasing the holder works.
    p.release_capture(touch(1), b).unwrap();
    assert!(p.process_pending_capture(touch(1)).is_empty());
    p.release_capture(touch(1), c).unwrap();
    assert_eq!(p.process_pending_capture(touch(1)), CaptureTransition { lost: c, got: NodeId::NULL });
    // Ending one pointer releases only its own capture.
    let end = t.pointer_up_with(touch(1), Some(a), leaf);
    assert_eq!(end.slot.unwrap().capture, NodeId::NULL);
    assert_eq!(t.pointers().capture_of(touch(2)), Some(b));
    // The primary pointer's capture governs the cursor; touch 2 is secondary.
    assert_eq!(t.captured(), None);
    // Unmounting the capture target prunes it.
    assert!(t.prune_disconnected(|n| n != b));
    assert_eq!(t.pointers().capture_of(touch(2)), None);
}

#[test]
fn captured_press_survives_leave_and_drag_off_hover_freezes() {
    let (a, b) = (NodeId::new(1, 0), NodeId::new(2, 0));
    let mut t = InteractionTracker::new();
    let _ = t.pointer_move_with(MOUSE, Some(a), leaf);
    let _ = down(&mut t, MOUSE, a);
    t.pointers_mut().capture_now(MOUSE, a, true).unwrap();
    assert_eq!(t.captured(), Some((MOUSE, a)));
    assert!(t.pointer_move_with(MOUSE, Some(b), leaf).is_empty(), "captured: hover frozen");
    assert_eq!((t.hovered(), t.active()), (Some(a), Some(a)));
    let _ = t.pointer_leave_slice();
    assert_eq!((t.hovered(), t.active(), t.captured_node()), (None, Some(a), Some(a)));
    let end = t.pointer_cancel(MOUSE);
    assert_eq!(end.slot.unwrap().capture, a);
    assert_eq!((t.active(), t.captured()), (None, None));
}

#[test]
fn cancel_all_clears_every_pointer_hover_active_and_drag_over() {
    let (a, b) = (NodeId::new(1, 0), NodeId::new(2, 0));
    let mut t = InteractionTracker::new();
    let _ = t.pointer_move_with(MOUSE, Some(a), leaf);
    let _ = down(&mut t, MOUSE, a);
    let _ = down(&mut t, touch(4), b);
    let _ = t.set_drag_over_with(Some(b), leaf);
    let dirty = t.pointer_cancel_all().to_vec();
    assert_eq!(dirty, vec![a, b]);
    assert!(t.pointers().is_empty());
    assert_eq!((t.hovered(), t.active(), t.drag_over()), (None, None, None));
    assert_eq!(t.exited(), &[a]);
    assert_eq!(t.drag_exited(), &[b]);
}

/// A press inside a disabled node or container activates nothing: not the node, and not its
/// enabled ancestor (HTML disabled controls dispatch no click; host conformance
/// `input/disabled_press`). Releasing into a disabled node cancels the press too.
#[test]
fn disabled_node_or_container_blocks_the_press_on_every_ancestor() {
    let (root, group, button) = (NodeId::new(1, 0), NodeId::new(2, 0), NodeId::new(3, 0));
    let parent = move |n: NodeId| match n.index() {
        3 => Some(group),
        2 => Some(root),
        _ => None,
    };
    let press = |t: &mut InteractionTracker, at: NodeId, up: NodeId| {
        t.pointer_down_with(MOUSE, [0.0, 0.0], TimestampUs(1), Some(at), parent).expect("primary");
        t.pointer_up_with(MOUSE, Some(up), parent).clicked
    };
    let mut t = InteractionTracker::new();
    assert_eq!(press(&mut t, button, button), Some(button));
    let _ = t.set_disabled_slice(button, true);
    assert_eq!(press(&mut t, button, button), None, "a disabled button presses no ancestor");
    let _ = t.set_disabled_slice(button, false);
    let _ = t.set_disabled_slice(group, true);
    assert_eq!(press(&mut t, button, button), None, "a disabled container disables its content");
    assert_eq!(press(&mut t, root, button), None, "releasing into a disabled container cancels");
    let _ = t.set_disabled_slice(group, false);
    assert_eq!(press(&mut t, button, button), Some(button));
}

#[test]
fn capture_requests_keep_the_latest_per_pointer_in_order_and_evict_the_oldest() {
    use nativeview_engine::tracker::{PointerCaptureRequest, PointerCaptureRequests};
    let req = |id: u32, node: u32, capture| PointerCaptureRequest { key: touch(id), node: NodeId::new(node, 0), capture, after_down: false };
    let mut q = PointerCaptureRequests::default();
    q.push(req(1, 5, true));
    q.push(req(2, 6, true));
    q.push(req(1, 7, false));
    assert_eq!(q.as_slice(), [req(2, 6, true), req(1, 7, false)], "the latest request per pointer, moved last");
    assert_eq!(q.get(touch(1)), Some(req(1, 7, false)));
    for id in 10..10 + MAX_ACTIVE_POINTERS as u32 {
        q.push(req(id, id, true));
    }
    assert_eq!(q.len(), MAX_ACTIVE_POINTERS, "bounded");
    assert_eq!(q.get(touch(2)), None, "the oldest pointer's request went first");
    let mut drained = Vec::new();
    q.drain(&mut |r| drained.push(r));
    assert_eq!(drained.len(), MAX_ACTIVE_POINTERS);
    assert!(q.is_empty());
    let collected = PointerCaptureRequests::collect(|sink| drained.iter().copied().for_each(sink));
    assert_eq!(collected.as_slice(), drained.as_slice());
}

#[test]
fn focus_within_clears_and_reports_dirty_on_disable_remove_and_prune() {
    let (root, panel, branch, btn) = (
        NodeId::new(1, 0),
        NodeId::new(2, 0),
        NodeId::new(3, 0),
        NodeId::new(4, 0),
    );
    let parent = move |n: NodeId| match n.index() {
        4 => Some(branch),
        3 => Some(panel),
        2 => Some(root),
        _ => None,
    };

    let mut t = InteractionTracker::new();

    // 1. Disabling the focused node clears FOCUS_WITHIN on all ancestors and marks them dirty.
    let _ = t.set_focus_with(Some(btn), FocusModality::Keyboard, parent);
    assert!(t.state(panel).contains(InteractionState::FOCUS_WITHIN));
    assert!(t.state(root).contains(InteractionState::FOCUS_WITHIN));
    let dirty = t.set_disabled_slice(btn, true);
    assert_eq!(dirty, &[root, panel, branch, btn]);
    assert_eq!(t.focused(), None);
    assert!(t.focus_chain().is_empty());
    assert!(!t.state(panel).contains(InteractionState::FOCUS_WITHIN));
    assert!(!t.state(root).contains(InteractionState::FOCUS_WITHIN));
    let _ = t.set_disabled_slice(btn, false);

    // 2. Disabling an ANCESTOR container clears focus & FOCUS_WITHIN on every node in focus_chain,
    //    and subsequent set_focus_ex_with on a descendant of the disabled container is rejected.
    let _ = t.set_focus_with(Some(btn), FocusModality::Keyboard, parent);
    let dirty = t.set_disabled_slice(branch, true);
    assert_eq!(dirty, &[root, panel, branch, btn]);
    assert_eq!(t.focused(), None);
    assert!(t.focus_chain().is_empty());
    assert!(t.set_focus_with(Some(btn), FocusModality::Keyboard, parent).is_empty());
    assert_eq!(t.focused(), None);
    let _ = t.set_disabled_slice(branch, false);

    // 3. Removing the focused node clears FOCUS_WITHIN and reports ancestors dirty.
    let _ = t.set_focus_with(Some(btn), FocusModality::Pointer, parent);
    let dirty = t.remove_node_slice(btn);
    assert_eq!(dirty, &[root, panel, branch, btn]);
    assert_eq!(t.focused(), None);
    assert!(!t.state(panel).contains(InteractionState::FOCUS_WITHIN));

    // 4. Removing an intermediate ancestor truncates focus_chain above it and reports those ancestors dirty.
    let _ = t.set_focus_with(Some(btn), FocusModality::Pointer, parent);
    let dirty = t.remove_node_slice(branch);
    assert_eq!(dirty, &[root, panel, branch]);
    assert_eq!(t.focus_chain(), &[btn]);
    assert!(!t.state(panel).contains(InteractionState::FOCUS_WITHIN));
    assert!(!t.state(root).contains(InteractionState::FOCUS_WITHIN));

    // 5. Detaching the focused subtree via prune_disconnected clears BOTH focused and FOCUS_WITHIN
    //    on surviving connected ancestors.
    let _ = t.set_focus_with(Some(btn), FocusModality::Keyboard, parent);
    assert!(t.prune_disconnected(|n| n == root || n == panel));
    assert_eq!(t.focused(), None);
    assert!(t.focus_chain().is_empty());
    assert_eq!(t.state(panel), InteractionState::NONE);
    assert_eq!(t.state(root), InteractionState::NONE);
    assert_eq!(t.state(btn), InteractionState::NONE);
}

#[test]
fn disabled_ancestor_suppresses_active_on_descendant_press_and_mid_press_disable() {
    let (root, panel, btn) = (NodeId::new(1, 0), NodeId::new(2, 0), NodeId::new(3, 0));
    let parent = move |n: NodeId| match n.index() {
        3 => Some(panel),
        2 => Some(root),
        _ => None,
    };

    let mut t = InteractionTracker::new();

    // 1. Pressing a child inside an already-disabled ancestor must NOT mark child ACTIVE or HOVER.
    let _ = t.set_disabled_slice(panel, true);
    let _ = t.pointer_move_with(MOUSE, Some(btn), parent);
    assert!(!t.state(btn).contains(InteractionState::HOVER));
    assert_eq!(
        t.pointer_down_with(MOUSE, [0.0, 0.0], TimestampUs(1), Some(btn), parent),
        Ok(true)
    );
    assert_eq!(t.active(), None);
    assert!(!t.state(btn).contains(InteractionState::ACTIVE));
    assert!(!t.state(panel).contains(InteractionState::ACTIVE));
    let _ = t.pointer_up_with(MOUSE, Some(btn), parent);
    let _ = t.set_disabled_slice(panel, false);

    // 2. Disabling an ancestor mid-press clears ACTIVE on the pressed descendant and ancestors.
    let _ = t.pointer_move_with(MOUSE, Some(btn), parent);
    assert_eq!(
        t.pointer_down_with(MOUSE, [0.0, 0.0], TimestampUs(2), Some(btn), parent),
        Ok(true)
    );
    assert!(t.state(btn).contains(InteractionState::ACTIVE));
    let dirty = t.set_disabled_slice(panel, true);
    assert!(dirty.contains(&btn));
    assert_eq!(t.active(), None);
    assert!(!t.state(btn).contains(InteractionState::ACTIVE));
    assert!(!t.state(panel).contains(InteractionState::ACTIVE));
}
