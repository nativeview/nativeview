//! Compositor adapter for `nativeview-motion`: [`MotionDriver`], a zero-idle-CPU [`CompositorFrameHook`] animating
//! declarative [`Motion`] transitions read zero-copy from `&NodeStore` through the shared
//! `crate::engine` channel state machine (velocity-preserving spring retargeting), and
//! FLIP layout / shared-element projection through the shared
//! [`crate::ProjectionEngine`].

use nativeview_abi::hash::{HashMap, HashSet};
use nativeview_abi::NvScrollContainer;
use nativeview_compositor::{CompositorFrameHook, NodeTargets, TargetsOf};
use nativeview_engine::LayoutRect;
use crate::engine::{filter_list_of, Channel, ChannelMask, ChannelValues, CornerValue, NodeChannels};
use nativeview_tables::filter::FilterList;
use nativeview_tables::shape::{BoxShapeRes, RectShape};
use crate::{
    read_presence_motion, resolve_transition_for, Motion, MotionPose, MotionPreference,
    StartingPose, Transitions,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, ResourceId};
use nativeview_tables::snapshots::VisualSnapshot;
use nativeview_tables::tables::Interaction;
use nativeview_tables::transform::Transform2D;

mod keyframes;
mod layout_rect;
mod presence;
mod projection;
mod scroll_anim;
mod value;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod anchor_glide_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod engine_parity_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod keyframe_release_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod presence_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

use keyframes::KeyframeStore;
use layout_rect::RectGlideStore;
use presence::PresenceExits;
use projection::Projection;
use scroll_anim::ScrollAnimStore;

pub use value::MotionValueHook;

/// The animatable channels of a resolved Skia paint target.
#[inline]
fn channel_values(visual: &VisualSnapshot, transform: Transform2D, corners: CornerValue) -> ChannelValues {
    ChannelValues {
        background: visual.background,
        border_color: visual.border_color,
        border_radius: visual.border_radius,
        opacity: visual.opacity,
        text_color: visual.text_color,
        transform,
        corners,
        ..ChannelValues::default()
    }
}

/// The animatable channels of `t`, its corners read from `store` (`t.border_shape`).
#[inline]
fn targets_values(store: &NodeStore, t: &NodeTargets) -> ChannelValues {
    let shape = (!t.border_shape.is_none()).then(|| store.resource::<BoxShapeRes>(t.border_shape)).flatten();
    let corners = CornerValue::of(shape, t.visual.border_radius, t.visual.corner_curve);
    ChannelValues {
        filter: filter_list_of(store, t.filter),
        backdrop_filter: filter_list_of(store, t.backdrop_filter),
        ..channel_values(&t.visual, t.transform, corners)
    }
}

/// Per-node declarative transition driver for `nativeview_backend_skia::SkiaBackend`.
///
/// Tracks nodes carrying a [`Motion`] row, remembers each node's last resolved target, and
/// animates the changed channels from the currently painted value. Work per commit is
/// proportional to the changed nodes (and tracked descendants of changed ancestors, whose
/// inherited styles may have moved), never to every tracked node.
#[derive(Debug, Clone, Default)]
pub struct MotionDriver {
    preference: MotionPreference,
    tracked: HashSet<NodeId>,
    last_target: HashMap<NodeId, ChannelValues>,
    active: HashMap<NodeId, NodeChannels>,
    rect_glides: RectGlideStore,
    scroll_anims: ScrollAnimStore,
    keyframes: KeyframeStore,
    exits: PresenceExits,
    projection: Projection,
    changed: HashSet<NodeId>,
    scratch: Vec<NodeId>,
    override_epoch: u64,
}

impl MotionDriver {
    /// Creates a new [`MotionDriver`] and ensures the style transition hook is registered.
    pub fn new() -> Self {
        crate::register_motion_style_hook();
        Self::default()
    }

    /// Returns the active [`MotionPreference`] (`Full` or `Reduce`).
    #[inline]
    pub fn preference(&self) -> MotionPreference {
        self.preference
    }

    /// Queue for scrubbing / releasing shared-element flights from gesture code; commands apply
    /// on the next frame.
    #[inline]
    pub fn projection_handle(&self) -> crate::projection::ProjectionHandle {
        self.projection.handle()
    }

    fn untrack(&mut self, id: NodeId) {
        self.tracked.remove(&id);
        self.last_target.remove(&id);
        self.active.remove(&id);
        self.rect_glides.untrack(id);
        self.scroll_anims.untrack(id);
        self.keyframes.untrack(id);
        self.exits.untrack(id);
    }

