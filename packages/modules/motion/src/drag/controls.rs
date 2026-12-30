//! [`DragControls`] and [`use_drag_controls`]: allows a separate drag-handle node (e.g. a sheet
//! grabber or window title bar) to start, steer, release, and cancel a drag on a target draggable
//! node with full mid-flight interruption and velocity handoff.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use super::config::DragAxis;
use super::controller::DragController;

#[cfg(all(feature = "view", feature = "gestures"))]
type AxisListener = Rc<dyn Fn(DragAxis)>;

struct DragControlsInner {
    target: Weak<RefCell<DragController>>,
    axis: DragAxis,
    #[cfg(all(feature = "view", feature = "gestures"))]
    next_listener_id: u64,
    #[cfg(all(feature = "view", feature = "gestures"))]
    axis_listeners: Vec<(u64, AxisListener)>,
}

impl Default for DragControlsInner {
    fn default() -> Self {
        Self {
            target: Weak::new(),
            axis: DragAxis::Both,
            #[cfg(all(feature = "view", feature = "gestures"))]
            next_listener_id: 0,
            #[cfg(all(feature = "view", feature = "gestures"))]
            axis_listeners: Vec::new(),
        }
    }
}

/// Handle linking a separate drag-handle node (`.drag_handle(controls)`) to a target draggable
/// node (`.drag_with_controls(..., controls)`).
///
/// Cloning [`DragControls`] shares the same lightweight handle; if the target unmounts while a
/// handle drag is active, the weak reference drops cleanly and handle calls become safe no-ops.
#[derive(Clone, Default)]
pub struct DragControls {
    inner: Rc<RefCell<DragControlsInner>>,
}

impl std::fmt::Debug for DragControls {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DragControls")
            .field("attached", &self.is_attached())
            .field("axis", &self.inner.borrow().axis)
            .finish()
    }
}

impl DragControls {
    /// Creates an unattached [`DragControls`] handle defaulting to [`DragAxis::Both`].
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an unattached [`DragControls`] handle pre-configured for `axis` so a handle
    /// mounted before its target immediately advertises the expected pan axis.
    #[inline]
    pub fn for_axis(axis: DragAxis) -> Self {
        Self {
            inner: Rc::new(RefCell::new(DragControlsInner {
                axis,
                ..DragControlsInner::default()
            })),
        }
    }

    /// Attaches this handle to a live [`DragController`] (used by `.drag_with_controls` and
    /// headless harnesses). Replacing an earlier target releases any in-flight drag on the old
    /// target cleanly and propagates the new target's [`DragAxis`] to mounted handles.
    pub fn attach(&self, controller: &Rc<RefCell<DragController>>) {
        let axis = controller.borrow().config().drag_axis();
        #[cfg(all(feature = "view", feature = "gestures"))]
        let listeners: Vec<AxisListener>;
        let prev_target = {
            let mut inner = self.inner.borrow_mut();
            let prev = inner
                .target
                .upgrade()
                .filter(|old| !Rc::ptr_eq(old, controller));
            #[cfg(all(feature = "view", feature = "gestures"))]
            let axis_changed = inner.axis != axis;
            inner.target = Rc::downgrade(controller);
            inner.axis = axis;
            #[cfg(all(feature = "view", feature = "gestures"))]
            {
                listeners = if axis_changed {
                    inner.axis_listeners.iter().map(|(_, f)| Rc::clone(f)).collect()
                } else {
                    Vec::new()
                };
            }
            prev
        };
        if let Some(old) = prev_target
            && old.borrow().is_dragging()
        {
            let calls = old.borrow_mut().cancel_deferred();
            calls.run(|| false);
        }
        #[cfg(all(feature = "view", feature = "gestures"))]
        for listener in listeners {
            listener(axis);
        }
    }

    #[cfg(all(feature = "view", feature = "gestures"))]
    pub(super) fn subscribe_axis(&self, f: impl Fn(DragAxis) + 'static) -> u64 {
        let mut inner = self.inner.borrow_mut();
        inner.next_listener_id = inner.next_listener_id.wrapping_add(1);
        let id = inner.next_listener_id;
        inner.axis_listeners.push((id, Rc::new(f)));
        id
    }

    #[cfg(all(feature = "view", feature = "gestures"))]
    pub(super) fn unsubscribe_axis(&self, id: u64) {
        self.inner.borrow_mut().axis_listeners.retain(|(k, _)| *k != id);
    }

