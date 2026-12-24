//! Press-drag-release scrub samples (`EventFlags::SCRUB`): one highlight, one haptic and one
//! `Press` per target, and no trace after every way a scrub can end.

use core::num::NonZeroU32;

use nativeview_abi::{
    EventBatchBuf, InteractionEvent, NodeId, PointerEventInput, ScrubTarget, TimestampUs,
    NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_TOUCH,
};
use nativeview_layout::{PointerOutcomeFlags as O, PointerResolution};
use nativeview_store::ChangeSet;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::tables::Interaction;
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

use InteractionEvent::{
    PointerCancel as Cancel, PointerDown as Down, PointerEnter as Enter, PointerLeave as Leave,
    PointerMove as Move, PointerUp as Up, Press,
};

use super::pointer_resolve::{Fx, S};

const FINGER: u32 = 4;
const HELD: InteractionState = InteractionState::ACTIVE;

fn push(raw: &mut EventBatchBuf, kind: InteractionEvent, ty: u8, id: u32, at: (f32, f32), hit: Option<ScrubTarget>) {
    raw.push_pointer_scrub(
        PointerEventInput {
            pointer_id: id,
            pointer_type: ty,
            ..PointerEventInput::at(S, NodeId::NULL, TimestampUs(9), kind, at.0, at.1)
        },
        hit,
    );
}

impl Fx {
    fn scrub_as(&mut self, kind: InteractionEvent, ty: u8, id: u32, y: f32, hit: Option<ScrubTarget>) -> PointerResolution {
        self.raw.clear();
        self.out.clear();
        push(&mut self.raw, kind, ty, id, (10.0, y), hit);
        let ev = self.raw.as_validated().get(0).expect("one scrub sample");
        self.scene.resolve_scrub_pointer(&self.store, &ev, Default::default(), &mut self.out)
    }

    fn scrub(&mut self, kind: InteractionEvent, y: f32, hit: Option<NodeId>) -> PointerResolution {
        self.scrub_as(kind, NV_POINTER_TYPE_TOUCH, FINGER, y, hit.map(ScrubTarget::Node))
    }

    /// A finger that opened a menu at `y = 10` and dragged onto the slider.
    fn dragged() -> Self {
        let mut f = Self::new(None);
        let hit = f.slider;
        let _ = f.scrub(Down, 10.0, None);
        assert_eq!(f.scrub(Move, 80.0, Some(hit)).outcome, O::TARGETED | O::HAPTIC_SELECTION);
        assert_eq!(f.state(hit), HELD);
        f
    }

    fn presses(&self) -> usize {
        self.kinds().iter().filter(|(k, _)| *k == Some(Press)).count()
    }

    /// Neither node is highlighted and lifting the finger presses nothing.
    fn assert_over(&mut self) {
        assert_eq!((self.state(self.a), self.state(self.b)), (InteractionState::NONE, InteractionState::NONE));
        let (a, b) = (self.a, self.b);
        for hit in [a, b] {
            let r = self.scrub(Up, 80.0, Some(hit));
            assert_eq!((r.clicked, self.presses(), r.outcome), (None, 0, O::empty()));
        }
    }
}

#[test]
fn a_touch_highlights_each_target_once_and_presses_the_one_it_is_released_on() {
    let mut f = Fx::dragged();
    let (a, b) = (f.a, f.b);
    let r = f.scrub(Move, 81.0, Some(a));
    assert!(r.changed);
    let slider = f.slider;
    assert_eq!(f.kinds(), vec![(Some(Leave), slider), (Some(Enter), a), (Some(Move), a)]);

    let r = f.scrub(Move, 82.0, Some(a));
    assert_eq!((r.outcome, r.changed), (O::TARGETED, false), "no repeated haptic");
    assert_eq!(f.kinds(), vec![(Some(Move), a)]);

    let r = f.scrub(Move, 83.0, Some(b));
    assert_eq!(r.outcome, O::TARGETED | O::HAPTIC_SELECTION);
    assert_eq!(f.kinds(), vec![(Some(Leave), a), (Some(Enter), b), (Some(Move), b)]);
    assert_eq!((f.state(a), f.state(b)), (InteractionState::NONE, HELD));

    let r = f.scrub(Move, 84.0, None);
    assert_eq!((r.outcome, f.kinds()), (O::empty(), vec![(Some(Leave), b)]));

    let _ = f.scrub(Move, 85.0, Some(b));
    let r = f.scrub(Up, 85.0, Some(b));
    assert_eq!(r.outcome, O::TARGETED | O::PRESSED | O::HAPTIC_IMPACT);
    assert_eq!(r.clicked, Some(b));
    assert_eq!(f.kinds(), vec![(Some(Up), b), (Some(Leave), b), (Some(Press), b)]);
    f.assert_over();
}

