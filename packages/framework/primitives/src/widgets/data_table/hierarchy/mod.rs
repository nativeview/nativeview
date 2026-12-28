//! Arena-backed collapsible row groups and nested tree sub-rows with flat **O(visible)**
//! virtualized projection and full WAI-ARIA treegrid semantics (`aria-expanded`, `aria-level`,
//! `aria-posinset`, `aria-setsize`).

mod tree;

pub use tree::{HierarchyNode, HierarchyTree, RowKind};
use tree::NONE_IDX;

use std::cmp::Ordering;
use std::hash::Hash;

use nativeview_abi::hash::HashSet;

/// One visible row emitted by [`HierarchyProjection::project`] carrying complete WAI-ARIA treegrid
/// coordinates (`aria-level`, `aria-expanded`, `aria-posinset`, `aria-setsize`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProjectedRow {
    /// Arena index into [`HierarchyTree::nodes`].
    pub node_index: usize,
    /// Group header or data row payload.
    pub kind: RowKind,
    /// Zero-based nesting depth (`aria-level = depth + 1`).
    pub depth: u16,
    /// Whether this row can expand/collapse.
    pub has_children: bool,
    /// Whether this branch is currently expanded (`false` for leaf rows).
    pub is_expanded: bool,
    /// 1-based WAI-ARIA `aria-posinset` among siblings.
    pub pos_in_set: u32,
    /// WAI-ARIA `aria-setsize` (total siblings under the same parent).
    pub set_size: u32,
    /// Index of this row's parent in [`HierarchyProjection::visible_rows`], if nested.
    pub parent_visible_index: Option<usize>,
}

impl ProjectedRow {
    /// 1-based WAI-ARIA `aria-level` (`depth + 1`, saturated to `u8::MAX`).
    #[inline]
    pub const fn aria_level(&self) -> u8 {
        let lvl = self.depth.saturating_add(1);
        if lvl > u8::MAX as u16 {
            u8::MAX
        } else {
            lvl as u8
        }
    }

    /// WAI-ARIA `aria-expanded`: `Some(is_expanded)` for branches, `None` for leaves.
    #[inline]
    pub const fn aria_expanded(&self) -> Option<bool> {
        if self.has_children {
            Some(self.is_expanded)
        } else {
            None
        }
    }
}

/// Keyboard treegrid navigation action emitted by [`HierarchyProjection::handle_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HierarchyKeyAction {
    /// Expanded the focused branch at `visible_index`.
    Expanded(usize),
    /// Collapsed the focused branch at `visible_index`.
    Collapsed(usize),
    /// Move focus to `target_visible_index` (first child or parent).
    FocusRow(usize),
}

#[derive(Debug, Clone, Copy)]
struct WalkFrame {
    next_node: u32,
    sibling_pos: u32,
    set_size: u32,
    parent_visible_index: Option<usize>,
}

#[derive(Debug, Clone, Copy)]
struct FilteredFrame {
    start: usize,
    cursor: usize,
    end: usize,
    parent_visible_index: Option<usize>,
}

/// Flat virtualized projection over a [`HierarchyTree`] maintaining expanded state and reusing
/// internal buffers so **100k-row** projections skip collapsed subtrees in **O(1)** and steady-state
/// reads + re-projections perform **zero heap allocations**.
#[derive(Debug, Clone)]
pub struct HierarchyProjection<K> {
    expanded: HashSet<K>,
    visible: Vec<ProjectedRow>,
    walk_stack: Vec<WalkFrame>,
    keep_mask: Vec<bool>,
    filtered_stack: Vec<FilteredFrame>,
    sibling_pool: Vec<u32>,
}

impl<K: Clone + Eq + Hash> Default for HierarchyProjection<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Clone + Eq + Hash> HierarchyProjection<K> {
    /// Creates a collapsed-by-default [`HierarchyProjection`] with zero upfront heap allocations.
    pub fn new() -> Self {
        Self {
            expanded: HashSet::default(),
            visible: Vec::new(),
            walk_stack: Vec::new(),
            keep_mask: Vec::new(),
            filtered_stack: Vec::new(),
            sibling_pool: Vec::new(),
        }
    }

    /// Retains each internal scratch `Vec` with the larger capacity independently (zero allocs).
    pub fn retain_larger_buffers_from(&mut self, other: &mut Self) {
        macro_rules! keep_cap {
            ($a:expr, $b:expr) => {
                if $b.capacity() > $a.capacity() {
                    std::mem::swap(&mut $a, &mut $b);
                }
            };
        }
        keep_cap!(self.visible, other.visible);
        keep_cap!(self.walk_stack, other.walk_stack);
        keep_cap!(self.keep_mask, other.keep_mask);
        keep_cap!(self.filtered_stack, other.filtered_stack);
        keep_cap!(self.sibling_pool, other.sibling_pool);
    }

