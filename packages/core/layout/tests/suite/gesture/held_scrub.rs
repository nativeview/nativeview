//! Hold → drag → release over a menu made of scene nodes: the long press that opened it keeps its
//! contact, so the raw samples every host already sends are all it takes.

use nativeview_layout::PointerOutcomeFlags as O;
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

use super::*;

/// The finger rests on `Fx::menu` at `(50, 250)`; the menu opens beside it:
///
/// ```text
/// overlay (400,200) 200×300
/// ├─ rows[0]  (400,200) 200×50  control
/// ├─ rows[1]  (400,250) 200×50  control
/// ├─ disabled (400,300) 200×50  disabled control
/// └─ preview  (400,350) 200×50  takes a tap, is no control
/// ```
struct Menu {
    f: Fx,
    overlay: NodeId,
    rows: [NodeId; 2],
    disabled: NodeId,
}

const ROWS: [(f32, f32); 2] = [(450.0, 225.0), (450.0, 275.0)];
const DISABLED: (f32, f32) = (450.0, 325.0);
const PREVIEW: (f32, f32) = (450.0, 375.0);
/// `Fx::outside`: a button of the page.
const PAGE: (f32, f32) = (450.0, 50.0);

impl Menu {
    /// Long-presses `Fx::menu`; the app opens its menu for the `ContextMenu` it gets.
    fn open() -> Self {
        let mut f = Fx::new();
        f.touch(Down, 0, 50.0, 250.0);
        f.tick(1_000);
        f.tick(1_600);
        assert!(f.kinds().contains(&(Some(ContextMenu), f.menu)));
        let mut changes = ChangeSet::default();
        let mut tx = f.store.tx();
        let overlay = boxed(&mut tx, 400.0, 200.0, 200.0, 300.0);
        tx.edit::<Overlay>(overlay).layer(OverlayLayer::Menu).options(OverlayFlags::OPEN);
        let row = |tx: &mut nativeview_store::Transaction<'_>, y: f32| {
            let id = boxed(tx, 0.0, y, 200.0, 50.0);
            tx.edit::<Interaction>(id).listeners(listeners()).focusable(true);
            id
        };
        let rows = [row(&mut tx, 0.0), row(&mut tx, 50.0)];
        let disabled = row(&mut tx, 100.0);
        tx.edit::<Interaction>(disabled).disabled(true);
        let preview = boxed(&mut tx, 0.0, 150.0, 200.0, 50.0);
        tx.edit::<Interaction>(preview).listeners(listeners());
        tx.set_children(overlay, &[rows[0], rows[1], disabled, preview]);
        tx.set_children(NodeId::ROOT, &[f.list, f.outside, overlay]);
        tx.commit_into(&mut changes);
        f.scene.commit_frame(&f.store, &changes);
        Self { f, overlay, rows, disabled }
    }

    fn to(&mut self, kind: InteractionEvent, (x, y): (f32, f32)) -> O {
        let o = self.f.touch(kind, 2_000, x, y).outcome;
        assert!(o.contains(O::CONSUMED), "the contact stays the core's");
        o.difference(O::CONSUMED)
    }

    fn pressed(&self) -> Vec<NodeId> {
        self.f.kinds().iter().filter(|(k, _)| *k == Some(Press)).map(|&(_, n)| n).collect()
    }

    fn assert_no_highlight(&self) {
        assert!(self.rows.iter().all(|&r| !self.f.active(r)) && !self.f.active(self.disabled));
    }

    fn update(&mut self, edit: impl FnOnce(&mut nativeview_store::Transaction<'_>)) {
        let mut changes = ChangeSet::default();
        let mut tx = self.f.store.tx();
        edit(&mut tx);
        tx.commit_into(&mut changes);
        self.f.scene.commit_frame(&self.f.store, &changes);
    }
}

