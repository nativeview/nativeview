//! Recursive internal tree operations for [`super::state::DockTreeState`].

use std::hash::Hash;
use std::mem;

use nativeview_abi::hash::HashSet;
use nativeview_primitives::SplitSide;
use nativeview_tables::tables::Side;

use super::node::{DockGroup, DockGroupId, DockNode, DockPanel, DockSplit, DockSplitId, axis_of, split_side};

impl<K> DockNode<K> {
    /// Calls `visit` for each group, from the leading to the trailing one.
    pub(super) fn each_group<'a>(&'a self, visit: &mut impl FnMut(&'a DockGroup<K>)) {
        match self {
            Self::Group(group) => visit(group),
            Self::Split(split) => {
                split.first.each_group(visit);
                split.second.each_group(visit);
            }
        }
    }

    pub(super) fn each_group_mut(&mut self, visit: &mut impl FnMut(&mut DockGroup<K>)) {
        match self {
            Self::Group(group) => visit(group),
            Self::Split(split) => {
                split.first.each_group_mut(visit);
                split.second.each_group_mut(visit);
            }
        }
    }

    /// Calls `visit` for each split, an outer one before those inside it.
    pub(super) fn each_split<'a>(&'a self, visit: &mut impl FnMut(&'a DockSplit<K>)) {
        if let Self::Split(split) = self {
            visit(split);
            split.first.each_split(visit);
            split.second.each_split(visit);
        }
    }

    /// The leading group.
    pub(super) fn first_group(&self) -> &DockGroup<K> {
        match self {
            Self::Group(group) => group,
            Self::Split(split) => split.first.first_group(),
        }
    }

    pub(super) fn is_collapsed(&self) -> bool {
        match self {
            Self::Group(group) => group.collapsed,
            Self::Split(split) => split.first.is_collapsed() && split.second.is_collapsed(),
        }
    }

    pub(super) fn depth(&self) -> usize {
        match self {
            Self::Group(_) => 0,
            Self::Split(split) => 1 + split.first.depth().max(split.second.depth()),
        }
    }

    pub(super) fn depth_of(&self, target: DockGroupId) -> Option<usize> {
        match self {
            Self::Group(group) => (group.id == target).then_some(0),
            Self::Split(split) => {
                let inner = split.first.depth_of(target).or_else(|| split.second.depth_of(target));
                inner.map(|depth| depth + 1)
            }
        }
    }

    /// How deep `target` is once the group `removed` is gone.
    pub(super) fn depth_without(&self, removed: DockGroupId, target: DockGroupId) -> Option<usize> {
        match self {
            Self::Group(group) => (group.id == target).then_some(0),
            Self::Split(split) => {
                let is_removed =
                    |node: &Self| matches!(node, Self::Group(group) if group.id == removed);
                if is_removed(&split.first) {
                    return split.second.depth_without(removed, target);
                }
                if is_removed(&split.second) {
                    return split.first.depth_without(removed, target);
                }
                let first = split.first.depth_without(removed, target);
                first.or_else(|| split.second.depth_without(removed, target)).map(|depth| depth + 1)
            }
        }
    }

    pub(super) fn group(&self, id: DockGroupId) -> Option<&DockGroup<K>> {
        match self {
            Self::Group(group) => (group.id == id).then_some(group),
            Self::Split(split) => split.first.group(id).or_else(|| split.second.group(id)),
        }
    }

    pub(super) fn group_mut(&mut self, id: DockGroupId) -> Option<&mut DockGroup<K>> {
        match self.group_node_mut(id)? {
            Self::Group(group) => Some(group),
            Self::Split(_) => None,
        }
    }

    fn group_node_mut(&mut self, id: DockGroupId) -> Option<&mut Self> {
        if let Self::Group(group) = &*self {
            return (group.id == id).then_some(self);
        }
        let Self::Split(split) = self else {
            return None;
        };
        match split.first.group_node_mut(id) {
            Some(node) => Some(node),
            None => split.second.group_node_mut(id),
        }
    }

    pub(super) fn split(&self, id: DockSplitId) -> Option<&DockSplit<K>> {
        let Self::Split(split) = self else {
            return None;
        };
        if split.id == id {
            return Some(split);
        }
        split.first.split(id).or_else(|| split.second.split(id))
    }

    pub(super) fn split_mut(&mut self, id: DockSplitId) -> Option<&mut DockSplit<K>> {
        let Self::Split(split) = self else {
            return None;
        };
        if split.id == id {
            return Some(split);
        }
        match split.first.split_mut(id) {
            Some(found) => Some(found),
            None => split.second.split_mut(id),
        }
    }

    pub(super) fn find_panel(&self, panel: &K) -> Option<(DockGroupId, usize)>
    where
        K: Eq,
    {
        match self {
            Self::Group(group) => {
                let at = group.panels.iter().position(|p| p.id == *panel)?;
                Some((group.id, at))
            }
            Self::Split(split) => {
                split.first.find_panel(panel).or_else(|| split.second.find_panel(panel))
            }
        }
    }

