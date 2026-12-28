//! Direct compositor bindings: `(NodeId, MotionChannel, MotionValueId)` records and
//! [`MotionValueTickHook`], the `FrameTickHook` that publishes bound values as
//! `ScenePublishOverrides` on every native host without touching `NodeStore`.

use nativeview_abi::{ColorRgba, NodeId};
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_engine::snapshots::VisualSnapshot;
use nativeview_engine::{
    FrameTickHook, NodePublishOverride, SlotWaker, ScenePublishOverrides, TickDemand, TickPriority, OVERRIDE_BACKGROUND,
    OVERRIDE_BORDER_COLOR, OVERRIDE_BORDER_RADIUS, OVERRIDE_OPACITY, OVERRIDE_PERSPECTIVE,
    OVERRIDE_ROTATE_DEG, OVERRIDE_ROTATE_X, OVERRIDE_ROTATE_Y, OVERRIDE_SCALE_X, OVERRIDE_SCALE_Y,
    OVERRIDE_TEXT_COLOR, OVERRIDE_TRANSLATE_X, OVERRIDE_TRANSLATE_Y, OVERRIDE_TRANSLATE_Z,
};
use nativeview_store::Transaction;
use nativeview_tables::transform::Transform2D;

pub use crate::keyframes::MotionChannel;

use super::arena::{Completions, MotionValueArena, MotionValueId, CHANGED_CHANNEL};
use super::MotionValues;
use crate::spring::MotionPreference;
use crate::waker::DriverWaker;

impl MotionChannel {
    /// The `NodePublishOverride::mask` bit the channel sets.
    #[inline]
    pub const fn override_bit(self) -> u32 {
        match self {
            Self::TranslateX => OVERRIDE_TRANSLATE_X,
            Self::TranslateY => OVERRIDE_TRANSLATE_Y,
            Self::ScaleX => OVERRIDE_SCALE_X,
            Self::ScaleY => OVERRIDE_SCALE_Y,
            Self::RotateDeg => OVERRIDE_ROTATE_DEG,
            Self::RotateX => OVERRIDE_ROTATE_X,
            Self::RotateY => OVERRIDE_ROTATE_Y,
            Self::TranslateZ => OVERRIDE_TRANSLATE_Z,
            Self::Perspective => OVERRIDE_PERSPECTIVE,
            Self::Opacity => OVERRIDE_OPACITY,
            Self::BorderRadius => OVERRIDE_BORDER_RADIUS,
            Self::Background => OVERRIDE_BACKGROUND,
            Self::BorderColor => OVERRIDE_BORDER_COLOR,
            Self::TextColor => OVERRIDE_TEXT_COLOR,
        }
    }

    /// Whether changes on this channel can be applied on the compositor tier without repainting.
    #[inline]
    pub const fn is_composite(self) -> bool {
        self.is_transform() || matches!(self, Self::Opacity)
    }

    /// Writes `value` / `color` into `ov`'s field for this channel and sets its mask bit.
    #[inline]
    pub fn write(self, ov: &mut NodePublishOverride, value: f32, color: ColorRgba) {
        ov.mask |= self.override_bit();
        match self {
            Self::TranslateX => ov.transform.translate_x = value,
            Self::TranslateY => ov.transform.translate_y = value,
            Self::ScaleX => ov.transform.scale_x = value,
            Self::ScaleY => ov.transform.scale_y = value,
            Self::RotateDeg => ov.transform.rotate_deg = value,
            Self::RotateX => ov.transform.rotate_x = value,
            Self::RotateY => ov.transform.rotate_y = value,
            Self::TranslateZ => ov.transform.translate_z = value,
            Self::Perspective => ov.transform.perspective = value.max(0.0),
            Self::Opacity => ov.opacity = value.clamp(0.0, 1.0),
            Self::BorderRadius => ov.border_radius = value.max(0.0),
            Self::Background => ov.background = color,
            Self::BorderColor => ov.border_color = color,
            Self::TextColor => ov.text_color = color,
        }
    }
}

/// One direct binding of a motion value to a node channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    /// Driven node.
    pub node: NodeId,
    /// Driven property.
    pub channel: MotionChannel,
    /// Bound value slot.
    pub value: u32,
}