    /// Replaces the cached visible projection slice in-place reusing capacity (zero allocs once warm).
    pub fn copy_visible_from(&mut self, rows: &[ProjectedRow]) {
        self.visible.clear();
        self.visible.extend_from_slice(rows);
    }

    /// Seeds initially expanded keys.
    pub fn with_expanded(mut self, keys: impl IntoIterator<Item = K>) -> Self {
        self.expanded.extend(keys);
        self
    }

    /// Returns `true` when `key` is currently marked expanded.
    #[inline]
    pub fn is_expanded(&self, key: &K) -> bool {
        self.expanded.contains(key)
    }

    /// Reference to the set of expanded keys.
    #[inline]
    pub fn expanded_keys(&self) -> &HashSet<K> {
        &self.expanded
    }

    /// Re-projects `tree` into a flat visible row slice in **O(visible)** time (collapsed subtrees
    /// are skipped in **O(1)** without traversal). Reuses buffer capacity for zero steady-state
    /// allocations.
    pub fn project(&mut self, tree: &HierarchyTree<K>) -> &[ProjectedRow] {
        self.visible.clear();
        self.walk_stack.clear();

        if tree.first_root != NONE_IDX {
            self.walk_stack.push(WalkFrame {
                next_node: tree.first_root,
                sibling_pos: 1,
                set_size: tree.root_count,
                parent_visible_index: None,
            });
        }

        while let Some(frame) = self.walk_stack.last_mut() {
            let cur = frame.next_node;
            if cur == NONE_IDX {
                self.walk_stack.pop();
                continue;
            }
            let node = &tree.nodes[cur as usize];
            let pos = frame.sibling_pos;
            let set_size = frame.set_size;
            let parent_visible_index = frame.parent_visible_index;
            frame.next_node = node.next_sibling;
            frame.sibling_pos = pos.saturating_add(1);

            let has_children = node.has_children();
            let is_expanded = has_children && self.expanded.contains(&node.key);
            let vis_idx = self.visible.len();
            self.visible.push(ProjectedRow {
                node_index: cur as usize,
                kind: node.kind,
                depth: node.depth,
                has_children,
                is_expanded,
                pos_in_set: pos,
                set_size,
                parent_visible_index,
            });

            if is_expanded && node.first_child != NONE_IDX {
                self.walk_stack.push(WalkFrame {
                    next_node: node.first_child,
                    sibling_pos: 1,
                    set_size: node.child_count,
                    parent_visible_index: Some(vis_idx),
                });
            }
        }

        &self.visible
    }

