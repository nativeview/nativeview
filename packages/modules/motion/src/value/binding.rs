//! Direct compositor bindings: `(NodeId, MotionChannel, MotionValueId)` records and
//! [`MotionValueTickHook`], the `FrameTickHook` that publishes bound values as
//! `ScenePublishOverrides` on every native host without touching `NodeStore`.

use nativeview_abi::{ColorRgba, NodeId};
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_engine::{
    FrameTickHook, NodePublishOverride, SlotWaker, ScenePublishOverrides, TickDemand, TickPriority, OVERRIDE_BACKGROUND,
    OVERRIDE_BORDER_COLOR, OVERRIDE_BORDER_RADIUS, OVERRIDE_OPACITY, OVERRIDE_ROTATE_DEG,
    OVERRIDE_SCALE_X, OVERRIDE_SCALE_Y, OVERRIDE_TEXT_COLOR, OVERRIDE_TRANSLATE_X,
    OVERRIDE_TRANSLATE_Y,
};
use nativeview_store::Transaction;

use super::arena::{Completions, MotionValueArena, MotionValueId};
use super::MotionValues;
use crate::spring::MotionPreference;
use crate::waker::DriverWaker;

/// A node property a motion value drives directly.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MotionChannel {
    /// `Transform::translate_x` (logical px).
    TranslateX,
    /// `Transform::translate_y` (logical px).
    TranslateY,
    /// `Transform::scale_x`.
    ScaleX,
    /// `Transform::scale_y`.
    ScaleY,
    /// `Transform::rotate_deg` (degrees).
    RotateDeg,
    /// `Visual::opacity` (clamped to `0..=1`).
    Opacity,
    /// `Visual::border_radius` (logical px, clamped to `>= 0`).
    BorderRadius,
    /// `Visual::background` (color value).
    Background,
    /// `Visual::border_color` (color value).
    BorderColor,
    /// `Typography::color` (color value).
    TextColor,
}

impl MotionChannel {
    /// Every channel.
    pub const ALL: [Self; 10] = [
        Self::TranslateX,
        Self::TranslateY,
        Self::ScaleX,
        Self::ScaleY,
        Self::RotateDeg,
        Self::Opacity,
        Self::BorderRadius,
        Self::Background,
        Self::BorderColor,
        Self::TextColor,
    ];

    /// Whether the channel takes a color value (`MotionValue<ColorRgba>`).
    #[inline]
    pub const fn is_color(self) -> bool {
        matches!(self, Self::Background | Self::BorderColor | Self::TextColor)
    }

    /// Whether the channel is a `Transform` component.
    #[inline]
    pub const fn is_transform(self) -> bool {
        matches!(self, Self::TranslateX | Self::TranslateY | Self::ScaleX | Self::ScaleY | Self::RotateDeg)
    }

    /// The `NodePublishOverride::mask` bit the channel sets.
    #[inline]
    pub const fn override_bit(self) -> u32 {
        match self {
            Self::TranslateX => OVERRIDE_TRANSLATE_X,
            Self::TranslateY => OVERRIDE_TRANSLATE_Y,
            Self::ScaleX => OVERRIDE_SCALE_X,
            Self::ScaleY => OVERRIDE_SCALE_Y,
            Self::RotateDeg => OVERRIDE_ROTATE_DEG,
            Self::Opacity => OVERRIDE_OPACITY,
            Self::BorderRadius => OVERRIDE_BORDER_RADIUS,
            Self::Background => OVERRIDE_BACKGROUND,
            Self::BorderColor => OVERRIDE_BORDER_COLOR,
            Self::TextColor => OVERRIDE_TEXT_COLOR,
        }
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
        // A settled value bound to a live node publishes on the next frame (Skia reads `changed`).
        self.slots[id.index()].changed = true;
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

    /// Removes every binding whose node fails `live`.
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
    }

    pub(super) fn release_binding(&mut self, node: NodeId, channel: MotionChannel) {
        self.released.push((node, channel));
        self.notify_binding(node, channel, false);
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

    /// Calls `f` for every binding whose value changed since the last drain, then clears the
    /// change flags.
    pub fn drain_changed(&mut self, mut f: impl FnMut(NodeId, MotionChannel)) {
        for b in &self.bindings {
            if self.slots[b.value as usize].changed {
                f(b.node, b.channel);
            }
        }
        for slot in &mut self.slots {
            slot.changed = false;
        }
    }

    /// Calls `f` for every binding released since the last drain.
    pub fn drain_released_with(&mut self, mut f: impl FnMut(NodeId, MotionChannel)) {
        for &(node, channel) in &self.released {
            f(node, channel);
        }
        self.released.clear();
    }

    /// Drains released bindings into `out`'s settled lists so hosts restore authored values.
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
    }

    /// Whether a publish must include this arena's overrides or released bindings.
    #[inline]
    pub fn has_publish_overrides(&self) -> bool {
        !self.bindings.is_empty() || !self.released.is_empty()
    }

    /// Whether bound values or bindings changed since the last drain (a repaint is pending).
    #[inline]
    pub fn has_pending_publish(&self) -> bool {
        self.publish_dirty || !self.released.is_empty()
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
    }
}

impl MotionValueTickHook {
    /// Dispatch priority: right after [`TickPriority::MOTION`], so bound channels are collected
    /// after (and override) the whole-transform overrides of `DeclarativeMotionTickHook` whatever
    /// the registration order.
    pub const PRIORITY: TickPriority = TickPriority(TickPriority::MOTION.0 + 1);

    /// Creates a hook driving `values`.
    pub fn new(values: MotionValues) -> Self {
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

    /// Advances the arena by `dt_s` after dropping bindings of nodes `live` rejects, then runs
    /// finished completion callbacks. Returns the demand for the next frame.
    pub(crate) fn advance(&mut self, dt_s: f32, live: impl FnMut(NodeId) -> bool) -> TickDemand {
        let needs = self.values.tick_collecting(dt_s, &mut self.completions, |a| {
            if !a.bindings().is_empty() {
                a.retain_bound_nodes(live);
            }
        }, |_| {});
        if self.completions.is_empty() {
            return demand_of(needs);
        }
        MotionValues::run_completions(&mut self.completions);
        // Callbacks may have started new animations (their bindings publish with this frame).
        demand_of(self.values.with_arena_ref(MotionValueArena::needs_frame))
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
        let needs = self.values.with_arena_ref(|a| a.needs_frame() || a.publish_dirty);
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
            a.drain_released(out);
        });
    }

    fn on_scene_reset(&mut self) {
        self.values.with_arena(|a| a.retain_bound_nodes(|_| false));
    }

    fn set_reduced_motion(&mut self, reduced: bool) -> TickDemand {
        let needs = self.values.with_arena(|a| {
            a.set_preference(MotionPreference::from_reduced_motion(reduced));
            a.needs_frame() || a.publish_dirty
        });
        demand_of(needs)
    }
}
