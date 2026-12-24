//! Declarative `nv.motion` animation driver ([`DeclarativeMotionTickHook`]) for native hosts via
//! `SurfaceRuntime` publish-time overrides.
//!
//! Reads declarative [`Motion`] (`nv.motion`) transitions directly from `NodeStore`, interpolates
//! `Visual` (`background`, `border_color`, `border_radius`, `opacity`), `Typography::color`,
//! `Transform` (`Transform2D`), and post-layout anchored geometry `(x, y, width, height)`
//! (`OVERRIDE_RECT`) across 60/120 Hz frames without mutating `NodeStore`, preserves
//! live spring velocity on mid-flight interruption/retargeting, honors `prefers-reduced-motion`,
//! sleeps at `TickDemand::Idle` once settled, and performs zero heap allocations in steady state.

mod c_abi_bridge;
mod commands;
mod compositor;
#[cfg(feature = "compositor")]
pub(crate) mod direct;
mod keyframes;
mod layout;
mod presence;
mod projection;
mod publish;
mod record;
mod scroll;
mod source;
mod state;

use std::sync::atomic::Ordering;
use std::sync::Arc;

use nativeview_abi::{
    NodeId, NvAnimKeyframe, NvLayoutRect, NvScrollContainer, NvScrollOffset, NV_COMP_ANIM_CAP_ALL,
};
use nativeview_engine::{FrameTickHook, ScenePublishOverrides, SlotWaker, TickDemand};
use nativeview_store::{ChangeSet, NodeStore, NvTable, Transaction};
use nativeview_tables::tables::{Responsive, Transform, Typography};

use crate::engine::{ChannelMask, SettledGroups};
use crate::projection::{ProjectionCommand, ProjectionEngine};
use crate::spring::MotionPreference;
use crate::table::Motion;
use layout::read_rect_specs;
pub(crate) use source::MotionSource;
use state::{hold_groups, MotionCommand, NodeMotionState, SharedMotionControl};

pub use state::DeclarativeMotionHandle;

/// Zero-allocation declarative `nv.motion` [`FrameTickHook`] driving smooth 60/120 Hz visual,
/// transform, text-color, and post-layout anchored geometry transitions through `SurfaceRuntime`
/// publish-time `NvSceneView` overrides.
pub struct DeclarativeMotionTickHook {
    shared: Arc<SharedMotionControl>,
    slots: Vec<Option<NodeMotionState>>,
    tracked_slots: Vec<usize>,
    active_slots: Vec<usize>,
    anchored_slots: Vec<usize>,
    exit_hold_slots: Vec<usize>,
    scroll_driven_slots: Vec<usize>,
    keyframe_slots: Vec<usize>,
    animation_words: Vec<u32>,
    cached_rects: Vec<NvLayoutRect>,
    cached_box_kinds: Vec<u8>,
    cached_parents: Vec<NodeId>,
    cached_scroll_containers: Vec<NvScrollContainer>,
    cached_scroll_offsets: Vec<NvScrollOffset>,
    layout_epoch: u64,
    scroll_eval_layout_epoch: u64,
    scroll_specs_dirty: bool,
    last_applied_reduced: bool,
    compositor_anim_caps: u32,
    current_now_ms: Option<u64>,
    last_step_now_ms: Option<u64>,
    keyframe_scratch: Vec<NvAnimKeyframe>,
    settled_visual: Vec<NodeId>,
    settled_transform: Vec<NodeId>,
    settled_typography: Vec<NodeId>,
    settled_rect: Vec<NodeId>,
    /// Whether `emit_settled` records into `settled_*` (disabled for direct `CompositorFrameHook`).
    record_settled: bool,
    /// Payload encoding scratch for C-ABI resource overrides.
    resource_scratch: Vec<u32>,
    command_scratch: Vec<MotionCommand>,
    /// `Enter` / `Exit` commands a storeless (C-ABI) tick deferred to the next commit.
    store_commands: Vec<MotionCommand>,
    publish_dirty: bool,
    projection: ProjectionEngine,
    /// Scrub / release commands waiting for the layout that creates their flight.
    pending_projection: Vec<ProjectionCommand>,
    tree: projection::TreeCache,
    proj_emitted: Vec<NodeId>,
}