    #[inline]
    fn bump_override_epoch(&mut self) {
        self.override_epoch = self.override_epoch.wrapping_add(1);
    }

    #[inline]
    fn has_any_overrides(&self) -> bool {
        !self.active.is_empty()
            || !self.keyframes.is_empty()
            || !self.scroll_anims.is_empty()
            || !self.exits.is_empty()
            || self.projection.has_promotions()
            || self.projection.has_active_poses()
    }

    fn retain_live(&mut self, store: &NodeStore) {
        self.tracked.retain(|&id| store.is_live(id));
        self.last_target.retain(|&id, _| store.is_live(id));
        self.active.retain(|&id, _| store.is_live(id));
        self.rect_glides.retain_live(store);
        self.scroll_anims.retain_live(store);
        self.keyframes.retain_live(store);
        self.exits.retain_live(store);
    }

    /// `id` or one of its ancestors changed this frame.
    fn affected(&self, store: &NodeStore, id: NodeId) -> bool {
        let mut cur = Some(id);
        while let Some(n) = cur {
            if self.changed.contains(&n) {
                return true;
            }
            cur = store.parent(n);
        }
        false
    }

    /// `id` references a changed `Transitions` resource, or `id` / an ancestor references a
    /// changed `StateRules` resource (whose in-place `Op::DefineResources` update can alter
    /// active `:hover`/`:focus`/`:active`/`:disabled` targets or inherited text color).
    fn affected_by_resource(
        store: &NodeStore,
        id: NodeId,
        res_changed: &impl Fn(ResourceId) -> bool,
    ) -> bool {
        if store
            .try_row::<Motion>(id)
            .is_some_and(|m| {
                res_changed(m.transitions())
                    || res_changed(m.scroll_animations())
                    || res_changed(m.animations())
            })
        {
            return true;
        }
        let mut cur = Some(id);
        while let Some(n) = cur {
            if store
                .try_row::<Interaction>(n)
                .is_some_and(|i| res_changed(i.state_rules()))
            {
                return true;
            }
            cur = store.parent(n);
        }
        false
    }

    /// Retargets every channel whose resolved target changed, starting from the painted value.
    /// In-flight springs keep their velocity (shared `crate::engine` state machine).
    fn sync(&mut self, store: &NodeStore, id: NodeId, targets: TargetsOf<'_>) {
        let next = self.exits.apply(id, targets_values(store, &targets(id)));
        let Some(prev) = self.last_target.insert(id, next) else {
            return;
        };
        let mask = ChannelMask::differing(&prev, &next);
        if mask.is_empty() {
            return;
        }
        let channels = self.active.entry(id).or_default();
        let current = channels.overlay(prev);
        let specs = store
            .try_row::<Motion>(id)
            .and_then(|m| store.resource::<Transitions>(m.transitions()));
        channels.retarget(
            mask,
            true,
            &current,
            &next,
            |p| specs.and_then(|s| resolve_transition_for(s.iter(), p)),
            self.preference,
        );
        // Skia paints the starting value in the commit frame itself, so the next `advance`
        // already steps (no one-frame publish deferral as on `SurfaceRuntime` hosts).
        channels.clear_just_started();
        if !channels.has_active() {
            self.active.remove(&id);
        }
    }
}

impl MotionDriver {
    /// Frame-0 `@starting-style` entry for a node created with a starting pose: its first painted
    /// frame shows the pose and every set channel transitions to the authored target.
    fn start_mount_entry(&mut self, store: &NodeStore, id: NodeId, pose: MotionPose, targets: TargetsOf<'_>) {
        let target = targets_values(store, &targets(id));
        self.last_target.insert(id, target);
        let specs = store
            .try_row::<Motion>(id)
            .and_then(|m| store.resource::<Transitions>(m.transitions()));
        let enter = read_presence_motion(store, id).and_then(|p| p.enter);
        let (mask, start) = pose.split(target);
        let channels = self.active.entry(id).or_default();
        channels.retarget(
            mask,
            false,
            &start,
            &target,
            |p| enter.or_else(|| specs.and_then(|s| resolve_transition_for(s.iter(), p))),
            self.preference,
        );
        channels.clear_just_started();
        if !channels.has_active() {
            self.active.remove(&id);
        }
    }
}

