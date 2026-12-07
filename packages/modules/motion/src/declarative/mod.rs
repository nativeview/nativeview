//! Declarative `nv.motion` animation driver ([`DeclarativeMotionTickHook`]) for native hosts via
//! `SurfaceRuntime` publish-time overrides.
//!
//! Reads declarative [`Motion`] (`nv.motion`) transitions directly from `NodeStore`, interpolates
//! `Visual` (`background`, `border_color`, `border_radius`, `opacity`), `Typography::color`, and
//! `Transform` (`Transform2D`) across 60/120 Hz frames without mutating `NodeStore`, preserves
//! live spring velocity on mid-flight interruption/retargeting, honors `prefers-reduced-motion`,
//! sleeps at `TickDemand::Idle` once settled, and performs zero heap allocations in steady state.

mod channels;
mod commands;
mod source;
mod state;

use core::ffi::c_void;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use nativeview_abi::{
    NodeId, NvCommitView, NvEmitPublishOverrideFn, NvEmitSettledOverrideFn, NvPublishOverride,
    NV_SETTLED_TRANSFORM, NV_SETTLED_TYPOGRAPHY, NV_SETTLED_VISUAL,
};
use nativeview_engine::{FrameTickHook, NodePublishOverride, ScenePublishOverrides, TickDemand};
use nativeview_store::{ChangeSet, NodeStore, NvTable, Transaction};
use nativeview_tables::tables::{Transform, Typography};

use crate::spring::MotionPreference;
use crate::table::{Motion, TransitionProperty};
use channels::transform_differs;
use commands::{update_color_channel, update_scalar_channel, update_transform_channel};
use source::{CommitViewSource, MotionSource};
use state::{MotionCommand, NodeMotionState, SharedMotionControl};

pub use state::{DeclarativeMotionHandle, MotionPose};