impl Default for DeclarativeMotionTickHook {
    fn default() -> Self {
        Self::new()
    }
}

impl DeclarativeMotionTickHook {
    /// Creates a declarative motion driver with [`MotionPreference::Full`].
    pub fn new() -> Self {
        Self::with_preference(MotionPreference::Full)
    }

    /// Creates a declarative motion driver initialized with `preference`.
    pub fn with_preference(preference: MotionPreference) -> Self {
        let _ = Motion::slot();
        #[cfg(feature = "style")]
        crate::register_motion_style_hook();
        Self {
            shared: Arc::new(SharedMotionControl::new(preference)),
            slots: Vec::new(),
            tracked_slots: Vec::new(),
            active_slots: Vec::new(),
            anchored_slots: Vec::new(),
            exit_hold_slots: Vec::new(),
            scroll_driven_slots: Vec::new(),
            keyframe_slots: Vec::new(),
            animation_words: Vec::new(),
            cached_rects: Vec::new(),
            cached_box_kinds: Vec::new(),
            cached_parents: Vec::new(),
            cached_scroll_containers: Vec::new(),
            cached_scroll_offsets: Vec::new(),
            layout_epoch: 0,
            scroll_eval_layout_epoch: 0,
            scroll_specs_dirty: false,
            last_applied_reduced: preference.is_reduced(),
            compositor_anim_caps: 0,
            current_now_ms: None,
            last_step_now_ms: None,
            keyframe_scratch: Vec::new(),
            settled_visual: Vec::new(),
            settled_transform: Vec::new(),
            settled_typography: Vec::new(),
            settled_rect: Vec::new(),
            record_settled: true,
            resource_scratch: Vec::new(),
            command_scratch: Vec::new(),
            store_commands: Vec::new(),
            publish_dirty: false,
            projection: ProjectionEngine::with_preference(preference),
            pending_projection: Vec::new(),
            tree: projection::TreeCache::default(),
            proj_emitted: Vec::new(),
        }
    }

    /// Returns a cloneable thread-safe [`DeclarativeMotionHandle`].
    #[inline]
    pub fn handle(&self) -> DeclarativeMotionHandle {
        DeclarativeMotionHandle {
            shared: Arc::clone(&self.shared),
        }
    }

    /// Returns the number of currently animating nodes (`0` when completely idle).
    #[inline]
    pub fn active_node_count(&self) -> usize {
        self.active_slots.len()
    }

    #[inline]
    fn ensure_slot_len(&mut self, idx: usize) {
        if self.slots.len() <= idx {
            self.slots.resize_with(idx + 1, || None);
        }
    }

