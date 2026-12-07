//! Pure flat-projection state machine ([`TreeViewState`]) implementing WAI-ARIA APG TreeView
//! projection and keyboard navigation.

use std::hash::Hash;

use nativeview_abi::hash::HashSet;

use super::model::{TreeKeyAction, TreeNode, VisibleTreeRow};

/// Pure flat-projection state machine for virtualized trees.
///
/// Flattens only expanded branches into `visible_rows` via iterative DFS (stack-safe for arbitrary
/// tree depth) and implements full WAI-ARIA APG TreeView keyboard navigation with **zero heap
/// allocations** on steady-state cursor navigation (`ArrowDown`, `ArrowUp`, `Home`, `End`,
/// `ArrowRight` into expanded child, `ArrowLeft` to parent).
#[derive(Debug, Clone)]
pub struct TreeViewState<K> {
    expanded: HashSet<K>,
    selected: HashSet<K>,
    visible: Vec<VisibleTreeRow<K>>,
    focused_index: Option<usize>,
    anchor_key: Option<K>,
    multi_select: bool,
}

impl<K: Clone + Eq + Hash> TreeViewState<K> {
    /// Creates an empty tree state with single-select (`multi_select = false`) or multi-select.
    pub fn new(multi_select: bool) -> Self {
        Self {
            expanded: HashSet::default(),
            selected: HashSet::default(),
            visible: Vec::new(),
            focused_index: None,
            anchor_key: None,
            multi_select,
        }
    }

    /// Seeds initially expanded keys before the first [`Self::rebuild`].
    pub fn with_expanded(mut self, keys: impl IntoIterator<Item = K>) -> Self {
        self.expanded.extend(keys);
        self
    }

    /// Seeds initially selected keys before the first [`Self::rebuild`].
    pub fn with_selected(mut self, keys: impl IntoIterator<Item = K>) -> Self {
        if self.multi_select {
            self.selected.extend(keys);
        } else if let Some(first) = keys.into_iter().next() {
            self.selected.clear();
            self.selected.insert(first);
        }
        self
    }

    /// Flattens only expanded branches of `roots` into `visible_rows`, reusing buffer capacity and
    /// preserving `focused_index` on the same key when still visible.
    pub fn rebuild(&mut self, roots: &[TreeNode<K>]) {
        let prev_focus_key = self
            .focused_index
            .and_then(|idx| self.visible.get(idx))
            .map(|r| r.key.clone());

        self.visible.clear();

        struct Frame<'a, K> {
            nodes: &'a [TreeNode<K>],
            next_idx: usize,
            depth: u16,
            parent_index: Option<usize>,
        }

        let mut stack: Vec<Frame<'_, K>> = Vec::with_capacity(16);
        if !roots.is_empty() {
            stack.push(Frame {
                nodes: roots,
                next_idx: 0,
                depth: 0,
                parent_index: None,
            });
        }

        while let Some(frame) = stack.last_mut() {
            if frame.next_idx >= frame.nodes.len() {
                stack.pop();
                continue;
            }
            let idx = frame.next_idx;
            let set_size = frame.nodes.len() as u32;
            let node = &frame.nodes[idx];
            let depth = frame.depth;
            let parent_index = frame.parent_index;
            frame.next_idx += 1;

            let has_children = node.has_children || !node.children.is_empty();
            let is_expanded = has_children && self.expanded.contains(&node.key);
            let row_index = self.visible.len();
            self.visible.push(VisibleTreeRow {
                key: node.key.clone(),
                depth,
                has_children,
                is_expanded,
                is_last_sibling: idx + 1 == frame.nodes.len(),
                disabled: node.disabled,
                parent_index,
                pos_in_set: (idx + 1) as u32,
                set_size,
            });

            if is_expanded && !node.children.is_empty() {
                stack.push(Frame {
                    nodes: &node.children,
                    next_idx: 0,
                    depth: depth.saturating_add(1),
                    parent_index: Some(row_index),
                });
            }
        }

