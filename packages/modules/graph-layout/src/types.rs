//! Generic flat-array (SoA) hierarchical graph input and typed `#[repr(transparent)]` handles.

use core::fmt;

/// Dense 0-based index of a node in a [`Graph`].
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeIndex(u32);

impl NodeIndex {
    /// Sentinel representing an invalid/absent node index (`u32::MAX`).
    pub const INVALID: Self = Self(u32::MAX);

    /// Wraps a raw 0-based `u32` node index.
    #[inline]
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    /// Returns the raw `u32` index.
    #[inline]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns the index widened to `usize` for slice indexing.
    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }

    /// Returns `true` when this index is not [`Self::INVALID`].
    #[inline]
    pub const fn is_valid(self) -> bool {
        self.0 != u32::MAX
    }
}

impl fmt::Display for NodeIndex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "NodeIndex({})", self.0)
    }
}

/// Dense 0-based index of a directed edge in a [`Graph`].
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EdgeIndex(u32);

impl EdgeIndex {
    /// Wraps a raw 0-based `u32` edge index.
    #[inline]
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    /// Returns the raw `u32` index.
    #[inline]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns the index widened to `usize` for slice indexing.
    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

impl fmt::Display for EdgeIndex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "EdgeIndex({})", self.0)
    }
}

/// Opaque numeric category tag for an edge (for filtering and LOD bundling).
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EdgeKind(u32);

impl EdgeKind {
    /// Default uncategorized edge kind (`0`).
    pub const DEFAULT: Self = Self(0);

    /// Wraps a raw numeric edge category tag.
    #[inline]
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    /// Returns the raw `u32` category tag.
    #[inline]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

impl fmt::Display for EdgeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "EdgeKind({})", self.0)
    }
}

/// One directed edge between two nodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Edge {
    /// Source node index.
    pub from: NodeIndex,
    /// Target node index.
    pub to: NodeIndex,
    /// Category tag used for filtering and LOD bundling.
    pub kind: EdgeKind,
}

/// Structure-of-Arrays (SoA) hierarchical directed graph.
///
/// Nodes are identified by dense [`NodeIndex`] values `0..node_count()`. Each node may optionally
/// name a parent node (forming a forest; out-of-range parents and parent cycles are safely turned
/// into roots by [`crate::Forest::new`]) and an integer `order` key used to sort siblings
/// deterministically (with [`NodeIndex`] breaking ties).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Graph {
    parent: Vec<Option<NodeIndex>>,
    order: Vec<u64>,
    edge_from: Vec<NodeIndex>,
    edge_to: Vec<NodeIndex>,
    edge_kind: Vec<EdgeKind>,
}

impl Graph {
    /// Creates an empty graph.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an empty graph with preallocated node and edge capacities.
    pub fn with_capacity(nodes: usize, edges: usize) -> Self {
        Self {
            parent: Vec::with_capacity(nodes),
            order: Vec::with_capacity(nodes),
            edge_from: Vec::with_capacity(edges),
            edge_to: Vec::with_capacity(edges),
            edge_kind: Vec::with_capacity(edges),
        }
    }

    /// Builds a graph from flat SoA slices.
    ///
    /// If `orders` is shorter than `parents`, missing entries default to `0`; extra entries are
    /// ignored. If edge arrays differ in length, the shortest length is used.
    pub fn from_parts(
        parents: Vec<Option<NodeIndex>>,
        mut orders: Vec<u64>,
        mut edge_from: Vec<NodeIndex>,
        mut edge_to: Vec<NodeIndex>,
        mut edge_kind: Vec<EdgeKind>,
    ) -> Self {
        let n = parents.len();
        orders.resize(n, 0);
        let m = edge_from.len().min(edge_to.len()).min(edge_kind.len());
        edge_from.truncate(m);
        edge_to.truncate(m);
        edge_kind.truncate(m);
        Self {
            parent: parents,
            order: orders,
            edge_from,
            edge_to,
            edge_kind,
        }
    }

    /// Appends a node with optional `parent` and default sibling order `0`.
    pub fn add_node(&mut self, parent: Option<NodeIndex>) -> NodeIndex {
        self.add_node_ordered(parent, 0)
    }

    /// Appends a node with optional `parent` and explicit sibling `order` key.
    pub fn add_node_ordered(&mut self, parent: Option<NodeIndex>, order: u64) -> NodeIndex {
        let idx = u32::try_from(self.parent.len()).unwrap_or(u32::MAX - 1);
        self.parent.push(parent);
        self.order.push(order);
        NodeIndex::new(idx)
    }

    /// Appends a directed edge from `from` to `to` tagged with `kind`.
    pub fn add_edge(&mut self, from: NodeIndex, to: NodeIndex, kind: EdgeKind) -> EdgeIndex {
        let idx = u32::try_from(self.edge_from.len()).unwrap_or(u32::MAX);
        self.edge_from.push(from);
        self.edge_to.push(to);
        self.edge_kind.push(kind);
        EdgeIndex::new(idx)
    }

    /// Total number of nodes in the graph.
    #[inline]
    pub fn node_count(&self) -> usize {
        self.parent.len()
    }

    /// Total number of directed edges in the graph.
    #[inline]
    pub fn edge_count(&self) -> usize {
        self.edge_from.len()
    }

    /// Returns `true` when the graph contains zero nodes.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.parent.is_empty()
    }

    /// Parallel slice of optional parent indices for each node.
    #[inline]
    pub fn parents(&self) -> &[Option<NodeIndex>] {
        &self.parent
    }

    /// Parallel slice of deterministic sibling sort keys for each node.
    #[inline]
    pub fn orders(&self) -> &[u64] {
        &self.order
    }

    /// Parallel slice of source node indices for each edge.
    #[inline]
    pub fn edge_from(&self) -> &[NodeIndex] {
        &self.edge_from
    }

    /// Parallel slice of target node indices for each edge.
    #[inline]
    pub fn edge_to(&self) -> &[NodeIndex] {
        &self.edge_to
    }

    /// Parallel slice of edge category tags for each edge.
    #[inline]
    pub fn edge_kind(&self) -> &[EdgeKind] {
        &self.edge_kind
    }

    /// Returns the edge at `ix`, or `None` if out of bounds.
    #[inline]
    pub fn edge(&self, ix: EdgeIndex) -> Option<Edge> {
        let i = ix.index();
        Some(Edge {
            from: *self.edge_from.get(i)?,
            to: *self.edge_to.get(i)?,
            kind: *self.edge_kind.get(i)?,
        })
    }

    /// Iterates over all edges in index order as `(EdgeIndex, Edge)`.
    pub fn edges(&self) -> impl ExactSizeIterator<Item = (EdgeIndex, Edge)> + '_ {
        (0..self.edge_from.len()).map(|i| {
            (
                EdgeIndex::new(i as u32),
                Edge {
                    from: self.edge_from[i],
                    to: self.edge_to[i],
                    kind: self.edge_kind[i],
                },
            )
        })
    }
}