/// Zero-allocation declarative `nv.motion` [`FrameTickHook`] driving smooth 60/120 Hz visual,
/// transform, and text-color transitions through `SurfaceRuntime` publish-time `NvSceneView`
/// overrides.
pub struct DeclarativeMotionTickHook {
    shared: Arc<SharedMotionControl>,
    slots: Vec<Option<NodeMotionState>>,
    tracked_slots: Vec<usize>,
    active_slots: Vec<usize>,
    exit_hold_slots: Vec<usize>,
    settled_visual: Vec<NodeId>,
    settled_transform: Vec<NodeId>,
    settled_typography: Vec<NodeId>,
    command_scratch: Vec<MotionCommand>,
    publish_dirty: bool,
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
        Self {
            shared: Arc::new(SharedMotionControl::new(preference)),
            slots: Vec::new(),
            tracked_slots: Vec::new(),
            active_slots: Vec::new(),
            exit_hold_slots: Vec::new(),
            settled_visual: Vec::new(),
            settled_transform: Vec::new(),
            settled_typography: Vec::new(),
            command_scratch: Vec::new(),
            publish_dirty: false,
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

    pub(super) fn take_exit_hold(&mut self, idx: usize) -> Option<NodePublishOverride> {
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

    pub(super) fn emit_settled(&mut self, id: NodeId, visual: bool, text: bool, tf: bool) {
        if visual {
            self.settled_visual.push(id);
            self.publish_dirty = true;
        }
        if text {
            self.settled_typography.push(id);
            self.publish_dirty = true;
        }
        if tf {
            self.settled_transform.push(id);
            self.publish_dirty = true;
        }
    }

    fn untrack_slot(&mut self, idx: usize, emit_settled: bool) {
        let Some(state) = self.slots.get_mut(idx).and_then(Option::take) else {
            return;
        };
        if emit_settled {
            let hold = state.exit_hold;
            self.emit_settled(
                state.id,
                state.has_visual_anim() || hold.is_some_and(|h| h.has_visual()),
                state.text_color.is_some() || hold.is_some_and(|h| h.has_text_color()),
                state.transform.is_some() || hold.is_some_and(|h| h.has_transform()),
            );
        }
        if state.in_active_list
            && let Some(pos) = self.active_slots.iter().position(|&s| s == idx)
        {
            self.active_slots.swap_remove(pos);
        }
        if state.in_exit_hold_list
            && let Some(pos) = self.exit_hold_slots.iter().position(|&s| s == idx)
        {
            self.exit_hold_slots.swap_remove(pos);
        }
        if let Some(pos) = self.tracked_slots.iter().position(|&s| s == idx) {
            self.tracked_slots.swap_remove(pos);
        }
    }

    fn retain_live<S: MotionSource>(&mut self, src: &S) {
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

    fn ensure_tracked<S: MotionSource>(&mut self, src: &S, id: NodeId) -> Option<usize> {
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
        self.slots[idx] = Some(NodeMotionState::new(
            id,
            src.read_visual(id),
            src.read_transform(id),
        ));
        self.tracked_slots.push(idx);
        Some(idx)
    }

    fn sync_node<S: MotionSource>(&mut self, src: &S, idx: usize) {
        let pref = self.shared.preference();
        let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) else {
            return;
        };
        let id = state.id;
        let next_vis = src.read_visual(id);
        let next_tf = src.read_transform(id);
        let prev_vis = state.target_visual;
        let prev_tf = state.target_transform;

        let vis_changed = prev_vis != next_vis;
        let tf_changed = transform_differs(&prev_tf, &next_tf);
        if !vis_changed && !tf_changed {
            return;
        }

        let cur_vis = state.current_visual();
        let cur_tf = state.current_transform();
        state.target_visual = next_vis;
        state.target_transform = next_tf;

        let mut started_or_changed = false;
        let mut visual_cancelled = false;
        let mut text_cancelled = false;
        let mut tf_cancelled = false;

        if let Some(hold) = self.take_exit_hold(idx) {
            visual_cancelled |= hold.has_visual();
            text_cancelled |= hold.has_text_color();
            tf_cancelled |= hold.has_transform();
        }
        let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) else {
            return;
        };

        if prev_vis.background != next_vis.background {
            let (s, c) = update_color_channel(
                &mut state.background,
                src,
                id,
                TransitionProperty::BackgroundColor,
                true,
                cur_vis.background,
                next_vis.background,
                pref,
            );
            started_or_changed |= s;
            visual_cancelled |= c;
        }
        if prev_vis.border_color != next_vis.border_color {
            let (s, c) = update_color_channel(
                &mut state.border_color,
                src,
                id,
                TransitionProperty::BorderColor,
                true,
                cur_vis.border_color,
                next_vis.border_color,
                pref,
            );
            started_or_changed |= s;
            visual_cancelled |= c;
        }
        if (prev_vis.border_radius - next_vis.border_radius).abs() > 1e-4 {
            let (s, c) = update_scalar_channel(
                &mut state.border_radius,
                src,
                id,
                TransitionProperty::BorderRadius,
                true,
                cur_vis.border_radius,
                next_vis.border_radius,
                pref,
            );
            started_or_changed |= s;
            visual_cancelled |= c;
        }
        if (prev_vis.opacity - next_vis.opacity).abs() > 1e-4 {
            let (s, c) = update_scalar_channel(
                &mut state.opacity,
                src,
                id,
                TransitionProperty::Opacity,
                true,
                cur_vis.opacity,
                next_vis.opacity,
                pref,
            );
            started_or_changed |= s;
            visual_cancelled |= c;
        }
        if prev_vis.text_color != next_vis.text_color {
            let (s, c) = update_color_channel(
                &mut state.text_color,
                src,
                id,
                TransitionProperty::Color,
                true,
                cur_vis.text_color,
                next_vis.text_color,
                pref,
            );
            started_or_changed |= s;
            text_cancelled |= c;
        }
        if tf_changed {
            let (s, c) = update_transform_channel(
                &mut state.transform,
                src,
                id,
                true,
                cur_tf,
                next_tf,
                pref,
            );
            started_or_changed |= s;
            tf_cancelled |= c;
        }

        let has_active = state.has_active();
        self.emit_settled(id, visual_cancelled, text_cancelled, tf_cancelled);
        if started_or_changed {
            self.publish_dirty = true;
        }
        if has_active {
            self.mark_active_slot(idx);
        } else {
            self.clear_active_slot(idx);
        }
    }

    fn sync_commit_changes<S: MotionSource>(
        &mut self,
        src: &S,
        delta: CommitChangeSlices<'_>,
    ) -> TickDemand {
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
            let _ = self.ensure_tracked(src, id);
        }
        for &id in delta.touched {
            if src.has_motion(id) {
                let idx = id.index();
                let tracked =
                    self.slots.get(idx).and_then(Option::as_ref).is_some_and(|s| s.id == id);
                if tracked {
                    self.sync_node(src, idx);
                } else {
                    let _ = self.ensure_tracked(src, id);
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
                    self.sync_node(src, idx);
                }
            }
        }
        self.drain_commands(src);
        self.demand()
    }