        self.prune_stale_keys(roots);
        self.focused_index = prev_focus_key
            .and_then(|k| {
                self.visible
                    .iter()
                    .position(|r| r.key == k && !r.disabled)
            })
            .or_else(|| self.first_enabled_index());
    }

    /// Removes stale keys from `selected` and `anchor_key` that no longer exist anywhere in
    /// `roots`, stopping as soon as every tracked key is accounted for.
    fn prune_stale_keys(&mut self, roots: &[TreeNode<K>]) {
        if self.selected.is_empty() && self.anchor_key.is_none() {
            return;
        }
        let mut need_anchor = self.anchor_key.is_some();
        let target_selected = self.selected.len();
        let mut found_selected: HashSet<K> = HashSet::default();
        let mut stack: Vec<&TreeNode<K>> = roots.iter().collect();
        while let Some(node) = stack.pop() {
            if self.selected.contains(&node.key) {
                found_selected.insert(node.key.clone());
            }
            if need_anchor && self.anchor_key.as_ref() == Some(&node.key) {
                need_anchor = false;
            }
            if !need_anchor && found_selected.len() == target_selected {
                return;
            }
            stack.extend(node.children.iter());
        }
        if need_anchor {
            self.anchor_key = None;
        }
        if found_selected.len() != target_selected {
            self.selected = found_selected;
        }
    }

    /// Flattened slice of currently visible tree rows.
    #[inline]
    pub fn visible_rows(&self) -> &[VisibleTreeRow<K>] {
        &self.visible
    }

    /// Number of currently visible rows.
    #[inline]
    pub fn visible_len(&self) -> usize {
        self.visible.len()
    }

    /// Returns `true` when multi-select mode is enabled.
    #[inline]
    pub fn multi_select(&self) -> bool {
        self.multi_select
    }

    /// Returns `true` if `key` is currently marked expanded.
    #[inline]
    pub fn is_expanded(&self, key: &K) -> bool {
        self.expanded.contains(key)
    }

    /// Returns `true` if `key` is currently selected.
    #[inline]
    pub fn is_selected(&self, key: &K) -> bool {
        self.selected.contains(key)
    }

    /// Reference to the set of currently expanded keys.
    #[inline]
    pub fn expanded_keys(&self) -> &HashSet<K> {
        &self.expanded
    }

    /// Reference to the set of currently selected keys.
    #[inline]
    pub fn selected_keys(&self) -> &HashSet<K> {
        &self.selected
    }

    /// Index of the currently focused row in [`Self::visible_rows`], if any.
    #[inline]
    pub fn focused_index(&self) -> Option<usize> {
        self.focused_index
    }

    /// Key of the currently focused visible row, if any.
    #[inline]
    pub fn focused_key(&self) -> Option<&K> {
        self.focused_index
            .and_then(|idx| self.visible.get(idx))
            .map(|r| &r.key)
    }

    /// Sets the focused visible index (ignoring disabled or out-of-bounds indices).
    pub fn set_focused_index(&mut self, index: usize) -> bool {
        if self.visible.get(index).is_some_and(|r| !r.disabled) && self.focused_index != Some(index)
        {
            self.focused_index = Some(index);
            return true;
        }
        false
    }

    /// Expands `key` and re-projects visible rows. Returns `true` if `key` was not already expanded.
    pub fn expand(&mut self, key: K, roots: &[TreeNode<K>]) -> bool {
        if self.expanded.insert(key) {
            self.rebuild(roots);
            true
        } else {
            false
        }
    }

    /// Collapses `key` and re-projects visible rows. Returns `true` if `key` was expanded.
    pub fn collapse(&mut self, key: &K, roots: &[TreeNode<K>]) -> bool {
        if self.expanded.remove(key) {
            self.rebuild(roots);
            true
        } else {
            false
        }
    }

    /// Toggles expansion state of `key`, re-projects visible rows, and returns the new expanded
    /// state (`true` = now expanded, `false` = now collapsed).
    pub fn toggle_expand(&mut self, key: K, roots: &[TreeNode<K>]) -> bool {
        let now_expanded = if self.expanded.contains(&key) {
            self.expanded.remove(&key);
            false
        } else {
            self.expanded.insert(key);
            true
        };
        self.rebuild(roots);
        now_expanded
    }

    /// Expands every expandable branch in `roots` (iterative DFS) and re-projects visible rows.
    pub fn expand_all(&mut self, roots: &[TreeNode<K>]) {
        let mut stack: Vec<&TreeNode<K>> = roots.iter().collect();
        while let Some(node) = stack.pop() {
            if node.has_children || !node.children.is_empty() {
                self.expanded.insert(node.key.clone());
                stack.extend(node.children.iter());
            }
        }
        self.rebuild(roots);
    }

    /// Collapses all branches and re-projects visible rows.
    pub fn collapse_all(&mut self, roots: &[TreeNode<K>]) {
        self.expanded.clear();
        self.rebuild(roots);
    }

    fn resolve_anchor_index(&self, fallback: usize) -> usize {
        self.anchor_key
            .as_ref()
            .and_then(|ak| self.visible.iter().position(|r| &r.key == ak))
            .unwrap_or(fallback)
    }

    /// Selects/toggles the visible row at `visible_idx` respecting `multi_select`, `shift` range
    /// selection, and `ctrl_or_meta` additive toggling. Returns `true` if selection changed.
    pub fn select_index(&mut self, visible_idx: usize, shift: bool, ctrl_or_meta: bool) -> bool {
        let Some(row) = self.visible.get(visible_idx) else {
            return false;
        };
        if row.disabled {
            return false;
        }
        self.focused_index = Some(visible_idx);
        let key = row.key.clone();

        if !self.multi_select {
            self.anchor_key = Some(key.clone());
            if self.selected.len() == 1 && self.selected.contains(&key) {
                return false;
            }
            self.selected.clear();
            self.selected.insert(key);
            return true;
        }

        if shift {
            let anchor = self.resolve_anchor_index(visible_idx);
            if self.anchor_key.is_none() {
                self.anchor_key = Some(self.visible[anchor].key.clone());
            }
            let (lo, hi) = if anchor <= visible_idx {
                (anchor, visible_idx)
            } else {
                (visible_idx, anchor)
            };
            if !ctrl_or_meta {
                let mut desired_count = 0usize;
                let mut all_present = true;
                for r in &self.visible[lo..=hi] {
                    if !r.disabled {
                        desired_count += 1;
                        if !self.selected.contains(&r.key) {
                            all_present = false;
                        }
                    }
                }
                if all_present && self.selected.len() == desired_count {
                    return false;
                }
                self.selected.clear();
                for r in &self.visible[lo..=hi] {
                    if !r.disabled {
                        self.selected.insert(r.key.clone());
                    }
                }
                return true;
            }
            let mut changed = false;
            for r in &self.visible[lo..=hi] {
                if !r.disabled && self.selected.insert(r.key.clone()) {
                    changed = true;
                }
            }
            return changed;
        }

        self.anchor_key = Some(key.clone());
        if ctrl_or_meta {
            if !self.selected.remove(&key) {
                self.selected.insert(key);
            }
            true
        } else {
            if self.selected.len() == 1 && self.selected.contains(&key) {
                return false;
            }
            self.selected.clear();
            self.selected.insert(key);
            true
        }
    }

    /// Processes a WAI-ARIA APG TreeView key press:
    /// - `ArrowDown` / `ArrowUp`: move focus across visible non-disabled rows (0 alloc), or extend
    ///   contiguous range selection when `shift && multi_select`
    /// - `ArrowRight`: expand closed branch, or move to first child of open branch (0 alloc on move)
    /// - `ArrowLeft`: collapse open branch, or move to nearest non-disabled ancestor (0 alloc on move)
    /// - `Home` / `End`: jump to first / last visible non-disabled row (0 alloc)
    /// - `*`: expand all collapsed expandable siblings at the focused row's level
    /// - `Enter`: select and activate the focused row (`Activated(key, selection_changed)`)
    /// - `" "` / `"Space"`: select or toggle selection of the focused row
    pub fn handle_key(
        &mut self,
        key: &str,
        shift: bool,
        ctrl_or_meta: bool,
        roots: &[TreeNode<K>],
    ) -> TreeKeyAction<K> {
        if self.visible.is_empty() {
            return TreeKeyAction::None;
        }
        match key {
            "ArrowDown" => {
                if shift && self.multi_select {
                    self.shift_move_select(1, ctrl_or_meta)
                } else {
                    self.move_focus_delta(1)
                }
            }
            "ArrowUp" => {
                if shift && self.multi_select {
                    self.shift_move_select(-1, ctrl_or_meta)
                } else {
                    self.move_focus_delta(-1)
                }
            }
            "Home" => self.move_focus_to(self.first_enabled_index()),
            "End" => self.move_focus_to(self.last_enabled_index()),
            "ArrowRight" => self.handle_arrow_right(roots),
            "ArrowLeft" => self.handle_arrow_left(roots),
            "*" => self.expand_siblings(roots),
            "Enter" => {
                let Some(idx) = self.focused_index else {
                    return TreeKeyAction::None;
                };
                if self.visible.get(idx).is_none_or(|r| r.disabled) {
                    return TreeKeyAction::None;
                }
                let sel_changed = self.select_index(idx, shift, ctrl_or_meta);
                TreeKeyAction::Activated(self.visible[idx].key.clone(), sel_changed)
            }
            " " | "Space" => {
                let Some(idx) = self.focused_index else {
                    return TreeKeyAction::None;
                };
                if self.select_index(idx, shift, ctrl_or_meta) {
                    TreeKeyAction::SelectionChanged
                } else {
                    TreeKeyAction::None
                }
            }
            _ => TreeKeyAction::None,
        }
    }

    fn shift_move_select(&mut self, delta: isize, ctrl_or_meta: bool) -> TreeKeyAction<K> {
        if self.anchor_key.is_none() {
            self.anchor_key = self.focused_key().cloned();
        }
        match self.move_focus_delta(delta) {
            TreeKeyAction::FocusChanged(next_idx) => {
                let _ = self.select_index(next_idx, true, ctrl_or_meta);
                TreeKeyAction::SelectionChanged
            }
            other => other,
        }
    }

    #[inline]
    fn first_enabled_index(&self) -> Option<usize> {
        self.visible.iter().position(|r| !r.disabled)
    }

    #[inline]
    fn last_enabled_index(&self) -> Option<usize> {
        self.visible.iter().rposition(|r| !r.disabled)
    }

    #[inline]
    fn move_focus_to(&mut self, target: Option<usize>) -> TreeKeyAction<K> {
        let Some(idx) = target else {
            return TreeKeyAction::None;
        };
        if self.visible.get(idx).is_none_or(|r| r.disabled) {
            return TreeKeyAction::None;
        }
        if self.focused_index == Some(idx) {
            TreeKeyAction::None
        } else {
            self.focused_index = Some(idx);
            TreeKeyAction::FocusChanged(idx)
        }
    }

    fn move_focus_delta(&mut self, delta: isize) -> TreeKeyAction<K> {
        let Some(cur) = self.focused_index else {
            return if delta >= 0 {
                self.move_focus_to(self.first_enabled_index())
            } else {
                self.move_focus_to(self.last_enabled_index())
            };
        };
        let target = if delta > 0 {
            ((cur + 1)..self.visible.len()).find(|&i| !self.visible[i].disabled)
        } else {
            (0..cur).rev().find(|&i| !self.visible[i].disabled)
        };
        self.move_focus_to(target)
    }

    fn handle_arrow_right(&mut self, roots: &[TreeNode<K>]) -> TreeKeyAction<K> {
        let Some(idx) = self.focused_index else {
            return TreeKeyAction::None;
        };
        let Some(row) = self.visible.get(idx) else {
            return TreeKeyAction::None;
        };
        if !row.has_children {
            return TreeKeyAction::None;
        }
        if !row.is_expanded {
            let key = row.key.clone();
            self.expanded.insert(key.clone());
            self.rebuild(roots);
            return TreeKeyAction::Expanded(key);
        }
        // Already expanded: move focus to first non-disabled direct child (0 alloc).
        let first_child = ((idx + 1)..self.visible.len())
            .take_while(|&i| self.visible[i].depth > self.visible[idx].depth)
            .find(|&i| self.visible[i].parent_index == Some(idx) && !self.visible[i].disabled);
        self.move_focus_to(first_child)
    }

    fn handle_arrow_left(&mut self, roots: &[TreeNode<K>]) -> TreeKeyAction<K> {
        let Some(idx) = self.focused_index else {
            return TreeKeyAction::None;
        };
        let Some(row) = self.visible.get(idx) else {
            return TreeKeyAction::None;
        };
        if row.has_children && row.is_expanded {
            let key = row.key.clone();
            self.expanded.remove(&key);
            self.rebuild(roots);
            return TreeKeyAction::Collapsed(key);
        }
        // Closed or leaf node: walk ancestors to find nearest non-disabled parent (0 alloc).
        let mut cur_parent = row.parent_index;
        while let Some(parent_idx) = cur_parent {
            let Some(parent_row) = self.visible.get(parent_idx) else {
                break;
            };
            if !parent_row.disabled {
                return self.move_focus_to(Some(parent_idx));
            }
            cur_parent = parent_row.parent_index;
        }
        TreeKeyAction::None
    }

    fn expand_siblings(&mut self, roots: &[TreeNode<K>]) -> TreeKeyAction<K> {
        let Some(idx) = self.focused_index else {
            return TreeKeyAction::None;
        };
        let Some(parent_idx) = self.visible.get(idx).map(|r| r.parent_index) else {
            return TreeKeyAction::None;
        };
        let mut newly_expanded = Vec::new();
        for row in &self.visible {
            if row.parent_index == parent_idx
                && row.has_children
                && !row.is_expanded
                && !row.disabled
            {
                self.expanded.insert(row.key.clone());
                newly_expanded.push(row.key.clone());
            }
        }
        if newly_expanded.is_empty() {
            return TreeKeyAction::None;
        }
        self.rebuild(roots);
        TreeKeyAction::ExpandedSiblings(newly_expanded)
    }
}
