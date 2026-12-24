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