impl CompositorFrameHook for MotionDriver {
    fn register_tables(&self) {
        let _ = Motion::slot();
    }

    fn after_commit(&mut self, store: &NodeStore, changes: &ChangeSet, targets: TargetsOf<'_>) {
        let had_overrides = self.has_any_overrides() || !self.tracked.is_empty();
        if !changes.removed.is_empty() {
            self.retain_live(store);
        }
        if let Some(tc) = changes.table(Motion::slot()) {
            for &id in &tc.detached {
                self.untrack(id);
            }
        }
        self.projection.after_commit(store, changes);
        for &id in &changes.created {
            let pose = store
                .try_row::<Motion>(id)
                .and_then(|m| store.resource::<StartingPose>(m.starting_pose()));
            if let Some(pose) = pose {
                self.tracked.insert(id);
                self.start_mount_entry(store, id, pose.pose(), targets);
            }
        }
        for &id in changes.created.iter().chain(changes.touched.iter()) {
            if store.has::<Motion>(id) {
                if self.tracked.insert(id) {
                    self.last_target.entry(id).or_insert_with(|| targets_values(store, &targets(id)));
                }
                self.scroll_anims.sync_commit(store, id, self.preference);
                self.keyframes.sync(store, id, self.preference);
                self.sync_presence(store, id, targets);
            } else if self.tracked.contains(&id) {
                self.untrack(id);
            }
        }
        if !self.keyframes.is_empty()
            && (!changes.resources_defined.is_empty() || !changes.resources_released.is_empty())
        {
            self.keyframes.sync_all(store, self.preference);
        }
        // A cleared, replaced, or in-place edited keyframe list may have ended a keyframe exit
        // (no-op without exits).
        self.report_settled_exits();
        let total_res_changed =
            changes.resources_defined.len() + changes.resources_released.len();
        if self.tracked.is_empty()
            || (changes.created.is_empty()
                && changes.touched.is_empty()
                && total_res_changed == 0)
        {
            if had_overrides || self.has_any_overrides() {
                self.bump_override_epoch();
            }
            return;
        }
        self.bump_override_epoch();
        self.changed.clear();
        self.changed.extend(changes.created.iter().chain(changes.touched.iter()).copied());
        let mut ids = std::mem::take(&mut self.scratch);
        ids.clear();
        if total_res_changed > 0 {
            let res_set = (total_res_changed > 4).then(|| {
                let mut set = HashSet::default();
                set.reserve(total_res_changed);
                set.extend(changes.resources_defined.iter().copied());
                set.extend(changes.resources_released.iter().copied());
                set
            });
            let res_changed = |rid: ResourceId| -> bool {
                if rid.is_none() {
                    return false;
                }
                if let Some(ref set) = res_set {
                    set.contains(&rid)
                } else {
                    changes.resources_defined.contains(&rid)
                        || changes.resources_released.contains(&rid)
                }
            };
            ids.extend(self.tracked.iter().copied().filter(|&id| {
                self.affected(store, id)
                    || Self::affected_by_resource(store, id, &res_changed)
            }));
        } else {
            ids.extend(self.tracked.iter().copied().filter(|&id| self.affected(store, id)));
        }
        for &id in &ids {
            self.sync(store, id, targets);
            self.scroll_anims.sync_commit(store, id, self.preference);
        }
        self.scratch = ids;
    }

    fn sync_nodes(&mut self, store: &NodeStore, dirty: &[NodeId], targets: TargetsOf<'_>) {
        let mut synced = false;
        for &id in dirty {
            if self.tracked.contains(&id) && store.is_live(id) {
                self.sync(store, id, targets);
                synced = true;
            }
        }
        if synced {
            self.bump_override_epoch();
        }
    }

    fn advance(&mut self, dt_s: f32) -> bool {
        if !(dt_s.is_finite() && dt_s > 0.0) {
            return false;
        }
        let changed = self.step_all_collecting(dt_s, None, None);
        if changed {
            self.bump_override_epoch();
        }
        changed
    }

    fn advance_collecting(
        &mut self,
        dt_s: f32,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) -> bool {
        if !(dt_s.is_finite() && dt_s > 0.0) {
            return false;
        }
        let changed = self.step_all_collecting(dt_s, Some(composite_dirty), Some(paint_dirty));
        if changed {
            self.bump_override_epoch();
        }
        changed
    }

    fn needs_next_frame(&self) -> bool {
        !self.active.is_empty()
            || self.rect_glides.has_active()
            || self.keyframes.is_running()
            || self.projection.needs_next_frame()
    }

