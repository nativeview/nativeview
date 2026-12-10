//! `.drag(..)` and `.edge_swipe_scrub(..)` node modifiers (features `view` + `gestures`): a pan
//! or edge-swipe recognizer on the node, merged into its `nv.gesture` row like every
//! `NodeGestureExt` gesture and removed with the modifier's scope.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_gestures::view::{Gesture, GestureModifier};
use nativeview_gestures::{EdgeSwipeRecognizer, TreePriority};
use nativeview_store::NodeId;
use nativeview_view::{Modifier, MountCx};

use super::{DragController, EdgeSwipeScrubController};
use crate::projection::ProjectionCommand;
use crate::value::MotionChannel;
use crate::view_ext::motion_bind_modifier;

/// The modifier behind `.drag(..)`: binds the dragged axes to `translate_x` / `translate_y` and
/// attaches the pan that drives them.
pub struct DragModifier(DragController);

/// `.drag(..)` modifier (usable in a `ModifierList`).
#[inline]
pub fn drag_modifier(controller: DragController) -> DragModifier {
    DragModifier(controller)
}

impl Modifier for DragModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let controller = self.0;
        let pan = controller.config().pan_config();
        let enabled = controller.config().drag_axis().enabled();
        let channels = [MotionChannel::TranslateX, MotionChannel::TranslateY];
        for ((value, channel), on) in [controller.x(), controller.y()].into_iter().zip(channels).zip(enabled) {
            if on {
                motion_bind_modifier(value, channel).apply(cx, node);
            }
        }
        let controller = Rc::new(RefCell::new(controller));
        let finalize = Rc::clone(&controller);
        // Callbacks run after the borrow ends: one may unmount the node, whose finalizer
        // borrows the controller again.
        let gesture = Gesture::pan()
            .config(|_| pan)
            .on_state(move |e, _| {
                let calls = controller.borrow_mut().pan_deferred(e);
                calls.run(|| controller.borrow().is_dragging());
            })
            // Unmounting mid-drag: settle where the drag left the values.
            .on_finalize(move |_| {
                let calls = finalize.borrow_mut().release_deferred(0.0, 0.0);
                calls.run(|| false);
            });
        GestureModifier::new(TreePriority::Default, gesture).apply(cx, node);
    }
}

/// The modifier behind `.edge_swipe_scrub(..)`.
pub struct EdgeSwipeScrubModifier {
    controller: EdgeSwipeScrubController,
    sink: Rc<dyn Fn(ProjectionCommand)>,
}

/// `.edge_swipe_scrub(..)` modifier (usable in a `ModifierList`); `sink` receives the scrub and
/// release commands (e.g. `DeclarativeMotionHandle::send_projection`).
#[inline]
pub fn edge_swipe_scrub_modifier(
    controller: EdgeSwipeScrubController,
    sink: impl Fn(ProjectionCommand) + 'static,
) -> EdgeSwipeScrubModifier {
    EdgeSwipeScrubModifier { controller, sink: Rc::new(sink) }
}

impl Modifier for EdgeSwipeScrubModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let Self { controller, sink } = self;
        let recognizer = controller.config().recognizer_config();
        let controller = Rc::new(RefCell::new(controller));
        let (finalize, finalize_sink) = (Rc::clone(&controller), Rc::clone(&sink));
        // Effects run after the borrow ends: `on_activate` may unmount the node (pop its
        // route), whose finalizer borrows the controller again.
        let gesture = Gesture::custom(EdgeSwipeRecognizer::KIND)
            .config(|_| recognizer)
            .on_state(move |e, _| {
                let fx = controller.borrow_mut().step(e);
                fx.run(&mut |cmd| sink(cmd), || controller.borrow().is_active());
            })
            .on_finalize(move |_| {
                let fx = finalize.borrow_mut().release(0.0, false);
                fx.run(&mut |cmd| finalize_sink(cmd), || false);
            });
        GestureModifier::new(TreePriority::Default, gesture).apply(cx, node);
    }
}
