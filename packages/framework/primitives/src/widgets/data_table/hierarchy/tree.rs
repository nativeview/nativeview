//! Arena-backed [`HierarchyTree`] and [`HierarchyNode`] types for data-table grouping and
//! treegrid sub-rows.

pub(super) const NONE_IDX: u32 = u32::MAX;

/// Semantic kind of row in a [`HierarchyTree`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RowKind {
    /// Collapsible group summary header wrapping `item_count` direct/descendant items.
    Group {
        /// Stable index of this group in the caller's group metadata table.
        group_index: usize,
        /// Number of descendant data items represented by this group.
        item_count: usize,
    },
    /// Concrete data row backed by `data_index` in the caller's dataset.
    Data {
        /// Zero-based index into the caller's source dataset.
        data_index: usize,
    },
}

/// One node stored contiguously inside [`HierarchyTree`] (zero per-node heap allocations).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HierarchyNode<K> {
    /// Stable row or group identifier.
    pub key: K,
    /// Group header or data row payload.
    pub kind: RowKind,
    /// Zero-based nesting depth (`aria-level = depth + 1`).
    pub depth: u16,
    pub(super) parent: u32,
    pub(super) first_child: u32,
    pub(super) last_child: u32,
    pub(super) next_sibling: u32,
    pub(super) child_count: u32,
    /// Explicit flag allowing lazy-loaded branches that have not yet populated children.
    pub(super) has_lazy_children: bool,
}

impl<K> HierarchyNode<K> {
    /// Returns `true` when this node has children (or lazy children).
    #[inline]
    pub const fn has_children(&self) -> bool {
        self.child_count > 0 || self.has_lazy_children
    }

    /// Direct child count.
    #[inline]
    pub const fn child_count(&self) -> u32 {
        self.child_count
    }

    /// 1-based WAI-ARIA `aria-level`.
    #[inline]
    pub const fn aria_level(&self) -> u8 {
        let lvl = self.depth.saturating_add(1);
        if lvl > u8::MAX as u16 {
            u8::MAX
        } else {
            lvl as u8
        }
    }
}

/// Arena-backed hierarchical row tree supporting flat tables, collapsible row groups, and
/// arbitrarily nested tree sub-rows with zero per-node heap allocations.
#[derive(Debug, Clone)]
pub struct HierarchyTree<K> {
    pub(super) nodes: Vec<HierarchyNode<K>>,
    pub(super) first_root: u32,
    pub(super) last_root: u32,
    pub(super) root_count: u32,
}

impl<K> Default for HierarchyTree<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K> HierarchyTree<K> {
    /// Creates an empty [`HierarchyTree`].
    pub fn new() -> Self {
        Self {
            nodes: Vec::new(),
            first_root: NONE_IDX,
            last_root: NONE_IDX,
            root_count: 0,
        }
    }

    /// Preallocates arena capacity for `capacity` total nodes.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            nodes: Vec::with_capacity(capacity),
            first_root: NONE_IDX,
            last_root: NONE_IDX,
            root_count: 0,
        }
    }

    /// Builds a flat (depth-0) tree of `row_count` data rows keyed by their index.
    pub fn from_flat_rows(row_count: usize) -> HierarchyTree<usize> {
        let mut tree = HierarchyTree::with_capacity(row_count);
        for i in 0..row_count {
            tree.push_root(i, RowKind::Data { data_index: i });
        }
        tree
    }

    /// Clears all nodes while retaining arena capacity for zero-alloc rebuilds.
    pub fn clear(&mut self) {
        self.nodes.clear();
        self.first_root = NONE_IDX;
        self.last_root = NONE_IDX;
        self.root_count = 0;
    }

    /// Total number of nodes (expanded + collapsed) in the tree.
    #[inline]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Returns `true` when the tree contains zero nodes.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Number of top-level root nodes.
    #[inline]
    pub const fn root_count(&self) -> u32 {
        self.root_count
    }

    /// Immutable slice of all arena nodes.
    #[inline]
    pub fn nodes(&self) -> &[HierarchyNode<K>] {
        &self.nodes
    }

    /// Appends a top-level root node and returns its arena index.
    pub fn push_root(&mut self, key: K, kind: RowKind) -> usize {
        let idx = self.nodes.len();
        let idx_u32 = idx as u32;
        self.nodes.push(HierarchyNode {
            key,
            kind,
            depth: 0,
            parent: NONE_IDX,
            first_child: NONE_IDX,
            last_child: NONE_IDX,
            next_sibling: NONE_IDX,
            child_count: 0,
            has_lazy_children: false,
        });
        if self.first_root == NONE_IDX {
            self.first_root = idx_u32;
        } else {
            self.nodes[self.last_root as usize].next_sibling = idx_u32;
        }
        self.last_root = idx_u32;
        self.root_count = self.root_count.saturating_add(1);
        idx
    }

    /// Appends a child node under `parent_idx` and returns its arena index.
    /// If `parent_idx` is out of bounds, appends as a root node.
    pub fn push_child(&mut self, parent_idx: usize, key: K, kind: RowKind) -> usize {
        if parent_idx >= self.nodes.len() {
            return self.push_root(key, kind);
        }
        let depth = self.nodes[parent_idx].depth.saturating_add(1);
        let idx = self.nodes.len();
        let idx_u32 = idx as u32;
        self.nodes.push(HierarchyNode {
            key,
            kind,
            depth,
            parent: parent_idx as u32,
            first_child: NONE_IDX,
            last_child: NONE_IDX,
            next_sibling: NONE_IDX,
            child_count: 0,
            has_lazy_children: false,
        });
        let prev_last = self.nodes[parent_idx].last_child;
        if prev_last == NONE_IDX {
            self.nodes[parent_idx].first_child = idx_u32;
        } else {
            self.nodes[prev_last as usize].next_sibling = idx_u32;
        }
        self.nodes[parent_idx].last_child = idx_u32;
        self.nodes[parent_idx].child_count = self.nodes[parent_idx].child_count.saturating_add(1);
        idx
    }

    /// Marks `node_idx` as having lazy (async-loaded) children even before children are inserted.
    pub fn set_lazy_children(&mut self, node_idx: usize, has_lazy: bool) {
        if let Some(node) = self.nodes.get_mut(node_idx) {
            node.has_lazy_children = has_lazy;
        }
    }
}
