//! Per-node declarative motion state (`NodeMotionState`), pose specification (`MotionPose`), and
//! lock-free/atomic off-tick control handle (`DeclarativeMotionHandle`).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{Key64, NodeId, NvLayoutRect};
use nativeview_engine::{
    NodePublishOverride, OVERRIDE_BACKGROUND, OVERRIDE_BORDER_COLOR,
    OVERRIDE_BORDER_RADIUS, OVERRIDE_OPACITY, OVERRIDE_RESOURCES, OVERRIDE_RECT, OVERRIDE_ROTATE_DEG, OVERRIDE_SCALE_X,
    OVERRIDE_SCALE_Y, OVERRIDE_TEXT_COLOR, OVERRIDE_TRANSFORM, OVERRIDE_TRANSLATE_X,
    OVERRIDE_TRANSLATE_Y,
};

use crate::scroll_anim::ScrollDrivenValues;
use crate::value::MotionValues;
use crate::waker::DriverWaker;
use crate::spring::MotionPreference;
use crate::table::TransitionSpec;
use crate::engine::{
    Channel, ChannelMask, ChannelValues, CornerValue, KeyframePlayer, NodeChannels, RectChannels, SettledGroups,
};
use crate::pose::MotionPose;

use super::record::MotionOverride;
use crate::presence::ExitToken;
use crate::projection::ProjectionCommand;

#[derive(Debug, Clone, Copy)]
pub(super) enum MotionCommand {
    Enter { node: NodeId, from: MotionPose },
    Exit { node: NodeId, to: MotionPose },
    CancelExit { node: NodeId },
    Projection(ProjectionCommand),
}

impl MotionCommand {
    /// The node an `Enter` / `Exit` / `CancelExit` targets.
    pub(super) const fn node(&self) -> Option<NodeId> {
        match *self {
            Self::Enter { node, .. } | Self::Exit { node, .. } | Self::CancelExit { node } => Some(node),
            Self::Projection(_) => None,
        }
    }
}

pub(super) struct SharedMotionControl {
    pub(super) owner_id: u64,
    pub(super) reduced_motion: AtomicBool,
    pub(super) time_scale: AtomicU32,
    pub(super) linked_values: Option<MotionValues>,
    pub(super) has_commands: AtomicBool,
    pub(super) waker: Mutex<Option<DriverWaker>>,
    pub(super) commands: Mutex<Vec<MotionCommand>>,
}

impl Default for SharedMotionControl {
    fn default() -> Self {
        Self::new(MotionPreference::Full, None)
    }
}

