//! Pure, `wasm32`-clean binary-tree docking state machine ([`DockTreeState`]).
//!
//! Tree invariants maintained by every mutating operation:
//! - Every [`DockNode::Group`] owns at least one [`DockPanel`] and `active < panels.len()`.
//! - Every [`DockNode::Split`] ratio is finite and clamped to `[MIN_SPLIT_RATIO, MAX_SPLIT_RATIO]`.
//! - Every [`DockGroupId`], [`DockSplitId`], and panel key `K` is unique across the tree.
//! - Tree nesting depth never exceeds [`MAX_DOCK_DEPTH`].
//! - Removing the last panel from a group removes the group and its parent split, so no empty
//!   leaves or single-child splits can ever exist.

use std::hash::Hash;
use std::mem;

use nativeview_abi::hash::HashSet;
use nativeview_primitives::SplitSide;
use nativeview_tables::tables::Side;

use crate::focus::Orientation;

use super::config::DockSizeConstraints;
use super::node::{DockGroup, DockGroupId, DockNode, DockPanel, DockSplit, DockSplitId, DockZone, MAX_DOCK_DEPTH, axis_of, clamp_ratio, split_side};
use super::ops::Taken;

/// What a panel gets of the dock that takes a whole side of it.
const EDGE_SHARE: f32 = 0.25;

/// Complete binary docking tree state with auto-collapsing invariants and binary persistence.
#[derive(Debug, Clone, PartialEq)]
pub struct DockTreeState<K: Clone + Eq + 'static> {
    root: Option<DockNode<K>>,
    next_group_id: u32,
    next_split_id: u32,
    maximized_group: Option<DockGroupId>,
}

impl<K: Clone + Eq + 'static> Default for DockTreeState<K> {
    #[inline]
    fn default() -> Self {
        Self::empty()
    }
}