#[test]
fn the_held_finger_goes_on_into_the_menu_and_presses_the_row_it_is_released_on() {
    let mut m = Menu::open();
    let [a, b] = m.rows;
    assert_eq!(m.to(Move, ROWS[0]), O::TARGETED | O::HAPTIC_SELECTION);
    assert_eq!(m.f.kinds(), [(Some(Enter), a), (Some(Move), a)]);
    assert!(m.f.active(a));
    assert_eq!(m.to(Move, ROWS[0]), O::TARGETED, "one tick per target");
    assert_eq!(m.to(Move, ROWS[1]), O::TARGETED | O::HAPTIC_SELECTION);
    assert_eq!(m.f.kinds(), [(Some(Leave), a), (Some(Enter), b), (Some(Move), b)]);
    assert!(!m.f.active(a) && m.f.active(b));
    assert_eq!(m.to(Up, ROWS[1]), O::TARGETED | O::PRESSED | O::HAPTIC_IMPACT);
    assert_eq!(m.pressed(), [b]);
    m.assert_no_highlight();

    // The gesture is over: the next tap is an ordinary one.
    m.f.touch(Down, 3_000, ROWS[0].0, ROWS[0].1);
    let r = m.f.touch(Up, 3_050, ROWS[0].0, ROWS[0].1);
    assert_eq!((r.clicked, m.pressed()), (Some(a), vec![a]));
}

#[test]
fn a_still_finger_presses_nothing_even_when_a_row_opened_under_it() {
    let mut m = Menu::open();
    let overlay = m.overlay;
    m.update(|tx| {
        tx.edit::<Layout>(overlay).inset_left(Length::points(0.0)).inset_top(Length::points(230.0));
    });
    assert_eq!(m.to(Move, (55.0, 254.0)), O::empty());
    m.assert_no_highlight();
    assert_eq!(m.to(Up, (55.0, 254.0)), O::empty());
    assert!(m.pressed().is_empty());
}

#[test]
fn only_enabled_controls_of_the_menu_are_targets() {
    for at in [DISABLED, PREVIEW, PAGE, (700.0, 550.0)] {
        let mut m = Menu::open();
        assert_eq!(m.to(Move, ROWS[0]), O::TARGETED | O::HAPTIC_SELECTION);
        assert_eq!(m.to(Move, at), O::empty(), "{at:?}");
        m.assert_no_highlight();
        assert_eq!(m.to(Up, at), O::empty(), "{at:?}");
        assert!(m.pressed().is_empty(), "{at:?}");
        assert_eq!(m.f.scene.open_overlays().len(), 1, "releasing on nothing leaves the menu open");
    }
}

#[test]
fn a_long_press_that_opened_nothing_presses_nothing() {
    let mut f = Fx::new();
    f.touch(Down, 0, 50.0, 250.0);
    f.tick(1_000);
    f.tick(1_600);
    for (kind, (x, y)) in [(Move, PAGE), (Move, (50.0, 50.0)), (Up, (50.0, 50.0))] {
        assert_eq!(f.touch(kind, 2_000, x, y).outcome, O::CONSUMED);
        assert!(f.kinds().is_empty());
    }
}

#[test]
fn a_menu_opened_from_inside_an_overlay_leaves_that_overlay_alone() {
    let mut m = Menu::open();
    // The trigger itself lies in the light-dismiss overlay now: its controls are the page.
    let (menu, overlay, list) = (m.f.menu, m.overlay, m.f.list);
    let rows = m.rows;
    m.update(|tx| {
        tx.set_children(list, &[]);
        tx.set_children(overlay, &[rows[0], rows[1], menu]);
    });
    assert_eq!(m.to(Move, ROWS[0]), O::empty());
    assert_eq!(m.to(Up, ROWS[0]), O::empty());
}

#[test]
fn cancel_a_second_finger_and_a_window_cancel_end_it_without_a_press() {
    for end in 0..3 {
        let mut m = Menu::open();
        let a = m.rows[0];
        let _ = m.to(Move, ROWS[0]);
        match end {
            0 => assert_eq!(m.to(Cancel, ROWS[0]), O::empty()),
            1 => drop(m.f.send(Down, NV_POINTER_TYPE_TOUCH, 4, 2_100, 700.0, 550.0)),
            _ => drop(m.f.send(Cancel, NV_POINTER_TYPE_TOUCH, nativeview_abi::NV_POINTER_ID_ALL, 2_100, 0.0, 0.0)),
        }
        assert!(m.f.kinds().contains(&(Some(Leave), a)), "ending {end}");
        m.assert_no_highlight();
        m.f.touch(Move, 2_200, ROWS[1].0, ROWS[1].1);
        m.f.touch(Up, 2_200, ROWS[1].0, ROWS[1].1);
        assert!(m.pressed().is_empty(), "ending {end}");
        m.assert_no_highlight();
    }
}

