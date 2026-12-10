//! Off-tick command draining (`Enter`, `Exit`, `CancelExit`, shared-element scrub / release)
//! for [`DeclarativeMotionTickHook`].

use std::sync::atomic::Ordering;

use nativeview_abi::NodeId;

use crate::engine::SettledGroups;
use crate::spring::MotionPreference;
use crate::table::{TransitionProperty, TransitionSpec};

use super::source::MotionSource;
use crate::pose::MotionPose;

use super::state::{hold_groups, pose_to_override, MotionCommand};
use super::DeclarativeMotionTickHook;

impl DeclarativeMotionTickHook {
    /// Moves the handle's queued commands into `command_scratch`; `false` when none were queued.
    fn take_queued_commands(&mut self) -> bool {
        if !self.shared.has_commands.swap(false, Ordering::AcqRel) {
            return false;
        }
        let mut cmds = self.shared.commands.lock().unwrap_or_else(|e| e.into_inner());
        self.command_scratch.append(&mut *cmds);
        true
    }

    /// Drops every command queued on the handle and not yet drained.
    pub(super) fn discard_queued_commands(&mut self) {
        let mut cmds = self.shared.commands.lock().unwrap_or_else(|e| e.into_inner());
        cmds.clear();
        self.shared.has_commands.store(false, Ordering::Release);
    }

    /// Applies queued commands with a `NodeStore` view: first the `Enter` / `Exit` commands a
    /// storeless tick deferred ([`Self::drain_storeless_commands`]), then newly queued ones.
    pub(super) fn drain_commands<S: MotionSource>(&mut self, src: &S) {
        self.command_scratch.clear();
        self.command_scratch.append(&mut self.store_commands);
        let _ = self.take_queued_commands();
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
                MotionCommand::CancelExit { node } => self.cancel_exit_on_node(node),
                // Applied after the next layout (or tick), like Skia: a scrub sent with the
                // event that navigates needs the flight that navigation's layout creates.
                MotionCommand::Projection(cmd) => self.pending_projection.push(cmd),
            }
        }
        self.command_scratch.clear();
    }

    /// Applies queued commands on a tick without a `NodeStore` (the C-ABI hook): projection
    /// scrubs / releases and `CancelExit` apply now; `Enter` / `Exit` read authored targets, so
    /// they wait in `store_commands` for the next commit, which applies them before anything
    /// queued later. `CancelExit` behind a deferred command for the same node waits with it to
    /// keep their order; one for any other node applies now.
    /// Deferred commands never ask for frames: the commit that applies them schedules one.
    pub(super) fn drain_storeless_commands(&mut self) {
        self.command_scratch.clear();
        if !self.take_queued_commands() {
            return;
        }
        for i in 0..self.command_scratch.len() {
            match self.command_scratch[i] {
                MotionCommand::Projection(cmd) => self.pending_projection.push(cmd),
                MotionCommand::CancelExit { node } if !self.store_commands.iter().any(|c| c.node() == Some(node)) => {
                    self.cancel_exit_on_node(node);
                }
                cmd => self.store_commands.push(cmd),
            }
        }
        self.command_scratch.clear();
    }

    /// Drops `node`'s active or held exit (`DeclarativeMotionHandle::cancel_exit`).
    fn cancel_exit_on_node(&mut self, node: NodeId) {
        let idx = node.index();
        if !self.slots.get(idx).and_then(Option::as_ref).is_some_and(|s| s.id == node) {
            return;
        }
        if let Some(hold) = self.take_exit_hold(idx) {
            self.emit_settled(node, hold_groups(Some(hold)), false);
        } else if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) {
            state.pending_exit_hold = None;
        }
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

#[cfg(test)]
mod tests {
    use nativeview_engine::FrameTickHook;

    use super::super::state::MotionCommand;
    use super::super::DeclarativeMotionTickHook;
    use crate::MotionPose;
    use nativeview_abi::NodeId;

    fn node(raw: u32) -> NodeId {
        NodeId::from_raw(raw).unwrap()
    }

    fn deferred(hook: &DeclarativeMotionTickHook) -> Vec<(&'static str, NodeId)> {
        hook.store_commands
            .iter()
            .map(|c| match *c {
                MotionCommand::Enter { node, .. } => ("enter", node),
                MotionCommand::Exit { node, .. } => ("exit", node),
                MotionCommand::CancelExit { node } => ("cancel", node),
                MotionCommand::Projection(_) => ("projection", NodeId::NULL),
            })
            .collect()
    }

    #[test]
    fn storeless_cancel_exit_waits_only_behind_its_own_nodes_commands() {
        let mut hook = DeclarativeMotionTickHook::new();
        let handle = hook.handle();
        handle.trigger_exit(node(4), MotionPose::default());
        handle.cancel_exit(node(9));
        handle.cancel_exit(node(4));
        hook.drain_storeless_commands();
        assert_eq!(deferred(&hook), [("exit", node(4)), ("cancel", node(4))], "node 9's cancel applies now");
    }

    #[test]
    fn scene_reset_drops_commands_deferred_from_the_previous_scene() {
        let mut hook = DeclarativeMotionTickHook::new();
        let handle = hook.handle();
        handle.trigger_enter(node(4), MotionPose::default());
        handle.trigger_exit(node(5), MotionPose::default());
        hook.drain_storeless_commands();
        assert_eq!(deferred(&hook).len(), 2);
        hook.on_scene_reset();
        assert!(deferred(&hook).is_empty(), "recycled ids of the next scene never receive them");
    }

    #[test]
    fn scene_reset_drops_commands_still_queued_on_the_handle() {
        let mut hook = DeclarativeMotionTickHook::new();
        let handle = hook.handle();
        handle.trigger_exit(node(5), MotionPose::default());
        handle.cancel_exit(node(6));
        hook.on_scene_reset();
        assert!(!hook.take_queued_commands(), "the old scene's queue never drains into the new one");
        hook.drain_storeless_commands();
        assert!(deferred(&hook).is_empty());

        // The handle keeps working for the new scene.
        handle.trigger_enter(node(5), MotionPose::default());
        hook.drain_storeless_commands();
        assert_eq!(deferred(&hook), [("enter", node(5))]);
    }
}
