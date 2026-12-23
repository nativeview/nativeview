//! `@keyframes` (`nv.res.animations`) and `@starting-style` (`nv.res.starting_pose`) tracking for
//! [`DeclarativeMotionTickHook`]: per-slot [`crate::engine::KeyframePlayer`] sync on commit,
//! resource redefinition, and reduced-motion changes, plus frame-0 mount entry.

use nativeview_abi::NodeId;

use crate::engine::{ChannelMask, KeyframeChange};
use crate::spring::MotionPreference;

use super::source::MotionSource;
use super::DeclarativeMotionTickHook;

impl DeclarativeMotionTickHook {
    fn set_keyframe_slot(&mut self, idx: usize, member: bool) {
        let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) else {
            return;
        };
        if state.in_keyframe_list == member {
            return;
        }
        state.in_keyframe_list = member;
        if member {
            self.keyframe_slots.push(idx);
        } else if let Some(pos) = self.keyframe_slots.iter().position(|&s| s == idx) {
            self.keyframe_slots.swap_remove(pos);
        }
    }

    /// Applies a [`KeyframeChange`] of slot `idx`: settles ended channels, updates list
    /// membership, and requests a publish.
    fn apply_keyframe_change(&mut self, idx: usize, change: KeyframeChange) {
        let Some(state) = self.slots.get(idx).and_then(Option::as_ref) else {
            return;
        };
        let (id, has_player, has_active) = (state.id, !state.keyframes.is_empty(), state.has_active());
        if change.moved {
            self.publish_dirty = true;
        }
        self.emit_settled(id, change.ended.groups(), false);
        self.set_keyframe_slot(idx, has_player);
        if has_active {
            self.mark_active_slot(idx);
        } else {
            self.clear_active_slot(idx);
        }
        self.report_presence_exit(idx);
    }

    /// Re-reads slot `idx`'s `nv.res.animations` words (0 allocations when unchanged), returning
    /// the channels whose visible keyframe values changed or ended.
    pub(crate) fn sync_keyframes<S: MotionSource>(&mut self, src: &S, idx: usize) -> ChannelMask {
        let pref = self.shared.preference();
        let Some(id) = self.slots.get(idx).and_then(Option::as_ref).map(|s| s.id) else {
            return ChannelMask::NONE;
        };
        let mut words = core::mem::take(&mut self.animation_words);
        src.read_animations_into(id, &mut words);
        let outcome = self.slots.get_mut(idx).and_then(Option::as_mut).map(|s| {
            let before = s.keyframes.visible();
            let change = s.keyframes.set_words(&words, pref);
            let after = s.keyframes.visible();
            let dirty = if change.moved { before.union(after) } else { change.ended };
            (change, dirty)
        });
        self.animation_words = words;
        if let Some((change, dirty)) = outcome {
            self.apply_keyframe_change(idx, change);
            dirty
        } else {
            ChannelMask::NONE
        }
    }

    /// Re-reads every tracked keyframe slot after in-place resource redefinitions.
    pub(super) fn refresh_all_keyframes<S: MotionSource>(&mut self, src: &S) {
        self.refresh_all_keyframes_with(src, |_, _| {});
    }

    /// Re-reads every tracked keyframe slot, notifying `on_change(id, dirty_channels)` for slots
    /// whose visible keyframe channels changed.
    pub(crate) fn refresh_all_keyframes_with<S: MotionSource>(
        &mut self,
        src: &S,
        mut on_change: impl FnMut(NodeId, ChannelMask),
    ) {
        for i in (0..self.keyframe_slots.len()).rev() {
            let Some(&idx) = self.keyframe_slots.get(i) else {
                continue;
            };
            let Some(id) = self.slots.get(idx).and_then(Option::as_ref).map(|s| s.id) else {
                continue;
            };
            let dirty = self.sync_keyframes(src, idx);
            if !dirty.is_empty() {
                on_change(id, dirty);
            }
        }
    }

    /// Re-resolves every keyframe slot under `pref` (`prefers-reduced-motion` toggled).
    pub(super) fn sync_keyframe_preference(&mut self, pref: MotionPreference) {
        let _ = self.sync_keyframe_preference_with(pref, |_, _| {});
    }

    /// Re-resolves every keyframe slot under `pref`, notifying `on_change(id, dirty_channels)`.
    pub(super) fn sync_keyframe_preference_with(
        &mut self,
        pref: MotionPreference,
        mut on_change: impl FnMut(NodeId, ChannelMask),
    ) -> bool {
        let mut changed = false;
        for i in (0..self.keyframe_slots.len()).rev() {
            let Some(&idx) = self.keyframe_slots.get(i) else {
                continue;
            };
            let outcome = self.slots.get_mut(idx).and_then(Option::as_mut).map(|s| {
                let before = s.keyframes.visible();
                let change = s.keyframes.set_preference(pref);
                let after = s.keyframes.visible();
                (s.id, change, before.union(after))
            });
            if let Some((id, change, mask)) = outcome {
                self.apply_keyframe_change(idx, change);
                if change.moved {
                    changed = true;
                    on_change(id, mask);
                }
            }
        }
        changed
    }

    /// Frame-0 `@starting-style` entry: a node created with a starting pose starts its enter
    /// transition in the same commit, so its first published frame already shows the pose.
    pub(crate) fn start_mount_entry<S: MotionSource>(&mut self, src: &S, idx: usize) {
        let Some(id) = self.slots.get(idx).and_then(Option::as_ref).map(|s| s.id) else {
            return;
        };
        if let Some(pose) = src.read_starting_pose(id) {
            let pref = self.shared.preference();
            let enter = src.read_presence(id).and_then(|p| p.enter);
            self.start_enter_on_slot(src, idx, pose, |p| enter.or_else(|| src.resolve_spec(id, p)), pref);
        }
    }

    /// Whether a keyframe slot resolves percent translations against its laid-out box.
    pub(super) fn keyframes_use_box_size(&self) -> bool {
        self.keyframe_slots.iter().any(|&idx| {
            self.slots
                .get(idx)
                .and_then(Option::as_ref)
                .is_some_and(|s| s.keyframes.uses_box_size())
        })
    }
}
