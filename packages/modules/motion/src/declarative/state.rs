//! Per-node declarative motion state (`NodeMotionState`), pose specification (`MotionPose`), and
//! lock-free/atomic off-tick control handle (`DeclarativeMotionHandle`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{ColorRgba, NodeId};
use nativeview_engine::{
    NodePublishOverride, SlotWaker, OVERRIDE_BACKGROUND, OVERRIDE_BORDER_COLOR,
    OVERRIDE_BORDER_RADIUS, OVERRIDE_OPACITY, OVERRIDE_TEXT_COLOR, OVERRIDE_TRANSFORM,
};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{Transform, Typography, Visual};
use nativeview_tables::transform::Transform2D;

use crate::spring::MotionPreference;
use super::channels::{ColorAnim, ScalarAnim, TransformAnim};

/// Optional per-channel pose used by [`DeclarativeMotionHandle::trigger_enter`] and
/// [`DeclarativeMotionHandle::trigger_exit`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MotionPose {
    pub background: Option<ColorRgba>,
    pub border_color: Option<ColorRgba>,
    pub border_radius: Option<f32>,
    pub opacity: Option<f32>,
    pub text_color: Option<ColorRgba>,
    pub transform: Option<Transform2D>,
}

impl MotionPose {
    #[inline]
    pub const fn new() -> Self {
        Self {
            background: None,
            border_color: None,
            border_radius: None,
            opacity: None,
            text_color: None,
            transform: None,
        }
    }