    fn step_active_slots(&mut self, dt_s: f32, is_live: impl Fn(NodeId) -> bool) -> TickDemand {
        if self.active_slots.is_empty() {
            return TickDemand::Idle;
        }
        let pref = self.shared.preference();
        let mut i = 0usize;
        while i < self.active_slots.len() {
            let idx = self.active_slots[i];
            let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) else {
                self.active_slots.swap_remove(i);
                continue;
            };
            if !is_live(state.id) {
                self.untrack_slot(idx, false);
                continue;
            }
            let id = state.id;
            let (moved, vis_settled, text_settled, tf_settled) = state.step(dt_s, pref);
            if moved {
                self.publish_dirty = true;
            }
            let still_active = state.has_active();
            let now_holding_exit = state.exit_hold.is_some() && !state.in_exit_hold_list;
            if !still_active {
                state.in_active_list = false;
                self.active_slots.swap_remove(i);
            } else {
                i += 1;
            }
            self.emit_settled(id, vis_settled, text_settled, tf_settled);
            if now_holding_exit {
                self.mark_exit_hold_slot(idx);
            }
        }
        self.demand()
    }

    /// C-ABI `on_commit` entry point backed by [`NvCommitView`] (0-alloc once warm).
    ///
    /// # Safety
    /// All non-null pointers inside `view` must be valid for the duration of this call.
    pub(crate) unsafe fn on_commit_view(&mut self, view: &NvCommitView) -> TickDemand {
        // SAFETY: Caller guarantees all non-null pointers inside `view` are valid for this call.
        let src = unsafe { CommitViewSource::new(view) };
        let delta = CommitChangeSlices {
            created: src.created(),
            touched: src.touched(),
            removed: src.removed(),
            motion_detached: src.motion_detached(),
            transform_detached: src.transform_detached(),
            typography_detached: src.typography_detached(),
        };
        self.sync_commit_changes(&src, delta)
    }

    /// C-ABI `tick` entry point: advances active animation slots without needing a `NodeStore`.
    pub(crate) fn tick_detached(&mut self, dt_s: f32) -> TickDemand {
        self.step_active_slots(dt_s, |_| true)
    }

    /// C-ABI `collect_publish_overrides` entry point emitting directly to the runtime's sinks.
    ///
    /// # Safety
    /// `emit_override` and `emit_settled` must be valid callbacks accepting `sink_ctx`.
    pub(crate) unsafe fn collect_publish_overrides_c(
        &mut self,
        sink_ctx: *mut c_void,
        emit_override: NvEmitPublishOverrideFn,
        emit_settled: NvEmitSettledOverrideFn,
    ) {
        self.publish_dirty = false;
        let emit_one = |ov: NodePublishOverride| {
            let raw = NvPublishOverride {
                node_id: ov.node,
                mask: u32::from(ov.mask),
                background: ov.background.to_u32(),
                border_color: ov.border_color.to_u32(),
                border_radius: ov.border_radius,
                opacity: ov.opacity,
                text_color: ov.text_color.to_u32(),
                translate_x: ov.transform.translate_x,
                translate_y: ov.transform.translate_y,
                scale_x: ov.transform.scale_x,
                scale_y: ov.transform.scale_y,
                rotate_deg: ov.transform.rotate_deg,
                origin_x: ov.transform.origin_x,
                origin_y: ov.transform.origin_y,
                _reserved0: 0,
                _reserved1: 0,
            };
            // SAFETY: Valid C sink for the synchronous collect call.
            unsafe { emit_override(sink_ctx, &raw const raw) };
        };
        for &idx in &self.active_slots {
            if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut)
                && let Some(ov) = state.build_publish_override_and_clear_just_started()
            {
                emit_one(ov);
            }
        }
        for &idx in &self.exit_hold_slots {
            if let Some(state) = self.slots.get(idx).and_then(Option::as_ref)
                && !state.in_active_list
                && let Some(ov) = state.exit_hold
            {
                emit_one(ov);
            }
        }
        for id in self.settled_visual.drain(..) {
            // SAFETY: Valid C sink for the synchronous collect call.
            unsafe { emit_settled(sink_ctx, id, NV_SETTLED_VISUAL) };
        }
        for id in self.settled_transform.drain(..) {
            // SAFETY: Valid C sink for the synchronous collect call.
            unsafe { emit_settled(sink_ctx, id, NV_SETTLED_TRANSFORM) };
        }
        for id in self.settled_typography.drain(..) {
            // SAFETY: Valid C sink for the synchronous collect call.
            unsafe { emit_settled(sink_ctx, id, NV_SETTLED_TYPOGRAPHY) };
        }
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
}