    /// Puts `self` at `edge` of `other`, in a new split where it has `share` of the space.
    pub(super) fn beside(self, edge: Side, other: Self, id: DockSplitId, share: f32) -> Self {
        let (ratio, first, second) = match split_side(edge) {
            SplitSide::First => (share, self, other),
            SplitSide::Second => (1.0 - share, other, self),
        };
        Self::Split(DockSplit {
            id,
            orientation: axis_of(edge),
            ratio,
            default_ratio: ratio,
            first: Box::new(first),
            second: Box::new(second),
        })
    }

    /// Replaces the group `target` with the split that `make` builds from it.
    pub(super) fn split_group(
        &mut self,
        target: DockGroupId,
        make: impl FnOnce(Self) -> Self,
    ) -> bool {
        let Some(node) = self.group_node_mut(target) else {
            return false;
        };
        let group = mem::replace(node, Self::vacant());
        *node = make(group);
        true
    }

    /// Takes `panel` out of its group. A group without panels goes, and its neighbour gets its place.
    pub(super) fn take_panel(&mut self, panel: &K) -> Option<Taken<K>>
    where
        K: Eq,
    {
        let split = match self {
            Self::Group(group) => {
                let at = group.panels.iter().position(|p| p.id == *panel)?;
                let taken = group.panels.remove(at);
                if group.panels.is_empty() {
                    return Some(Taken::Last(taken));
                }
                if group.active > at || group.active == group.panels.len() {
                    group.active -= 1;
                }
                return Some(Taken::One(taken));
            }
            Self::Split(split) => split,
        };
        let (taken, neighbour) = match split.first.take_panel(panel) {
            Some(taken) => (taken, &mut split.second),
            None => (split.second.take_panel(panel)?, &mut split.first),
        };
        if let Taken::Last(taken) = taken {
            let neighbour = mem::replace(&mut **neighbour, Self::vacant());
            *self = neighbour;
            return Some(Taken::One(taken));
        }
        Some(taken)
    }

    /// Stands in for a node while it moves within the tree.
    const fn vacant() -> Self {
        Self::Group(DockGroup::new(DockGroupId(0), Vec::new()))
    }

    /// Leaves out panels that are in `seen` already.
    pub(super) fn without_duplicates(self, seen: &mut HashSet<K>) -> Option<Self>
    where
        K: Clone + Eq + Hash,
    {
        match self {
            Self::Group(mut group) => {
                group.panels.retain(|panel| seen.insert(panel.id.clone()));
                let last = group.panels.len().checked_sub(1)?;
                group.active = group.active.min(last);
                Some(Self::Group(group))
            }
            Self::Split(split) => {
                let first = split.first.without_duplicates(seen);
                let second = split.second.without_duplicates(seen);
                match (first, second) {
                    (Some(first), Some(second)) => Some(Self::Split(DockSplit {
                        first: Box::new(first),
                        second: Box::new(second),
                        ..split
                    })),
                    (only, None) | (None, only) => only,
                }
            }
        }
    }

    /// Turns what is deeper than `max_depth` into one group with all of its panels.
    pub(super) fn with_max_depth(self, max_depth: usize) -> Self {
        if self.depth() <= max_depth {
            return self;
        }
        match self {
            Self::Split(split) if max_depth > 0 => Self::Split(DockSplit {
                first: Box::new(split.first.with_max_depth(max_depth - 1)),
                second: Box::new(split.second.with_max_depth(max_depth - 1)),
                ..split
            }),
            node => {
                let mut panels = Vec::new();
                node.into_panels(&mut panels);
                Self::Group(DockGroup::new(DockGroupId(1), panels))
            }
        }
    }

    fn into_panels(self, out: &mut Vec<DockPanel<K>>) {
        match self {
            Self::Group(group) => out.extend(group.panels),
            Self::Split(split) => {
                split.first.into_panels(out);
                split.second.into_panels(out);
            }
        }
    }

    pub(super) fn renumber(&mut self, next_group: &mut u32, next_split: &mut u32) {
        match self {
            Self::Group(group) => {
                group.id = DockGroupId(*next_group);
                // It names a split by its old number.
                group.folded_by = None;
                *next_group += 1;
            }
            Self::Split(split) => {
                split.id = DockSplitId(*next_split);
                *next_split += 1;
                split.first.renumber(next_group, next_split);
                split.second.renumber(next_group, next_split);
            }
        }
    }
}

/// A panel that [`DockNode::take_panel`] took out.
pub(super) enum Taken<K> {
    /// The place it was in is valid.
    One(DockPanel<K>),
    /// It was the last one of the group, which has to go.
    Last(DockPanel<K>),
}