    /// Projects `tree` using an external `is_expanded` predicate, optional data-row filter, and
    /// optional sibling comparator (zero steady-state allocations).
    pub fn project_filtered_sorted_with_expanded<E, F, C>(
        &mut self,
        tree: &HierarchyTree<K>,
        is_expanded_fn: E,
        row_matches: Option<F>,
        mut sort_cmp: Option<C>,
    ) -> &[ProjectedRow]
    where
        E: Fn(&K) -> bool,
        F: Fn(usize) -> bool,
        C: FnMut(usize, usize) -> Ordering,
    {
        let n = tree.nodes.len();
        self.visible.clear();
        self.filtered_stack.clear();
        self.sibling_pool.clear();
        let filtering = row_matches.is_some();
        if let Some(ref pred) = row_matches {
            self.keep_mask.clear();
            self.keep_mask.resize(n, false);
            for idx in (0..n).rev() {
                let node = &tree.nodes[idx];
                if matches!(node.kind, RowKind::Data { data_index } if pred(data_index))
                    || self.keep_mask[idx]
                {
                    self.keep_mask[idx] = true;
                    if node.parent != NONE_IDX {
                        self.keep_mask[node.parent as usize] = true;
                    }
                }
            }
        }
        let push_children =
            |pool: &mut Vec<u32>, first: u32, keep: &[bool], cmp: &mut Option<C>| {
                let (start, mut cur) = (pool.len(), first);
                while cur != NONE_IDX {
                    if !filtering || keep[cur as usize] {
                        pool.push(cur);
                    }
                    cur = tree.nodes[cur as usize].next_sibling;
                }
                let end = pool.len();
                if let Some(c) = cmp.as_mut() {
                    sort_sibling_slice(&mut pool[start..end], &tree.nodes, c);
                }
                (start, end)
            };
        let (rs, re) = push_children(
            &mut self.sibling_pool,
            tree.first_root,
            &self.keep_mask,
            &mut sort_cmp,
        );
        if rs < re {
            self.filtered_stack.push(FilteredFrame {
                start: rs,
                cursor: rs,
                end: re,
                parent_visible_index: None,
            });
        }
        while let Some(frame) = self.filtered_stack.last_mut() {
            if frame.cursor >= frame.end {
                let start = frame.start;
                self.filtered_stack.pop();
                self.sibling_pool.truncate(start);
                continue;
            }
            let (pos, set_size, parent_visible_index) = (
                (frame.cursor - frame.start + 1) as u32,
                (frame.end - frame.start) as u32,
                frame.parent_visible_index,
            );
            let node_idx = self.sibling_pool[frame.cursor] as usize;
            frame.cursor += 1;
            let node = &tree.nodes[node_idx];
            let (kept_children, has_children) = if !filtering {
                (node.child_count, node.has_children())
            } else {
                let (mut ch, mut cnt) = (node.first_child, 0u32);
                while ch != NONE_IDX {
                    if self.keep_mask[ch as usize] {
                        cnt += 1;
                    }
                    ch = tree.nodes[ch as usize].next_sibling;
                }
                (cnt, cnt > 0)
            };
            let is_expanded = has_children && is_expanded_fn(&node.key);
            let vis_idx = self.visible.len();
            self.visible.push(ProjectedRow {
                node_index: node_idx,
                kind: node.kind,
                depth: node.depth,
                has_children,
                is_expanded,
                pos_in_set: pos,
                set_size,
                parent_visible_index,
            });
            if is_expanded && kept_children > 0 {
                let (cs, ce) = push_children(
                    &mut self.sibling_pool,
                    node.first_child,
                    &self.keep_mask,
                    &mut sort_cmp,
                );
                self.filtered_stack.push(FilteredFrame {
                    start: cs,
                    cursor: cs,
                    end: ce,
                    parent_visible_index: Some(vis_idx),
                });
            }
        }
        &self.visible
    }

    /// Projects `tree` with optional data-row filter and sibling comparator (zero allocs).
    pub fn project_filtered_sorted<F, C>(
        &mut self,
        tree: &HierarchyTree<K>,
        row_matches: Option<F>,
        sort_cmp: Option<C>,
    ) -> &[ProjectedRow]
    where
        F: Fn(usize) -> bool,
        C: FnMut(usize, usize) -> Ordering,
    {
        if row_matches.is_none() && sort_cmp.is_none() {
            return self.project(tree);
        }
        let expanded = std::mem::take(&mut self.expanded);
        let _ = self.project_filtered_sorted_with_expanded(
            tree,
            |k| expanded.contains(k),
            row_matches,
            sort_cmp,
        );
        self.expanded = expanded;
        &self.visible
    }

    /// All currently projected visible rows. Zero allocations.
    #[inline]
    pub fn visible_rows(&self) -> &[ProjectedRow] {
        &self.visible
    }

    /// Number of currently projected visible rows. Zero allocations.
    #[inline]
    pub fn visible_len(&self) -> usize {
        self.visible.len()
    }

    /// Returns a clamped window `&self.visible[start..end]` for virtualized rendering.
    /// Zero allocations.
    #[inline]
    pub fn visible_window(&self, start: usize, end: usize) -> &[ProjectedRow] {
        let len = self.visible.len();
        let lo = start.min(len);
        let hi = end.min(len).max(lo);
        &self.visible[lo..hi]
    }

    /// Expands `key` and re-projects `tree`. Returns `true` if state changed.
    pub fn expand(&mut self, key: K, tree: &HierarchyTree<K>) -> bool {
        if self.expanded.insert(key) {
            self.project(tree);
            true
        } else {
            false
        }
    }

    /// Collapses `key` and re-projects `tree`. Returns `true` if state changed.
    pub fn collapse(&mut self, key: &K, tree: &HierarchyTree<K>) -> bool {
        if self.expanded.remove(key) {
            self.project(tree);
            true
        } else {
            false
        }
    }

    /// Toggles expansion of `key` and re-projects `tree`. Returns the new expanded state.
    pub fn toggle(&mut self, key: K, tree: &HierarchyTree<K>) -> bool {
        let now_expanded = if self.expanded.contains(&key) {
            self.expanded.remove(&key);
            false
        } else {
            self.expanded.insert(key);
            true
        };
        self.project(tree);
        now_expanded
    }

