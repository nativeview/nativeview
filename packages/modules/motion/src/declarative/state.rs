//! Per-node declarative motion state (`NodeMotionState`), pose specification (`MotionPose`), and
//! lock-free/atomic off-tick control handle (`DeclarativeMotionHandle`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{ColorRgba, NodeId, NvLayoutRect};
use nativeview_engine::{
    NodePublishOverride, SlotWaker, OVERRIDE_BACKGROUND, OVERRIDE_BORDER_COLOR,
    OVERRIDE_BORDER_RADIUS, OVERRIDE_OPACITY, OVERRIDE_RECT, OVERRIDE_ROTATE_DEG, OVERRIDE_SCALE_X,
    OVERRIDE_SCALE_Y, OVERRIDE_TEXT_COLOR, OVERRIDE_TRANSFORM, OVERRIDE_TRANSLATE_X,
    OVERRIDE_TRANSLATE_Y,
};
use nativeview_tables::transform::Transform2D;

use crate::scroll_anim::ScrollDrivenValues;
use crate::spring::MotionPreference;
use crate::table::TransitionSpec;
use crate::engine::{Channel, ChannelMask, ChannelValues, NodeChannels, RectChannels, SettledGroups};

/// Optional per-channel pose used by [`DeclarativeMotionHandle::trigger_enter`] and
/// [`DeclarativeMotionHandle::trigger_exit`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MotionPose {
    /// Optional background color override for the enter/exit endpoint.
    pub background: Option<ColorRgba>,
    /// Optional border color override for the enter/exit endpoint.
    pub border_color: Option<ColorRgba>,
    /// Optional corner radius override for the enter/exit endpoint.
    pub border_radius: Option<f32>,
    /// Optional opacity override (`0.0..=1.0`) for the enter/exit endpoint.
    pub opacity: Option<f32>,
    /// Optional text color override for the enter/exit endpoint.
    pub text_color: Option<ColorRgba>,
    /// Optional 2D transform override for the enter/exit endpoint.
    pub transform: Option<Transform2D>,
}

impl MotionPose {
    /// Creates an empty [`MotionPose`] with no channel overrides.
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

