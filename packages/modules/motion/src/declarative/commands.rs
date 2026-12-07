//! Off-tick command draining (`Enter`, `Exit`, `CancelExit`) and single-sourced per-channel
//! transition update helpers for [`DeclarativeMotionTickHook`].

use std::sync::atomic::Ordering;

use nativeview_abi::{ColorRgba, NodeId};
use nativeview_store::NodeStore;
use nativeview_tables::transform::Transform2D;

use crate::spring::MotionPreference;
use crate::table::{resolve_transition_for, Motion, TransitionProperty, TransitionSpec, Transitions};

use super::channels::{transform_differs, ColorAnim, ScalarAnim, TransformAnim};
use super::state::{pose_to_override, read_transform, read_visual, MotionCommand, MotionPose};
use super::DeclarativeMotionTickHook;

#[inline]
pub(super) fn resolve_spec(
    store: &NodeStore,
    node: NodeId,
    prop: TransitionProperty,
) -> Option<TransitionSpec> {
    let row = store.try_row::<Motion>(node)?;
    let specs = store.resource::<Transitions>(row.transitions())?;
    resolve_transition_for(specs.iter(), prop)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn update_color_channel(
    slot: &mut Option<ColorAnim>,
    store: &NodeStore,
    id: NodeId,
    prop: TransitionProperty,
    preserve_existing: bool,
    from: ColorRgba,
    to: ColorRgba,
    pref: MotionPreference,
) -> (bool, bool) {
    let existing = if preserve_existing { *slot } else { None };
    let had = slot.is_some();
    *slot = if existing.is_some() || from != to {
        resolve_spec(store, id, prop)
            .and_then(|s| ColorAnim::start_or_retarget(existing, from, to, &s, pref))
    } else {
        None
    };
    (slot.is_some(), had && slot.is_none())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn update_scalar_channel(
    slot: &mut Option<ScalarAnim>,
    store: &NodeStore,
    id: NodeId,
    prop: TransitionProperty,
    preserve_existing: bool,
    from: f32,
    to: f32,
    pref: MotionPreference,
) -> (bool, bool) {
    let existing = if preserve_existing { *slot } else { None };
    let had = slot.is_some();
    *slot = if existing.is_some() || (from - to).abs() > 1e-4 {
        resolve_spec(store, id, prop)
            .and_then(|s| ScalarAnim::start_or_retarget(existing, from, to, &s, pref))
    } else {
        None
    };
    (slot.is_some(), had && slot.is_none())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn update_transform_channel(
    slot: &mut Option<TransformAnim>,
    store: &NodeStore,
    id: NodeId,
    preserve_existing: bool,
    from: Transform2D,
    to: Transform2D,
    pref: MotionPreference,
) -> (bool, bool) {
    let existing = if preserve_existing { *slot } else { None };
    let had = slot.is_some();
    *slot = if existing.is_some() || transform_differs(&from, &to) {
        resolve_spec(store, id, TransitionProperty::Transform)
            .and_then(|s| TransformAnim::start_or_retarget(existing, from, to, &s, pref))
    } else {
        None
    };
    (slot.is_some(), had && slot.is_none())
}

impl DeclarativeMotionTickHook {
    pub(super) fn drain_commands(&mut self, store: &NodeStore) {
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
                    let matches_node = self
                        .slots
                        .get(idx)
                        .and_then(Option::as_ref)
                        .is_some_and(|s| s.id == node);
                    if matches_node {
                        if let Some(hold) = self.take_exit_hold(idx) {
                            self.emit_settled(
                                node,
                                hold.has_visual(),
                                hold.has_text_color(),
                                hold.has_transform(),
                            );
                        } else if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut)
                        {
                            state.pending_exit_hold = None;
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
        let Some(id) = self.slots.get(idx).and_then(Option::as_ref).map(|s| s.id) else {
            return;
        };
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
        let dst_vis = read_visual(store, id);
        let dst_tf = read_transform(store, id);
        state.target_visual = dst_vis;
        state.target_transform = dst_tf;

        if let Some(bg) = from.background {
            visual_cancelled |= update_color_channel(
                &mut state.background,
                store,
                id,
                TransitionProperty::BackgroundColor,
                false,
                bg,
                dst_vis.background,
                pref,
            )
            .1;
        }
        if let Some(bc) = from.border_color {
            visual_cancelled |= update_color_channel(
                &mut state.border_color,
                store,
                id,
                TransitionProperty::BorderColor,
                false,
                bc,
                dst_vis.border_color,
                pref,
            )
            .1;
        }
        if let Some(br) = from.border_radius {
            visual_cancelled |= update_scalar_channel(
                &mut state.border_radius,
                store,
                id,
                TransitionProperty::BorderRadius,
                false,
                br,
                dst_vis.border_radius,
                pref,
            )
            .1;
        }
        if let Some(op) = from.opacity {
            visual_cancelled |= update_scalar_channel(
                &mut state.opacity,
                store,
                id,
                TransitionProperty::Opacity,
                false,
                op,
                dst_vis.opacity,
                pref,
            )
            .1;
        }
        if let Some(tc) = from.text_color {
            text_cancelled |= update_color_channel(
                &mut state.text_color,
                store,
                id,
                TransitionProperty::Color,
                false,
                tc,
                dst_vis.text_color,
                pref,
            )
            .1;
        }
        if let Some(tf) = from.transform {
            tf_cancelled |=
                update_transform_channel(&mut state.transform, store, id, false, tf, dst_tf, pref)
                    .1;
        }
        let has_active = state.has_active();
        self.emit_settled(id, visual_cancelled, text_cancelled, tf_cancelled);
        if has_active {
            self.publish_dirty = true;
            self.mark_active_slot(idx);
        } else {
            self.clear_active_slot(idx);
        }
    }

    fn start_exit_on_slot(
        &mut self,
        store: &NodeStore,
        idx: usize,
        to: MotionPose,
        pref: MotionPreference,
    ) {
        let Some((id, cur_vis, cur_tf, had_vis_anim, had_text_anim, had_tf_anim)) =
            self.slots.get(idx).and_then(Option::as_ref).map(|s| {
                (
                    s.id,
                    s.current_visual(),
                    s.current_transform(),
                    s.has_visual_anim(),
                    s.text_color.is_some(),
                    s.transform.is_some(),
                )
            })
        else {
            return;
        };
        let old_hold = self.take_exit_hold(idx);
        let had_vis = had_vis_anim || old_hold.is_some_and(|h| h.has_visual());
        let had_text = had_text_anim || old_hold.is_some_and(|h| h.has_text_color());
        let had_tf = had_tf_anim || old_hold.is_some_and(|h| h.has_transform());

        let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) else {
            return;
        };

        if let Some(bg) = to.background {
            let _ = update_color_channel(
                &mut state.background,
                store,
                id,
                TransitionProperty::BackgroundColor,
                true,
                cur_vis.background,
                bg,
                pref,
            );
        }
        if let Some(bc) = to.border_color {
            let _ = update_color_channel(
                &mut state.border_color,
                store,
                id,
                TransitionProperty::BorderColor,
                true,
                cur_vis.border_color,
                bc,
                pref,
            );
        }
        if let Some(br) = to.border_radius {
            let _ = update_scalar_channel(
                &mut state.border_radius,
                store,
                id,
                TransitionProperty::BorderRadius,
                true,
                cur_vis.border_radius,
                br,
                pref,
            );
        }
        if let Some(op) = to.opacity {
            let _ = update_scalar_channel(
                &mut state.opacity,
                store,
                id,
                TransitionProperty::Opacity,
                true,
                cur_vis.opacity,
                op,
                pref,
            );
        }
        if let Some(tc) = to.text_color {
            let _ = update_color_channel(
                &mut state.text_color,
                store,
                id,
                TransitionProperty::Color,
                true,
                cur_vis.text_color,
                tc,
                pref,
            );
        }
        if let Some(tf) = to.transform {
            let _ = update_transform_channel(
                &mut state.transform,
                store,
                id,
                true,
                cur_tf,
                tf,
                pref,
            );
        }

        let has_active = state.has_active();
        let new_hold = if has_active {
            state.pending_exit_hold = Some(to);
            None
        } else {
            let ov = pose_to_override(id, to);
            let held = (ov.mask != 0).then_some(ov);
            state.exit_hold = held;
            state.pending_exit_hold = None;
            held
        };
        let now_vis = state.has_visual_anim() || new_hold.is_some_and(|h| h.has_visual());
        let now_text = state.text_color.is_some() || new_hold.is_some_and(|h| h.has_text_color());
        let now_tf = state.transform.is_some() || new_hold.is_some_and(|h| h.has_transform());

        self.emit_settled(
            id,
            had_vis && !now_vis,
            had_text && !now_text,
            had_tf && !now_tf,
        );
        if has_active {
            self.publish_dirty = true;
            self.mark_active_slot(idx);
        } else {
            self.clear_active_slot(idx);
            if new_hold.is_some() {
                self.publish_dirty = true;
                self.mark_exit_hold_slot(idx);
            }
        }
    }
}
