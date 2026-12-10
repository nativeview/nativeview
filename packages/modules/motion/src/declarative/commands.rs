//! Off-tick command draining (`Enter`, `Exit`, `CancelExit`, shared-element scrub / release)
//! for [`DeclarativeMotionTickHook`].

use std::sync::atomic::Ordering;

use crate::engine::SettledGroups;
use crate::spring::MotionPreference;
use crate::table::{TransitionProperty, TransitionSpec};

use super::source::MotionSource;
use crate::pose::MotionPose;

use super::state::{hold_groups, pose_to_override, MotionCommand};
use super::DeclarativeMotionTickHook;

impl DeclarativeMotionTickHook {
    pub(super) fn drain_commands<S: MotionSource>(&mut self, src: &S) {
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
                    if let Some(idx) = self.ensure_tracked(src, node) {
                        self.start_enter_on_slot(src, idx, from, |p| src.resolve_spec(node, p), pref);
                    }
                }
                MotionCommand::Exit { node, to } => {
                    if let Some(idx) = self.ensure_tracked(src, node) {
                        self.start_exit_on_slot(idx, to, |p| src.resolve_spec(node, p), pref);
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
                            self.emit_settled(node, hold_groups(Some(hold)), false);
                        } else if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut)
                        {
                            state.pending_exit_hold = None;
                        }
                    }
                }
                // Applied after the next layout (or tick), like Skia: a scrub sent with the
                // event that navigates needs the flight that navigation's layout creates.
                MotionCommand::Projection(cmd) => self.pending_projection.push(cmd),
            }
        }
        self.command_scratch.clear();
    }

    /// Animates slot `idx` from `from` to its authored values under `resolve`.
    pub(super) fn start_enter_on_slot<S: MotionSource>(
        &mut self,
        src: &S,
        idx: usize,
        from: MotionPose,
        resolve: impl Fn(TransitionProperty) -> Option<TransitionSpec>,
        pref: MotionPreference,
    ) {
        let Some(id) = self.slots.get(idx).and_then(Option::as_ref).map(|s| s.id) else {
            return;
        };
        let mut cancelled = hold_groups(self.take_exit_hold(idx));
        let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) else {
            return;
        };
        let dst = src.read_targets(id);
        state.target = dst;
        let (mask, start) = from.split(dst);
        let out = state.channels.retarget(mask, false, &start, &dst, resolve, pref);
        cancelled.merge(out.cancelled);
        let has_active = state.has_active();
        self.emit_settled(id, cancelled, false);
        if has_active {
            self.publish_dirty = true;
            self.mark_active_slot(idx);
        } else {
            self.clear_active_slot(idx);
        }
    }

    /// Animates slot `idx` from its presented values to `to` under `resolve`, then holds `to`.
    pub(super) fn start_exit_on_slot(
        &mut self,
        idx: usize,
        to: MotionPose,
        resolve: impl Fn(TransitionProperty) -> Option<TransitionSpec>,
        pref: MotionPreference,
    ) {
        let Some((id, cur, had)) = self
            .slots
            .get(idx)
            .and_then(Option::as_ref)
            .map(|s| (s.id, s.current_values(), s.published_groups()))
        else {
            return;
        };
        let _ = self.take_exit_hold(idx);
        let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) else {
            return;
        };
        let (mask, end) = to.split(cur);
        let _ = state.channels.retarget(mask, true, &cur, &end, resolve, pref);

        let new_hold = if !state.channels.active_mask().and(mask).is_empty() {
            state.pending_exit_hold = Some(to);
            None
        } else {
            let ov = pose_to_override(id, to);
            let held = (ov.mask != 0).then_some(ov);
            state.exit_hold = held;
            state.pending_exit_hold = None;
            held
        };
        let has_active = state.has_active();
        let now = state.published_groups();
        let ended = SettledGroups {
            visual: had.visual && !now.visual,
            text: had.text && !now.text,
            transform: had.transform && !now.transform,
        };
        self.emit_settled(id, ended, false);
        if has_active {
            self.publish_dirty = true;
            self.mark_active_slot(idx);
        } else {
            self.clear_active_slot(idx);
        }
        if new_hold.is_some() {
            self.publish_dirty = true;
            self.mark_exit_hold_slot(idx);
        }
    }
}