    /// Sets the pose opacity channel.
    #[inline]
    pub const fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = Some(opacity);
        self
    }

    /// Sets the pose background color channel.
    #[inline]
    pub const fn background(mut self, color: ColorRgba) -> Self {
        self.background = Some(color);
        self
    }

    /// Sets the pose border color channel.
    #[inline]
    pub const fn border_color(mut self, color: ColorRgba) -> Self {
        self.border_color = Some(color);
        self
    }

    /// Sets the pose corner radius channel.
    #[inline]
    pub const fn border_radius(mut self, radius: f32) -> Self {
        self.border_radius = Some(radius);
        self
    }

    /// Sets the pose foreground text color channel.
    #[inline]
    pub const fn text_color(mut self, color: ColorRgba) -> Self {
        self.text_color = Some(color);
        self
    }

    /// Sets the pose 2D transform channel.
    #[inline]
    pub const fn transform(mut self, transform: Transform2D) -> Self {
        self.transform = Some(transform);
        self
    }

    /// The channels this pose sets, and `base` with those channels replaced by the pose values.
    pub(super) fn split(self, mut base: ChannelValues) -> (ChannelMask, ChannelValues) {
        let mut mask = ChannelMask::NONE;
        macro_rules! take {
            ($($field:ident => $ch:ident),*) => {$(
                if let Some(v) = self.$field {
                    base.$field = v;
                    mask = mask.with(Channel::$ch);
                }
            )*};
        }
        take!(
            background => Background,
            border_color => BorderColor,
            border_radius => BorderRadius,
            opacity => Opacity,
            text_color => TextColor,
            transform => Transform
        );
        (mask, base)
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


/// `OVERRIDE_*` flag publishing each [`Channel`].
#[inline]
const fn override_flag(ch: Channel) -> u32 {
    match ch {
        Channel::Background => OVERRIDE_BACKGROUND,
        Channel::BorderColor => OVERRIDE_BORDER_COLOR,
        Channel::BorderRadius => OVERRIDE_BORDER_RADIUS,
        Channel::Opacity => OVERRIDE_OPACITY,
        Channel::TextColor => OVERRIDE_TEXT_COLOR,
        Channel::Transform => OVERRIDE_TRANSFORM,
    }
}

/// Writes the `mask` channels of `v` into `ov` (radius clamped to `>= 0`, opacity to `0..=1`).
fn write_channels(ov: &mut NodePublishOverride, mask: ChannelMask, v: &ChannelValues) {
    for ch in Channel::ALL {
        if !mask.contains(ch) {
            continue;
        }
        match ch {
            Channel::Background => ov.background = v.background,
            Channel::BorderColor => ov.border_color = v.border_color,
            Channel::BorderRadius => ov.border_radius = v.border_radius.max(0.0),
            Channel::Opacity => ov.opacity = v.opacity.clamp(0.0, 1.0),
            Channel::TextColor => ov.text_color = v.text_color,
            Channel::Transform => ov.transform = v.transform,
        }
        ov.mask |= override_flag(ch);
    }
}

/// `base` with every channel `ov` overrides replaced by its override value.
fn read_channels(ov: &NodePublishOverride, mut base: ChannelValues) -> ChannelValues {
    let has = |ch| (ov.mask & override_flag(ch)) != 0;
    if has(Channel::Background) {
        base.background = ov.background;
    }
    if has(Channel::BorderColor) {
        base.border_color = ov.border_color;
    }
    if has(Channel::BorderRadius) {
        base.border_radius = ov.border_radius;
    }
    if has(Channel::Opacity) {
        base.opacity = ov.opacity;
    }
    if has(Channel::TextColor) {
        base.text_color = ov.text_color;
    }
    if has(Channel::Transform) {
        base.transform = ov.transform;
    }
    base
}

/// Settle groups an exit-hold override covers.
#[inline]
pub(super) fn hold_groups(hold: Option<NodePublishOverride>) -> SettledGroups {
    hold.map_or_else(SettledGroups::default, |h| SettledGroups {
        visual: h.has_visual(),
        text: h.has_text_color(),
        transform: h.has_transform(),
    })
}

#[derive(Debug, Clone)]
pub(super) struct NodeMotionState {
    pub(super) id: NodeId,
    pub(super) target: ChannelValues,
    pub(super) target_rect: Option<NvLayoutRect>,
    pub(super) is_anchored: bool,
    pub(super) rect_specs: [Option<TransitionSpec>; 4],
    pub(super) channels: NodeChannels,
    pub(super) rect: RectChannels,
    pub(super) exit_hold: Option<NodePublishOverride>,
    pub(super) pending_exit_hold: Option<MotionPose>,
    pub(super) in_active_list: bool,
    pub(super) in_anchored_list: bool,
    pub(super) in_exit_hold_list: bool,
    pub(super) has_scroll_anim: bool,
    pub(super) in_scroll_driven_list: bool,
    pub(super) scroll_scrollers_valid: bool,
    pub(super) scroll_v_scroller: Option<NodeId>,
    pub(super) scroll_h_scroller: Option<NodeId>,
    pub(super) scroll_spec_words: Vec<u32>,
    pub(super) scroll_active: ScrollDrivenValues,
}

impl NodeMotionState {
    pub(super) fn new(
        id: NodeId,
        target: ChannelValues,
        is_anchored: bool,
        rect_specs: [Option<TransitionSpec>; 4],
        has_scroll_anim: bool,
    ) -> Self {
        Self {
            id,
            target,
            target_rect: None,
            is_anchored,
            rect_specs,
            channels: NodeChannels::default(),
            rect: RectChannels::default(),
            exit_hold: None,
            pending_exit_hold: None,
            in_active_list: false,
            in_anchored_list: false,
            in_exit_hold_list: false,
            has_scroll_anim,
            in_scroll_driven_list: false,
            scroll_scrollers_valid: false,
            scroll_v_scroller: None,
            scroll_h_scroller: None,
            scroll_spec_words: Vec::new(),
            scroll_active: ScrollDrivenValues::default(),
        }
    }

    #[inline]
    pub(super) fn has_active(&self) -> bool {
        self.channels.has_active() || self.rect.is_active()
    }

    /// Settle groups whose overrides this node currently publishes (animations or exit hold).
    pub(super) fn published_groups(&self) -> SettledGroups {
        let hold = hold_groups(self.exit_hold);
        SettledGroups {
            visual: self.channels.has_visual() || hold.visual,
            text: self.channels.text_color.is_some() || hold.text,
            transform: self.channels.transform.is_some() || hold.transform,
        }
    }

    /// Presented values: target, then the exit hold, then running animations.
    pub(super) fn current_values(&self) -> ChannelValues {
        let base = self.exit_hold.map_or(self.target, |h| read_channels(&h, self.target));
        self.channels.overlay(base)
    }

    pub(super) fn current_rect(&self) -> Option<NvLayoutRect> {
        let t = self.target_rect?;
        let [x, y, width, height] = self.rect.current([t.x, t.y, t.width, t.height]);
        Some(NvLayoutRect { x, y, width, height })
    }

    pub(super) fn build_publish_override_and_clear_just_started(&mut self) -> Option<NodePublishOverride> {
        let mut ov = self.exit_hold.unwrap_or_else(|| NodePublishOverride::new(self.id));
        let values = self.channels.overlay(ChannelValues::default());
        write_channels(&mut ov, self.channels.active_mask(), &values);
        self.channels.clear_just_started();
        if self.rect.is_active()
            && let Some(cur) = self.current_rect()
        {
            ov.rect = cur;
            ov.mask |= OVERRIDE_RECT;
            self.rect.clear_just_started();
        }
        self.apply_scroll_override_to(&mut ov);
        (ov.mask != 0).then_some(ov)
    }

    pub(super) fn apply_scroll_override_to(&self, ov: &mut NodePublishOverride) {
        let s = &self.scroll_active;
        if let Some(op) = s.opacity {
            ov.opacity = op;
            ov.mask |= OVERRIDE_OPACITY;
        }
        if let Some(br) = s.border_radius {
            ov.border_radius = br;
            ov.mask |= OVERRIDE_BORDER_RADIUS;
        }
        if s.has_transform() {
            if (ov.mask & OVERRIDE_TRANSFORM) != 0 {
                ov.transform = s.apply_to_transform(ov.transform);
            } else {
                if let Some(tx) = s.translate_x {
                    ov.transform.translate_x = tx;
                    ov.mask |= OVERRIDE_TRANSLATE_X;
                }
                if let Some(ty) = s.translate_y {
                    ov.transform.translate_y = ty;
                    ov.mask |= OVERRIDE_TRANSLATE_Y;
                }
                if let Some(sx) = s.scale_x {
                    ov.transform.scale_x = sx;
                    ov.mask |= OVERRIDE_SCALE_X;
                }
                if let Some(sy) = s.scale_y {
                    ov.transform.scale_y = sy;
                    ov.mask |= OVERRIDE_SCALE_Y;
                }
                if let Some(rot) = s.rotate_deg {
                    ov.transform.rotate_deg = rot;
                    ov.mask |= OVERRIDE_ROTATE_DEG;
                }
            }
        }
    }

    pub(super) fn build_scroll_publish_override(&self) -> Option<NodePublishOverride> {
        if !self.scroll_active.has_any() {
            return None;
        }
        let mut ov = NodePublishOverride::new(self.id);
        self.apply_scroll_override_to(&mut ov);
        (ov.mask != 0).then_some(ov)
    }

    /// Steps every active channel; returns `(any_moved, settled_groups, rect_settled)`.
    pub(super) fn step(&mut self, dt_s: f32, pref: MotionPreference) -> (bool, SettledGroups, bool) {
        let s = self.channels.step(dt_s, pref);
        let (rect_moved, rect_finished) = self.rect.step(dt_s, pref);
        let mut any_moved = s.moved() || rect_moved;
        let mut settled = s.settled;
        let rect_settled = rect_finished && !self.rect.is_active();

        if let Some(exit_pose) = self.pending_exit_hold
            && !self.has_active()
        {
            let hold = pose_to_override(self.id, exit_pose);
            self.exit_hold = Some(hold);
            self.pending_exit_hold = None;
            let held = hold_groups(Some(hold));
            settled.visual &= !held.visual;
            settled.text &= !held.text;
            settled.transform &= !held.transform;
            any_moved = true;
        }

        (any_moved, settled, rect_settled)
    }
}

pub(super) fn pose_to_override(node: NodeId, pose: MotionPose) -> NodePublishOverride {
    let mut ov = NodePublishOverride::new(node);
    let (mask, values) = pose.split(ChannelValues::default());
    write_channels(&mut ov, mask, &values);
    ov
}
