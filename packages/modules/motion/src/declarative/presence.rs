//! Presence exits (`nv.res.presence`) for [`DeclarativeMotionTickHook`]: starts the exit when a
//! node's exit token appears, returns to the authored values (keeping spring velocity) when it is
//! cleared, and reports the settled exit through [`crate::settle_exit`].

use crate::engine::ChannelMask;
use crate::presence::settle_exit;

use super::source::MotionSource;
use super::state::hold_groups;
use super::DeclarativeMotionTickHook;

impl DeclarativeMotionTickHook {
    /// Applies slot `idx`'s current [`crate::PresenceMotion`] exit token.
    pub(crate) fn sync_presence<S: MotionSource>(&mut self, src: &S, idx: usize) {
        let Some(state) = self.slots.get(idx).and_then(Option::as_ref) else {
            return;
        };
        let id = state.id;
        let current = state.presence_exit;
        let presence = src.read_presence(id).unwrap_or_default();
        let pref = self.shared.preference();
        match presence.exiting {
            Some(token) if current != Some(token) => {
                let pose = presence.exit.map(|(pose, _)| pose);
                if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) {
                    state.presence_exit = Some(token);
                    state.presence_exit_reported = false;
                    state.presence_exit_keyframes = pose.is_none();
                    state.presence_exit_mask = pose.map_or(ChannelMask::NONE, |p| p.split(state.target).0);
                }
                if let Some((pose, spec)) = presence.exit {
                    self.start_exit_on_slot(idx, pose, |_| Some(spec), pref);
                }
                self.report_presence_exit(idx);
            }
            None if current.is_some() => {
                if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) {
                    state.presence_exit = None;
                    state.presence_exit_mask = ChannelMask::NONE;
                    state.presence_exit_keyframes = false;
                }
                let spec = presence.return_spec();
                self.return_from_exit(src, idx, |p| spec.or_else(|| src.resolve_spec(id, p)));
            }
            _ => {}
        }
    }

    /// Animates slot `idx` from its presented (exiting) values back to its authored values,
    /// retargeting in-flight springs with their velocity.
    fn return_from_exit<S: MotionSource>(
        &mut self,
        src: &S,
        idx: usize,
        resolve: impl Fn(crate::TransitionProperty) -> Option<crate::TransitionSpec>,
    ) {
        let Some((id, cur)) = self.slots.get(idx).and_then(Option::as_ref).map(|s| (s.id, s.current_values())) else {
            return;
        };
        let mut cancelled = hold_groups(self.take_exit_hold(idx));
        let pref = self.shared.preference();
        let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) else {
            return;
        };
        let dst = src.read_targets(id);
        state.target = dst;
        let mask = ChannelMask::differing(&cur, &dst).union(state.channels.active_mask());
        let out = state.channels.retarget(mask, true, &cur, &dst, resolve, pref);
        cancelled.merge(out.cancelled);
        let has_active = state.has_active();
        self.emit_settled(id, cancelled, false);
        self.publish_dirty = true;
        if has_active {
            self.mark_active_slot(idx);
        } else {
            self.clear_active_slot(idx);
        }
    }

    /// Reports slot `idx`'s presence exit once it has settled.
    pub(super) fn report_presence_exit(&mut self, idx: usize) {
        let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) else {
            return;
        };
        if let Some(token) = state.settled_presence_exit() {
            state.presence_exit_reported = true;
            settle_exit(token);
        }
    }

    /// Promotes any in-flight `pending_exit_hold` to `exit_hold` when `snap_node` clears active
    /// channels (single-frame `suppress_transitions`), subtracts held groups from `settled`, and
    /// fires `settle_exit` so presence exits are never orphaned.
    pub(super) fn finish_snapped_presence_exit(
        &mut self,
        idx: usize,
        settled: &mut crate::engine::SettledGroups,
    ) {
        let promoted = self.slots.get_mut(idx).and_then(Option::as_mut).and_then(|state| {
            let exit_pose = state.pending_exit_hold.take()?;
            let hold = super::state::pose_to_override(state.id, exit_pose);
            if hold.mask == 0 {
                return None;
            }
            state.exit_hold = Some(hold);
            Some(hold)
        });
        if let Some(hold) = promoted {
            let held = hold_groups(Some(hold));
            settled.visual &= !held.visual;
            settled.text &= !held.text;
            settled.transform &= !held.transform;
            self.publish_dirty = true;
            self.mark_exit_hold_slot(idx);
        }
        self.report_presence_exit(idx);
    }
}
