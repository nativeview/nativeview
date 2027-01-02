//! Zero-allocation direct-access methods on [`DeclarativeMotionTickHook`] used by the
//! `CompositorFrameHook` adapter ([`crate::MotionDriver`]), keeping ONE motion state machine
//! across `FrameTickHook`, `AppTickHook`, and `CompositorFrameHook`.

use core::fmt;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use nativeview_abi::{NodeId, NvLayoutRect, NV_BOX_KIND_BOX, NV_BOX_KIND_NONE};
use nativeview_engine::snapshots::VisualSnapshot;
use nativeview_engine::LayoutRect;
use nativeview_store::NvTable;
use nativeview_tables::filter::FilterList;
use nativeview_tables::shape::RectShape;
use nativeview_tables::transform::Transform2D;

use crate::engine::{Channel, ChannelMask, ChannelValues, RectChannels};
use crate::projection::ProjectionEngine;
use crate::spring::MotionPreference;

use super::state::{read_channels, NodeMotionState, SharedMotionControl};
use super::DeclarativeMotionTickHook;

/// Pushes `id` into `paint_dirty` / `composite_dirty` according to `channels`.
#[inline]
pub(crate) fn push_channel_dirty(
    id: NodeId,
    channels: ChannelMask,
    composite_dirty: &mut Option<&mut Vec<NodeId>>,
    paint_dirty: &mut Option<&mut Vec<NodeId>>,
) {
    if !channels.without(ChannelMask::COMPOSITE).is_empty()
        && let Some(out) = paint_dirty.as_deref_mut()
    {
        out.push(id);
    }
    if !channels.and(ChannelMask::COMPOSITE).is_empty()
        && let Some(out) = composite_dirty.as_deref_mut()
    {
        out.push(id);
    }
}

impl DeclarativeMotionTickHook {
    /// Creates an instance for direct in-process `CompositorFrameHook` reads (no `settled_*` queue).
    pub(crate) fn new_direct() -> Self {
        let mut s = Self::new();
        s.record_settled = false;
        s
    }

    /// Creates a direct compositor instance whose `time_scale` follows `values`.
    pub(crate) fn new_direct_with_values(values: crate::value::MotionValues) -> Self {
        let mut s = Self::with_motion_values(values);
        s.record_settled = false;
        s
    }

    /// Deep-clones all motion state with an independent `SharedMotionControl`.
    pub(crate) fn clone_direct(&self) -> Self {
        let shared = Arc::new(SharedMotionControl::new(
            self.shared.preference(),
            self.shared.linked_values,
        ));
        if self.shared.linked_values.is_none() {
            shared.set_time_scale(self.shared.time_scale());
        }
        Self {
            shared,
            slots: self.slots.clone(),
            tracked_slots: self.tracked_slots.clone(),
            active_slots: self.active_slots.clone(),
            anchored_slots: self.anchored_slots.clone(),
            exit_hold_slots: self.exit_hold_slots.clone(),
            scroll_driven_slots: self.scroll_driven_slots.clone(),
            scroll_names: self.scroll_names.clone(),
            keyframe_slots: self.keyframe_slots.clone(),
            animation_words: self.animation_words.clone(),
            cached_rects: self.cached_rects.clone(),
            cached_box_kinds: self.cached_box_kinds.clone(),
            cached_parents: self.cached_parents.clone(),
            cached_scroll_containers: self.cached_scroll_containers.clone(),
            cached_scroll_offsets: self.cached_scroll_offsets.clone(),
            layout_epoch: self.layout_epoch,
            scroll_eval_layout_epoch: self.scroll_eval_layout_epoch,
            scroll_specs_dirty: self.scroll_specs_dirty,
            last_applied_reduced: self.last_applied_reduced,
            last_applied_time_scale: self.last_applied_time_scale,
            compositor_anim_caps: self.compositor_anim_caps,
            current_now_ms: self.current_now_ms,
            last_step_now_ms: self.last_step_now_ms,
            keyframe_scratch: self.keyframe_scratch.clone(),
            settled_visual: self.settled_visual.clone(),
            settled_transform: self.settled_transform.clone(),
            settled_typography: self.settled_typography.clone(),
            settled_rect: self.settled_rect.clone(),
            record_settled: self.record_settled,
            resource_scratch: self.resource_scratch.clone(),
            command_scratch: self.command_scratch.clone(),
            store_commands: self.store_commands.clone(),
            publish_dirty: self.publish_dirty,
            projection: self.projection.clone(),
            pending_projection: self.pending_projection.clone(),
            tree: self.tree.clone(),
            proj_emitted: self.proj_emitted.clone(),
        }
    }