#[test]
fn a_mouse_scrub_also_hovers() {
    let mut f = Fx::new(None);
    let b = f.b;
    let hit = Some(ScrubTarget::Node(b));
    let _ = f.scrub_as(Down, NV_POINTER_TYPE_MOUSE, 1, 10.0, None);
    let _ = f.scrub_as(Move, NV_POINTER_TYPE_MOUSE, 1, 80.0, hit);
    assert_eq!(f.state(b), InteractionState::HOVER | HELD);
    let r = f.scrub_as(Up, NV_POINTER_TYPE_MOUSE, 1, 80.0, hit);
    assert_eq!((r.clicked, f.state(b)), (Some(b), InteractionState::NONE));
}

#[test]
fn a_still_finger_neither_highlights_nor_presses_what_appears_under_it() {
    let mut f = Fx::new(None);
    let a = f.a;
    let _ = f.scrub(Down, 10.0, None);
    let r = f.scrub(Move, 19.0, Some(a));
    assert_eq!((r.outcome, f.state(a)), (O::empty(), InteractionState::NONE));
    let r = f.scrub(Up, 19.0, Some(a));
    assert_eq!((r.clicked, f.kinds()), (None, vec![]));
}

#[test]
fn a_host_row_comes_back_as_outcome_bits_only() {
    let mut f = Fx::dragged();
    let row = Some(ScrubTarget::Host(NonZeroU32::new(3).unwrap()));
    let mut row_sample = |kind| f.scrub_as(kind, NV_POINTER_TYPE_TOUCH, FINGER, 90.0, row).outcome;
    assert_eq!(row_sample(Move), O::TARGETED | O::HAPTIC_SELECTION);
    assert_eq!(row_sample(Move), O::TARGETED);
    assert_eq!(row_sample(Up), O::TARGETED | O::HAPTIC_IMPACT);
    assert_eq!(row_sample(Up), O::empty());
    assert!(f.kinds().is_empty());
}

#[test]
fn a_node_that_takes_no_press_resolves_to_the_one_around_it() {
    let mut f = Fx::new(None);
    let mut changes = ChangeSet::default();
    let mut tx = f.store.tx();
    let label = tx.create();
    tx.set_children(f.a, &[label]);
    tx.commit_into(&mut changes);
    f.scene.commit_frame(&f.store, &changes);
    let a = f.a;
    let _ = f.scrub(Down, 10.0, None);
    assert_eq!(f.scrub(Move, 80.0, Some(label)).outcome, O::TARGETED | O::HAPTIC_SELECTION);
    assert_eq!(f.scrub(Move, 81.0, Some(a)).outcome, O::TARGETED, "label and button are one target");
    assert_eq!(f.scrub(Move, 82.0, Some(NodeId::ROOT)).outcome, O::empty(), "nothing above takes a press");
    assert_eq!(f.scrub(Up, 83.0, Some(label)).clicked, Some(a));
}

#[test]
fn releasing_on_nothing_presses_nothing() {
    let mut f = Fx::dragged();
    let r = f.scrub(Up, 90.0, None);
    assert_eq!((r.outcome, r.clicked, f.presses()), (O::empty(), None, 0));
    f.assert_over();
}

#[test]
fn cancel_clears_the_highlight_without_a_press() {
    let mut f = Fx::dragged();
    let a = f.a;
    let _ = f.scrub(Move, 80.0, Some(a));
    let r = f.scrub(Cancel, 80.0, None);
    assert_eq!((r.outcome, f.kinds()), (O::empty(), vec![(Some(Leave), a)]));
    f.assert_over();
}

#[test]
fn a_second_finger_ends_the_scrub_through_either_channel() {
    for raw in [false, true] {
        let mut f = Fx::dragged();
        let a = f.a;
        let _ = f.scrub(Move, 80.0, Some(a));
        if raw {
            let _ = f.touch(Down, FINGER + 1, 700.0, 500.0);
            assert!(f.kinds().contains(&(Some(Leave), a)));
        } else {
            let _ = f.scrub_as(Down, NV_POINTER_TYPE_TOUCH, FINGER + 1, 80.0, None);
        }
        assert_eq!(f.scrub(Move, 81.0, Some(a)).outcome, O::empty());
        f.assert_over();
    }
}

