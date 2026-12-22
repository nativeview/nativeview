//! `@keyframes` (`nv.res.animations`) state for [`crate::MotionDriver`]: one shared
//! [`KeyframePlayer`] per animated node plus its laid-out box size (percent translations).

use nativeview_abi::hash::HashMap;
use nativeview_compositor::StyleCascade;
use nativeview_engine::LayoutRect;
use crate::engine::{ChannelMask, ChannelValues, KeyframePlayer};
use crate::{Animations, MotionPreference};
use nativeview_store::{NodeId, NodeStore, ResourceId};

use super::cascade::resolve_motion_resources;

#[derive(Debug, Clone, Default)]
struct Entry {
    player: KeyframePlayer,
    size: [f32; 2],
}

/// Keyframe players of every node carrying `Motion::animations`.
#[derive(Debug, Clone, Default)]
pub(crate) struct KeyframeStore {
    nodes: HashMap<NodeId, Entry>,
    /// Nodes whose keyframe channels changed outside a frame step (resource redefinitions),
    /// flushed into the dirty lists by [`Self::flush_dirty`].
    pending: Vec<(NodeId, ChannelMask)>,
}

/// Pushes `id` into `paint_dirty` when `channels` holds a paint channel and into
/// `composite_dirty` when it holds `opacity` / `transform` (both for mixed sets).
fn push_dirty(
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

impl KeyframeStore {
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Whether channels recorded by [`Self::sync_all`] still wait for [`Self::flush_dirty`].
    #[inline]
    pub(crate) fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub(crate) fn is_running(&self) -> bool {
        self.nodes.values().any(|e| e.player.is_running())
    }

    /// Whether `id`'s keyframe animations are still running.
    pub(crate) fn is_running_node(&self, id: NodeId) -> bool {
        self.nodes.get(&id).is_some_and(|e| e.player.is_running())
    }

    pub(crate) fn untrack(&mut self, id: NodeId) {
        self.nodes.remove(&id);
    }

    pub(crate) fn retain_live(&mut self, store: &NodeStore) {
        self.nodes.retain(|&id, _| store.is_live(id));
    }

    /// Re-reads `id`'s animations from `anim_res` (no state change when the words are unchanged);
    /// returns the channels to repaint.
    pub(crate) fn sync_res(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        anim_res: ResourceId,
        pref: MotionPreference,
    ) -> ChannelMask {
        let words = (!anim_res.is_none())
            .then(|| store.resource::<Animations>(anim_res))
            .flatten()
            .map_or(&[][..], |v| v.words());
        if words.is_empty() && !self.nodes.contains_key(&id) {
            return ChannelMask::NONE;
        }
        let entry = self.nodes.entry(id).or_default();
        let before = entry.player.visible();
        let change = entry.player.set_words(words, pref);
        let after = entry.player.visible();
        if entry.player.is_empty() {
            self.nodes.remove(&id);
        }
        if change.moved { before.union(after) } else { change.ended }
    }

    /// Re-syncs every animated node after resource redefinitions or releases (no state change
    /// for nodes whose words are unchanged), recording the channels to repaint.
    pub(crate) fn sync_all(
        &mut self,
        store: &NodeStore,
        cascade: Option<&StyleCascade<'_>>,
        pref: MotionPreference,
    ) {
        for (&id, e) in &mut self.nodes {
            let (_, anim_res) = resolve_motion_resources(store, id, cascade);
            let words = (!anim_res.is_none())
                .then(|| store.resource::<Animations>(anim_res))
                .flatten()
                .map_or(&[][..], |v| v.words());
            let before = e.player.visible();
            if e.player.set_words(words, pref).moved {
                self.pending.push((id, before.union(e.player.visible())));
            }
        }
        self.nodes.retain(|_, e| !e.player.is_empty());
    }

    /// Moves channels recorded by [`Self::sync_all`] into the dirty lists.
    pub(crate) fn flush_dirty(&mut self, composite_dirty: &mut Vec<NodeId>, paint_dirty: &mut Vec<NodeId>) {
        let (mut c, mut p) = (Some(composite_dirty), Some(paint_dirty));
        for (id, channels) in self.pending.drain(..) {
            push_dirty(id, channels, &mut c, &mut p);
        }
    }

    /// Advances every running player by `dt_s` (zero allocations); returns whether any painted
    /// value changed.
    pub(crate) fn step(
        &mut self,
        dt_s: f32,
        mut composite_dirty: Option<&mut Vec<NodeId>>,
        mut paint_dirty: Option<&mut Vec<NodeId>>,
    ) -> bool {
        let mut changed = false;
        for (&id, e) in &mut self.nodes {
            let before = e.player.visible();
            if e.player.step(dt_s).moved {
                changed = true;
                push_dirty(id, before.union(e.player.visible()), &mut composite_dirty, &mut paint_dirty);
            }
        }
        changed
    }

    /// Re-resolves every player under `pref`; returns whether any painted value changed.
    pub(crate) fn set_preference(
        &mut self,
        pref: MotionPreference,
        mut composite_dirty: Option<&mut Vec<NodeId>>,
        mut paint_dirty: Option<&mut Vec<NodeId>>,
    ) -> bool {
        let mut changed = false;
        for (&id, e) in &mut self.nodes {
            let before = e.player.visible();
            let change = e.player.set_preference(pref);
            if change.moved {
                changed = true;
                push_dirty(id, before.union(e.player.visible()), &mut composite_dirty, &mut paint_dirty);
            }
        }
        changed
    }

    /// Records laid-out box sizes of nodes with percent translations; their transform is
    /// re-composited when the size changes.
    pub(crate) fn sync_layout(&mut self, layout_of: &dyn Fn(NodeId) -> Option<LayoutRect>, composite_dirty: &mut Vec<NodeId>) {
        for (&id, e) in &mut self.nodes {
            if !e.player.uses_box_size() {
                continue;
            }
            let size = layout_of(id).map_or([0.0; 2], |r| [r.width.max(0.0), r.height.max(0.0)]);
            if size != e.size {
                e.size = size;
                composite_dirty.push(id);
            }
        }
    }

    /// `base` with `id`'s keyframe values applied to the channels in `only`.
    #[inline]
    pub(crate) fn apply(&self, id: NodeId, base: ChannelValues, only: ChannelMask) -> Option<ChannelValues> {
        let e = self.nodes.get(&id)?;
        let (v, mask) = e.player.apply(base, e.size, only);
        (!mask.is_empty()).then_some(v)
    }

    /// Channels `id`'s animations currently write.
    #[inline]
    pub(crate) fn visible(&self, id: NodeId) -> ChannelMask {
        self.nodes.get(&id).map_or(ChannelMask::NONE, |e| e.player.visible())
    }
}