#[test]
fn a_menu_closed_or_changed_mid_drag_is_followed_live() {
    let mut m = Menu::open();
    let [a, _] = m.rows;
    let _ = m.to(Move, ROWS[0]);
    m.update(|tx| {
        tx.edit::<Interaction>(a).disabled(true);
    });
    m.assert_no_highlight();
    assert_eq!(m.to(Move, ROWS[0]), O::empty());
    assert_eq!(m.to(Move, ROWS[1]), O::TARGETED | O::HAPTIC_SELECTION, "the drag goes on");
    let overlay = m.overlay;
    m.update(|tx| {
        tx.edit::<Overlay>(overlay).options(OverlayFlags::empty());
    });
    assert_eq!(m.to(Up, ROWS[1]), O::empty());
    assert!(m.pressed().is_empty());
    m.assert_no_highlight();
}

#[test]
fn a_lost_release_does_not_leak_into_the_next_contact() {
    let mut m = Menu::open();
    let _ = m.to(Move, ROWS[0]);
    let [_, b] = m.rows;
    m.f.touch(Down, 3_000, ROWS[1].0, ROWS[1].1);
    assert!(m.f.active(b) && !m.f.active(m.rows[0]));
    let r = m.f.touch(Up, 3_050, ROWS[1].0, ROWS[1].1);
    assert_eq!((r.clicked, m.pressed()), (Some(b), vec![b]));
}

#[test]
fn a_host_that_presents_its_own_menu_takes_the_scrub_over() {
    let mut m = Menu::open();
    m.f.raw.clear();
    m.f.raw.push_pointer_scrub(
        nativeview_abi::PointerEventInput {
            pointer_id: 3,
            pointer_type: NV_POINTER_TYPE_TOUCH,
            ..nativeview_abi::PointerEventInput::at(S, NodeId::NULL, TimestampUs(1), Down, 50.0, 250.0)
        },
        None,
    );
    let ev = m.f.raw.as_validated().get(0).expect("one scrub sample");
    let _ = m.f.scene.resolve_scrub_pointer(&m.f.store, &ev, EventSet::EMPTY, &mut m.f.out);
    // The host hit-tests from here on: the raw samples of the contact decide nothing.
    assert_eq!(m.f.touch(Move, 2_000, ROWS[0].0, ROWS[0].1).outcome, O::empty());
    m.assert_no_highlight();
}

#[test]
fn held_samples_allocate_nothing_in_steady_state() {
    assert_counts_only_this_thread();
    let mut m = Menu::open();
    let run = |m: &mut Menu| {
        for at in [ROWS[0], ROWS[1], PAGE] {
            m.f.touch(Move, 2_000, at.0, at.1);
        }
    };
    run(&mut m);
    run(&mut m);
    let (_, allocs) = count_allocs(|| (0..100).for_each(|_| run(&mut m)));
    assert_eq!(allocs, 0, "steady-state scrubbing allocated {allocs} times");
}

fn send_mouse_btn(
    f: &mut Fx,
    phase: InteractionEvent,
    button: u8,
    buttons: u16,
    ms: u64,
    (x, y): (f32, f32),
) -> nativeview_layout::PointerResolution {
    f.raw.clear();
    f.raw.push_pointer_raw(nativeview_abi::RawPointerInput {
        surface: S,
        timestamp: TimestampUs(ms * 1_000),
        event: phase,
        x,
        y,
        pointer_id: 1,
        buttons,
        pointer_type: nativeview_abi::NV_POINTER_TYPE_MOUSE,
        flags: EventFlags::EMPTY.with_pointer_button(button),
    });
    f.out.clear();
    let ev = f.raw.as_validated().get(0).expect("one sample");
    f.scene.resolve_pointer(&f.store, &ev, &mut f.out).expect("resolved")
}

