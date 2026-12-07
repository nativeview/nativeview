//! Declarative `nv.motion` animation driver ([`DeclarativeMotionTickHook`]) for all native
//! non-Skia hosts via `SurfaceRuntime` publish-time overrides.
//!
//! Reads declarative [`Motion`] (`nv.motion`) transitions directly from `NodeStore`, interpolates
//! `Visual` (`background`, `border_color`, `border_radius`, `opacity`), `Typography::color`, and
//! `Transform` (`Transform2D`) across 60/120 Hz frames without mutating `NodeStore`, preserves
//! live spring velocity on mid-flight interruption/retargeting, honors `prefers-reduced-motion`,
//! sleeps at `TickDemand::Idle` once settled, and performs zero heap allocations in steady state.

mod channels;
mod state;

use std::sync::atomic::Ordering;
use std::sync::Arc;

use nativeview_abi::NodeId;
use nativeview_engine::{FrameTickHook, ScenePublishOverrides, TickDemand};
use nativeview_store::{ChangeSet, NodeStore, NvTable, Transaction};
use nativeview_tables::tables::{Transform, Typography};

use crate::spring::MotionPreference;
use crate::table::{resolve_transition_for, Motion, TransitionProperty, TransitionSpec, Transitions};
use channels::{transform_differs, ColorAnim, ScalarAnim, TransformAnim};
use state::{
    pose_to_override, read_transform, read_visual, MotionCommand, NodeMotionState,
    SharedMotionControl,
};

pub use state::{DeclarativeMotionHandle, MotionPose};

#[inline]
fn resolve_spec(store: &NodeStore, node: NodeId, prop: TransitionProperty) -> Option<TransitionSpec> {
    let row = store.try_row::<Motion>(node)?;
    let specs = store.resource::<Transitions>(row.transitions())?;
    resolve_transition_for(specs.iter(), prop)
}

