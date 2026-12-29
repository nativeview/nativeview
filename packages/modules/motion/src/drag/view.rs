//! `.drag(..)` and `.edge_swipe_scrub(..)` node modifiers (features `view` + `gestures`): a pan
//! or edge-swipe recognizer on the node, merged into its `nv.gesture` row like every
//! `NodeGestureExt` gesture and removed with the modifier's scope.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_gestures::view::{Gesture, GestureModifier};
use nativeview_gestures::{EdgeSwipeRecognizer, TreePriority};
use nativeview_store::NodeId;
use nativeview_view::{Modifier, MountCx};

use super::{DragAxis, DragController, DragControls, EdgeSwipeScrubController, PinchZoomController};
use crate::projection::ProjectionCommand;
use crate::value::MotionChannel;
use crate::view_ext::motion_bind_modifier;

/// The modifier behind `.drag(..)` / `.drag_with_controls(..)`: binds the dragged axes to
/// `translate_x` / `translate_y`, optionally links [`DragControls`], and attaches a pan when
/// `config.has_drag_listener()` is `true`.
pub struct DragModifier {
    controller: DragController,
    controls: Option<DragControls>,
}

/// `.drag(..)` modifier (usable in a `ModifierList`).
#[inline]
pub fn drag_modifier(controller: DragController) -> DragModifier {
    DragModifier { controller, controls: None }
}

/// `.drag_with_controls(..)` modifier linking a separate [`DragControls`] handle to `controller`.
#[inline]
pub fn drag_with_controls_modifier(
    controller: DragController,
    controls: DragControls,
) -> DragModifier {
    DragModifier { controller, controls: Some(controls) }
}

impl Modifier for DragModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let Self { controller, controls } = self;
        let pan = controller.config().pan_config();
        let attach_listener = controller.config().has_drag_listener();
        let enabled = controller.config().drag_axis().enabled();
        let channels = [MotionChannel::TranslateX, MotionChannel::TranslateY];
        for ((value, channel), on) in [controller.x(), controller.y()].into_iter().zip(channels).zip(enabled) {
            if on {
                motion_bind_modifier(value, channel).apply(cx, node);
            }
        }
        let controller = Rc::new(RefCell::new(controller));
        if let Some(controls) = controls {
            controls.attach(&controller);
        }
        if attach_listener {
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
        } else {
            // Keep the controller alive for the node's scope and settle cleanly on unmount.
            nativeview_reactive::on_cleanup(move || {
                let calls = controller.borrow_mut().release_deferred(0.0, 0.0);
                calls.run(|| false);
            });
        }
    }
}

/// The modifier behind `.drag_handle(controls)`: turns a separate node into a pan handle steering
/// the target bound to `controls`.
pub struct DragHandleModifier(DragControls);

/// `.drag_handle(controls)` modifier (usable in a `ModifierList`).
#[inline]
pub fn drag_handle_modifier(controls: DragControls) -> DragHandleModifier {
    DragHandleModifier(controls)
}

impl Modifier for DragHandleModifier {
    fn apply(self, _cx: &mut MountCx<'_>, node: NodeId) {
        let controls = self.0;
        let scope = nativeview_reactive::current_scope_id();
        let axis_sig = nativeview_reactive::LocalSignal::new_in_scope(scope, controls.axis());
        let sub_id = controls.subscribe_axis(move |next_axis| {
            axis_sig.set(next_axis);
        });
        let unsub_controls = controls.clone();
        nativeview_reactive::on_cleanup(move || {
            unsub_controls.unsubscribe_axis(sub_id);
        });
        let child_scope = std::cell::Cell::new(None::<nativeview_reactive::ScopeId>);
        nativeview_reactive::create_effect_with_payload_in_scope(scope, move |payload| {
            let axis = axis_sig.get();
            nativeview_reactive::untrack(|| {
                let _ = nativeview_view::with_mount_cx(payload, |cx| {
                    if let Some(prev) = child_scope.take() {
                        cx.dispose_scope(prev);
                    }
                    if !cx.tx.store().is_live(node) {
                        return;
                    }
                    let Some(next_scope) = nativeview_reactive::create_child_scope(scope) else {
                        return;
                    };
                    let pan = match axis {
                        DragAxis::X => nativeview_gestures::PanConfig::horizontal(),
                        DragAxis::Y => nativeview_gestures::PanConfig::vertical(),
                        DragAxis::Both => nativeview_gestures::PanConfig::new(),
                    };
                    let steer = controls.clone();
                    let finalize = controls.clone();
                    let gesture = Gesture::pan()
                        .config(|_| pan)
                        .on_state(move |e, _| steer.handle_pan(e))
                        .on_finalize(move |_| finalize.release(0.0, 0.0));
                    nativeview_reactive::in_scope(next_scope, || {
                        GestureModifier::new(TreePriority::Default, gesture).apply(cx, node);
                    });
                    child_scope.set(Some(next_scope));
                });
            });
        });
    }
}

/// The modifier behind `.pinch_zoom(..)`: binds `scale` (and optional `rotation` / `pan`) and
/// attaches simultaneous pinch + rotation recognizers with clean settle on unmount.
pub struct PinchZoomModifier(PinchZoomController);

/// `.pinch_zoom(..)` modifier (usable in a `ModifierList`).
#[inline]
pub fn pinch_zoom_modifier(controller: PinchZoomController) -> PinchZoomModifier {
    PinchZoomModifier(controller)
}

impl Modifier for PinchZoomModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let controller = self.0;
        let allow_rotation = controller.config().is_rotation_enabled() && controller.rotation().is_some();
        motion_bind_modifier(controller.scale(), MotionChannel::ScaleX).apply(cx, node);
        motion_bind_modifier(controller.scale(), MotionChannel::ScaleY).apply(cx, node);
        if let Some(rot) = controller.rotation() {
            motion_bind_modifier(rot, MotionChannel::RotateDeg).apply(cx, node);
        }
        if let Some((px, py)) = controller.pan() {
            motion_bind_modifier(px, MotionChannel::TranslateX).apply(cx, node);
            motion_bind_modifier(py, MotionChannel::TranslateY).apply(cx, node);
        }
        let controller = Rc::new(RefCell::new(controller));
        let p_ctrl = Rc::clone(&controller);
        let p_fin = Rc::clone(&controller);
        let pinch = Gesture::pinch()
            .on_state(move |e, _| {
                let calls = p_ctrl.borrow_mut().pinch_deferred(e);
                calls.run(|| p_ctrl.borrow().is_active());
            })
            .on_finalize(move |_| {
                let calls = p_fin.borrow_mut().release_pinch_deferred(0.0);
                calls.run(|| false);
            });
        if allow_rotation {
            let r_ctrl = Rc::clone(&controller);
            let r_fin = Rc::clone(&controller);
            let rotate = Gesture::rotate()
                .on_state(move |e, _| {
                    let calls = r_ctrl.borrow_mut().rotate_deferred(e);
                    calls.run(|| r_ctrl.borrow().is_active());
                })
                .on_finalize(move |_| {
                    let calls = r_fin.borrow_mut().release_rotate_deferred(0.0);
                    calls.run(|| false);
                });
            GestureModifier::new(TreePriority::Default, Gesture::simultaneous(pinch, rotate))
                .apply(cx, node);
        } else {
            GestureModifier::new(TreePriority::Default, pinch).apply(cx, node);
        }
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