impl SharedMotionControl {
    pub(super) fn new(pref: MotionPreference, linked_values: Option<MotionValues>) -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        let waker = Mutex::new(None);
        let commands = Mutex::new(Vec::new());
        drop(waker.lock());
        drop(commands.lock());
        let initial_scale = linked_values.map_or(1.0, |v| v.time_scale());
        Self {
            owner_id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            reduced_motion: AtomicBool::new(pref.is_reduced()),
            time_scale: AtomicU32::new(initial_scale.to_bits()),
            linked_values,
            has_commands: AtomicBool::new(false),
            waker,
            commands,
        }
    }

    #[inline]
    pub(super) fn preference(&self) -> MotionPreference {
        MotionPreference::from_reduced_motion(self.reduced_motion.load(Ordering::Acquire))
    }

    #[inline]
    pub(super) fn time_scale(&self) -> f32 {
        match self.linked_values {
            Some(values) => values.time_scale(),
            None => f32::from_bits(self.time_scale.load(Ordering::Acquire)),
        }
    }

    pub(super) fn set_time_scale(&self, scale: f32) {
        if let Some(values) = self.linked_values {
            values.set_time_scale(scale);
            return;
        }
        let Some(clamped) = crate::clamp_time_scale(scale) else {
            return;
        };
        let prev = self.time_scale.swap(clamped.to_bits(), Ordering::AcqRel);
        if prev != clamped.to_bits() {
            self.wake();
        }
    }

    /// Wakes the bound driver under the waker lock, so unbinding waits for an in-flight wake.
    pub(super) fn wake(&self) {
        nativeview_abi::with_locked_option(&self.waker, DriverWaker::wake);
    }

    /// Clears the bound driver waker (the hook that owns it is going away).
    pub(super) fn unbind_waker(&self) {
        if let Some(values) = self.linked_values {
            values.unbind_time_scale_waker(self.owner_id);
        }
        *self.waker.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// Thread-safe control handle for a [`super::DeclarativeMotionTickHook`] registered on
/// `SurfaceRuntime`.
#[derive(Clone)]
pub struct DeclarativeMotionHandle {
    pub(super) shared: Arc<SharedMotionControl>,
}

impl DeclarativeMotionHandle {
    /// Binds the driver's waker, so queued commands wake it (the runtime binds the hook's own
    /// slot on registration; see `FrameTickHook::bind_waker`).
    pub fn bind_waker(&self, waker: impl Into<DriverWaker>) {
        let waker = waker.into();
        if let Some(values) = self.shared.linked_values {
            values.bind_time_scale_waker(self.shared.owner_id, waker.clone());
        }
        *self.shared.waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(waker);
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

    /// Returns the active playback speed multiplier (defaults to `1.0`).
    ///
    /// When the hook is linked to a [`MotionValues`] arena (such as via
    /// [`crate::install_tick_hooks`]), reads that arena's shared `time_scale`.
    #[inline]
    pub fn time_scale(&self) -> f32 {
        self.shared.time_scale()
    }

    /// Sets the playback speed multiplier (`0.05..=8.0`) applied to declarative transitions,
    /// keyframes, `Presence` enter/exit, and `ProjectionEngine` flights.
    ///
    /// Finite positive values are clamped to `0.05..=8.0`; non-finite and non-positive values are
    /// ignored. When linked to a [`MotionValues`] arena, updates its shared `time_scale` too.
    pub fn set_time_scale(&self, scale: f32) {
        self.shared.set_time_scale(scale);
    }

    /// Triggers an enter transition on `node` starting from `from` toward `node`'s authored
    /// `NodeStore` target governed by `node`'s `nv.motion` `Transitions` spec.
    pub fn trigger_enter(&self, node: NodeId, from: MotionPose) {
        self.push(MotionCommand::Enter { node, from });
    }

    /// Triggers an exit transition on `node` from its current pose toward `to`, holding the final
    /// exited pose in `NvSceneView` until `node` is removed or cancelled.
    pub fn trigger_exit(&self, node: NodeId, to: MotionPose) {
        self.push(MotionCommand::Exit { node, to });
    }

    /// Cancels any active or held exit override on `node`, restoring its authored `NodeStore` state.
    pub fn cancel_exit(&self, node: NodeId) {
        self.push(MotionCommand::CancelExit { node });
    }

    /// Poses shared element `layout_id` (as resolved by its `LayoutGroup`) at `progress` along
    /// its current flight plus a free `drag_offset` in dp, pausing its springs (interactive
    /// swipe-back). Ignored when the element has no flight.
    pub fn scrub_shared(&self, layout_id: Key64, progress: f32, drag_offset: (f32, f32)) {
        self.send_projection(ProjectionCommand::Scrub { layout_id, progress, drag_offset });
    }

    /// Releases a scrubbed shared element with finger velocity `(vel_x, vel_y)` dp/s, springing
    /// to its laid-out box (`commit`) or back to its source.
    pub fn release_shared(&self, layout_id: Key64, vel_x: f32, vel_y: f32, commit: bool) {
        self.send_projection(ProjectionCommand::Release { layout_id, velocity: (vel_x, vel_y), commit });
    }

    /// Like [`Self::release_shared`] with a gesture velocity in progress per second.
    pub fn release_shared_progress(&self, layout_id: Key64, progress_per_s: f32, commit: bool) {
        self.send_projection(ProjectionCommand::ReleaseProgress { layout_id, progress_per_s, commit });
    }

    /// Queues any [`ProjectionCommand`] (e.g. from an `EdgeSwipeScrubController`).
    pub fn send_projection(&self, cmd: ProjectionCommand) {
        self.push(MotionCommand::Projection(cmd));
    }

    fn push(&self, cmd: MotionCommand) {
        {
            let mut cmds = self.shared.commands.lock().unwrap_or_else(|e| e.into_inner());
            cmds.push(cmd);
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
        Channel::Corners | Channel::Filter | Channel::BackdropFilter => OVERRIDE_RESOURCES,
    }
}

/// Writes the `mask` channels of `v` into `ov` (radius clamped to `>= 0`, opacity to `0..=1`).
fn write_channels(ov: &mut MotionOverride, mask: ChannelMask, v: &ChannelValues) {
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
            Channel::Corners => match v.corners.shape {
                Some(shape) => ov.set_corners(shape),
                None => continue,
            },
            Channel::Filter => ov.set_filter(false, v.filter),
            Channel::BackdropFilter => ov.set_filter(true, v.backdrop_filter),
        }
        ov.mask |= override_flag(ch);
    }
}

/// `base` with every channel `ov` overrides replaced by its override value.
pub(super) fn read_channels(ov: &MotionOverride, mut base: ChannelValues) -> ChannelValues {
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
    if let Some(shape) = ov.corners {
        base.corners = CornerValue { shape: Some(shape), authored: true };
    }
    if let Some(list) = ov.filter {
        base.filter = list;
    }
    if let Some(list) = ov.backdrop_filter {
        base.backdrop_filter = list;
    }
    base
}

/// Settle groups an exit-hold override covers.
#[inline]
pub(super) fn hold_groups(hold: Option<MotionOverride>) -> SettledGroups {
    hold.map_or_else(SettledGroups::default, |h| SettledGroups {
        visual: h.has_visual(),
        text: h.has_text_color(),
        transform: h.has_transform(),
    })
}

/// The containers whose offsets drive the scroll animations of a node.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Scrollers {
    /// The nearest one around the node that scrolls vertically.
    pub(super) vertical: Option<NodeId>,
    /// The nearest one around it that scrolls horizontally.
    pub(super) horizontal: Option<NodeId>,
    /// The one that its tracks name.
    pub(super) named: Option<NodeId>,
}