    /// Returns `true` while a live target [`DragController`] is attached.
    #[inline]
    pub fn is_attached(&self) -> bool {
        self.inner.borrow().target.strong_count() > 0
    }

    /// Returns `true` while the attached target is actively dragging.
    #[inline]
    pub fn is_dragging(&self) -> bool {
        self.target().is_some_and(|c| c.borrow().is_dragging())
    }

    /// Returns the attached target's [`DragAxis`] (defaults to [`DragAxis::Both`] before attach).
    #[inline]
    pub fn axis(&self) -> DragAxis {
        self.inner.borrow().axis
    }

    /// Starts (or catches mid-flight) a drag on the attached target.
    pub fn start(&self) {
        if let Some(ctrl) = self.target() {
            let calls = ctrl.borrow_mut().begin_deferred();
            calls.run(|| false);
        }
    }

    /// Updates the attached target's drag translation `(dx, dy)` since [`Self::start`].
    pub fn update(&self, dx: f32, dy: f32) {
        if let Some(ctrl) = self.target() {
            let calls = ctrl.borrow_mut().update_deferred(dx, dy);
            calls.run(|| ctrl.borrow().is_dragging());
        }
    }

    /// Releases the attached target's drag with velocity `(vx, vy)` (units/s).
    pub fn release(&self, vx: f32, vy: f32) {
        if let Some(ctrl) = self.target() {
            let calls = ctrl.borrow_mut().release_deferred(vx, vy);
            calls.run(|| false);
        }
    }

    /// Cancels an active drag on the attached target without momentum.
    #[inline]
    pub fn cancel(&self) {
        if let Some(ctrl) = self.target() {
            let calls = ctrl.borrow_mut().cancel_deferred();
            calls.run(|| false);
        }
    }

    /// Dispatches a `PanEvent` from a separate handle node into the attached target controller
    /// with full re-entrancy safety.
    #[cfg(feature = "gestures")]
    #[cfg_attr(docsrs, doc(cfg(feature = "gestures")))]
    pub fn handle_pan(&self, ev: &nativeview_gestures::PanEvent) {
        if let Some(ctrl) = self.target() {
            let calls = ctrl.borrow_mut().pan_deferred(ev);
            calls.run(|| ctrl.borrow().is_dragging());
        }
    }

    #[inline]
    fn target(&self) -> Option<Rc<RefCell<DragController>>> {
        self.inner.borrow().target.upgrade()
    }
}

/// Creates a [`DragControls`] handle for driving a target draggable node from a separate drag
/// handle (e.g. a bottom-sheet grabber or dialog title bar).
#[inline]
pub fn use_drag_controls() -> DragControls {
    DragControls::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DragConfig, MotionValues};

    #[test]
    fn drag_controls_steers_catches_mid_flight_and_detaches_cleanly_on_drop() {
        let values = MotionValues::new();
        let (x, y) = (values.create(0.0), values.create(0.0));
        let controls = use_drag_controls();
        assert!(!controls.is_attached());

        let target = Rc::new(RefCell::new(DragController::new(
            DragConfig::new()
                .axis(DragAxis::Y)
                .bounds_y(0.0, 400.0)
                .snap_points_y([0.0, 200.0, 400.0]),
            x,
            y,
        )));
        controls.attach(&target);
        assert!(controls.is_attached());
        assert_eq!(controls.axis(), DragAxis::Y);

        // Start & steer from separate handle; X is ignored per DragAxis::Y.
        controls.start();
        controls.update(90.0, 140.0);
        assert!(controls.is_dragging());
        assert_eq!((x.get(), y.get()), (0.0, 140.0));

        // Release with upward-positive velocity -> springs toward 200.0 detent.
        controls.release(0.0, 250.0);
        assert!(!controls.is_dragging());
        assert!(y.is_animating());

        // Mid-flight interruption & reversal: catch mid-spring and drag back to 20.0.
        values.tick(1.0 / 60.0);
        let caught = y.get();
        controls.start();
        assert!(!y.is_animating(), "catching must stop running settle");
        controls.update(0.0, 20.0 - caught);
        assert!((y.get() - 20.0).abs() < 1e-3);
        controls.cancel();
        while values.tick(1.0 / 120.0) {}
        assert!((y.get() - 0.0).abs() < 1e-2);

        // Dropping target detaches weakly without panicking on subsequent handle calls.
        drop(target);
        assert!(!controls.is_attached());
        controls.start();
        controls.update(10.0, 10.0);
        controls.release(0.0, 0.0);
    }
}