    fn set_reduce_animations(&mut self, reduced: bool) -> bool {
        let pref = MotionPreference::from_reduced_motion(reduced);
        if self.preference == pref {
            return false;
        }
        self.preference = pref;
        let mut changed = self.scroll_anims.set_preference(None, pref, None, None);
        changed |= self.keyframes.set_preference(pref, None, None);
        changed |= self.projection.set_preference(pref);
        if pref.is_reduced() {
            changed |= self.step_all_collecting(0.0, None, None);
        }
        self.report_settled_exits();
        if changed {
            self.bump_override_epoch();
        }
        changed
    }

    fn set_reduce_animations_collecting(
        &mut self,
        store: &NodeStore,
        reduced: bool,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) -> bool {
        let pref = MotionPreference::from_reduced_motion(reduced);
        if self.preference == pref {
            return false;
        }
        self.preference = pref;
        let mut changed = self.scroll_anims.set_preference(
            Some(store),
            pref,
            Some(composite_dirty),
            Some(paint_dirty),
        );
        changed |= self.keyframes.set_preference(pref, Some(composite_dirty), Some(paint_dirty));
        changed |= self.projection.set_preference(pref);
        if pref.is_reduced() {
            changed |= self.step_all_collecting(0.0, Some(composite_dirty), Some(paint_dirty));
        }
        self.report_settled_exits();
        if changed {
            self.bump_override_epoch();
        }
        changed
    }

    fn watches_changes(&self, changes: &ChangeSet) -> bool {
        changes.table(Motion::slot()).is_some()
            || self.keyframes.has_pending()
            || ((!self.scroll_anims.is_empty() || !self.keyframes.is_empty())
                && (!changes.resources_defined.is_empty()
                    || !changes.resources_released.is_empty()))
    }

    fn apply_visual(&self, node: NodeId, style: &mut VisualSnapshot) {
        let authored = channel_values(style, Transform2D::IDENTITY, CornerValue::default());
        let held = self.exits.pose(node).map(|p| p.split(authored).1);
        let base = held.unwrap_or(authored);
        let transitioned = self.active.get(&node).map(|c| c.overlay_visual(base)).or(held);
        let visual = ChannelMask::ALL.without(ChannelMask::of(Channel::Transform));
        if let Some(v) = self.keyframes.apply(node, transitioned.unwrap_or(base), visual).or(transitioned) {
            style.background = v.background;
            style.border_color = v.border_color;
            style.border_radius = v.border_radius;
            style.opacity = v.opacity;
            style.text_color = v.text_color;
        }
        if !self.scroll_anims.is_empty() {
            self.scroll_anims.apply_visual(node, style);
        }
        self.projection.apply_visual(node, style);
    }

    fn overrides_text_color(&self, node: NodeId) -> bool {
        self.active.get(&node).is_some_and(|c| c.text_color.is_some())
            || self.keyframes.visible(node).contains(Channel::TextColor)
            || self.exits.pose(node).is_some_and(|p| p.text_color.is_some())
    }

    fn resolve_transform(&self, node: NodeId, target: Option<Transform2D>) -> Option<Transform2D> {
        let base = self
            .active
            .get(&node)
            .and_then(|c| c.transform)
            .map(|a| a.current())
            .or(self.exits.pose(node).and_then(|p| p.transform))
            .or(target);
        let base = if self.keyframes.visible(node).contains(Channel::Transform) {
            let under = ChannelValues { transform: base.unwrap_or(Transform2D::IDENTITY), ..ChannelValues::default() };
            self.keyframes
                .apply(node, under, ChannelMask::of(Channel::Transform))
                .map_or(base, |v| Some(v.transform))
        } else {
            base
        };
        let base = if self.scroll_anims.is_empty() { base } else { self.scroll_anims.resolve_transform(node, base) };
        self.projection.resolve_transform(node, base)
    }