    pub(crate) fn fmt_direct(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeclarativeMotionTickHook")
            .field("preference", &self.shared.preference())
            .field("tracked", &self.tracked_slots.len())
            .field("active", &self.active_slots.len())
            .field("projection_poses", &self.projection.has_poses())
            .finish()
    }

    #[inline] pub(crate) fn preference(&self) -> MotionPreference { self.shared.preference() }
    #[inline] pub(crate) fn has_tracked(&self) -> bool { !self.tracked_slots.is_empty() }
    #[inline] pub(crate) fn has_keyframes(&self) -> bool { !self.keyframe_slots.is_empty() }
    #[inline] pub(crate) fn has_scroll_anims(&self) -> bool { !self.scroll_driven_slots.is_empty() }
    #[inline] pub(crate) fn has_active_motion(&self) -> bool { !self.active_slots.is_empty() || self.projection.needs_tick() }
    #[inline] pub(crate) fn projection_ref(&self) -> &ProjectionEngine { &self.projection }
    #[inline] pub(crate) fn projection_mut(&mut self) -> &mut ProjectionEngine { &mut self.projection }

    #[inline]
    pub(crate) fn set_preference_direct(&mut self, reduced: bool) {
        self.shared.reduced_motion.store(reduced, Ordering::Release);
        self.last_applied_reduced = reduced;
    }

    #[inline]
    fn slot_of(&self, id: NodeId) -> Option<&NodeMotionState> {
        self.slots.get(id.index()).and_then(Option::as_ref).filter(|s| s.id == id)
    }

    #[inline]
    pub(crate) fn slot_index_of(&self, id: NodeId) -> Option<usize> {
        let idx = id.index();
        self.slots.get(idx).and_then(Option::as_ref).is_some_and(|s| s.id == id).then_some(idx)
    }

    #[inline]
    pub(crate) fn has_any_direct_overrides(&self) -> bool {
        !self.active_slots.is_empty()
            || !self.exit_hold_slots.is_empty()
            || !self.scroll_driven_slots.is_empty()
            || !self.keyframe_slots.is_empty()
            || self.projection.has_promotions()
            || self.projection.has_poses()
    }

    #[inline]
    pub(crate) fn has_active_rect_glides(&self) -> bool {
        self.anchored_slots
            .iter()
            .any(|&idx| self.slots.get(idx).and_then(Option::as_ref).is_some_and(|s| s.rect.is_active()))
    }

    #[inline]
    pub(crate) fn current_rect_override(&self, id: NodeId) -> Option<LayoutRect> {
        let slot = self.slot_of(id)?;
        let r = slot.rect.is_active().then(|| slot.current_rect()).flatten()?;
        Some(LayoutRect { x: r.x, y: r.y, width: r.width, height: r.height })
    }

    #[inline]
    pub(crate) fn active_rect_delta(&self, id: NodeId) -> Option<(f32, f32)> {
        let slot = self.slot_of(id)?;
        let (cur, target) = slot.rect.is_active().then(|| slot.current_rect().zip(slot.target_rect)).flatten()?;
        Some((cur.x - target.x, cur.y - target.y))
    }

    pub(crate) fn for_each_active_rect_glider(&self, mut f: impl FnMut(NodeId)) {
        for &idx in &self.anchored_slots {
            if let Some(slot) = self.slots.get(idx).and_then(Option::as_ref)
                && slot.rect.is_active()
            {
                f(slot.id);
            }
        }
    }

    pub(crate) fn clear_all_just_started(&mut self) {
        for &idx in &self.active_slots {
            if let Some(slot) = self.slots.get_mut(idx).and_then(Option::as_mut) {
                slot.clear_just_started();
            }
        }
    }

    pub(crate) fn snap_all_rects_direct(&mut self) {
        for i in 0..self.anchored_slots.len() {
            let idx = self.anchored_slots[i];
            let clear = self.slots.get_mut(idx).and_then(Option::as_mut).is_some_and(|s| {
                if !s.rect.is_active() {
                    return false;
                }
                s.rect = RectChannels::default();
                !s.has_active()
            });
            if clear {
                self.clear_active_slot(idx);
            }
        }
    }

