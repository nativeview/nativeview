//! Pure, `wasm32`-clean binary-tree docking state machine ([`DockTreeState`]) and geometric
//! drop-zone classifier ([`hit_test_drop_zone`]).
//!
//! Tree invariants maintained by every mutating operation:
//! - Every [`DockNode::Group`] owns at least one [`DockPanel`] and `active < panels.len()`.
//! - Every [`DockNode::Split`] ratio is finite and clamped to `[MIN_SPLIT_RATIO, MAX_SPLIT_RATIO]`.
//! - Every [`DockGroupId`], [`DockSplitId`], and panel key `K` is unique across the tree.
//! - Tree nesting depth never exceeds [`MAX_DOCK_DEPTH`].
//! - Removing the last panel from a group automatically collapses its parent split so no empty
//!   leaves or single-child splits can ever exist.

use std::hash::Hash;

use nativeview_abi::hash::HashSet;

use crate::focus::Orientation;

use super::ops::{
    clamp_tree_depth, collect_panel_ids, count_groups, count_panels, find_group_in,
    find_group_mut, find_panel_in, find_split_ratio, find_split_ratio_mut, group_depth,
    insert_split_at, max_depth, projected_depth_after_group_collapse, remove_panel_node,
    renumber_node, strip_duplicate_panels,
};

/// Minimum allowed split ratio (`10%`).
pub const MIN_SPLIT_RATIO: f32 = 0.1;
/// Maximum allowed split ratio (`90%`).
pub const MAX_SPLIT_RATIO: f32 = 0.9;
/// Maximum nesting depth permitted in a dock tree (also enforced on binary decode).
pub const MAX_DOCK_DEPTH: usize = 32;

/// Stable typed identifier for a tabbed [`DockNode::Group`] pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DockGroupId(pub u32);

/// Stable typed identifier for a [`DockNode::Split`] divider node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DockSplitId(pub u32);

/// Drop target zone relative to an existing [`DockGroupId`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DockZone {
    /// Merge into the target group's tab bar.
    Center,
    /// Split the target group horizontally, placing the docked panel on the left.
    Left,
    /// Split the target group horizontally, placing the docked panel on the right.
    Right,
    /// Split the target group vertically, placing the docked panel on the top.
    Top,
    /// Split the target group vertically, placing the docked panel on the bottom.
    Bottom,
}

/// Metadata for a single dockable panel tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockPanel<K> {
    /// Unique panel identifier passed to the content renderer.
    pub id: K,
    /// Human-readable tab label.
    pub title: String,
    /// Whether the user may close this panel from the tab bar.
    pub closable: bool,
}

impl<K> DockPanel<K> {
    /// Creates a closable [`DockPanel`] with `id` and `title`.
    pub fn new(id: K, title: impl Into<String>) -> Self {
        Self {
            id,
            title: title.into(),
            closable: true,
        }
    }

    /// Configures whether the panel can be closed via [`DockTreeState::close_panel`].
    #[inline]
    pub const fn closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }
}

/// Binary dock layout tree node: either a tabbed [`Self::Group`] or a two-way [`Self::Split`].
#[derive(Debug, Clone, PartialEq)]
pub enum DockNode<K> {
    /// Leaf tab group holding one or more panels.
    Group {
        /// Stable group identifier.
        id: DockGroupId,
        /// Ordered tabs in this group (always non-empty inside [`DockTreeState`]).
        panels: Vec<DockPanel<K>>,
        /// Index of the currently active tab (`< panels.len()`).
        active: usize,
    },
    /// Internal binary split dividing space along `orientation` by `ratio`.
    Split {
        /// Stable split divider identifier.
        id: DockSplitId,
        /// Split axis (`Horizontal` = side-by-side left/right; `Vertical` = stacked top/bottom).
        orientation: Orientation,
        /// Fraction (`MIN_SPLIT_RATIO..=MAX_SPLIT_RATIO`) allocated to `first`.
        ratio: f32,
        /// Leading child (left or top).
        first: Box<DockNode<K>>,
        /// Trailing child (right or bottom).
        second: Box<DockNode<K>>,
    },
}