    pub(super) fn mark_active_slot(&mut self, idx: usize) {
        if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut)
            && !state.in_active_list
        {
            state.in_active_list = true;
            self.active_slots.push(idx);
        }
    }

    pub(super) fn mark_exit_hold_slot(&mut self, idx: usize) {
        if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut)
            && !state.in_exit_hold_list
        {
            state.in_exit_hold_list = true;
            self.exit_hold_slots.push(idx);
        }
    }

    pub(super) fn clear_active_slot(&mut self, idx: usize) {
        if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut)
            && state.in_active_list
        {
            state.in_active_list = false;
            if let Some(pos) = self.active_slots.iter().position(|&s| s == idx) {
                self.active_slots.swap_remove(pos);
            }
        }
    }

    pub(super) fn take_exit_hold(&mut self, idx: usize) -> Option<record::MotionOverride> {
        let state = self.slots.get_mut(idx).and_then(Option::as_mut)?;
        state.pending_exit_hold = None;
        let hold = state.exit_hold.take()?;
        if state.in_exit_hold_list {
            state.in_exit_hold_list = false;
            if let Some(pos) = self.exit_hold_slots.iter().position(|&s| s == idx) {
                self.exit_hold_slots.swap_remove(pos);
            }
        }
        Some(hold)
    }

    pub(super) fn emit_settled(&mut self, id: NodeId, groups: SettledGroups, rect: bool) {
        if !self.record_settled {
            return;
        }
        if groups.visual { self.settled_visual.push(id); self.publish_dirty = true; }
        if groups.text { self.settled_typography.push(id); self.publish_dirty = true; }
        if groups.transform { self.settled_transform.push(id); self.publish_dirty = true; }
        if rect { self.settled_rect.push(id); self.publish_dirty = true; }
    }

    fn untrack_slot(&mut self, idx: usize, emit_settled: bool) {
        let Some(state) = self.slots.get_mut(idx).and_then(Option::take) else {
            return;
        };
        if emit_settled {
            let mut groups = state.published_groups();
            groups.visual |= state.scroll_active.has_visual();
            groups.transform |= state.scroll_active.has_transform();
            self.emit_settled(state.id, groups, state.rect.is_active());
        }
        if state.in_active_list
            && let Some(pos) = self.active_slots.iter().position(|&s| s == idx)
        {
            self.active_slots.swap_remove(pos);
        }
        if state.in_anchored_list
            && let Some(pos) = self.anchored_slots.iter().position(|&s| s == idx)
        {
            self.anchored_slots.swap_remove(pos);
        }
        if state.in_exit_hold_list
            && let Some(pos) = self.exit_hold_slots.iter().position(|&s| s == idx)
        {
            self.exit_hold_slots.swap_remove(pos);
        }
        if state.in_scroll_driven_list
            && let Some(pos) = self.scroll_driven_slots.iter().position(|&s| s == idx)
        {
            self.scroll_driven_slots.swap_remove(pos);
        }
        if state.in_keyframe_list
            && let Some(pos) = self.keyframe_slots.iter().position(|&s| s == idx)
        {
            self.keyframe_slots.swap_remove(pos);
        }
        if let Some(pos) = self.tracked_slots.iter().position(|&s| s == idx) {
            self.tracked_slots.swap_remove(pos);
        }
        if let Some(kind) = self.cached_box_kinds.get_mut(idx) {
            *kind = nativeview_abi::NV_BOX_KIND_NONE;
        }
    }

    pub(crate) fn retain_live<S: MotionSource>(&mut self, src: &S) {
        let mut i = 0usize;
        while i < self.tracked_slots.len() {
            let idx = self.tracked_slots[i];
            let live = self.slots[idx]
                .as_ref()
                .is_some_and(|s| src.is_live(s.id));
            if !live {
                self.untrack_slot(idx, false);
            } else {
                i += 1;
            }
        }
    }

    pub(crate) fn ensure_tracked<S: MotionSource>(&mut self, src: &S, id: NodeId) -> Option<usize> {
        if !src.is_live(id) || !src.has_motion(id) {
            return None;
        }
        let idx = id.index();
        self.ensure_slot_len(idx);
        if let Some(existing) = self.slots[idx].as_ref() {
            if existing.id == id {
                return Some(idx);
            }
            self.untrack_slot(idx, false);
        }
        let is_anchored = src.is_anchored(id);
        let rect_specs = if is_anchored { read_rect_specs(src, id) } else { [None; 4] };
        let has_scroll_anim = src.has_scroll_animations(id);
        self.slots[idx] = Some(NodeMotionState::new(
            id,
            src.read_targets(id),
            is_anchored,
            rect_specs,
            has_scroll_anim,
        ));
        self.tracked_slots.push(idx);
        if is_anchored {
            self.mark_anchored_slot(idx);
        }
        if has_scroll_anim {
            self.mark_scroll_driven_slot(idx);
            if let Some(state) = self.slots[idx].as_mut() {
                src.read_scroll_animations_into(id, &mut state.scroll_spec_words);
                self.scroll_specs_dirty = true;
            }
        }
        self.sync_keyframes(src, idx);
        Some(idx)
    }

    fn sync_node<S: MotionSource>(&mut self, src: &S, idx: usize) {
        let pref = self.shared.preference();
        let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) else {
            return;
        };
        let id = state.id;
        let next = src.read_targets(id);
        // A presence exit keeps its pose channels until it settles or the node re-enters.
        let exit_mask = state.presence_exit_mask;
        let mask = ChannelMask::differing(&state.target, &next).without(exit_mask);
        let cur = state.current_values();
        state.target = next;
        if mask.is_empty() {
            return;
        }

        let mut cancelled = if state.presence_exit.is_some() {
            SettledGroups::default()
        } else {
            hold_groups(self.take_exit_hold(idx))
        };
        let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) else {
            return;
        };
        let out = state.channels.retarget(mask, true, &cur, &next, |p| src.resolve_spec(id, p), pref);
        cancelled.merge(out.cancelled);
        let has_active = state.has_active();
        self.emit_settled(id, cancelled, false);
        if out.started {
            self.publish_dirty = true;
        }
        if has_active {
            self.mark_active_slot(idx);
        } else {
            self.clear_active_slot(idx);
        }
    }

    fn snap_node<S: MotionSource>(&mut self, src: &S, idx: usize) {
        let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) else { return };
        let id = state.id;
        state.target = src.read_targets(id);
        let mut settled = state.channels.active_mask().groups();
        state.channels = crate::engine::NodeChannels::default();
        let rect_settled = state.rect.is_active();
        if rect_settled {
            state.rect = crate::engine::RectChannels::default();
        }
        if !state.has_active() {
            self.clear_active_slot(idx);
        }
        self.finish_snapped_presence_exit(idx, &mut settled);
        if settled.visual || settled.text || settled.transform || rect_settled {
            self.emit_settled(id, settled, rect_settled);
        }
    }

    pub(crate) fn sync_or_snap_node<S: MotionSource>(&mut self, src: &S, idx: usize, suppress: bool) {
        if suppress { self.snap_node(src, idx); } else { self.sync_node(src, idx); }
    }

    fn sync_commit_changes<S: MotionSource>(
        &mut self,
        src: &S,
        delta: CommitChangeSlices<'_>,
    ) -> TickDemand {
        self.catch_up_offloaded_slots(|id| src.is_live(id));
        if !delta.removed.is_empty() {
            self.retain_live(src);
        }
        for &id in delta.motion_detached {
            let idx = id.index();
            if self.slots.get(idx).and_then(Option::as_ref).is_some_and(|s| s.id == id) {
                self.untrack_slot(idx, true);
            }
        }
        for &id in delta.created {
            if let Some(idx) = self.ensure_tracked(src, id) {
                self.start_mount_entry(src, idx);
            }
        }
        let suppress = delta.suppress_transitions;
        for &id in delta.touched {
            if src.has_motion(id) {
                let idx = id.index();
                let tracked =
                    self.slots.get(idx).and_then(Option::as_ref).is_some_and(|s| s.id == id);
                if tracked {
                    self.sync_or_snap_node(src, idx, suppress);
                    self.sync_anchor_metadata(src, idx);
                    self.sync_scroll_metadata(src, idx);
                    self.sync_keyframes(src, idx);
                    self.sync_presence(src, idx);
                } else if let Some(idx) = self.ensure_tracked(src, id) {
                    self.sync_presence(src, idx);
                }
            } else {
                let idx = id.index();
                if self.slots.get(idx).and_then(Option::as_ref).is_some_and(|s| s.id == id) {
                    self.untrack_slot(idx, true);
                }
            }
        }
        for detached in [delta.transform_detached, delta.typography_detached] {
            for &id in detached {
                let idx = id.index();
                if self.slots.get(idx).and_then(Option::as_ref).is_some_and(|s| s.id == id) {
                    self.sync_or_snap_node(src, idx, suppress);
                }
            }
        }
        if delta.tokens_changed || suppress {
            for i in 0..self.tracked_slots.len() {
                let idx = self.tracked_slots[i];
                self.sync_or_snap_node(src, idx, suppress);
            }
            if suppress && self.projection.snap_all() {
                self.projection_dirty();
            }
        }
        for &id in delta.responsive_detached {
            let idx = id.index();
            if self.slots.get(idx).and_then(Option::as_ref).is_some_and(|s| s.id == id) {
                self.sync_anchor_metadata(src, idx);
            }
        }
        self.drain_commands(src);
        self.demand()
    }
}