impl<K: Clone + Eq + 'static> DockTreeState<K> {
    pub(super) const fn from_decoded(
        root: Option<DockNode<K>>,
        next_group_id: u32,
        next_split_id: u32,
        maximized_group: Option<DockGroupId>,
    ) -> Self {
        Self {
            root,
            next_group_id,
            next_split_id,
            maximized_group,
        }
    }

    /// Creates an empty dock tree containing zero groups.
    #[inline]
    pub const fn empty() -> Self {
        Self {
            root: None,
            next_group_id: 1,
            next_split_id: 1,
            maximized_group: None,
        }
    }

    /// Creates a dock tree with a single tabbed group containing deduplicated `panels`.
    pub fn single(panels: Vec<DockPanel<K>>) -> Self
    where
        K: Hash,
    {
        let mut seen = HashSet::with_capacity_and_hasher(panels.len(), Default::default());
        let mut deduped: Vec<DockPanel<K>> = Vec::with_capacity(panels.len());
        for p in panels {
            if seen.insert(p.id.clone()) {
                deduped.push(p);
            }
        }
        if deduped.is_empty() {
            return Self::empty();
        }
        Self {
            root: Some(DockNode::Group(DockGroup::new(DockGroupId(1), deduped))),
            next_group_id: 2,
            next_split_id: 1,
            maximized_group: None,
        }
    }

    /// Composes `first` and `second` across a split along `orientation` at `ratio`, renumbering
    /// internal group/split IDs uniquely, stripping duplicate panel IDs in `second`, and clamping
    /// subtree nesting so total depth never exceeds [`MAX_DOCK_DEPTH`].
    pub fn split(
        orientation: Orientation,
        ratio: f32,
        first: Self,
        mut second: Self,
    ) -> Self
    where
        K: Hash,
    {
        let Some(first_root) = first.root else {
            second.maximized_group = None;
            return second;
        };
        let Some(sec_root) = second.root.take() else {
            return Self {
                root: Some(first_root),
                next_group_id: first.next_group_id,
                next_split_id: first.next_split_id,
                maximized_group: None,
            };
        };
        let mut seen: HashSet<K> = HashSet::default();
        first_root.each_group(&mut |group| seen.extend(group.panels.iter().map(|p| p.id.clone())));
        let Some(second_root) = sec_root.without_duplicates(&mut seen) else {
            return Self {
                root: Some(first_root),
                next_group_id: first.next_group_id,
                next_split_id: first.next_split_id,
                maximized_group: None,
            };
        };
        let ratio = clamp_ratio(ratio);
        let mut root = DockNode::Split(DockSplit {
            id: DockSplitId(1),
            orientation,
            ratio,
            default_ratio: ratio,
            first: Box::new(first_root.with_max_depth(MAX_DOCK_DEPTH - 1)),
            second: Box::new(second_root.with_max_depth(MAX_DOCK_DEPTH - 1)),
        });
        let (mut next_group_id, mut next_split_id) = (1, 1);
        root.renumber(&mut next_group_id, &mut next_split_id);
        Self { root: Some(root), next_group_id, next_split_id, maximized_group: None }
    }

    fn alloc_group_id(&mut self) -> DockGroupId {
        let root = self.root.as_ref();
        let (id, next) = free_id(self.next_group_id, |id| {
            root.is_some_and(|root| root.group(DockGroupId(id)).is_some())
        });
        self.next_group_id = next;
        DockGroupId(id)
    }

    fn alloc_split_id(&mut self) -> DockSplitId {
        let root = self.root.as_ref();
        let (id, next) = free_id(self.next_split_id, |id| {
            root.is_some_and(|root| root.split(DockSplitId(id)).is_some())
        });
        self.next_split_id = next;
        DockSplitId(id)
    }

    /// Root node of the dock tree, or `None` when empty.
    #[inline]
    pub fn root(&self) -> Option<&DockNode<K>> {
        self.root.as_ref()
    }

    /// Current nesting depth of the dock tree (`0` for empty or a single group).
    #[inline]
    pub fn depth(&self) -> usize {
        self.root.as_ref().map_or(0, DockNode::depth)
    }

    /// Currently maximized [`DockGroupId`], if any.
    #[inline]
    pub const fn maximized_group(&self) -> Option<DockGroupId> {
        self.maximized_group
    }

    /// Total number of leaf tab groups in the tree.
    pub fn group_count(&self) -> usize {
        self.count(|_| 1)
    }

    /// Total number of panels across all groups.
    pub fn panel_count(&self) -> usize {
        self.count(|group| group.panels.len())
    }

    fn count(&self, of: impl Fn(&DockGroup<K>) -> usize) -> usize {
        let mut sum = 0;
        if let Some(root) = &self.root {
            root.each_group(&mut |group| sum += of(group));
        }
        sum
    }

    /// Locates `panel_id`, returning its `(DockGroupId, tab_index)`.
    pub fn find_panel(&self, panel_id: &K) -> Option<(DockGroupId, usize)> {
        self.root.as_ref()?.find_panel(panel_id)
    }

    /// Returns the group `group_id`.
    pub fn group(&self, group_id: DockGroupId) -> Option<&DockGroup<K>> {
        self.root.as_ref()?.group(group_id)
    }

    fn group_mut(&mut self, group_id: DockGroupId) -> Option<&mut DockGroup<K>> {
        self.root.as_mut()?.group_mut(group_id)
    }

    /// Returns the split `split_id`.
    pub fn split_at(&self, split_id: DockSplitId) -> Option<&DockSplit<K>> {
        self.root.as_ref()?.split(split_id)
    }

    /// Returns the active panel id of `group_id`.
    pub fn active_panel(&self, group_id: DockGroupId) -> Option<&K> {
        let group = self.group(group_id)?;
        group.panels.get(group.active).map(|p| &p.id)
    }

    /// Returns the current ratio of split `split_id`.
    pub fn split_ratio(&self, split_id: DockSplitId) -> Option<f32> {
        self.split_at(split_id).map(|split| split.ratio)
    }

    /// Returns the constraints set for `group_id` itself.
    pub fn group_constraints(&self, group_id: DockGroupId) -> DockSizeConstraints {
        self.group(group_id).map_or(DockSizeConstraints::NONE, |group| group.constraints)
    }

    /// Sets the constraints of `group_id`. They add to those of its panels. Returns `true` if they changed.
    pub fn set_group_constraints(&mut self, group_id: DockGroupId, constraints: DockSizeConstraints) -> bool {
        let next = DockSizeConstraints::NONE.merge(constraints);
        self.group_mut(group_id).is_some_and(|group| replace(&mut group.constraints, next))
    }

    /// Whether `group_id` is folded to its spine.
    pub fn is_group_collapsed(&self, group_id: DockGroupId) -> bool {
        self.group(group_id).is_some_and(|group| group.collapsed)
    }

    /// The groups that are folded, in the order of the tree.
    pub(super) fn folded(&self) -> Vec<DockGroupId> {
        let mut folded = Vec::new();
        if let Some(root) = &self.root {
            root.each_group(&mut |group| folded.extend(group.collapsed.then_some(group.id)));
        }
        folded
    }

    /// The titles of the panels beside `split_id` that are folded with their whole side, or `None` if no side is.
    pub(super) fn folded_titles(&self, split_id: DockSplitId) -> Option<String> {
        let split = self.split_at(split_id)?;
        let mut panels = Vec::new();
        for side in [&split.first, &split.second] {
            if side.is_collapsed() {
                side.each_group(&mut |group| panels.extend(&group.panels));
            }
        }
        (!panels.is_empty()).then(|| titles(panels))
    }

    /// Folds `group_id` to its spine. The ratio of its split stays for when it opens again. Returns `true` if it was
    /// open.
    pub fn collapse_group(&mut self, group_id: DockGroupId) -> bool {
        let is_new = self.group_mut(group_id).is_some_and(|group| group.fold(None));
        if is_new && self.maximized_group == Some(group_id) {
            self.maximized_group = None;
        }
        is_new
    }

    /// Opens `group_id` where it was. Returns `true` if it was folded.
    pub fn uncollapse_group(&mut self, group_id: DockGroupId) -> bool {
        self.group_mut(group_id).is_some_and(DockGroup::open)
    }

    /// Whether every group on `side` of `split_id` is folded.
    pub fn is_side_collapsed(&self, split_id: DockSplitId, side: SplitSide) -> bool {
        self.split_at(split_id).is_some_and(|split| split.side(side).is_collapsed())
    }

    /// Folds or opens `side` of `split_id`, and calls `changed` for each group that was not like that. Groups that were
    /// folded before their side was stay folded when it opens.
    pub fn set_side_collapsed(
        &mut self,
        split_id: DockSplitId,
        side: SplitSide,
        collapsed: bool,
        mut changed: impl FnMut(DockGroupId),
    ) {
        let split = self.root.as_mut().and_then(|root| root.split_mut(split_id));
        let node = split.map(|split| match side {
            SplitSide::First => &mut split.first,
            SplitSide::Second => &mut split.second,
        });
        let Some(node) = node else {
            return;
        };
        let (mut is_partly_folded, mut has_folded) = (false, false);
        node.each_group(&mut |group| {
            is_partly_folded |= group.collapsed;
            has_folded |= group.folded_by == Some(split_id);
        });
        node.each_group_mut(&mut |group| {
            let is_new = if collapsed {
                group.fold(is_partly_folded.then_some(split_id))
            } else {
                (!has_folded || group.folded_by == Some(split_id)) && group.open()
            };
            if is_new {
                changed(group.id);
            }
        });
    }

    /// Selects tab `index` inside `group_id`. Returns `true` if active tab changed.
    pub fn select_tab(&mut self, group_id: DockGroupId, index: usize) -> bool {
        self.group_mut(group_id)
            .is_some_and(|group| index < group.panels.len() && replace(&mut group.active, index))
    }

    /// Activates the tab owning `panel_id`. Returns `true` if the active tab changed.
    pub fn activate_panel(&mut self, panel_id: &K) -> bool {
        let Some((gid, idx)) = self.find_panel(panel_id) else {
            return false;
        };
        self.select_tab(gid, idx)
    }

    /// Reorders a tab within `group_id` from `from` to `to`, keeping the previously active panel
    /// selected.
    pub fn reorder_tab(&mut self, group_id: DockGroupId, from: usize, to: usize) -> bool {
        let Some(DockGroup { panels, active, .. }) = self.group_mut(group_id) else {
            return false;
        };
        if from >= panels.len() || to >= panels.len() || from == to {
            return false;
        }
        let panel = panels.remove(from);
        panels.insert(to, panel);
        *active = if *active == from {
            to
        } else if from < *active && *active <= to {
            *active - 1
        } else if to <= *active && *active < from {
            *active + 1
        } else {
            *active
        };
        true
    }

    /// Adds a new unique `panel` into `target_group` at `zone`, returning the [`DockGroupId`] that
    /// now owns `panel` (or `None` if `panel.id` already exists, `target_group` was not found, or
    /// splitting would exceed [`MAX_DOCK_DEPTH`]).
    ///
    /// The panel can be seen afterwards: a folded `target_group` opens for a new tab, and a new group ends a maximized
    /// one.
    pub fn add_panel(
        &mut self,
        target_group: DockGroupId,
        panel: DockPanel<K>,
        zone: DockZone,
    ) -> Option<DockGroupId> {
        if self.find_panel(&panel.id).is_some() {
            return None;
        }
        if self.root.is_none() {
            let id = self.alloc_group_id();
            self.root = Some(DockNode::Group(DockGroup::new(id, vec![panel])));
            return Some(id);
        }
        let Some(edge) = zone.edge() else {
            let group = self.group_mut(target_group)?;
            group.panels.push(panel);
            group.active = group.panels.len() - 1;
            group.open();
            if self.maximized_group != Some(target_group) {
                self.maximized_group = None;
            }
            return Some(target_group);
        };
        if self.root.as_ref()?.depth_of(target_group)? >= MAX_DOCK_DEPTH {
            return None;
        }
        let (group_id, split_id) = (self.alloc_group_id(), self.alloc_split_id());
        self.maximized_group = None;
        let is_added = self.root.as_mut()?.split_group(target_group, |existing| {
            let incoming = DockNode::Group(DockGroup::new(group_id, vec![panel]));
            incoming.beside(edge, existing, split_id, 0.5)
        });
        is_added.then_some(group_id)
    }

    /// Moves an existing `panel_id` to `target_group` at `zone`, removing a source group that has
    /// no more panels. Rejects splits that would exceed [`MAX_DOCK_DEPTH`] without mutating the tree.
    pub fn move_panel(&mut self, panel_id: &K, target_group: DockGroupId, zone: DockZone) -> bool {
        let Some((src_group, src_idx)) = self.find_panel(panel_id) else {
            return false;
        };
        let is_last = self.group(src_group).is_some_and(|group| group.panels.len() == 1);
        let is_inside = src_group == target_group;
        if is_inside && zone == DockZone::Center {
            return self.select_tab(src_group, src_idx);
        }
        if is_inside && is_last {
            return false;
        }
        let Some(root) = self.root.as_ref() else {
            return false;
        };
        let depth =
            if is_last { root.depth_without(src_group, target_group) } else { root.depth_of(target_group) };
        if depth.is_none_or(|depth| zone != DockZone::Center && depth >= MAX_DOCK_DEPTH) {
            return false;
        }
        self.take_panel(panel_id)
            .is_some_and(|panel| self.add_panel(target_group, panel, zone).is_some())
    }

    /// Lets `panel_id` and `with` change places. Each one is in front in its new group, and the group that `panel_id` gets
    /// into opens. Sizes stay with the places, and the minimums of a panel go along with it. Returns `false` for two
    /// panels of one group: [`Self::reorder_tab`] is for these.
    pub fn swap_panels(&mut self, panel_id: &K, with: &K) -> bool {
        let (Some((from, at)), Some((to, to_at))) = (self.find_panel(panel_id), self.find_panel(with)) else {
            return false;
        };
        if from == to {
            return false;
        }
        let Some(panel) = self.group(from).and_then(|group| group.panels.get(at)).cloned() else {
            return false;
        };
        let Some(target) = self.group_mut(to) else {
            return false;
        };
        let other = mem::replace(&mut target.panels[to_at], panel);
        target.active = to_at;
        target.open();
        if let Some(source) = self.group_mut(from) {
            source.panels[at] = other;
            source.active = at;
        }
        self.maximized_group = self.maximized_group.filter(|&id| id == to);
        true
    }

    /// Gives `panel_id` the whole side of the dock at `edge`, where [`Side::Left`] is the leading one: a quarter of the
    /// dock. Changes nothing and returns `false` for
    /// the only panel, for one that has this side already, and where the tree would get deeper than
    /// [`MAX_DOCK_DEPTH`].
    pub fn move_panel_to_edge(&mut self, panel_id: &K, edge: Side) -> bool {
        if self.has_edge(panel_id, edge) {
            return false;
        }
        let mut next = self.clone();
        let Some(panel) = next.take_panel(panel_id) else {
            return false;
        };
        let (group_id, split_id) = (next.alloc_group_id(), next.alloc_split_id());
        let Some(rest) = next.root.take().filter(|rest| rest.depth() < MAX_DOCK_DEPTH) else {
            return false;
        };
        let group = DockNode::Group(DockGroup::new(group_id, vec![panel]));
        next.root = Some(group.beside(edge, rest, split_id, EDGE_SHARE));
        next.maximized_group = None;
        *self = next;
        true
    }

    /// Whether `panel_id` alone has the side of the dock at `edge`.
    fn has_edge(&self, panel_id: &K, edge: Side) -> bool {
        let Some(DockNode::Split(split)) = &self.root else {
            return false;
        };
        let DockNode::Group(group) = split.side(split_side(edge)) else {
            return false;
        };
        split.orientation == axis_of(edge) && matches!(&*group.panels, [only] if only.id == *panel_id)
    }

    /// Closes `panel_id` if it exists and `panel.closable == true`, removing a group that has no more
    /// panels.
    pub fn close_panel(&mut self, panel_id: &K) -> bool {
        let is_closable = self
            .find_panel(panel_id)
            .and_then(|(group, at)| self.group(group)?.panels.get(at))
            .is_some_and(|panel| panel.closable);
        is_closable && self.take_panel(panel_id).is_some()
    }

    fn take_panel(&mut self, panel_id: &K) -> Option<DockPanel<K>> {
        let panel = match self.root.as_mut()?.take_panel(panel_id)? {
            Taken::One(panel) => panel,
            Taken::Last(panel) => {
                self.root = None;
                panel
            }
        };
        self.maximized_group = self.maximized_group.filter(|&id| self.group(id).is_some());
        Some(panel)
    }

    /// Sets split `split_id`'s ratio (clamped to `[MIN_SPLIT_RATIO, MAX_SPLIT_RATIO]`).
    /// Returns `true` when the ratio changed. Executes with zero heap allocations.
    pub fn set_split_ratio(&mut self, split_id: DockSplitId, ratio: f32) -> bool {
        if !ratio.is_finite() {
            return false;
        }
        let Some(split) = self.root.as_mut().and_then(|root| root.split_mut(split_id)) else {
            return false;
        };
        let slot = &mut split.ratio;
        let clamped = clamp_ratio(ratio);
        if (*slot - clamped).abs() <= 1e-5 {
            return false;
        }
        *slot = clamped;
        true
    }

    /// Toggles maximized state for `group_id`. Returns `true` when maximized state changed.
    pub fn toggle_maximize(&mut self, group_id: DockGroupId) -> bool {
        if self.maximized_group == Some(group_id) {
            self.maximized_group = None;
            return true;
        }
        if self.group(group_id).is_none() {
            return false;
        }
        self.maximized_group = Some(group_id);
        true
    }
}

/// The titles of `panels` in one line, as they are on a spine.
pub(super) fn titles<'a, K: 'a>(panels: impl IntoIterator<Item = &'a DockPanel<K>>) -> String {
    let mut all = String::new();
    for panel in panels {
        if !all.is_empty() {
            all.push_str(" · ");
        }
        all.push_str(&panel.title);
    }
    all
}

/// Puts `next` into `slot`, and says whether that is new.
fn replace<T: PartialEq>(slot: &mut T, next: T) -> bool {
    let is_new = *slot != next;
    *slot = next;
    is_new
}

/// The first id from `next` on that is not taken, and where to look for the one after it. 0 and `u32::MAX` are no ids.
fn free_id(next: u32, is_taken: impl Fn(u32) -> bool) -> (u32, u32) {
    let after = |id: u32| if id >= u32::MAX - 1 { 1 } else { id + 1 };
    let mut id = if next == u32::MAX { 1 } else { next.max(1) };
    while is_taken(id) {
        id = after(id);
    }
    (id, after(id))
}
