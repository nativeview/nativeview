//! Presence exits (`nv.res.presence`) for [`crate::MotionDriver`]: an exiting node animates to
//! its exit pose under the exit spec and keeps painting it until removal; clearing the token
//! animates it back to its authored values (keeping spring velocity); a settled exit is reported
//! through [`nativeview_motion::settle_exit`].

use nativeview_abi::hash::HashMap;
use nativeview_backend_skia::TargetsOf;
use nativeview_motion::engine::{ChannelMask, ChannelValues};
use nativeview_motion::{
    read_presence_motion, resolve_transition_for, settle_exit, ExitToken, Motion, MotionPose,
    Transitions,
};
use nativeview_store::{NodeId, NodeStore};

use crate::{targets_values, MotionDriver};

#[derive(Debug, Clone, Copy)]
struct Exit {
    token: ExitToken,
    /// `None`: a keyframe exit on the node's `animations`.
    pose: Option<MotionPose>,
    /// Channels the exit pose sets (only these delay the settle report).
    mask: ChannelMask,
    reported: bool,
}

/// Exiting nodes of a [`MotionDriver`].
#[derive(Debug, Clone, Default)]
pub(crate) struct PresenceExits {
    nodes: HashMap<NodeId, Exit>,
}

impl PresenceExits {
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub(crate) fn untrack(&mut self, id: NodeId) {
        self.nodes.remove(&id);
    }

    pub(crate) fn retain_live(&mut self, store: &NodeStore) {
        self.nodes.retain(|&id, _| store.is_live(id));
    }

    /// The exit pose `id` holds, if it is exiting toward one.
    #[inline]
    pub(crate) fn pose(&self, id: NodeId) -> Option<MotionPose> {
        if self.nodes.is_empty() {
            return None;
        }
        self.nodes.get(&id).and_then(|e| e.pose)
    }

    /// `base` with `id`'s exit pose applied (the values an exiting node rests at).
    #[inline]
    pub(crate) fn apply(&self, id: NodeId, base: ChannelValues) -> ChannelValues {
        self.pose(id).map_or(base, |p| p.split(base).1)
    }
}

impl MotionDriver {
    /// Starts or cancels `id`'s presence exit when its `nv.res.presence` token changed.
    pub(crate) fn sync_presence(&mut self, store: &NodeStore, id: NodeId, targets: TargetsOf<'_>) {
        let presence = read_presence_motion(store, id).unwrap_or_default();
        let current = self.exits.nodes.get(&id).map(|e| e.token);
        match presence.exiting {
            Some(token) if current != Some(token) => {
                let pose = presence.exit.map(|(pose, _)| pose);
                let mask = pose.map_or(ChannelMask::NONE, MotionPose::channels);
                self.exits.nodes.insert(id, Exit { token, pose, mask, reported: false });
                if let Some((pose, spec)) = presence.exit {
                    let authored = targets_values(&targets(id));
                    let prev = self.last_target.get(&id).copied().unwrap_or(authored);
                    let channels = self.active.entry(id).or_default();
                    let current = channels.overlay(prev);
                    let (mask, end) = pose.split(authored);
                    channels.retarget(mask, true, &current, &end, |_| Some(spec), self.preference);
                    channels.clear_just_started();
                    if !channels.has_active() {
                        self.active.remove(&id);
                    }
                    // Only the exit channels jump to the pose: an authored change to another
                    // channel in the same commit still transitions in `sync`.
                    self.last_target.insert(id, pose.split(prev).1);
                }
                self.report_settled_exits();
            }
            None if current.is_some() => {
                self.exits.untrack(id);
                let authored = targets_values(&targets(id));
                let prev = self.last_target.insert(id, authored).unwrap_or(authored);
                let specs = store
                    .try_row::<Motion>(id)
                    .and_then(|m| store.resource::<Transitions>(m.transitions()));
                let spec = presence.return_spec();
                let channels = self.active.entry(id).or_default();
                let current = channels.overlay(prev);
                let mask = ChannelMask::differing(&current, &authored).union(channels.active_mask());
                channels.retarget(
                    mask,
                    true,
                    &current,
                    &authored,
                    |p| spec.or_else(|| specs.and_then(|s| resolve_transition_for(s.iter(), p))),
                    self.preference,
                );
                channels.clear_just_started();
                if !channels.has_active() {
                    self.active.remove(&id);
                }
            }
            _ => {}
        }
    }

    /// Reports every exit whose exit channels (or exit keyframes) stopped; other channels still
    /// animating on the node never delay it (no allocation).
    pub(crate) fn report_settled_exits(&mut self) {
        if self.exits.is_empty() {
            return;
        }
        let (active, keyframes) = (&self.active, &self.keyframes);
        for (&id, exit) in &mut self.exits.nodes {
            let moving = match exit.pose {
                Some(_) => active.get(&id).is_some_and(|c| !c.active_mask().and(exit.mask).is_empty()),
                None => keyframes.is_running_node(id),
            };
            if !exit.reported && !moving {
                exit.reported = true;
                settle_exit(exit.token);
            }
        }
    }
}