/// Borrowed commit-change slices shared by in-process `ChangeSet` and C-ABI `NvCommitView`.
struct CommitChangeSlices<'a> {
    created: &'a [NodeId],
    touched: &'a [NodeId],
    removed: &'a [NodeId],
    motion_detached: &'a [NodeId],
    transform_detached: &'a [NodeId],
    typography_detached: &'a [NodeId],
    responsive_detached: &'a [NodeId],
    tokens_changed: bool,
    suppress_transitions: bool,
}

impl Drop for DeclarativeMotionTickHook {
    fn drop(&mut self) {
        // Handles may outlive the hook; their waker must not outlive the hook's runtime slot.
        self.shared.unbind_waker();
    }
}

impl FrameTickHook for DeclarativeMotionTickHook {
    fn bind_waker(&mut self, waker: SlotWaker) {
        self.handle().bind_waker(waker);
    }

    #[inline]
    fn demand(&self) -> TickDemand {
        if self.projection.needs_tick()
            || !self.pending_projection.is_empty()
            || self.shared.has_commands.load(Ordering::Acquire)
            || self.shared.preference().is_reduced() != self.last_applied_reduced
        {
            TickDemand::NextFrame
        } else {
            self.active_slots_demand()
        }
    }

    #[inline]
    fn on_clock(&mut self, now_ms: u64) {
        self.current_now_ms = Some(now_ms);
    }