    pub(crate) fn untrack_direct(&mut self, id: NodeId) -> (bool, bool) {
        let Some(idx) = self.slot_index_of(id) else {
            return (false, false);
        };
        let scroll_dirty = self.slots[idx].as_ref().map_or((false, false), |s| {
            (
                s.scroll_active.opacity.is_some() || s.scroll_active.has_transform(),
                s.scroll_active.border_radius.is_some(),
            )
        });
        self.untrack_slot(idx, false);
        scroll_dirty
    }

    pub(crate) fn for_each_tracked_id(&self, mut f: impl FnMut(NodeId)) {
        for &idx in &self.tracked_slots {
            if let Some(slot) = self.slots.get(idx).and_then(Option::as_ref) {
                f(slot.id);
            }
        }
    }

    pub(crate) fn sync_layout_rects_direct(
        &mut self,
        layout_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
        scroll_only: bool,
    ) {
        let _ = self.sync_layout_rects_with(
            |_, id| layout_of(id).map(|r| NvLayoutRect { x: r.x, y: r.y, width: r.width, height: r.height }),
            scroll_only,
        );
        self.clear_all_just_started();
    }

    pub(super) fn set_cached_rect(&mut self, idx: usize, rect: Option<LayoutRect>) {
        if self.cached_rects.len() <= idx {
            self.cached_rects.resize(idx + 1, NvLayoutRect { x: 0.0, y: 0.0, width: 0.0, height: 0.0 });
        }
        if self.cached_box_kinds.len() <= idx {
            self.cached_box_kinds.resize(idx + 1, NV_BOX_KIND_NONE);
        }
        match rect {
            Some(r) => {
                self.cached_rects[idx] = NvLayoutRect { x: r.x, y: r.y, width: r.width, height: r.height };
                self.cached_box_kinds[idx] = NV_BOX_KIND_BOX;
            }
            None => self.cached_box_kinds[idx] = NV_BOX_KIND_NONE,
        }
    }

    pub(crate) fn sync_keyframes_layout_direct(
        &mut self,
        layout_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
        composite_dirty: &mut Vec<NodeId>,
    ) {
        for i in 0..self.keyframe_slots.len() {
            let idx = self.keyframe_slots[i];
            let Some(id) = self
                .slots
                .get(idx)
                .and_then(Option::as_ref)
                .filter(|s| s.keyframes.uses_box_size())
                .map(|s| s.id)
            else {
                continue;
            };
            let prev = self.box_size(idx);
            self.set_cached_rect(idx, layout_of(id));
            if self.box_size(idx) != prev {
                composite_dirty.push(id);
            }
        }
    }

    pub(crate) fn set_preference_scroll_and_keyframes_direct(
        &mut self,
        pref: MotionPreference,
        mut composite_dirty: Option<&mut Vec<NodeId>>,
        mut paint_dirty: Option<&mut Vec<NodeId>>,
    ) -> bool {
        let c0 = composite_dirty.as_deref().map_or(0, Vec::len);
        let p0 = paint_dirty.as_deref().map_or(0, Vec::len);
        let mut changed = self.sync_scroll_reduced_motion_with(pref.is_reduced(), |id, comp, paint| {
            if comp && let Some(out) = composite_dirty.as_deref_mut() && !out[..c0].contains(&id) {
                out.push(id);
            }
            if paint && let Some(out) = paint_dirty.as_deref_mut() && !out[..p0].contains(&id) {
                out.push(id);
            }
        });
        changed |= self.sync_keyframe_preference_with(pref, |id, mask| {
            push_channel_dirty(id, mask, &mut composite_dirty, &mut paint_dirty);
        });
        changed
    }

    pub(crate) fn step_slots_direct(
        &mut self,
        dt_s: f32,
        mut composite_dirty: Option<&mut Vec<NodeId>>,
        mut paint_dirty: Option<&mut Vec<NodeId>>,
        mut on_rect: impl FnMut(NodeId, bool, bool),
    ) -> bool {
        let mut changed = false;
        let _ = self.step_active_slots_with(dt_s, 0, |_| true, |id, _, r| {
            changed |= r.moved;
            if r.paint_moved && let Some(out) = paint_dirty.as_deref_mut() { out.push(id); }
            if r.composite_moved && let Some(out) = composite_dirty.as_deref_mut() { out.push(id); }
            if r.rect_moved || r.rect_settled { on_rect(id, r.rect_moved, r.rect_settled); }
        });
        changed
    }