impl MotionValueArena {
    /// Binds `id` to `node`'s `channel`, replacing an existing binding of that channel. Color
    /// channels take derived color values and scalar channels take scalar values; a mismatched
    /// or disposed value is rejected (`false`).
    pub fn bind(&mut self, node: NodeId, channel: MotionChannel, id: MotionValueId) -> bool {
        self.sync_clock();
        let Some(kind) = self.kind(id) else {
            return false;
        };
        if kind.is_color() != channel.is_color() {
            debug_assert!(false, "{channel:?} cannot bind a {kind:?} value");
            return false;
        }
        let binding = Binding { node, channel, value: id.0 };
        match self.bindings.binary_search_by_key(&(node, channel), |b| (b.node, b.channel)) {
            Ok(i) => self.bindings[i] = binding,
            Err(i) => self.bindings.insert(i, binding),
        }
        self.released.retain(|&(n, c)| (n, c) != (node, channel));
        // A settled value bound to a live node publishes on the next frame (Skia reads `changed_mask`).
        self.slots[id.index()].changed_mask |= CHANGED_CHANNEL;
        self.publish_dirty = true;
        self.notify_binding(node, channel, true);
        true
    }

    /// Removes `node`'s `channel` binding; the next publish restores the authored value.
    pub fn unbind(&mut self, node: NodeId, channel: MotionChannel) {
        if let Ok(i) = self.bindings.binary_search_by_key(&(node, channel), |b| (b.node, b.channel)) {
            self.bindings.remove(i);
            self.release_binding(node, channel);
        }
    }

    /// Removes `node`'s `channel` binding only while it is still bound to `id` (a binding scope
    /// never removes a binding another owner replaced it with).
    pub fn unbind_value(&mut self, node: NodeId, channel: MotionChannel, id: MotionValueId) {
        if let Ok(i) = self.bindings.binary_search_by_key(&(node, channel), |b| (b.node, b.channel))
            && self.bindings[i].value == id.0
        {
            self.bindings.remove(i);
            self.release_binding(node, channel);
        }
    }

    /// Removes every channel and parameter binding whose node fails `live`.
    pub fn retain_bound_nodes(&mut self, mut live: impl FnMut(NodeId) -> bool) {
        let mut i = 0;
        while i < self.bindings.len() {
            let b = self.bindings[i];
            if live(b.node) {
                i += 1;
            } else {
                self.bindings.remove(i);
                self.release_binding(b.node, b.channel);
            }
        }
        self.retain_param_nodes(live);
    }

    pub(super) fn release_binding(&mut self, node: NodeId, channel: MotionChannel) {
        self.released.push((node, channel));
        self.notify_binding(node, channel, false);
    }

    /// Notifies the observer of a binding change.
    pub(super) fn notify_binding(&mut self, node: NodeId, channel: MotionChannel, bound: bool) {
        self.publish_dirty = true;
        self.override_epoch = self.override_epoch.wrapping_add(1);
        if let Some(mut observer) = self.observer.take() {
            observer.binding_changed(self, node, channel, bound);
            self.observer = Some(observer);
        }
    }

    /// All bindings, sorted by `(node, channel)`.
    #[inline]
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    /// Bindings of `node` (a contiguous, channel-sorted run).
    #[inline]
    pub fn bindings_of(&self, node: NodeId) -> &[Binding] {
        let start = self.bindings.partition_point(|b| b.node < node);
        let end = start + self.bindings[start..].partition_point(|b| b.node == node);
        &self.bindings[start..end]
    }

    /// Writes every bound channel of `node` into `ov`.
    #[inline]
    pub fn apply_bindings(&self, node: NodeId, ov: &mut NodePublishOverride) {
        for b in self.bindings_of(node) {
            let slot = &self.slots[b.value as usize];
            b.channel.write(ov, slot.value, slot.color);
        }
    }

    /// Emits one composed override per bound node (allocates nothing).
    pub fn for_each_override(&self, mut emit: impl FnMut(NodePublishOverride)) {
        let mut i = 0;
        while i < self.bindings.len() {
            let node = self.bindings[i].node;
            let mut ov = NodePublishOverride::new(node);
            while i < self.bindings.len() && self.bindings[i].node == node {
                let b = self.bindings[i];
                let slot = &self.slots[b.value as usize];
                b.channel.write(&mut ov, slot.value, slot.color);
                i += 1;
            }
            emit(ov);
        }
    }

    /// Calls `f` for every channel binding whose value changed since the last drain, then clears
    /// only the channel-changed bit (parameter-changed bits stay intact).
    pub fn drain_changed(&mut self, mut f: impl FnMut(NodeId, MotionChannel)) {
        for b in &self.bindings {
            if (self.slots[b.value as usize].changed_mask & CHANGED_CHANNEL) != 0 {
                f(b.node, b.channel);
            }
        }
        for slot in &mut self.slots {
            slot.changed_mask &= !CHANGED_CHANNEL;
        }
    }

    /// Calls `f` for every binding released since the last drain.
    pub fn drain_released_with(&mut self, mut f: impl FnMut(NodeId, MotionChannel)) {
        for &(node, channel) in &self.released {
            f(node, channel);
        }
        self.released.clear();
    }

