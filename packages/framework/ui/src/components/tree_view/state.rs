//! Pure flat-projection state machine ([`TreeNode`], [`VisibleTreeRow`], [`TreeKeyAction`],
//! [`TreeViewState`]) implementing WAI-ARIA APG TreeView projection and keyboard navigation.

use std::hash::Hash;

use nativeview_abi::hash::HashSet;

/// Hierarchical node input for [`TreeViewState`] and [`super::TreeView`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeNode<K> {
    /// Stable unique node identifier.
    pub key: K,
    /// Direct child nodes (empty for leaves or lazy-loadable collapsed folders).
    pub children: Vec<TreeNode<K>>,
    /// Whether this node can expand/collapse (automatically `true` when `children` is non-empty,
    /// or set explicitly for lazy-loaded branches).
    pub has_children: bool,
    /// When `true`, the row is skipped during keyboard navigation and cannot be selected.
    pub disabled: bool,
}

impl<K> TreeNode<K> {
    /// Creates an enabled leaf node with no children.
    pub fn leaf(key: K) -> Self {
        Self {
            key,
            children: Vec::new(),
            has_children: false,
            disabled: false,
        }
    }

    /// Creates an enabled branch node with the given child list.
    pub fn branch(key: K, children: Vec<TreeNode<K>>) -> Self {
        let has_children = !children.is_empty();
        Self {
            key,
            children,
            has_children,
            disabled: false,
        }
    }

    /// Creates an enabled expandable branch whose children may be populated lazily on expand.
    pub fn lazy_branch(key: K) -> Self {
        Self {
            key,
            children: Vec::new(),
            has_children: true,
            disabled: false,
        }
    }

    /// Marks this node disabled.
    #[inline]
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// One flattened visible row produced by [`TreeViewState::rebuild`] carrying full WAI-ARIA tree
/// metadata (`aria-level`, `aria-expanded`, `aria-posinset`, `aria-setsize`) and parent linkage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleTreeRow<K> {
    /// Stable unique key of this node.
    pub key: K,
    /// Zero-based nesting depth (`0` for root items; WAI-ARIA `aria-level` is `depth + 1`).
    pub depth: u16,
    /// Whether this node has expandable children.
    pub has_children: bool,
    /// Whether this branch is currently expanded.
    pub is_expanded: bool,
    /// Whether this node is the last sibling under its parent.
    pub is_last_sibling: bool,
    /// Whether this row is disabled.
    pub disabled: bool,
    /// Index into [`TreeViewState::visible_rows`] of this row's parent (`None` for root rows).
    pub parent_index: Option<usize>,
    /// 1-based position within the sibling set (`aria-posinset`).
    pub pos_in_set: u32,
    /// Total number of siblings at this parent (`aria-setsize`).
    pub set_size: u32,
}

impl<K> VisibleTreeRow<K> {
    /// 1-based WAI-ARIA `aria-level` clamped to `u8` (`1..=255`).
    #[inline]
    pub const fn aria_level(&self) -> u8 {
        let lvl = self.depth.saturating_add(1);
        if lvl > 255 { 255 } else { lvl as u8 }
    }
}

/// Outcome returned by [`TreeViewState::handle_key`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeKeyAction<K> {
    /// Key was ignored or produced no state change.
    None,
    /// Keyboard focus moved to the given visible row index.
    FocusChanged(usize),
    /// Focused closed branch was expanded.
    Expanded(K),
    /// Focused open branch was collapsed.
    Collapsed(K),
    /// `*` expanded all collapsed expandable siblings at the focused row's level.
    ExpandedSiblings(Vec<K>),
    /// Selection set changed (`Space` or click).
    SelectionChanged,
    /// Focused item was activated (`Enter`).
    Activated(K),
}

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
    anchor_index: Option<usize>,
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
            anchor_index: None,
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

        self.focused_index = prev_focus_key
            .and_then(|k| {
                self.visible
                    .iter()
                    .position(|r| r.key == k && !r.disabled)
            })
            .or_else(|| self.first_enabled_index());
        if let Some(a) = self.anchor_index
            && a >= self.visible.len()
        {
            self.anchor_index = self.focused_index;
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
            self.anchor_index = Some(visible_idx);
            if self.selected.len() == 1 && self.selected.contains(&key) {
                return false;
            }
            self.selected.clear();
            self.selected.insert(key);
            return true;
        }

        if shift {
            let anchor = self.anchor_index.unwrap_or(visible_idx);
            let (lo, hi) = if anchor <= visible_idx {
                (anchor, visible_idx)
            } else {
                (visible_idx, anchor)
            };
            if !ctrl_or_meta {
                self.selected.clear();
            }
            for r in &self.visible[lo..=hi] {
                if !r.disabled {
                    self.selected.insert(r.key.clone());
                }
            }
            return true;
        }

        self.anchor_index = Some(visible_idx);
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
    /// - `ArrowDown` / `ArrowUp`: move focus across visible non-disabled rows (0 alloc)
    /// - `ArrowRight`: expand closed branch, or move to first child of open branch (0 alloc on move)
    /// - `ArrowLeft`: collapse open branch, or move to parent row (0 alloc on move)
    /// - `Home` / `End`: jump to first / last visible non-disabled row (0 alloc)
    /// - `*`: expand all collapsed expandable siblings at the focused row's level
    /// - `Enter`: select and activate the focused row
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
            "ArrowDown" => self.move_focus_delta(1),
            "ArrowUp" => self.move_focus_delta(-1),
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
                let _ = self.select_index(idx, shift, ctrl_or_meta);
                TreeKeyAction::Activated(self.visible[idx].key.clone())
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
        // Closed or leaf node: move focus to parent row (0 alloc).
        if let Some(parent_idx) = row.parent_index {
            return self.move_focus_to(Some(parent_idx));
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