    #[inline]
    pub(crate) fn apply_visual_direct(&self, node: NodeId, style: &mut VisualSnapshot) {
        if let Some(slot) = self.slot_of(node) {
            let authored = ChannelValues {
                background: style.background,
                border_color: style.border_color,
                border_radius: style.border_radius,
                opacity: style.opacity,
                text_color: style.text_color,
                ..ChannelValues::default()
            };
            let held = slot
                .exit_hold
                .map(|h| read_channels(&h, authored))
                .or_else(|| slot.pending_exit_hold.map(|p| p.split(authored).1));
            let base = held.unwrap_or(authored);
            let transitioned = slot.channels.has_active().then(|| slot.channels.overlay_visual(base)).or(held);
            let visual = ChannelMask::ALL.without(ChannelMask::of(Channel::Transform));
            let kf = (!slot.keyframes.is_empty()).then(|| {
                let (v, m) = slot.keyframes.apply(transitioned.unwrap_or(base), self.box_size(node.index()), visual);
                (!m.is_empty()).then_some(v)
            }).flatten();
            if let Some(v) = kf.or(transitioned) {
                style.background = v.background;
                style.border_color = v.border_color;
                style.border_radius = v.border_radius;
                style.opacity = v.opacity;
                style.text_color = v.text_color;
            }
            if slot.has_scroll_anim {
                if let Some(op) = slot.scroll_active.opacity { style.opacity = op; }
                if let Some(br) = slot.scroll_active.border_radius { style.border_radius = br; }
            }
        }
        if let Some(p) = self.projection.pose(node) {
            if let Some(r) = p.radius { style.border_radius = r; }
            style.opacity = p.opacity_of(style.opacity);
        }
    }

    #[inline]
    pub(crate) fn overrides_text_color_direct(&self, node: NodeId) -> bool {
        let Some(slot) = self.slot_of(node) else { return false };
        slot.channels.text_color.is_some()
            || slot.keyframes.visible().contains(Channel::TextColor)
            || slot.exit_hold.is_some_and(|h| h.has_text_color())
            || slot.pending_exit_hold.is_some_and(|p| p.text_color.is_some())
    }

    #[inline]
    pub(crate) fn resolve_transform_direct(&self, node: NodeId, target: Option<Transform2D>) -> Option<Transform2D> {
        let base = if let Some(slot) = self.slot_of(node) {
            let base = slot
                .channels
                .transform
                .map(|a| a.current())
                .or_else(|| slot.exit_hold.and_then(|h| h.has_transform().then_some(h.transform)))
                .or_else(|| slot.pending_exit_hold.and_then(|p| p.transform))
                .or(target);
            let base = if slot.keyframes.visible().contains(Channel::Transform) {
                let under = ChannelValues { transform: base.unwrap_or(Transform2D::IDENTITY), ..ChannelValues::default() };
                let (v, m) = slot.keyframes.apply(under, self.box_size(node.index()), ChannelMask::of(Channel::Transform));
                if m.is_empty() { base } else { Some(v.transform) }
            } else {
                base
            };
            if slot.scroll_active.has_transform() {
                let under = base.unwrap_or(Transform2D {
                    origin_x: slot.scroll_origin.0,
                    origin_y: slot.scroll_origin.1,
                    ..Transform2D::IDENTITY
                });
                Some(slot.scroll_active.apply_to_transform(under))
            } else {
                base
            }
        } else {
            target
        };
        self.projection.pose(node).map_or(base, |p| p.transform(base))
    }

    #[inline]
    pub(crate) fn resolve_border_shape_direct(&self, node: NodeId) -> Option<RectShape> {
        self.slot_of(node).and_then(|s| s.channels.corners).map(|a| a.current())
    }

    #[inline]
    pub(crate) fn resolve_filter_direct(&self, node: NodeId, backdrop: bool) -> Option<FilterList> {
        let slot = self.slot_of(node)?;
        if backdrop {
            return slot
                .channels
                .backdrop_filter
                .map(|a| a.current())
                .or_else(|| slot.exit_hold.and_then(|h| h.backdrop_filter));
        }
        slot.channels
            .filter
            .map(|a| a.current())
            .or_else(|| slot.exit_hold.and_then(|h| h.filter))
            .or_else(|| {
                slot.pending_exit_hold
                    .filter(|p| p.blur.is_some())
                    .map(|p| p.split(ChannelValues::default()).1.filter)
            })
    }
}

/// Registers the `Motion` table slot so wire replicas map it to the static slot.
#[inline]
pub(crate) fn register_motion_table_slot() {
    let _ = crate::table::Motion::slot();
}