impl FrameTickHook for DeclarativeMotionTickHook {
    #[inline]
    fn demand(&self) -> TickDemand {
        if !self.active_slots.is_empty() || self.shared.has_commands.load(Ordering::Acquire) {
            TickDemand::NextFrame
        } else {
            TickDemand::Idle
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) -> TickDemand {
        self.shared.reduced_motion.store(reduced, Ordering::Release);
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
        self.sync_commit_changes(
            store,
            CommitChangeSlices {
                created: &changes.created,
                touched: &changes.touched,
                removed: &changes.removed,
                motion_detached: motion_det,
                transform_detached: tf_det,
                typography_detached: typo_det,
            },
        )
    }

    fn tick(&mut self, tx: &mut Transaction<'_>, dt_s: f32, _now_ms: u64) -> TickDemand {
        let store = tx.store();
        self.drain_commands(store);
        self.step_active_slots(dt_s, |id| store.is_live(id))
    }

    #[inline]
    fn has_publish_overrides(&self) -> bool {
        !self.active_slots.is_empty()
            || !self.exit_hold_slots.is_empty()
            || !self.settled_visual.is_empty()
            || !self.settled_transform.is_empty()
            || !self.settled_typography.is_empty()
    }

    #[inline]
    fn take_publish_dirty(&mut self) -> bool {
        core::mem::take(&mut self.publish_dirty)
    }

    fn collect_publish_overrides(&mut self, out: &mut ScenePublishOverrides) {
        self.publish_dirty = false;
        for &idx in &self.active_slots {
            if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut)
                && let Some(ov) = state.build_publish_override_and_clear_just_started()
            {
                out.entries.push(ov);
            }
        }
        for &idx in &self.exit_hold_slots {
            if let Some(state) = self.slots.get(idx).and_then(Option::as_ref)
                && !state.in_active_list
                && let Some(ov) = state.exit_hold
            {
                out.entries.push(ov);
            }
        }
        out.settled_visual.append(&mut self.settled_visual);
        out.settled_transform.append(&mut self.settled_transform);
        out.settled_typography.append(&mut self.settled_typography);
    }

    fn on_scene_reset(&mut self) {
        for &idx in &self.tracked_slots {
            if let Some(slot) = self.slots.get_mut(idx) {
                *slot = None;
            }
        }
        self.tracked_slots.clear();
        self.active_slots.clear();
        self.exit_hold_slots.clear();
        self.settled_visual.clear();
        self.settled_transform.clear();
        self.settled_typography.clear();
        self.publish_dirty = false;
    }
}