impl Menu {
    /// Opens the same custom overlay menu from a mouse secondary button-down on `Fx::menu`.
    fn open_by_mouse_down() -> Self {
        let mut f = Fx::new();
        f.scene.set_context_menu_on_secondary_down(true);
        let r = send_mouse_btn(&mut f, Down, 2, 2, 100, (50.0, 250.0));
        assert!(r.outcome.contains(O::CONSUMED));
        assert!(f.kinds().contains(&(Some(ContextMenu), f.menu)));
        let mut changes = ChangeSet::default();
        let mut tx = f.store.tx();
        let overlay = boxed(&mut tx, 400.0, 200.0, 200.0, 300.0);
        tx.edit::<Overlay>(overlay).layer(OverlayLayer::Menu).options(OverlayFlags::OPEN);
        let row = |tx: &mut nativeview_store::Transaction<'_>, y: f32| {
            let id = boxed(tx, 0.0, y, 200.0, 50.0);
            tx.edit::<Interaction>(id).listeners(listeners()).focusable(true);
            id
        };
        let rows = [row(&mut tx, 0.0), row(&mut tx, 50.0)];
        let disabled = row(&mut tx, 100.0);
        tx.edit::<Interaction>(disabled).disabled(true);
        let preview = boxed(&mut tx, 0.0, 150.0, 200.0, 50.0);
        tx.edit::<Interaction>(preview).listeners(listeners());
        tx.set_children(overlay, &[rows[0], rows[1], disabled, preview]);
        tx.set_children(NodeId::ROOT, &[f.list, f.outside, overlay]);
        tx.commit_into(&mut changes);
        f.scene.commit_frame(&f.store, &changes);
        Self { f, overlay, rows, disabled }
    }

    fn mouse_to(&mut self, kind: InteractionEvent, at: (f32, f32)) -> O {
        let (btn, btns) = match kind {
            Up => (2, 0),
            Move => (0, 2),
            Cancel => (0, 0),
            _ => (2, 2),
        };
        let o = send_mouse_btn(&mut self.f, kind, btn, btns, 200, at).outcome;
        assert!(o.contains(O::CONSUMED), "held mouse scrub stays consumed");
        o.difference(O::CONSUMED)
    }

    fn hovered(&self, node: NodeId) -> bool {
        self.f.scene.interaction_tracker().hovered_chain().contains(&node)
    }
}

#[test]
fn mouse_secondary_down_hold_drag_release_scrubs_and_activates_custom_menu() {
    let mut m = Menu::open_by_mouse_down();
    let [a, b] = m.rows;

    // Drag across rows while right button is held: mouse sets both `:active` and `:hover`.
    assert_eq!(m.mouse_to(Move, ROWS[0]), O::TARGETED | O::HAPTIC_SELECTION);
    assert!(m.f.active(a) && m.hovered(a));
    assert_eq!(m.mouse_to(Move, ROWS[1]), O::TARGETED | O::HAPTIC_SELECTION);
    assert!(!m.f.active(a) && !m.hovered(a) && m.f.active(b) && m.hovered(b));

    // Releasing right button over row B activates it and ends the scrub cleanly.
    assert_eq!(m.mouse_to(Up, ROWS[1]), O::TARGETED | O::PRESSED | O::HAPTIC_IMPACT);
    assert_eq!(m.pressed(), [b]);
    m.assert_no_highlight();
    assert!(!m.hovered(b));

    // Subsequent normal left-click works cleanly.
    let _ = send_mouse_btn(&mut m.f, Down, 0, 1, 300, ROWS[0]);
    let r = send_mouse_btn(&mut m.f, Up, 0, 0, 320, ROWS[0]);
    assert_eq!((r.clicked, m.pressed()), (Some(a), vec![a]));
}