    fn set_reduced_motion(&mut self, reduced: bool) -> TickDemand {
        self.shared.reduced_motion.store(reduced, Ordering::Release);
        self.last_applied_reduced = reduced;
        self.sync_scroll_reduced_motion(reduced);
        self.sync_keyframe_preference(MotionPreference::from_reduced_motion(reduced));
        self.projection_preference(MotionPreference::from_reduced_motion(reduced));
        self.demand()
    }

    fn set_compositor_anim_caps(&mut self, caps: u32) -> TickDemand {
        let masked = caps & NV_COMP_ANIM_CAP_ALL;
        if self.compositor_anim_caps != masked {
            self.compositor_anim_caps = masked;
            if !self.active_slots.is_empty() || !self.keyframe_slots.is_empty() {
                self.publish_dirty = true;
            }
        }
        self.demand()
    }

    fn on_commit(&mut self, store: &NodeStore, changes: &ChangeSet) -> TickDemand {
        let motion_det = changes
            .table(Motion::slot())
            .map_or(&[][..], |tc| tc.detached.as_slice());
        let tf_det = changes
            .table(Transform::slot())
            .map_or(&[][..], |tc| tc.detached.as_slice());
        let typo_det = changes
            .table(Typography::slot())
            .map_or(&[][..], |tc| tc.detached.as_slice());
        let resp_det = changes
            .table(Responsive::slot())
            .map_or(&[][..], |tc| tc.detached.as_slice());
        self.sync_commit_changes(
            store,
            CommitChangeSlices {
                created: &changes.created,
                touched: &changes.touched,
                removed: &changes.removed,
                motion_detached: motion_det,
                transform_detached: tf_det,
                typography_detached: typo_det,
                responsive_detached: resp_det,
                tokens_changed: changes.tokens_changed,
                suppress_transitions: changes.suppress_transitions,
            },
        );
        self.projection_commit(store, &changes.created, &changes.touched, &changes.removed, motion_det);
        self.projection_replay_store_layout(store, &changes.created);
        if !changes.resources_defined.is_empty() || !changes.resources_released.is_empty() {
            if !self.scroll_driven_slots.is_empty() {
                self.refresh_all_scroll_specs(store);
            }
            self.refresh_all_keyframes(store);
        }
        self.demand()
    }