impl Scrollers {
    pub(super) fn iter(self) -> impl Iterator<Item = NodeId> {
        [self.vertical, self.horizontal, self.named].into_iter().flatten()
    }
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
    pub(super) exit_hold: Option<MotionOverride>,
    /// Exit pose to hold once its channels stop animating.
    pub(super) pending_exit_hold: Option<MotionPose>,
    pub(super) in_active_list: bool,
    pub(super) in_anchored_list: bool,
    pub(super) in_exit_hold_list: bool,
    pub(super) has_scroll_anim: bool,
    pub(super) in_scroll_driven_list: bool,
    pub(super) scroll_scrollers_valid: bool,
    pub(super) scrollers: Scrollers,
    pub(super) scroll_spec_words: Vec<u32>,
    pub(super) scroll_active: ScrollDrivenValues,
    #[cfg(feature = "compositor")]
    pub(super) scroll_origin: (f32, f32),
    pub(super) keyframes: KeyframePlayer,
    pub(super) in_keyframe_list: bool,
    /// Presence exit in progress (`nv.res.presence` token).
    pub(super) presence_exit: Option<ExitToken>,
    /// Channels the presence exit pose holds (authored changes to them wait for re-entry).
    pub(super) presence_exit_mask: ChannelMask,
    /// The presence exit is a keyframe animation (settles once keyframes stop).
    pub(super) presence_exit_keyframes: bool,
    /// [`crate::settle_exit`] already ran for `presence_exit`.
    pub(super) presence_exit_reported: bool,
}