    /// Expands every branch node in `tree` and re-projects. Returns `true` if any node expanded.
    pub fn expand_all(&mut self, tree: &HierarchyTree<K>) -> bool {
        let before = self.expanded.len();
        for node in &tree.nodes {
            if node.has_children() {
                self.expanded.insert(node.key.clone());
            }
        }
        let changed = self.expanded.len() != before;
        if changed || self.visible.len() != tree.len() {
            self.project(tree);
        }
        changed
    }

    /// Collapses all branches and re-projects `tree`. Returns `true` if any branch was expanded.
    pub fn collapse_all(&mut self, tree: &HierarchyTree<K>) -> bool {
        if self.expanded.is_empty() {
            return false;
        }
        self.expanded.clear();
        self.project(tree);
        true
    }

    /// Handles WAI-ARIA treegrid `ArrowRight`/`ArrowLeft` on `visible_index` against the current
    /// `self.visible` projection (filtered or unfiltered).
    pub fn handle_key_in_current_view(
        &mut self,
        visible_index: usize,
        key: &str,
        is_rtl: bool,
        tree: &HierarchyTree<K>,
        reproject_unfiltered: bool,
    ) -> Option<HierarchyKeyAction> {
        let row = *self.visible.get(visible_index)?;
        let open_key = if is_rtl { "ArrowLeft" } else { "ArrowRight" };
        let close_key = if is_rtl { "ArrowRight" } else { "ArrowLeft" };
        if key == open_key {
            if row.has_children && !row.is_expanded {
                if self.expanded.insert(tree.nodes[row.node_index].key.clone())
                    && reproject_unfiltered
                {
                    self.project(tree);
                }
                return Some(HierarchyKeyAction::Expanded(visible_index));
            }
            if row.has_children
                && row.is_expanded
                && self
                    .visible
                    .get(visible_index + 1)
                    .is_some_and(|n| n.parent_visible_index == Some(visible_index))
            {
                return Some(HierarchyKeyAction::FocusRow(visible_index + 1));
            }
        } else if key == close_key {
            if row.has_children && row.is_expanded {
                if self.expanded.remove(&tree.nodes[row.node_index].key) && reproject_unfiltered {
                    self.project(tree);
                }
                return Some(HierarchyKeyAction::Collapsed(visible_index));
            }
            if let Some(parent_vis) = row.parent_visible_index {
                return Some(HierarchyKeyAction::FocusRow(parent_vis));
            }
        }
        None
    }

    /// Handles WAI-ARIA treegrid `ArrowRight` / `ArrowLeft` (mirrored in RTL) on `visible_index`.
    #[inline]
    pub fn handle_key(
        &mut self,
        visible_index: usize,
        key: &str,
        is_rtl: bool,
        tree: &HierarchyTree<K>,
    ) -> Option<HierarchyKeyAction> {
        self.handle_key_in_current_view(visible_index, key, is_rtl, tree, true)
    }

    /// Toggles `key` in the expanded set without re-projecting.
    pub fn toggle_expanded_only(&mut self, key: K) -> bool {
        if self.expanded.remove(&key) {
            false
        } else {
            self.expanded.insert(key);
            true
        }
    }

    /// Marks every branch in `tree` expanded without re-projecting.
    pub fn expand_all_only(&mut self, tree: &HierarchyTree<K>) -> bool {
        let before = self.expanded.len();
        for node in &tree.nodes {
            if node.has_children() {
                self.expanded.insert(node.key.clone());
            }
        }
        self.expanded.len() != before
    }

    /// Replaces the expanded set with `keys` without running an intermediate projection pass.
    pub fn reset_expanded(&mut self, keys: impl IntoIterator<Item = K>) {
        self.expanded.clear();
        self.expanded.extend(keys);
    }

    /// Clears all expanded branches without re-projecting.
    pub fn collapse_all_only(&mut self) -> bool {
        let had = !self.expanded.is_empty();
        self.expanded.clear();
        had
    }
}

fn sort_sibling_slice<K, C>(siblings: &mut [u32], nodes: &[HierarchyNode<K>], cmp: &mut C)
where
    C: FnMut(usize, usize) -> Ordering,
{
    if siblings.len() <= 1 {
        return;
    }
    siblings.sort_unstable_by(|&a, &b| {
        match (nodes[a as usize].kind, nodes[b as usize].kind) {
            (RowKind::Data { data_index: da }, RowKind::Data { data_index: db }) => cmp(da, db),
            (
                RowKind::Group {
                    group_index: ga, ..
                },
                RowKind::Group {
                    group_index: gb, ..
                },
            ) => ga.cmp(&gb),
            (RowKind::Group { .. }, RowKind::Data { .. }) => Ordering::Less,
            (RowKind::Data { .. }, RowKind::Group { .. }) => Ordering::Greater,
        }
        .then_with(|| a.cmp(&b))
    });
}
