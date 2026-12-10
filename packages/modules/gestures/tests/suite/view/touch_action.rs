//! The automatic `touch-action`: derived from the node's gestures, kept in step as gestures come
//! and go, restored when the last one leaves, and never over the app's own value.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::NodeId;
use nativeview_gestures::GestureTable;
use nativeview_gestures::view::{Gesture, GestureModifier, NodeGestureExt};
use nativeview_gestures::TreePriority;
use nativeview_reactive::Signal;
use nativeview_tables::tables::{Interaction, TouchAction};
use nativeview_view::{Node, table_fn};

use super::fixture::{Stage, ViewFx, id_slot, place};

struct Toggle {
    f: ViewFx,
    node: NodeId,
    pan: Signal<bool>,
}

/// A node with a tap, a horizontal pan while `pan` is set, and `own` written by the app first.
fn toggle(own: Option<TouchAction>) -> Toggle {
    let id = id_slot();
    let sig = Rc::new(Cell::new(None));
    let (slot, s) = (Rc::clone(&id), Rc::clone(&sig));
    let f = ViewFx::new(Stage::Two, move || {
        let pan = Signal::new(true);
        s.set(Some(pan));
        let node = Node::new().with(place(&slot, 0.0, 0.0, 200.0, 200.0));
        let node = match own {
            Some(ta) => node.with(table_fn(move |tx, n| {
                tx.set(n, Interaction::TOUCH_ACTION, ta);
            })),
            None => node,
        };
        Node::new().child(node.gesture(Gesture::tap()).when(pan, || {
            GestureModifier::new(TreePriority::Default, Gesture::pan_horizontal())
        }))
    });
    Toggle {
        f,
        node: id.get(),
        pan: sig.get().expect("mounted"),
    }
}

impl Toggle {
    fn set_pan(&mut self, on: bool) {
        let pan = self.pan;
        self.f.surface.in_root_scope(|| pan.set(on));
        self.f.reconcile();
    }

    fn touch_action(&self) -> TouchAction {
        self.f.touch_action(self.node)
    }
}

#[test]
fn derived_from_the_gestures_and_kept_in_step() {
    let mut t = toggle(None);
    assert_eq!(t.touch_action(), TouchAction::PAN_Y, "a horizontal pan leaves vertical scrolling");
    t.set_pan(false);
    assert_eq!(t.touch_action(), TouchAction::MANIPULATION, "taps only");
    t.set_pan(true);
    assert_eq!(t.touch_action(), TouchAction::PAN_Y);
}

#[test]
fn the_apps_own_touch_action_wins() {
    let mut t = toggle(Some(TouchAction::PAN_X));
    assert_eq!(t.touch_action(), TouchAction::PAN_X);
    t.set_pan(false);
    assert_eq!(t.touch_action(), TouchAction::PAN_X);
    t.set_pan(true);
    assert_eq!(t.touch_action(), TouchAction::PAN_X);
}

#[test]
fn the_last_gesture_leaving_restores_auto_and_drops_the_row() {
    let id = id_slot();
    let sig = Rc::new(Cell::new(None));
    let (slot, s) = (Rc::clone(&id), Rc::clone(&sig));
    let mut f = ViewFx::new(Stage::Three, move || {
        let on = Signal::new(true);
        s.set(Some(on));
        Node::new().child(
            Node::new()
                .with(place(&slot, 0.0, 0.0, 200.0, 200.0))
                .when(on, || GestureModifier::new(TreePriority::Default, Gesture::pinch())),
        )
    });
    let (node, on) = (id.get(), sig.get().expect("mounted"));
    assert_eq!(f.touch_action(node), TouchAction::NONE);
    assert!(f.surface.store().has::<GestureTable>(node));
    f.surface.in_root_scope(|| on.set(false));
    f.reconcile();
    assert_eq!(f.touch_action(node), TouchAction::AUTO);
    assert!(!f.surface.store().has::<GestureTable>(node));
}

#[test]
fn manual_touch_action_leaves_the_node_to_the_app() {
    let id = id_slot();
    let sig = Rc::new(Cell::new(None));
    let (slot, s) = (Rc::clone(&id), Rc::clone(&sig));
    let mut f = ViewFx::new(Stage::Three, move || {
        let manual = Signal::new(false);
        s.set(Some(manual));
        Node::new().child(
            Node::new()
                .with(place(&slot, 0.0, 0.0, 200.0, 200.0))
                .gesture(Gesture::pan())
                .when(manual, || nativeview_gestures::view::ManualTouchAction),
        )
    });
    let (node, manual) = (id.get(), sig.get().expect("mounted"));
    assert_eq!(f.touch_action(node), TouchAction::NONE);
    f.surface.in_root_scope(|| manual.set(true));
    f.reconcile();
    assert_eq!(f.touch_action(node), TouchAction::AUTO, "the written value is withdrawn");
    let flags = f.surface.store().try_row::<GestureTable>(node).expect("row").flags();
    assert!(!flags.contains(nativeview_gestures::GestureNodeFlags::AUTO_TOUCH_ACTION));
    f.surface.in_root_scope(|| manual.set(false));
    f.reconcile();
    assert_eq!(f.touch_action(node), TouchAction::NONE);
}

#[test]
fn a_gesture_that_does_not_compile_keeps_the_nodes_other_gestures() {
    let id = id_slot();
    let slot = Rc::clone(&id);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ViewFx::new(Stage::Three, move || {
            Node::new().child(
                Node::new()
                    .with(place(&slot, 0.0, 0.0, 200.0, 200.0))
                    .gesture(Gesture::tap())
                    .gesture(Gesture::pan().min_pointers(0)),
            )
        })
    }));
    if cfg!(debug_assertions) {
        assert!(result.is_err(), "debug builds flag the configuration");
    } else {
        let f = result.expect("release builds keep going");
        assert_eq!(f.touch_action(id.get()), TouchAction::MANIPULATION, "the tap stays");
    }
}