    /// Drains released channel and parameter bindings into `out`'s settled lists so hosts restore
    /// authored values.
    pub fn drain_released(&mut self, out: &mut ScenePublishOverrides) {
        self.drain_released_with(|node, channel| {
            let list = if channel.is_transform() {
                &mut out.settled_transform
            } else if channel == MotionChannel::TextColor {
                &mut out.settled_typography
            } else {
                &mut out.settled_visual
            };
            if !list.contains(&node) {
                list.push(node);
            }
        });
        self.drain_released_params(out);
    }

    /// Whether a publish must include this arena's overrides or released bindings.
    #[inline]
    pub fn has_publish_overrides(&self) -> bool {
        !self.bindings.is_empty()
            || !self.released.is_empty()
            || !self.param_bindings.is_empty()
            || !self.released_params.is_empty()
    }

    /// Whether bound values or bindings changed since the last drain (a repaint is pending).
    #[inline]
    pub fn has_pending_publish(&self) -> bool {
        self.publish_dirty || !self.released.is_empty() || !self.released_params.is_empty()
    }

    /// Overrides `style` with every bound visual / text-color channel of `node` (0 allocations).
    pub fn apply_visual(&self, node: NodeId, style: &mut VisualSnapshot) {
        for b in self.bindings_of(node) {
            let slot = &self.slots[b.value as usize];
            match b.channel {
                MotionChannel::Opacity => style.opacity = slot.value.clamp(0.0, 1.0),
                MotionChannel::BorderRadius => style.border_radius = slot.value.max(0.0),
                MotionChannel::Background => style.background = slot.color,
                MotionChannel::BorderColor => style.border_color = slot.color,
                MotionChannel::TextColor => style.text_color = slot.color,
                _ => {}
            }
        }
    }

    /// Whether `node` has a direct `TextColor` motion-value binding.
    #[inline]
    pub fn overrides_text_color(&self, node: NodeId) -> bool {
        self.bindings_of(node).iter().any(|b| b.channel == MotionChannel::TextColor)
    }

    /// Applies every bound transform channel of `node` onto `target` (0 allocations).
    pub fn resolve_transform(&self, node: NodeId, target: Option<Transform2D>) -> Option<Transform2D> {
        let bindings = self.bindings_of(node);
        if !bindings.iter().any(|b| b.channel.is_transform()) {
            return target;
        }
        let mut tf = target.unwrap_or(Transform2D::IDENTITY);
        for b in bindings {
            let v = self.slots[b.value as usize].value;
            match b.channel {
                MotionChannel::TranslateX => tf.translate_x = v,
                MotionChannel::TranslateY => tf.translate_y = v,
                MotionChannel::ScaleX => tf.scale_x = v,
                MotionChannel::ScaleY => tf.scale_y = v,
                MotionChannel::RotateDeg => tf.rotate_deg = v,
                MotionChannel::RotateX => tf.rotate_x = v,
                MotionChannel::RotateY => tf.rotate_y = v,
                MotionChannel::TranslateZ => tf.translate_z = v,
                MotionChannel::Perspective => tf.perspective = v.max(0.0),
                _ => {}
            }
        }
        Some(tf)
    }
}

/// Routes a changed channel to the compositor tier (`transform` / `opacity`) or the paint tier.
#[cfg(feature = "compositor")]
#[inline]
pub(crate) fn route_dirty_tier(
    channel: MotionChannel,
    node: NodeId,
    composite: &mut Vec<NodeId>,
    paint: &mut Vec<NodeId>,
) {
    let list = if channel.is_composite() { composite } else { paint };
    if list.last() != Some(&node) {
        list.push(node);
    }
}

/// `FrameTickHook` advancing a [`MotionValues`] arena and publishing its bindings as
/// `ScenePublishOverrides` (every native host reads them from `NvSceneView`).
///
/// Register it on the `SurfaceRuntime` with [`Self::PRIORITY`]
/// (`add_tick_hook_with_priority(MotionValueTickHook::PRIORITY, ..)`), or from a native app with
/// [`crate::install_tick_hooks`]; the runtime hands it its slot's waker, so `set` / `animate`
/// wake an idle runtime. Animating values never commit to `NodeStore` and never notify reactive
/// signals; the hook reports `TickDemand::Idle` once every animation settled.
pub struct MotionValueTickHook {
    values: MotionValues,
    completions: Completions,
    /// Tags the arena waker this hook bound, so dropping it clears only its own.
    id: u64,
    /// Released-binding scratch of the C-ABI collect path (capacity kept).
    scratch: ScenePublishOverrides,
}

impl Drop for MotionValueTickHook {
    fn drop(&mut self) {
        self.values.unbind_waker(self.id);
        self.values.detach();
    }
}