    fn on_layout(&mut self, store: &NodeStore, rects: &[NvLayoutRect], box_kinds: &[u8], flags: u32) -> TickDemand {
        let demand = self.sync_layout_rects(rects, box_kinds, flags);
        self.cache_scroll_layout(rects, box_kinds);
        self.projection_layout(store, rects, box_kinds, flags);
        demand.merge(FrameTickHook::demand(self))
    }

    fn on_scroll(
        &mut self,
        store: &NodeStore,
        scroll_offsets: &[NvScrollOffset],
        scroll_containers: &[NvScrollContainer],
    ) -> TickDemand {
        self.projection_scroll(scroll_offsets);
        self.sync_scroll_offsets(scroll_offsets, scroll_containers, |id| store.parent(id))
            .merge(FrameTickHook::demand(self))
    }

    fn tick(&mut self, tx: &mut Transaction<'_>, dt_s: f32, now_ms: u64) -> TickDemand {
        self.current_now_ms = Some(now_ms);
        let store = tx.store();
        self.drain_commands(store);
        self.sync_pending_reduced_motion();
        self.projection_tick(dt_s);
        self.step_active_slots(dt_s, now_ms, |id| store.is_live(id))
            .merge(FrameTickHook::demand(self))
    }

    #[inline]
    fn has_publish_overrides(&self) -> bool {
        !self.active_slots.is_empty()
            || !self.exit_hold_slots.is_empty()
            || !self.scroll_driven_slots.is_empty()
            || !self.keyframe_slots.is_empty()
            || !self.settled_visual.is_empty()
            || !self.settled_transform.is_empty()
            || !self.settled_typography.is_empty()
            || !self.settled_rect.is_empty()
            || self.projection.has_poses()
    }

    #[inline]
    fn take_publish_dirty(&mut self) -> bool {
        core::mem::take(&mut self.publish_dirty)
    }

    fn collect_publish_overrides(&mut self, out: &mut ScenePublishOverrides) {
        self.for_each_override(|ov| ov.push_into(out));
        self.for_each_compositor_animation(|anim, kfs| out.push_compositor_animation(*anim, kfs));
        self.drain_projection_settled(|id| {
            out.settled_visual.push(id);
            out.settled_transform.push(id);
        });
        out.settled_visual.append(&mut self.settled_visual);
        out.settled_transform.append(&mut self.settled_transform);
        out.settled_typography.append(&mut self.settled_typography);
        out.settled_rect.append(&mut self.settled_rect);
    }

    fn on_scene_reset(&mut self) {
        for &idx in &self.tracked_slots {
            if let Some(slot) = self.slots.get_mut(idx) {
                *slot = None;
            }
        }
        self.tracked_slots.clear();
        self.active_slots.clear();
        self.anchored_slots.clear();
        self.exit_hold_slots.clear();
        self.keyframe_slots.clear();
        self.reset_scroll_state();
        self.settled_visual.clear();
        self.settled_transform.clear();
        self.settled_typography.clear();
        self.settled_rect.clear();
        self.projection.reset();
        self.pending_projection.clear();
        self.tree = projection::TreeCache::default();
        self.proj_emitted.clear();
        // Deferred and still-queued commands of the discarded scene would hit recycled
        // `NodeId`s (a stale `Exit` would hide a new node); losing a command queued for the next
        // scene before its first commit only skips that entry animation.
        self.store_commands.clear();
        self.discard_queued_commands();
        self.last_step_now_ms = None;
        self.publish_dirty = false;
    }

    #[cfg(feature = "devtools")]
    fn collect_active_animations(
        &self,
        out: &mut Vec<nativeview_engine::devtools::ActiveAnimationInfo>,
    ) {
        for &idx in &self.active_slots {
            if let Some(Some(slot)) = self.slots.get(idx) {
                crate::devtools::collect_node_channels_animations(slot.id, &slot.channels, out);
            }
        }
    }
}
