//! Cycle-safe hierarchy (forest) derived from a [`Graph`].
//!
//! Every node sits under its parent with siblings sorted deterministically (by `(order, index)` or
//! a caller-provided comparator). An out-of-range parent or any node on a parent cycle becomes a
//! root so malformed inputs never panic or loop.

use core::cmp::Ordering;

use crate::types::{Graph, NodeIndex};

/// Resolved hierarchy of a [`Graph`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Forest {
    /// Validated, cycle-free parent index for each node (`None` for roots).
    pub parent: Vec<Option<NodeIndex>>,
    /// Deterministically sorted direct children list for each node.
    pub children: Vec<Vec<NodeIndex>>,
    /// Top-level roots in deterministic sibling order.
    pub roots: Vec<NodeIndex>,
    /// Tree depth per node (`0` for roots).
    pub depth: Vec<u32>,
}

impl Forest {
    /// Builds a forest from `graph`, sorting siblings by `(graph.orders()[i], i)`.
    pub fn new(graph: &Graph) -> Self {
        let orders = graph.orders();
        Self::with_sibling_cmp(graph, |a, b| {
            orders[a.index()].cmp(&orders[b.index()]).then(a.cmp(&b))
        })
    }

    /// Builds a forest from `graph`, sorting each sibling list and the root list with `cmp`.
    pub fn with_sibling_cmp(
        graph: &Graph,
        mut cmp: impl FnMut(NodeIndex, NodeIndex) -> Ordering,
    ) -> Self {
        let n = graph.node_count();
        let mut parent: Vec<Option<NodeIndex>> = graph
            .parents()
            .iter()
            .map(|p| p.filter(|ix| ix.is_valid() && ix.index() < n))
            .collect();

        // Break parent cycles using three-colour traversal (0 = unvisited, 1 = on path, 2 = done).
        // Every node on a cycle becomes a root; descendants of a cycle stay attached below it.
        let mut colour = vec![0u8; n];
        let mut path = Vec::new();
        for start in 0..n {
            let mut v = start;
            while colour[v] == 0 {
                colour[v] = 1;
                path.push(v);
                match parent[v] {
                    Some(p) => v = p.index(),
                    None => break,
                }
            }
            if colour[v] == 1 && parent[v].is_some() {
                let at = path.iter().position(|&x| x == v).unwrap_or(0);
                for &c in &path[at..] {
                    parent[c] = None;
                }
            }
            for &c in &path {
                colour[c] = 2;
            }
            path.clear();
        }

        let mut children = vec![Vec::new(); n];
        let mut roots = Vec::new();
        for (i, &p) in parent.iter().enumerate() {
            let ix = NodeIndex::new(i as u32);
            match p {
                Some(pa) => children[pa.index()].push(ix),
                None => roots.push(ix),
            }
        }

        for kids in &mut children {
            kids.sort_by(|&a, &b| cmp(a, b));
        }
        roots.sort_by(|&a, &b| cmp(a, b));

        let mut depth = vec![0u32; n];
        let mut stack: Vec<NodeIndex> = roots.clone();
        while let Some(v) = stack.pop() {
            let next_depth = depth[v.index()] + 1;
            for &c in &children[v.index()] {
                depth[c.index()] = next_depth;
                stack.push(c);
            }
        }

        Self {
            parent,
            children,
            roots,
            depth,
        }
    }

    /// Total number of nodes in the forest.
    #[inline]
    pub fn len(&self) -> usize {
        self.parent.len()
    }

    /// Returns `true` when the forest contains zero nodes.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.parent.is_empty()
    }

    /// Returns `true` when `node` has no children (or is out of bounds).
    #[inline]
    pub fn is_leaf(&self, node: NodeIndex) -> bool {
        self.children.get(node.index()).is_none_or(Vec::is_empty)
    }

    /// Returns the cluster node `node` belongs to: itself when it has children, else its parent
    /// (a root leaf is its own cluster).
    #[inline]
    pub fn cluster(&self, node: NodeIndex) -> NodeIndex {
        if self.is_leaf(node) {
            self.parent
                .get(node.index())
                .copied()
                .flatten()
                .unwrap_or(node)
        } else {
            node
        }
    }

    /// Writes the ancestor chain from the root down to `node` (both inclusive) into `out`.
    pub fn chain(&self, node: NodeIndex, out: &mut Vec<NodeIndex>) {
        out.clear();
        if node.index() >= self.parent.len() {
            return;
        }
        let mut cur = Some(node);
        while let Some(x) = cur {
            out.push(x);
            cur = self.parent[x.index()];
        }
        out.reverse();
    }

    /// Returns the root ancestor above `node`.
    pub fn root(&self, mut node: NodeIndex) -> NodeIndex {
        while let Some(p) = self.parent.get(node.index()).copied().flatten() {
            node = p;
        }
        node
    }
}
