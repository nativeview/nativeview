//! Data model types ([`TreeNode`], [`VisibleTreeRow`], [`TreeKeyAction`]) for [`super::TreeView`]
//! and [`super::TreeViewState`].

/// Hierarchical node input for [`super::TreeViewState`] and [`super::TreeView`].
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

/// One flattened visible row produced by [`super::TreeViewState::rebuild`] carrying full WAI-ARIA
/// tree metadata (`aria-level`, `aria-expanded`, `aria-posinset`, `aria-setsize`) and parent linkage.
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
    /// Index into [`super::TreeViewState::visible_rows`] of this row's parent (`None` for root rows).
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

/// Outcome returned by [`super::TreeViewState::handle_key`].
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
    /// Selection set changed (`Space`, `Shift+ArrowUp`/`Shift+ArrowDown`, or click).
    SelectionChanged,
    /// Focused item was activated (`Enter`): `(key, selection_changed)`.
    Activated(K, bool),
}