/// Action emitted by [`super::DockLayout`] when the user mutates dock state.
#[derive(Debug, Clone, PartialEq)]
pub enum DockAction<K> {
    /// Active tab switched in `group` to `panel`.
    Activated {
        /// Group whose active tab changed.
        group: DockGroupId,
        /// Newly active panel id.
        panel: K,
    },
    /// Closable `panel` was removed.
    Closed {
        /// Closed panel id.
        panel: K,
    },
    /// `panel` was moved/docked into `target_group` at `zone`.
    Moved {
        /// Moved panel id.
        panel: K,
        /// Target group id.
        target_group: DockGroupId,
        /// Drop zone applied.
        zone: DockZone,
    },
    /// Tab within `group` was reordered from `from` to `to`.
    Reordered {
        /// Group whose tabs were reordered.
        group: DockGroupId,
        /// Original tab index.
        from: usize,
        /// New tab index.
        to: usize,
    },
    /// Split divider `split` was resized to `ratio`.
    Resized {
        /// Resized split id.
        split: DockSplitId,
        /// Clamped split ratio.
        ratio: f32,
    },
    /// Maximized group toggled (`Some(id)` when maximized, `None` when restored).
    Maximized {
        /// Currently maximized group, if any.
        group: Option<DockGroupId>,
    },
}

/// Classifies local pointer coordinates `(local_x, local_y)` inside a group rectangle
/// `(width, height)` into a [`DockZone`] with zero heap allocations.
#[inline]
pub fn hit_test_drop_zone(local_x: f32, local_y: f32, width: f32, height: f32) -> DockZone {
    if !local_x.is_finite()
        || !local_y.is_finite()
        || !width.is_finite()
        || !height.is_finite()
        || width <= 0.0
        || height <= 0.0
    {
        return DockZone::Center;
    }
    let nx = (local_x / width).clamp(0.0, 1.0);
    let ny = (local_y / height).clamp(0.0, 1.0);
    const EDGE: f32 = 0.25;
    let d_left = nx;
    let d_right = 1.0 - nx;
    let d_top = ny;
    let d_bottom = 1.0 - ny;
    let min_edge = d_left.min(d_right).min(d_top).min(d_bottom);
    if min_edge >= EDGE {
        return DockZone::Center;
    }
    if (min_edge - d_left).abs() <= f32::EPSILON {
        DockZone::Left
    } else if (min_edge - d_right).abs() <= f32::EPSILON {
        DockZone::Right
    } else if (min_edge - d_top).abs() <= f32::EPSILON {
        DockZone::Top
    } else {
        DockZone::Bottom
    }
}