#[test]
fn mouse_short_right_click_stays_open_even_when_row_opens_under_cursor() {
    let mut m = Menu::open_by_mouse_down();
    let overlay = m.overlay;
    // Move the overlay directly beneath the right-click origin `(50, 250)`.
    m.update(|tx| {
        tx.edit::<Layout>(overlay).inset_left(Length::points(0.0)).inset_top(Length::points(230.0));
    });
    // Slight jitter within 10px scrub slop: must neither highlight nor activate on release.
    assert_eq!(m.mouse_to(Move, (54.0, 253.0)), O::empty());
    m.assert_no_highlight();
    assert_eq!(m.mouse_to(Up, (54.0, 253.0)), O::empty());
    assert!(m.pressed().is_empty());
    assert_eq!(m.f.scene.open_overlays().len(), 1, "short right-click leaves custom menu open");

    // A follow-up normal left click activates the row under the cursor.
    let a = m.rows[0];
    let _ = send_mouse_btn(&mut m.f, Down, 0, 1, 300, (54.0, 253.0));
    let r = send_mouse_btn(&mut m.f, Up, 0, 0, 320, (54.0, 253.0));
    assert_eq!((r.clicked, m.pressed()), (Some(a), vec![a]));
}

#[test]
fn mouse_scrub_chord_and_window_cancel_end_without_activation() {
    // 1. Chorded Right+Left: pressing Left while holding Right cancels scrub without activating
    //    on Left down, emits NO orphan PointerUp on Left release, keeps secondary slot alive, and
    //    balances the original trigger PointerDown with exactly one terminal PointerUp when Right releases!
    let mut m = Menu::open_by_mouse_down();
    let trigger = m.f.menu;
    let [a, b] = m.rows;
    assert_eq!(m.mouse_to(Move, ROWS[0]), O::TARGETED | O::HAPTIC_SELECTION);
    assert!(m.f.active(a));
    let _ = send_mouse_btn(&mut m.f, Down, 0, 3, 210, ROWS[0]);
    m.assert_no_highlight();
    assert!(m.pressed().is_empty(), "chorded left-down must not activate");
    assert!(m.f.kinds().iter().all(|(k, _)| *k != Some(Down)), "consumed chord left-down emits no PointerDown");
    let _ = send_mouse_btn(&mut m.f, Up, 0, 2, 220, ROWS[0]);
    assert!(m.pressed().is_empty(), "chorded left-up must not activate row A");
    assert!(m.f.kinds().iter().all(|(k, _)| *k != Some(Up)), "consumed chord left-up must emit no orphan PointerUp");
    assert!(!m.f.scene.interaction_tracker().pointers().is_empty(), "secondary slot stays alive until Right releases");
    let _ = send_mouse_btn(&mut m.f, Up, 2, 0, 230, ROWS[1]);
    assert!(m.pressed().is_empty(), "final right-up after chord must not activate");
    let ups: Vec<_> = m.f.kinds().into_iter().filter(|(k, _)| *k == Some(Up)).collect();
    assert_eq!(ups, vec![(Some(Up), trigger)], "final right-up delivers exactly one balanced PointerUp to original trigger");
    assert!(m.f.scene.interaction_tracker().pointers().is_empty(), "final right-up closes slot cleanly");

    // 2. Window unfocus (`NV_POINTER_ID_ALL` cancel) clears scrub cleanly.
    let mut m2 = Menu::open_by_mouse_down();
    let _ = m2.mouse_to(Move, ROWS[0]);
    let _ = m2.f.send(Cancel, nativeview_abi::NV_POINTER_TYPE_MOUSE, nativeview_abi::NV_POINTER_ID_ALL, 250, 0.0, 0.0);
    m2.assert_no_highlight();
    let _ = send_mouse_btn(&mut m2.f, Up, 2, 0, 260, ROWS[1]);
    assert!(m2.pressed().is_empty());
    let _ = b;
}

#[test]
fn mouse_held_scrub_allocates_nothing_in_steady_state() {
    assert_counts_only_this_thread();
    let mut m = Menu::open_by_mouse_down();
    let run = |m: &mut Menu| {
        for at in [ROWS[0], ROWS[1], PAGE] {
            let _ = m.mouse_to(Move, at);
        }
    };
    run(&mut m);
    run(&mut m);
    let (_, allocs) = count_allocs(|| (0..100).for_each(|_| run(&mut m)));
    assert_eq!(allocs, 0, "steady-state mouse scrubbing allocated {allocs} times");
}