#[test]
fn a_window_cancel_ends_the_scrub() {
    let mut f = Fx::dragged();
    let _ = f.touch(Cancel, nativeview_abi::NV_POINTER_ID_ALL, 0.0, 0.0);
    f.assert_over();
}

#[test]
fn a_target_disabled_or_removed_mid_drag_is_released_untouched() {
    for remove in [false, true] {
        let mut f = Fx::new(None);
        let a = f.a;
        let _ = f.scrub(Down, 10.0, None);
        let _ = f.scrub(Move, 80.0, Some(a));
        let mut changes = ChangeSet::default();
        let mut tx = f.store.tx();
        if remove {
            tx.remove(a);
        } else {
            tx.edit::<Interaction>(a).disabled(true);
        }
        tx.commit_into(&mut changes);
        f.scene.commit_frame(&f.store, &changes);
        assert_eq!(f.state(a) & HELD, InteractionState::NONE);
        assert_eq!(f.state(NodeId::ROOT), InteractionState::NONE, "no ancestor keeps the highlight");
        assert_eq!(f.scrub(Move, 81.0, Some(a)).outcome, O::empty());
        // The drag goes on: another target still works.
        let b = f.b;
        assert_eq!(f.scrub(Move, 82.0, Some(b)).outcome, O::TARGETED | O::HAPTIC_SELECTION);
        let r = f.scrub(Up, 82.0, Some(a));
        assert_eq!((r.clicked, f.presses()), (None, 0));
        assert_eq!(f.state(b), InteractionState::NONE);
    }
}

#[test]
fn starting_cancels_the_press_that_opened_the_menu_and_owns_its_contact() {
    let mut f = Fx::new(None);
    let (a, b) = (f.a, f.b);
    let _ = f.touch(Down, FINGER, 10.0, 10.0);
    assert_eq!(f.state(a), HELD);
    let _ = f.scrub(Down, 10.0, None);
    assert!(f.kinds().contains(&(Some(Cancel), a)));
    assert_eq!(f.state(a), InteractionState::NONE);
    let _ = f.scrub(Move, 80.0, Some(b));
    // The surface under the menu may still forward the same contact.
    for kind in [Move, Up, Cancel] {
        let r = f.touch(kind, FINGER, 10.0, 80.0);
        assert_eq!((r.outcome, f.kinds()), (O::empty(), vec![]));
    }
    assert_eq!(f.state(b), HELD);
    assert_eq!(f.scrub(Up, 80.0, Some(b)).clicked, Some(b));
}

#[test]
fn scrub_samples_allocate_nothing_in_steady_state() {
    assert_counts_only_this_thread();
    let mut f = Fx::new(None);
    let node = |id| Some(ScrubTarget::Node(id));
    let row = Some(ScrubTarget::Host(NonZeroU32::MIN));
    let plan = [
        (Down, 10.0, None),
        (Move, 80.0, node(f.a)),
        (Move, 81.0, node(f.a)),
        (Move, 82.0, node(f.thumb)),
        (Move, 83.0, row),
        (Move, 84.0, None),
        (Move, 85.0, node(f.b)),
        (Up, 85.0, node(f.b)),
        (Down, 10.0, None),
        (Move, 80.0, node(f.a)),
        (Cancel, 80.0, None),
    ];
    let mut raws = EventBatchBuf::with_capacity(plan.len(), 0);
    for (kind, y, hit) in plan {
        push(&mut raws, kind, NV_POINTER_TYPE_TOUCH, FINGER, (10.0, y), hit);
    }
    let mut run = || {
        for ev in raws.as_validated().iter() {
            f.out.clear();
            let _ = f.scene.resolve_scrub_pointer(&f.store, &ev, Default::default(), &mut f.out);
        }
    };
    run();
    run();
    let (probe, n) = count_allocs(|| Box::new(1u8));
    assert!(n >= 1);
    drop(probe);
    let (_, allocs) = count_allocs(|| (0..100).for_each(|_| run()));
    assert_eq!(allocs, 0, "steady-state scrubbing allocated {allocs} times");
}