/// Zero-allocation declarative `nv.motion` [`FrameTickHook`] driving smooth 60/120 Hz visual,
/// transform, and text-color transitions across all native non-Skia hosts through `NvSceneView`.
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

    fn mark_active_slot(&mut self, idx: usize) {
        if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut)
            && !state.in_active_list
        {
            state.in_active_list = true;
            self.active_slots.push(idx);
        }
    }

    fn mark_exit_hold_slot(&mut self, idx: usize) {
        if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut)
            && !state.in_exit_hold_list
        {
            state.in_exit_hold_list = true;
            self.exit_hold_slots.push(idx);
        }
    }

    fn untrack_slot(&mut self, idx: usize, emit_settled: bool) {
        let Some(state) = self.slots.get_mut(idx).and_then(Option::take) else {
            return;
        };
        if emit_settled {
            let hold = state.exit_hold;
            if state.has_visual_anim() || hold.is_some_and(|h| h.has_visual()) {
                self.settled_visual.push(state.id);
                self.publish_dirty = true;
            }
            if state.transform.is_some() || hold.is_some_and(|h| h.has_transform()) {
                self.settled_transform.push(state.id);
                self.publish_dirty = true;
            }
            if state.text_color.is_some() || hold.is_some_and(|h| h.has_text_color()) {
                self.settled_typography.push(state.id);
                self.publish_dirty = true;
            }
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

    fn retain_live(&mut self, store: &NodeStore) {
        let mut i = 0usize;
        while i < self.tracked_slots.len() {
            let idx = self.tracked_slots[i];
            let live = self.slots[idx]
                .as_ref()
                .is_some_and(|s| store.is_live(s.id));
            if !live {
                self.untrack_slot(idx, false);
            } else {
                i += 1;
            }
        }
    }

    fn ensure_tracked(&mut self, store: &NodeStore, id: NodeId) -> Option<usize> {
        if !store.is_live(id) || !store.has::<Motion>(id) {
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
            read_visual(store, id),
            read_transform(store, id),
        ));
        self.tracked_slots.push(idx);
        Some(idx)
    }

    fn sync_node(&mut self, store: &NodeStore, idx: usize) {
        let pref = self.shared.preference();
        let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) else {
            return;
        };
        let id = state.id;
        let next_vis = read_visual(store, id);
        let next_tf = read_transform(store, id);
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
        if state.exit_hold.take().is_some() {
            state.pending_exit_hold = None;
            state.in_exit_hold_list = false;
            if let Some(pos) = self.exit_hold_slots.iter().position(|&s| s == idx) {
                self.exit_hold_slots.swap_remove(pos);
            }
        }

        let mut started_or_changed = false;
        let mut visual_cancelled = false;
        let mut text_cancelled = false;
        let mut tf_cancelled = false;

        if prev_vis.background != next_vis.background {
            let had = state.background.is_some();
            state.background = resolve_spec(store, id, TransitionProperty::BackgroundColor)
                .and_then(|s| ColorAnim::start_or_retarget(state.background, cur_vis.background, next_vis.background, &s, pref));
            started_or_changed |= state.background.is_some();
            visual_cancelled |= had && state.background.is_none();
        }
        if prev_vis.border_color != next_vis.border_color {
            let had = state.border_color.is_some();
            state.border_color = resolve_spec(store, id, TransitionProperty::BorderColor)
                .and_then(|s| ColorAnim::start_or_retarget(state.border_color, cur_vis.border_color, next_vis.border_color, &s, pref));
            started_or_changed |= state.border_color.is_some();
            visual_cancelled |= had && state.border_color.is_none();
        }
        if (prev_vis.border_radius - next_vis.border_radius).abs() > 1e-4 {
            let had = state.border_radius.is_some();
            state.border_radius = resolve_spec(store, id, TransitionProperty::BorderRadius)
                .and_then(|s| ScalarAnim::start_or_retarget(state.border_radius, cur_vis.border_radius, next_vis.border_radius, &s, pref));
            started_or_changed |= state.border_radius.is_some();
            visual_cancelled |= had && state.border_radius.is_none();
        }
        if (prev_vis.opacity - next_vis.opacity).abs() > 1e-4 {
            let had = state.opacity.is_some();
            state.opacity = resolve_spec(store, id, TransitionProperty::Opacity)
                .and_then(|s| ScalarAnim::start_or_retarget(state.opacity, cur_vis.opacity, next_vis.opacity, &s, pref));
            started_or_changed |= state.opacity.is_some();
            visual_cancelled |= had && state.opacity.is_none();
        }
        if prev_vis.text_color != next_vis.text_color {
            let had = state.text_color.is_some();
            state.text_color = resolve_spec(store, id, TransitionProperty::Color)
                .and_then(|s| ColorAnim::start_or_retarget(state.text_color, cur_vis.text_color, next_vis.text_color, &s, pref));
            started_or_changed |= state.text_color.is_some();
            text_cancelled |= had && state.text_color.is_none();
        }
        if tf_changed {
            let had = state.transform.is_some();
            state.transform = resolve_spec(store, id, TransitionProperty::Transform)
                .and_then(|s| TransformAnim::start_or_retarget(state.transform, cur_tf, next_tf, &s, pref));
            started_or_changed |= state.transform.is_some();
            tf_cancelled |= had && state.transform.is_none();
        }

        let has_active = state.has_active();
        if visual_cancelled {
            self.settled_visual.push(id);
            self.publish_dirty = true;
        }
        if text_cancelled {
            self.settled_typography.push(id);
            self.publish_dirty = true;
        }
        if tf_cancelled {
            self.settled_transform.push(id);
            self.publish_dirty = true;
        }
        if started_or_changed {
            self.publish_dirty = true;
        }
        if has_active {
            self.mark_active_slot(idx);
        }
    }

    fn drain_commands(&mut self, store: &NodeStore) {
        if !self.shared.has_commands.swap(false, Ordering::AcqRel) {
            return;
        }
        self.command_scratch.clear();
        {
            let mut cmds = self.shared.commands.lock().unwrap_or_else(|e| e.into_inner());
            self.command_scratch.append(&mut *cmds);
        }
        let pref = self.shared.preference();
        for i in 0..self.command_scratch.len() {
            match self.command_scratch[i] {
                MotionCommand::Enter { node, from } => {
                    if let Some(idx) = self.ensure_tracked(store, node) {
                        self.start_enter_on_slot(store, idx, from, pref);
                    }
                }
                MotionCommand::Exit { node, to } => {
                    if let Some(idx) = self.ensure_tracked(store, node) {
                        self.start_exit_on_slot(store, idx, to, pref);
                    }
                }
                MotionCommand::CancelExit { node } => {
                    let idx = node.index();
                    if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut)
                        && state.id == node
                    {
                        let had_hold = state.exit_hold.take().is_some();
                        state.pending_exit_hold = None;
                        if had_hold {
                            state.in_exit_hold_list = false;
                            if let Some(pos) =
                                self.exit_hold_slots.iter().position(|&s| s == idx)
                            {
                                self.exit_hold_slots.swap_remove(pos);
                            }
                            self.settled_visual.push(node);
                            self.settled_transform.push(node);
                            self.settled_typography.push(node);
                            self.publish_dirty = true;
                        }
                    }
                }
            }
        }
        self.command_scratch.clear();
    }

    fn start_enter_on_slot(
        &mut self,
        store: &NodeStore,
        idx: usize,
        from: MotionPose,
        pref: MotionPreference,
    ) {
        let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) else {
            return;
        };
        let id = state.id;
        let dst_vis = read_visual(store, id);
        let dst_tf = read_transform(store, id);
        state.target_visual = dst_vis;
        state.target_transform = dst_tf;
        state.exit_hold = None;
        state.pending_exit_hold = None;

        if let Some(bg) = from.background
            && bg != dst_vis.background
        {
            state.background = resolve_spec(store, id, TransitionProperty::BackgroundColor)
                .and_then(|s| ColorAnim::start_or_retarget(state.background, bg, dst_vis.background, &s, pref));
        }
        if let Some(bc) = from.border_color
            && bc != dst_vis.border_color
        {
            state.border_color = resolve_spec(store, id, TransitionProperty::BorderColor)
                .and_then(|s| ColorAnim::start_or_retarget(state.border_color, bc, dst_vis.border_color, &s, pref));
        }
        if let Some(br) = from.border_radius
            && (br - dst_vis.border_radius).abs() > 1e-4
        {
            state.border_radius = resolve_spec(store, id, TransitionProperty::BorderRadius)
                .and_then(|s| ScalarAnim::start_or_retarget(state.border_radius, br, dst_vis.border_radius, &s, pref));
        }
        if let Some(op) = from.opacity
            && (op - dst_vis.opacity).abs() > 1e-4
        {
            state.opacity = resolve_spec(store, id, TransitionProperty::Opacity)
                .and_then(|s| ScalarAnim::start_or_retarget(state.opacity, op, dst_vis.opacity, &s, pref));
        }
        if let Some(tc) = from.text_color
            && tc != dst_vis.text_color
        {
            state.text_color = resolve_spec(store, id, TransitionProperty::Color)
                .and_then(|s| ColorAnim::start_or_retarget(state.text_color, tc, dst_vis.text_color, &s, pref));
        }
        if let Some(tf) = from.transform
            && transform_differs(&tf, &dst_tf)
        {
            state.transform = resolve_spec(store, id, TransitionProperty::Transform)
                .and_then(|s| TransformAnim::start_or_retarget(state.transform, tf, dst_tf, &s, pref));
        }
        if state.has_active() {
            self.publish_dirty = true;
            self.mark_active_slot(idx);
        }
    }

    fn start_exit_on_slot(
        &mut self,
        store: &NodeStore,
        idx: usize,
        to: MotionPose,
        pref: MotionPreference,
    ) {
        let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) else {
            return;
        };
        let id = state.id;
        let cur_vis = state.current_visual();
        let cur_tf = state.current_transform();

        if let Some(bg) = to.background {
            state.background = resolve_spec(store, id, TransitionProperty::BackgroundColor)
                .and_then(|s| ColorAnim::start_or_retarget(state.background, cur_vis.background, bg, &s, pref));
        }
        if let Some(bc) = to.border_color {
            state.border_color = resolve_spec(store, id, TransitionProperty::BorderColor)
                .and_then(|s| ColorAnim::start_or_retarget(state.border_color, cur_vis.border_color, bc, &s, pref));
        }
        if let Some(br) = to.border_radius {
            state.border_radius = resolve_spec(store, id, TransitionProperty::BorderRadius)
                .and_then(|s| ScalarAnim::start_or_retarget(state.border_radius, cur_vis.border_radius, br, &s, pref));
        }
        if let Some(op) = to.opacity {
            state.opacity = resolve_spec(store, id, TransitionProperty::Opacity)
                .and_then(|s| ScalarAnim::start_or_retarget(state.opacity, cur_vis.opacity, op, &s, pref));
        }
        if let Some(tc) = to.text_color {
            state.text_color = resolve_spec(store, id, TransitionProperty::Color)
                .and_then(|s| ColorAnim::start_or_retarget(state.text_color, cur_vis.text_color, tc, &s, pref));
        }
        if let Some(tf) = to.transform {
            state.transform = resolve_spec(store, id, TransitionProperty::Transform)
                .and_then(|s| TransformAnim::start_or_retarget(state.transform, cur_tf, tf, &s, pref));
        }

        if state.has_active() {
            state.pending_exit_hold = Some(to);
            self.publish_dirty = true;
            self.mark_active_slot(idx);
        } else {
            state.exit_hold = Some(pose_to_override(id, to));
            state.pending_exit_hold = None;
            self.publish_dirty = true;
            self.mark_exit_hold_slot(idx);
        }
    }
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

    fn on_commit(&mut self, store: &NodeStore, changes: &ChangeSet) -> TickDemand {
        if !changes.removed.is_empty() {
            self.retain_live(store);
        }
        if let Some(tc) = changes.table(Motion::slot()) {
            for &id in &tc.detached {
                let idx = id.index();
                if self.slots.get(idx).and_then(Option::as_ref).is_some_and(|s| s.id == id) {
                    self.untrack_slot(idx, true);
                }
            }
        }
        for &id in &changes.created {
            let _ = self.ensure_tracked(store, id);
        }
        for &id in &changes.touched {
            if store.has::<Motion>(id) {
                let idx = id.index();
                let tracked = self.slots.get(idx).and_then(Option::as_ref).is_some_and(|s| s.id == id);
                if tracked {
                    self.sync_node(store, idx);
                } else {
                    let _ = self.ensure_tracked(store, id);
                }
            } else {
                let idx = id.index();
                if self.slots.get(idx).and_then(Option::as_ref).is_some_and(|s| s.id == id) {
                    self.untrack_slot(idx, true);
                }
            }
        }
        for slot in [Transform::slot(), Typography::slot()] {
            if let Some(tc) = changes.table(slot) {
                for &id in &tc.detached {
                    let idx = id.index();
                    if self.slots.get(idx).and_then(Option::as_ref).is_some_and(|s| s.id == id) {
                        self.sync_node(store, idx);
                    }
                }
            }
        }
        self.drain_commands(store);
        self.demand()
    }

    fn tick(&mut self, tx: &mut Transaction<'_>, dt_s: f32, _now_ms: u64) -> TickDemand {
        let store = tx.store();
        self.drain_commands(store);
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
            if !store.is_live(state.id) {
                self.untrack_slot(idx, false);
                continue;
            }
            let id = state.id;
            let (moved, vis_settled, text_settled, tf_settled) = state.step(dt_s, pref);
            if moved {
                self.publish_dirty = true;
            }
            if vis_settled {
                self.settled_visual.push(id);
                self.publish_dirty = true;
            }
            if text_settled {
                self.settled_typography.push(id);
                self.publish_dirty = true;
            }
            if tf_settled {
                self.settled_transform.push(id);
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
            if now_holding_exit {
                self.mark_exit_hold_slot(idx);
            }
        }
        self.demand()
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