#[test]
fn mouse_secondary_down_respects_nested_native_trigger_precedence_and_balances_pointer_lifecycle() {
    // 1. Nested native menu_trigger (no Interaction listener) inside an outer Custom ContextMenu
    //    listener must NOT be stolen by the outer Custom listener (deepest painted node wins).
    let mut f = Fx::new();
    f.scene.set_context_menu_on_secondary_down(true);
    let native_child = {
        let mut changes = ChangeSet::default();
        let mut tx = f.store.tx();
        let child = boxed(&mut tx, 10.0, 10.0, 80.0, 80.0);
        tx.set_children(f.menu, &[child]);
        tx.commit_into(&mut changes);
        f.scene.commit_frame(&f.store, &changes);
        child
    };
    // Mark `native_child` as a native menu trigger (via a flag-free predicate matching `native_child`'s parent).
    f.scene.set_menu_trigger(Some(|store, node| {
        store.parent(node).is_some() && store.children(node).is_empty() && store.try_row::<Interaction>(node).is_none()
    }));
    let r = send_mouse_btn(&mut f, Down, 2, 2, 100, (50.0, 250.0));
    assert!(!r.outcome.contains(O::CONSUMED), "nested native trigger must not be consumed by ancestor Custom listener");
    assert!(f.kinds().iter().all(|(k, _)| *k != Some(ContextMenu)));
    let _ = native_child;

    // 2. Balanced pointer lifecycle: short right-click balances PointerDown with PointerUp,
    //    scrub activation balances PointerDown on trigger with PointerCancel, and pending capture
    //    settles with LostPointerCapture on release/cancel.
    let mut m = Menu::open_by_mouse_down();
    let trigger = m.f.menu;
    let _ = m.mouse_to(Up, (52.0, 252.0));
    assert!(m.f.kinds().iter().any(|(k, n)| *k == Some(Up) && *n == trigger), "short right-click balances PointerDown with PointerUp");

    let mut m2 = Menu::open_by_mouse_down();
    let trigger2 = m2.f.menu;
    let b = m2.rows[1];
    let _ = m2.mouse_to(Move, ROWS[1]);
    let _ = m2.mouse_to(Up, ROWS[1]);
    assert!(m2.f.kinds().contains(&(Some(Press), b)));
    assert!(m2.f.kinds().contains(&(Some(Cancel), trigger2)), "scrub activation balances trigger PointerDown with PointerCancel");

    let mut m3 = Menu::open_by_mouse_down();
    let trigger3 = m3.f.menu;
    let key = nativeview_engine::tracker::PointerKey::new(nativeview_engine::tracker::PointerType::Mouse, 1);
    m3.f.scene.request_pointer_capture(&m3.f.store, nativeview_engine::tracker::PointerCaptureRequest { key, node: trigger3, capture: true, after_down: false }).expect("capture");
    // Intervening Move directly over a menu row settles GotPointerCapture, sets TARGETED|CAPTURED
    // + r.capture, and delivers ONLY ONE PointerMove (CAPTURE, to trigger3) — never a duplicate!
    let r_cap_move = send_mouse_btn(&mut m3.f, Move, 2, 2, 200, ROWS[0]);
    assert_eq!(r_cap_move.capture, Some(trigger3), "captured move records r.capture");
    assert!(r_cap_move.outcome.contains(O::TARGETED | O::CAPTURED), "captured row move sets TARGETED|CAPTURED");
    assert!(m3.f.kinds().contains(&(Some(Got), trigger3)), "intervening move settles GotPointerCapture");
    let moves: Vec<_> = m3.f.out.as_validated().iter().filter(|e| e.interaction() == Some(Move)).collect();
    assert_eq!(moves.len(), 1, "captured scrub move must emit exactly one PointerMove: {moves:?}");
    assert_eq!(moves[0].node(), trigger3, "captured PointerMove targets capture owner, not hovered row");
    assert!(moves[0].flags().contains(EventFlags::CAPTURE), "captured PointerMove carries CAPTURE flag");
    // Captured move over empty page space also reports TARGETED|CAPTURED and routes to trigger3.
    let r_cap_page = send_mouse_btn(&mut m3.f, Move, 2, 2, 205, PAGE);
    assert_eq!(r_cap_page.capture, Some(trigger3));
    assert!(r_cap_page.outcome.contains(O::TARGETED | O::CAPTURED), "captured page move sets TARGETED|CAPTURED");
    let _ = m3.mouse_to(Up, PAGE);
    assert!(m3.f.kinds().contains(&(Some(Up), trigger3)), "captured release balances PointerUp");
    assert!(m3.f.kinds().contains(&(Some(Lost), trigger3)), "captured release emits LostPointerCapture");

    // 3. Releasing over a non-activating unrelated node delivers terminal PointerUp to the original
    //    trigger (not the unrelated node), avoiding a stranded PointerDown on the trigger.
    let mut m4 = Menu::open_by_mouse_down();
    let trigger4 = m4.f.menu;
    let unrelated = {
        let mut kids = m4.f.store.children(NodeId::ROOT).to_vec();
        let mut changes = ChangeSet::default();
        let mut tx = m4.f.store.tx();
        let u = boxed(&mut tx, 260.0, 200.0, 80.0, 80.0);
        tx.edit::<Interaction>(u).listen(Up);
        kids.push(u);
        tx.set_children(NodeId::ROOT, &kids);
        tx.commit_into(&mut changes);
        m4.f.scene.commit_frame(&m4.f.store, &changes);
        u
    };
    let _ = m4.mouse_to(Move, (290.0, 240.0));
    let _ = m4.mouse_to(Up, (290.0, 240.0));
    assert!(m4.f.kinds().contains(&(Some(Up), trigger4)), "release over unrelated node balances original trigger PointerUp");
    assert!(!m4.f.kinds().contains(&(Some(Up), unrelated)), "unrelated non-activating node must not steal trigger PointerUp");

    // 4. Subtree hit-testing must NEVER corrupt subsequent full-scene hit queries for siblings.
    let sub_hit = m4.f.scene.hit_test_subtree_with_overrides(
        &m4.f.store, trigger4, 50.0, 250.0, nativeview_layout::TransformOverrides(|_, b| b), |_| true,
    );
    assert_eq!(sub_hit, Some(trigger4));
    assert_eq!(
        m4.f.scene.hit_test_painted(&m4.f.store, 290.0, 240.0),
        Some(unrelated),
        "full-scene hit query after hit_test_subtree_with_overrides must still hit siblings"
    );
}