    fn after_layout(
        &mut self,
        store: &NodeStore,
        layout_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
        scroll_of: &dyn Fn(NodeId) -> Option<(NvScrollContainer, (f32, f32))>,
        scroll_only: bool,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) {
        let c0 = composite_dirty.len();
        let p0 = paint_dirty.len();
        let had = self.has_any_overrides();
        self.rect_glides
            .sync_layout(store, &self.tracked, layout_of, scroll_only, self.preference);
        self.keyframes.sync_layout(layout_of, composite_dirty);
        self.keyframes.flush_dirty(composite_dirty, paint_dirty);
        self.projection.after_layout(store, layout_of, scroll_of, scroll_only, composite_dirty, paint_dirty);
        if !scroll_only {
            self.scroll_anims.sync_layout(
                store,
                &self.tracked,
                layout_of,
                scroll_of,
                self.preference,
                composite_dirty,
                paint_dirty,
            );
        }
        if had || self.has_any_overrides() || composite_dirty.len() != c0 || paint_dirty.len() != p0 {
            self.bump_override_epoch();
        }
    }

    fn on_scroll(
        &mut self,
        store: &NodeStore,
        scroll_id: NodeId,
        scroll_x: f32,
        scroll_y: f32,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) {
        let c0 = composite_dirty.len();
        let p0 = paint_dirty.len();
        self.scroll_anims.on_scroll(
            store,
            scroll_id,
            (scroll_x, scroll_y),
            self.preference,
            composite_dirty,
            paint_dirty,
        );
        self.projection.on_scroll(scroll_id, scroll_x, scroll_y, composite_dirty, paint_dirty);
        if composite_dirty.len() != c0 || paint_dirty.len() != p0 {
            self.bump_override_epoch();
        }
    }

    fn has_rect_overrides(&self) -> bool {
        self.rect_glides.has_active()
    }

    fn resolve_rect(&self, node: NodeId, base: Option<LayoutRect>) -> Option<LayoutRect> {
        self.rect_glides.resolve_rect(node, base)
    }

    fn take_rect_dirty(&mut self, out: &mut Vec<NodeId>) {
        self.rect_glides.take_dirty(out);
    }

    fn has_top_layer_promotions(&self) -> bool {
        self.projection.has_promotions()
    }

    fn take_needs_full_sync(&mut self) -> bool {
        self.projection.take_needs_full_sync()
    }

    fn is_top_layer_promoted(&self, node: NodeId) -> bool {
        self.projection.is_promoted(node)
    }

    fn resolve_border_shape(&self, node: NodeId) -> Option<RectShape> {
        self.active.get(&node).and_then(|c| c.corners).map(|a| a.current())
    }

    fn resolve_filter(&self, node: NodeId, backdrop: bool) -> Option<FilterList> {
        let c = self.active.get(&node)?;
        if backdrop { c.backdrop_filter } else { c.filter }.map(|a| a.current())
    }

    fn resolve_clip_rect(&self, node: NodeId) -> Option<(LayoutRect, f32)> {
        self.projection.clip(node)
    }

    fn overrides_epoch(&self) -> Option<u64> {
        Some(self.override_epoch)
    }

    fn reset(&mut self) {
        let handle = self.projection.handle();
        let next_epoch = self.override_epoch.wrapping_add(1);
        *self = Self::default();
        self.projection = Projection::with_handle(handle);
        self.override_epoch = next_epoch;
    }

    #[cfg(feature = "devtools")]
    fn collect_active_animations(
        &self,
        out: &mut Vec<nativeview_engine::devtools::ActiveAnimationInfo>,
    ) {
        for (&node_id, channels) in &self.active {
            crate::devtools::collect_node_channels_animations(node_id, channels, out);
        }
    }
}

impl MotionDriver {
    /// Steps every running animation by `dt_s` (zero steady-state allocations), pushing each moved
    /// node once into `paint_dirty` and/or `composite_dirty`; returns whether any painted value
    /// changed.
    fn step_all_collecting(
        &mut self,
        dt_s: f32,
        mut composite_dirty: Option<&mut Vec<NodeId>>,
        mut paint_dirty: Option<&mut Vec<NodeId>>,
    ) -> bool {
        let pref = self.preference;
        let mut changed = false;
        self.active.retain(|&id, channels| {
            let step = channels.step(dt_s, pref);
            changed |= step.moved();
            if step.paint_moved
                && let Some(out) = paint_dirty.as_deref_mut()
            {
                out.push(id);
            }
            if step.composite_moved
                && let Some(out) = composite_dirty.as_deref_mut()
            {
                out.push(id);
            }
            channels.has_active()
        });
        changed |= self.rect_glides.step(dt_s, pref);
        changed |= self.keyframes.step(dt_s, composite_dirty.as_deref_mut(), paint_dirty.as_deref_mut());
        self.report_settled_exits();
        changed |= self.projection.advance(dt_s, composite_dirty, paint_dirty);
        changed
    }
}