/// Per-slot outcome of [`NodeMotionState::step`], feeding both `FrameTickHook` publish dirtiness
/// and `CompositorFrameHook` composite/paint/rect dirty lists with zero extra state.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct StepReport {
    pub(super) moved: bool,
    #[cfg(feature = "compositor")]
    pub(super) composite_moved: bool,
    #[cfg(feature = "compositor")]
    pub(super) paint_moved: bool,
    #[cfg(feature = "compositor")]
    pub(super) rect_moved: bool,
    pub(super) rect_settled: bool,
    pub(super) settled: SettledGroups,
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
            scrollers: Scrollers::default(),
            scroll_spec_words: Vec::new(),
            scroll_active: ScrollDrivenValues::default(),
            #[cfg(feature = "compositor")]
            scroll_origin: (0.5, 0.5),
            keyframes: KeyframePlayer::default(),
            in_keyframe_list: false,
            presence_exit: None,
            presence_exit_mask: ChannelMask::NONE,
            presence_exit_keyframes: false,
            presence_exit_reported: false,
        }
    }

    #[inline]
    pub(super) fn has_active(&self) -> bool {
        self.transitions_active() || self.keyframes.is_running()
    }

    /// Whether a transition channel or the rect is still moving.
    #[inline]
    pub(super) fn transitions_active(&self) -> bool {
        self.channels.has_active() || self.rect.is_active()
    }

    /// The unreported presence exit token once its exit animation has settled: the exit pose's
    /// channels stopped (and are held), or the exit keyframes stopped. Unrelated channels, such as
    /// an entry still running on other properties or a rect glide, never delay it.
    pub(super) fn settled_presence_exit(&self) -> Option<ExitToken> {
        let token = self.presence_exit?;
        let moving = if self.presence_exit_keyframes {
            self.keyframes.is_running()
        } else {
            self.pending_exit_hold.is_some() || !self.channels.active_mask().and(self.presence_exit_mask).is_empty()
        };
        (!self.presence_exit_reported && !moving).then_some(token)
    }

    /// Settle groups whose overrides this node currently publishes (animations or exit hold).
    pub(super) fn published_groups(&self) -> SettledGroups {
        let mut groups = hold_groups(self.exit_hold);
        if let Some(pending) = self.pending_exit_hold {
            groups.merge(pending.channels().groups());
        }
        groups.merge(self.channels.active_mask().union(self.keyframes.visible()).groups());
        groups
    }

    /// Presented values: target, then the exit hold (or pending exit hold), then running animations.
    pub(super) fn current_values(&self) -> ChannelValues {
        let base = self
            .exit_hold
            .map(|h| read_channels(&h, self.target))
            .or_else(|| self.pending_exit_hold.map(|p| p.split(self.target).1))
            .unwrap_or(self.target);
        self.channels.overlay(base)
    }

    pub(super) fn current_rect(&self) -> Option<NvLayoutRect> {
        let t = self.target_rect?;
        let [x, y, width, height] = self.rect.current([t.x, t.y, t.width, t.height]);
        Some(NvLayoutRect { x, y, width, height })
    }

    /// The node's full publish override: exit hold, then non-offloaded transition channels (plus
    /// already-settled channels of a pending exit hold), then non-offloaded keyframe animations
    /// (`box_size` resolves percent translations), then the anchored rect and scroll-driven
    /// values. `None` when nothing is overridden on CPU.
    pub(super) fn compose_override(&self, box_size: [f32; 2], caps: u32) -> Option<MotionOverride> {
        let mut ov = self.exit_hold.unwrap_or_else(|| MotionOverride::new(self.id));
        let active_tr = self.channels.active_mask();
        let cpu_tr_mask = active_tr.without(super::compositor::offloaded_transition_mask(self, caps));
        let pending_held_mask = self
            .pending_exit_hold
            .map_or(ChannelMask::NONE, |p| p.channels().without(active_tr));
        let cpu_kf_only = ChannelMask::ALL.without(super::compositor::offloaded_keyframe_channels(self, caps));
        let (values, kf_mask) = self.keyframes.apply(self.current_values(), box_size, cpu_kf_only);
        write_channels(&mut ov, cpu_tr_mask.union(pending_held_mask).union(kf_mask), &values);
        if self.rect.is_active()
            && let Some(cur) = self.current_rect()
        {
            ov.rect = cur;
            ov.mask |= OVERRIDE_RECT;
        }
        self.apply_scroll_override_to(&mut ov);
        (ov.mask != 0).then_some(ov)
    }

    /// Lets freshly started channels advance after their starting value was presented.
    #[inline]
    pub(super) fn clear_just_started(&mut self) {
        self.channels.clear_just_started();
        self.rect.clear_just_started();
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

    /// Steps every active channel; returns a [`StepReport`] covering paint/composite/rect movement
    /// and settled groups.
    pub(super) fn step(&mut self, dt_s: f32, pref: MotionPreference) -> StepReport {
        let s = self.channels.step(dt_s, pref);
        let (rect_moved, rect_finished) = self.rect.step(dt_s, pref);
        #[cfg(feature = "compositor")]
        let kf_before = self.keyframes.visible();
        let kf = self.keyframes.step(dt_s);
        #[cfg(feature = "compositor")]
        let (composite_moved, paint_moved) = {
            let mut c = s.composite_moved;
            let mut p = s.paint_moved;
            if kf.moved {
                let kf_mask = kf_before.union(self.keyframes.visible());
                c |= !kf_mask.and(ChannelMask::COMPOSITE).is_empty();
                p |= !kf_mask.without(ChannelMask::COMPOSITE).is_empty();
            }
            (c, p)
        };
        let mut moved = s.moved() || rect_moved || kf.moved;
        let mut settled = s.settled;
        settled.merge(kf.ended.groups());
        let rect_settled = rect_finished && !self.rect.is_active();

        // Hold the exit pose as soon as its own channels stop: an unrelated channel still moving
        // must not let them fall back to their authored values. While some exit channels are still
        // moving, keep already-settled exit channels held (suppressing premature settle notices).
        if let Some(exit_pose) = self.pending_exit_hold {
            if self.channels.active_mask().and(exit_pose.channels()).is_empty() {
                let hold = pose_to_override(self.id, exit_pose);
                self.exit_hold = Some(hold);
                self.pending_exit_hold = None;
                let held = hold_groups(Some(hold));
                settled.visual &= !held.visual;
                settled.text &= !held.text;
                settled.transform &= !held.transform;
                moved = true;
            } else {
                let held = exit_pose.channels().groups();
                settled.visual &= !held.visual;
                settled.text &= !held.text;
                settled.transform &= !held.transform;
            }
        }

        StepReport {
            moved,
            #[cfg(feature = "compositor")]
            composite_moved,
            #[cfg(feature = "compositor")]
            paint_moved,
            #[cfg(feature = "compositor")]
            rect_moved,
            rect_settled,
            settled,
        }
    }
}

pub(super) fn pose_to_override(node: NodeId, pose: MotionPose) -> MotionOverride {
    let mut ov = MotionOverride::new(node);
    let (mask, values) = pose.split(ChannelValues::default());
    write_channels(&mut ov, mask, &values);
    ov
}