#[inline]
pub(super) fn clamp_ratio(ratio: f32) -> f32 {
    if ratio.is_finite() {
        ratio.clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO)
    } else {
        0.5
    }
}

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
            root: Some(DockNode::Group {
                id: DockGroupId(1),
                panels: deduped,
                active: 0,
            }),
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
        collect_panel_ids(&first_root, &mut seen);
        let Some(second_root) = strip_duplicate_panels(sec_root, &mut seen) else {
            return Self {
                root: Some(first_root),
                next_group_id: first.next_group_id,
                next_split_id: first.next_split_id,
                maximized_group: None,
            };
        };
        let max_child_depth = MAX_DOCK_DEPTH.saturating_sub(1);
        let mut left = clamp_tree_depth(first_root, max_child_depth);
        let mut right = clamp_tree_depth(second_root, max_child_depth);
        let mut next_g = 1u32;
        let mut next_s = 1u32;
        let split_id = DockSplitId(next_s);
        next_s += 1;
        renumber_node(&mut left, &mut next_g, &mut next_s);
        renumber_node(&mut right, &mut next_g, &mut next_s);
        Self {
            root: Some(DockNode::Split {
                id: split_id,
                orientation,
                ratio: clamp_ratio(ratio),
                first: Box::new(left),
                second: Box::new(right),
            }),
            next_group_id: next_g,
            next_split_id: next_s,
            maximized_group: None,
        }
    }

    fn alloc_group_id(&mut self) -> DockGroupId {
        let mut candidate = self.next_group_id.max(1);
        while candidate == u32::MAX
            || self
                .root
                .as_ref()
                .is_some_and(|r| find_group_in(r, DockGroupId(candidate)).is_some())
        {
            candidate = if candidate >= u32::MAX - 1 {
                1
            } else {
                candidate + 1
            };
        }
        self.next_group_id = if candidate >= u32::MAX - 1 {
            1
        } else {
            candidate + 1
        };
        DockGroupId(candidate)
    }

    fn alloc_split_id(&mut self) -> DockSplitId {
        let mut candidate = self.next_split_id.max(1);
        while candidate == u32::MAX
            || self
                .root
                .as_ref()
                .is_some_and(|r| find_split_ratio(r, DockSplitId(candidate)).is_some())
        {
            candidate = if candidate >= u32::MAX - 1 {
                1
            } else {
                candidate + 1
            };
        }
        self.next_split_id = if candidate >= u32::MAX - 1 {
            1
        } else {
            candidate + 1
        };
        DockSplitId(candidate)
    }

    /// Root node of the dock tree, or `None` when empty.
    #[inline]
    pub fn root(&self) -> Option<&DockNode<K>> {
        self.root.as_ref()
    }

    /// Current nesting depth of the dock tree (`0` for empty or a single group).
    #[inline]
    pub fn depth(&self) -> usize {
        self.root.as_ref().map_or(0, max_depth)
    }

    /// Currently maximized [`DockGroupId`], if any.
    #[inline]
    pub const fn maximized_group(&self) -> Option<DockGroupId> {
        self.maximized_group
    }

    /// Total number of leaf tab groups in the tree.
    pub fn group_count(&self) -> usize {
        self.root.as_ref().map_or(0, count_groups)
    }

    /// Total number of panels across all groups.
    pub fn panel_count(&self) -> usize {
        self.root.as_ref().map_or(0, count_panels)
    }

    /// Locates `panel_id`, returning its `(DockGroupId, tab_index)`.
    pub fn find_panel(&self, panel_id: &K) -> Option<(DockGroupId, usize)> {
        find_panel_in(self.root.as_ref()?, panel_id)
    }

    /// Returns a reference to group `group_id` as `(panels, active_index)`.
    pub fn group(&self, group_id: DockGroupId) -> Option<(&[DockPanel<K>], usize)> {
        find_group_in(self.root.as_ref()?, group_id)
    }

    /// Returns the active panel id of `group_id`.
    pub fn active_panel(&self, group_id: DockGroupId) -> Option<&K> {
        let (panels, active) = self.group(group_id)?;
        panels.get(active).map(|p| &p.id)
    }

    /// Returns the current ratio of split `split_id`.
    pub fn split_ratio(&self, split_id: DockSplitId) -> Option<f32> {
        find_split_ratio(self.root.as_ref()?, split_id)
    }

    /// Selects tab `index` inside `group_id`. Returns `true` if active tab changed.
    pub fn select_tab(&mut self, group_id: DockGroupId, index: usize) -> bool {
        let Some(root) = self.root.as_mut() else {
            return false;
        };
        let Some((panels, active)) = find_group_mut(root, group_id) else {
            return false;
        };
        if index >= panels.len() || *active == index {
            return false;
        }
        *active = index;
        true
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
        let Some(root) = self.root.as_mut() else {
            return false;
        };
        let Some((panels, active)) = find_group_mut(root, group_id) else {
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
            let gid = self.alloc_group_id();
            self.root = Some(DockNode::Group {
                id: gid,
                panels: vec![panel],
                active: 0,
            });
            return Some(gid);
        }
        if zone == DockZone::Center {
            let root = self.root.as_mut()?;
            let (panels, active) = find_group_mut(root, target_group)?;
            panels.push(panel);
            *active = panels.len() - 1;
            return Some(target_group);
        }
        let target_depth = group_depth(self.root.as_ref()?, target_group)?;
        if target_depth >= MAX_DOCK_DEPTH {
            return None;
        }
        let new_gid = self.alloc_group_id();
        let new_sid = self.alloc_split_id();
        let root = self.root.take()?;
        let mut pending = Some(panel);
        let (next_root, inserted) =
            insert_split_at(root, target_group, new_gid, new_sid, &mut pending, zone);
        self.root = Some(next_root);
        inserted.then_some(new_gid)
    }

    /// Moves an existing `panel_id` to `target_group` at `zone`, automatically collapsing any
    /// vacated source group and its parent split. Rejects splits that would exceed
    /// [`MAX_DOCK_DEPTH`] without mutating the tree.
    pub fn move_panel(&mut self, panel_id: &K, target_group: DockGroupId, zone: DockZone) -> bool {
        let Some((src_group, src_idx)) = self.find_panel(panel_id) else {
            return false;
        };
        if self.group(target_group).is_none() {
            return false;
        }
        let src_len = self.group(src_group).map_or(0, |(p, _)| p.len());
        if src_group == target_group {
            if zone == DockZone::Center {
                return self.select_tab(src_group, src_idx);
            }
            if src_len <= 1 {
                return false;
            }
        }
        if zone != DockZone::Center {
            let Some(root_ref) = self.root.as_ref() else {
                return false;
            };
            let projected_depth = if src_len == 1 && src_group != target_group {
                projected_depth_after_group_collapse(root_ref, src_group, target_group).1
            } else {
                group_depth(root_ref, target_group)
            };
            if projected_depth.is_none_or(|d| d >= MAX_DOCK_DEPTH) {
                return false;
            }
        }
        let Some(root) = self.root.take() else {
            return false;
        };
        let (pruned, extracted) = remove_panel_node(root, panel_id, false);
        let Some(panel) = extracted else {
            self.root = pruned;
            return false;
        };
        self.root = pruned;
        if let Some(max_g) = self.maximized_group
            && self.group(max_g).is_none()
        {
            self.maximized_group = None;
        }
        self.add_panel(target_group, panel, zone).is_some()
    }

    /// Closes `panel_id` if it exists and `panel.closable == true`, collapsing any emptied group
    /// and parent split automatically.
    pub fn close_panel(&mut self, panel_id: &K) -> bool {
        let Some(root) = self.root.take() else {
            return false;
        };
        let (pruned, removed) = remove_panel_node(root, panel_id, true);
        self.root = pruned;
        if removed.is_none() {
            return false;
        }
        if let Some(max_g) = self.maximized_group
            && self.group(max_g).is_none()
        {
            self.maximized_group = None;
        }
        true
    }

    /// Sets split `split_id`'s ratio (clamped to `[MIN_SPLIT_RATIO, MAX_SPLIT_RATIO]`).
    /// Returns `true` when the ratio changed. Executes with zero heap allocations.
    pub fn set_split_ratio(&mut self, split_id: DockSplitId, ratio: f32) -> bool {
        if !ratio.is_finite() {
            return false;
        }
        let Some(root) = self.root.as_mut() else {
            return false;
        };
        let Some(slot) = find_split_ratio_mut(root, split_id) else {
            return false;
        };
        let clamped = clamp_ratio(ratio);
        if (*slot - clamped).abs() <= 1e-5 {
            return false;
        }
        *slot = clamped;
        true
    }

    /// Resizes split `split_id` by pointer drag delta `delta_px` inside a container of
    /// `container_px` along the split axis. Executes with zero heap allocations.
    pub fn resize_split_delta(
        &mut self,
        split_id: DockSplitId,
        delta_px: f32,
        container_px: f32,
    ) -> bool {
        if !delta_px.is_finite() || !container_px.is_finite() || container_px <= 0.0 {
            return false;
        }
        let Some(cur) = self.split_ratio(split_id) else {
            return false;
        };
        self.set_split_ratio(split_id, cur + delta_px / container_px)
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