#[test]
fn secondary_click_stays_inside_the_popover_in_both_button_conventions() {
    use nativeview_abi::NV_POINTER_TYPE_MOUSE;
    for on_down in [true, false] {
        for (inside, pressable) in [(false, true), (true, true), (false, false)] {
            let mut f = Fx::new();
            f.scene.set_context_menu_on_secondary_down(on_down);
            let mut changes = ChangeSet::default();
            let mut tx = f.store.tx();
            let popup = boxed(&mut tx, 0., 0., 200., 100.);
            let row = boxed(&mut tx, 0., 0., 180., 80.);
            tx.edit::<Overlay>(popup).layer(OverlayLayer::Popover).options(OverlayFlags::OPEN);
            if pressable {
                tx.edit::<Interaction>(row).listeners(EventSet::default().with(Press));
            }
            if inside {
                tx.edit::<Interaction>(popup).listeners(listeners());
            }
            tx.set_children(popup, &[row]);
            tx.set_children(f.menu, &[popup]);
            tx.commit_into(&mut changes);
            f.scene.commit_frame(&f.store, &changes);
            let overlay = f.scene.resolved_overlay(popup).expect("open popover");
            let (x, y) = (overlay.origin_x + 30., overlay.origin_y + 30.);
            for phase in [Down, Up] {
                f.send_button(phase, NV_POINTER_TYPE_MOUSE, 1, 2, 10, x, y);
                let menus: Vec<_> = f.kinds().into_iter()
                    .filter_map(|(k, n)| (k == Some(ContextMenu)).then_some(n)).collect();
                let expected = (inside && (phase == Down) == on_down).then_some(popup);
                assert_eq!(menus, expected.as_slice(), "{phase:?}, on_down {on_down}, inside {inside}, pressable {pressable}");
            }
        }
    }
}