impl MotionValueTickHook {
    /// Dispatch priority: right after [`TickPriority::MOTION`], so bound channels are collected
    /// after (and override) the whole-transform overrides of `DeclarativeMotionTickHook` whatever
    /// the registration order.
    pub const PRIORITY: TickPriority = TickPriority(TickPriority::MOTION.0 + 1);

    /// Creates a hook driving `values`.
    pub fn new(values: MotionValues) -> Self {
        values.attach();
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        Self {
            values,
            completions: Vec::with_capacity(16),
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            scratch: ScenePublishOverrides::default(),
        }
    }

    #[inline]
    pub(crate) fn scratch_mut(&mut self) -> &mut ScenePublishOverrides {
        &mut self.scratch
    }

    /// Advances the arena by `dt_s`, running `before_tick` / `after_tick` under the arena lock and
    /// invoking finished completion callbacks outside the lock. Returns `(needs_frame_before_cb,
    /// ran_completions)` without re-locking when the caller does not need a post-callback demand.
    pub(crate) fn tick_and_run_completions(
        &mut self,
        dt_s: f32,
        before_tick: impl FnMut(&mut MotionValueArena),
        after_tick: impl FnMut(&mut MotionValueArena),
    ) -> (bool, bool) {
        let needs = self.values.tick_collecting(dt_s, &mut self.completions, before_tick, after_tick);
        if self.completions.is_empty() {
            return (needs, false);
        }
        MotionValues::run_completions(&mut self.completions);
        (needs, true)
    }

    /// Advances the arena by `dt_s`, running `before_tick` / `after_tick` under the arena lock and
    /// invoking finished completion callbacks outside the lock. Returns the demand for the next
    /// frame.
    pub(crate) fn advance_with(
        &mut self,
        dt_s: f32,
        before_tick: impl FnMut(&mut MotionValueArena),
        after_tick: impl FnMut(&mut MotionValueArena),
    ) -> TickDemand {
        let (needs, ran_cb) = self.tick_and_run_completions(dt_s, before_tick, after_tick);
        if !ran_cb {
            return demand_of(needs);
        }
        // Callbacks may have started new animations (their bindings publish with this frame).
        demand_of(self.values.with_arena_ref(MotionValueArena::needs_frame))
    }

    /// Advances the arena by `dt_s` after dropping bindings of nodes `live` rejects, then runs
    /// finished completion callbacks. Returns the demand for the next frame.
    pub(crate) fn advance(&mut self, dt_s: f32, mut live: impl FnMut(NodeId) -> bool) -> TickDemand {
        self.advance_with(
            dt_s,
            |a| {
                if !a.bindings().is_empty() || !a.param_bindings().is_empty() {
                    a.retain_bound_nodes(&mut live);
                }
            },
            |_| {},
        )
    }

    /// Binds the arena's waker to this hook's driver.
    pub(crate) fn bind_driver(&self, waker: DriverWaker) {
        self.values.bind_waker(self.id, waker);
    }

    /// The driven arena.
    #[inline]
    pub const fn values(&self) -> MotionValues {
        self.values
    }
}

#[inline]
const fn demand_of(needs_frame: bool) -> TickDemand {
    if needs_frame {
        TickDemand::NextFrame
    } else {
        TickDemand::Idle
    }
}

impl FrameTickHook for MotionValueTickHook {
    fn demand(&self) -> TickDemand {
        let needs = self.values.with_arena_ref(|a| a.needs_frame() || a.has_pending_publish());
        demand_of(needs)
    }

    fn tick(&mut self, tx: &mut Transaction<'_>, dt_s: f32, _now_ms: u64) -> TickDemand {
        let store = tx.store();
        self.advance(dt_s, |n| store.is_live(n))
    }

    fn bind_waker(&mut self, waker: SlotWaker) {
        self.bind_driver(waker.into());
    }

    fn has_publish_overrides(&self) -> bool {
        self.values.with_arena_ref(MotionValueArena::has_publish_overrides)
    }

    fn take_publish_dirty(&mut self) -> bool {
        self.values.with_arena(MotionValueArena::take_publish_dirty)
    }

    fn collect_publish_overrides(&mut self, out: &mut ScenePublishOverrides) {
        self.values.with_arena(|a| {
            a.for_each_override(|ov| out.entries.push(ov));
            a.for_each_param_override(|ov| out.push_param_override(ov));
            a.drain_released(out);
        });
    }

    fn on_scene_reset(&mut self) {
        self.values.with_arena(|a| a.retain_bound_nodes(|_| false));
    }

    fn set_reduced_motion(&mut self, reduced: bool) -> TickDemand {
        let needs = self.values.with_arena(|a| {
            a.set_preference(MotionPreference::from_reduced_motion(reduced));
            a.needs_frame() || a.has_pending_publish()
        });
        demand_of(needs)
    }
}