    #[inline]
    pub const fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = Some(opacity);
        self
    }

    #[inline]
    pub const fn background(mut self, color: ColorRgba) -> Self {
        self.background = Some(color);
        self
    }

    #[inline]
    pub const fn border_color(mut self, color: ColorRgba) -> Self {
        self.border_color = Some(color);
        self
    }

    #[inline]
    pub const fn border_radius(mut self, radius: f32) -> Self {
        self.border_radius = Some(radius);
        self
    }

    #[inline]
    pub const fn text_color(mut self, color: ColorRgba) -> Self {
        self.text_color = Some(color);
        self
    }

    #[inline]
    pub const fn transform(mut self, transform: Transform2D) -> Self {
        self.transform = Some(transform);
        self
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum MotionCommand {
    Enter { node: NodeId, from: MotionPose },
    Exit { node: NodeId, to: MotionPose },
    CancelExit { node: NodeId },
}

#[derive(Default)]
pub(super) struct SharedMotionControl {
    pub(super) reduced_motion: AtomicBool,
    pub(super) has_commands: AtomicBool,
    pub(super) waker: Mutex<Option<SlotWaker>>,
    pub(super) commands: Mutex<Vec<MotionCommand>>,
}

impl SharedMotionControl {
    pub(super) fn new(pref: MotionPreference) -> Self {
        let waker = Mutex::new(None);
        let commands = Mutex::new(Vec::new());
        drop(waker.lock());
        drop(commands.lock());
        Self {
            reduced_motion: AtomicBool::new(pref.is_reduced()),
            has_commands: AtomicBool::new(false),
            waker,
            commands,
        }
    }

    #[inline]
    pub(super) fn preference(&self) -> MotionPreference {
        MotionPreference::from_reduced_motion(self.reduced_motion.load(Ordering::Acquire))
    }

    pub(super) fn wake(&self) {
        let waker = self
            .waker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(w) = waker {
            w.wake();
        }
    }
}

/// Thread-safe control handle for a [`super::DeclarativeMotionTickHook`] registered on
/// `SurfaceRuntime`.
#[derive(Clone)]
pub struct DeclarativeMotionHandle {
    pub(super) shared: Arc<SharedMotionControl>,
}

impl DeclarativeMotionHandle {
    /// Binds the [`SlotWaker`] returned by `SurfaceRuntime::add_tick_hook*`.
    pub fn bind_waker(&self, waker: SlotWaker) {
        {
            let mut slot = self.shared.waker.lock().unwrap_or_else(|e| e.into_inner());
            *slot = Some(waker);
        }
        if self.shared.has_commands.load(Ordering::Acquire) {
            self.shared.wake();
        }
    }

    /// Updates the live `prefers-reduced-motion` setting (lock-free atomic + wake on change).
    pub fn set_reduced_motion(&self, reduced: bool) {
        let prev = self.shared.reduced_motion.swap(reduced, Ordering::AcqRel);
        if prev != reduced {
            self.shared.wake();
        }
    }

    /// Returns the currently active [`MotionPreference`].
    #[inline]
    pub fn preference(&self) -> MotionPreference {
        self.shared.preference()
    }

    /// Triggers an enter transition on `node` starting from `from` toward `node`'s authored
    /// `NodeStore` target governed by `node`'s `nv.motion` `Transitions` spec.
    pub fn trigger_enter(&self, node: NodeId, from: MotionPose) {
        {
            let mut cmds = self.shared.commands.lock().unwrap_or_else(|e| e.into_inner());
            cmds.push(MotionCommand::Enter { node, from });
            self.shared.has_commands.store(true, Ordering::Release);
        }
        self.shared.wake();
    }

    /// Triggers an exit transition on `node` from its current pose toward `to`, holding the final
    /// exited pose in `NvSceneView` until `node` is removed or cancelled.
    pub fn trigger_exit(&self, node: NodeId, to: MotionPose) {
        {
            let mut cmds = self.shared.commands.lock().unwrap_or_else(|e| e.into_inner());
            cmds.push(MotionCommand::Exit { node, to });
            self.shared.has_commands.store(true, Ordering::Release);
        }
        self.shared.wake();
    }

    /// Cancels any active or held exit override on `node`, restoring its authored `NodeStore` state.
    pub fn cancel_exit(&self, node: NodeId) {
        {
            let mut cmds = self.shared.commands.lock().unwrap_or_else(|e| e.into_inner());
            cmds.push(MotionCommand::CancelExit { node });
            self.shared.has_commands.store(true, Ordering::Release);
        }
        self.shared.wake();
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct TrackedVisual {
    pub(super) background: ColorRgba,
    pub(super) border_color: ColorRgba,
    pub(super) border_radius: f32,
    pub(super) opacity: f32,
    pub(super) text_color: ColorRgba,
}

impl Default for TrackedVisual {
    fn default() -> Self {
        Self {
            background: ColorRgba::TRANSPARENT,
            border_color: ColorRgba::TRANSPARENT,
            border_radius: 0.0,
            opacity: 1.0,
            text_color: ColorRgba::BLACK,
        }
    }
}

pub(super) fn read_visual(store: &NodeStore, id: NodeId) -> TrackedVisual {
    let mut out = TrackedVisual::default();
    if let Some(v) = store.try_row::<Visual>(id) {
        out.background = ColorRgba::from(v.background());
        out.border_color = ColorRgba::from(v.border_color());
        out.border_radius = v.border_radius();
        out.opacity = v.opacity();
    }
    if let Some(t) = store.try_row::<Typography>(id) {
        out.text_color = ColorRgba::from(t.color());
    }
    out
}

pub(super) fn read_transform(store: &NodeStore, id: NodeId) -> Transform2D {
    match store.try_row::<Transform>(id) {
        Some(t) => Transform2D {
            translate_x: t.translate_x(),
            translate_y: t.translate_y(),
            scale_x: t.scale_x(),
            scale_y: t.scale_y(),
            rotate_deg: t.rotate_deg(),
            origin_x: t.origin_x(),
            origin_y: t.origin_y(),
        },
        None => Transform2D::IDENTITY,
    }
}

#[derive(Debug, Clone)]
pub(super) struct NodeMotionState {
    pub(super) id: NodeId,
    pub(super) target_visual: TrackedVisual,
    pub(super) target_transform: Transform2D,
    pub(super) background: Option<ColorAnim>,
    pub(super) border_color: Option<ColorAnim>,
    pub(super) border_radius: Option<ScalarAnim>,
    pub(super) opacity: Option<ScalarAnim>,
    pub(super) text_color: Option<ColorAnim>,
    pub(super) transform: Option<TransformAnim>,
    pub(super) exit_hold: Option<NodePublishOverride>,
    pub(super) pending_exit_hold: Option<MotionPose>,
    pub(super) in_active_list: bool,
    pub(super) in_exit_hold_list: bool,
}

impl NodeMotionState {
    pub(super) fn new(id: NodeId, visual: TrackedVisual, transform: Transform2D) -> Self {
        Self {
            id,
            target_visual: visual,
            target_transform: transform,
            background: None,
            border_color: None,
            border_radius: None,
            opacity: None,
            text_color: None,
            transform: None,
            exit_hold: None,
            pending_exit_hold: None,
            in_active_list: false,
            in_exit_hold_list: false,
        }
    }

    #[inline]
    pub(super) fn has_active(&self) -> bool {
        self.background.is_some()
            || self.border_color.is_some()
            || self.border_radius.is_some()
            || self.opacity.is_some()
            || self.text_color.is_some()
            || self.transform.is_some()
    }

    #[inline]
    pub(super) fn has_visual_anim(&self) -> bool {
        self.background.is_some()
            || self.border_color.is_some()
            || self.border_radius.is_some()
            || self.opacity.is_some()
    }

    pub(super) fn current_visual(&self) -> TrackedVisual {
        let mut cur = self.target_visual;
        if let Some(hold) = self.exit_hold {
            if (hold.mask & OVERRIDE_BACKGROUND) != 0 {
                cur.background = hold.background;
            }
            if (hold.mask & OVERRIDE_BORDER_COLOR) != 0 {
                cur.border_color = hold.border_color;
            }
            if (hold.mask & OVERRIDE_BORDER_RADIUS) != 0 {
                cur.border_radius = hold.border_radius;
            }
            if (hold.mask & OVERRIDE_OPACITY) != 0 {
                cur.opacity = hold.opacity;
            }
            if (hold.mask & OVERRIDE_TEXT_COLOR) != 0 {
                cur.text_color = hold.text_color;
            }
        }
        if let Some(ref a) = self.background {
            cur.background = a.current();
        }
        if let Some(ref a) = self.border_color {
            cur.border_color = a.current();
        }
        if let Some(ref a) = self.border_radius {
            cur.border_radius = a.value().max(0.0);
        }
        if let Some(ref a) = self.opacity {
            cur.opacity = a.value().clamp(0.0, 1.0);
        }
        if let Some(ref a) = self.text_color {
            cur.text_color = a.current();
        }
        cur
    }

    pub(super) fn current_transform(&self) -> Transform2D {
        if let Some(ref a) = self.transform {
            return a.current();
        }
        if let Some(hold) = self.exit_hold
            && (hold.mask & OVERRIDE_TRANSFORM) != 0
        {
            return hold.transform;
        }
        self.target_transform
    }

    pub(super) fn build_publish_override_and_clear_just_started(&mut self) -> Option<NodePublishOverride> {
        let mut ov = self.exit_hold.unwrap_or_else(|| NodePublishOverride::new(self.id));
        if let Some(ref mut a) = self.background {
            ov.background = a.current();
            ov.mask |= OVERRIDE_BACKGROUND;
            a.clear_just_started();
        }
        if let Some(ref mut a) = self.border_color {
            ov.border_color = a.current();
            ov.mask |= OVERRIDE_BORDER_COLOR;
            a.clear_just_started();
        }
        if let Some(ref mut a) = self.border_radius {
            ov.border_radius = a.value().max(0.0);
            ov.mask |= OVERRIDE_BORDER_RADIUS;
            a.clear_just_started();
        }
        if let Some(ref mut a) = self.opacity {
            ov.opacity = a.value().clamp(0.0, 1.0);
            ov.mask |= OVERRIDE_OPACITY;
            a.clear_just_started();
        }
        if let Some(ref mut a) = self.text_color {
            ov.text_color = a.current();
            ov.mask |= OVERRIDE_TEXT_COLOR;
            a.clear_just_started();
        }
        if let Some(ref mut a) = self.transform {
            ov.transform = a.current();
            ov.mask |= OVERRIDE_TRANSFORM;
            a.clear_just_started();
        }
        (ov.mask != 0).then_some(ov)
    }

    /// Steps every active channel; returns `(any_moved, visual_settled, text_settled, tf_settled)`.
    pub(super) fn step(&mut self, dt_s: f32, pref: MotionPreference) -> (bool, bool, bool, bool) {
        let mut any_moved = false;
        let mut visual_settled = false;
        let mut text_settled = false;
        let mut tf_settled = false;

        if let Some(ref mut a) = self.background {
            let (done, moved) = a.step(dt_s, pref);
            any_moved |= moved;
            if done {
                self.background = None;
                visual_settled = true;
            }
        }
        if let Some(ref mut a) = self.border_color {
            let (done, moved) = a.step(dt_s, pref);
            any_moved |= moved;
            if done {
                self.border_color = None;
                visual_settled = true;
            }
        }
        if let Some(ref mut a) = self.border_radius {
            let (done, moved) = a.step(dt_s, pref);
            any_moved |= moved;
            if done {
                self.border_radius = None;
                visual_settled = true;
            }
        }
        if let Some(ref mut a) = self.opacity {
            let (done, moved) = a.step(dt_s, pref);
            any_moved |= moved;
            if done {
                self.opacity = None;
                visual_settled = true;
            }
        }
        if let Some(ref mut a) = self.text_color {
            let (done, moved) = a.step(dt_s, pref);
            any_moved |= moved;
            if done {
                self.text_color = None;
                text_settled = true;
            }
        }
        if let Some(ref mut a) = self.transform {
            let (done, moved) = a.step(dt_s, pref);
            any_moved |= moved;
            if done {
                self.transform = None;
                tf_settled = true;
            }
        }

        if let Some(exit_pose) = self.pending_exit_hold
            && !self.has_active()
        {
            self.exit_hold = Some(pose_to_override(self.id, exit_pose));
            self.pending_exit_hold = None;
            visual_settled = false;
            text_settled = false;
            tf_settled = false;
            any_moved = true;
        }

        (any_moved, visual_settled, text_settled, tf_settled)
    }
}

pub(super) fn pose_to_override(node: NodeId, pose: MotionPose) -> NodePublishOverride {
    let mut ov = NodePublishOverride::new(node);
    if let Some(bg) = pose.background {
        ov.background = bg;
        ov.mask |= OVERRIDE_BACKGROUND;
    }
    if let Some(bc) = pose.border_color {
        ov.border_color = bc;
        ov.mask |= OVERRIDE_BORDER_COLOR;
    }
    if let Some(br) = pose.border_radius {
        ov.border_radius = br.max(0.0);
        ov.mask |= OVERRIDE_BORDER_RADIUS;
    }
    if let Some(op) = pose.opacity {
        ov.opacity = op.clamp(0.0, 1.0);
        ov.mask |= OVERRIDE_OPACITY;
    }
    if let Some(tc) = pose.text_color {
        ov.text_color = tc;
        ov.mask |= OVERRIDE_TEXT_COLOR;
    }
    if let Some(tf) = pose.transform {
        ov.transform = tf;
        ov.mask |= OVERRIDE_TRANSFORM;
    }
    ov
}
