//! Compressed-row bidirectional adjacency, bounded BFS neighbourhoods, and shortest-path routing.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::types::{EdgeIndex, EdgeKind, Graph, NodeIndex};

/// One incidence entry in an [`Adjacency`] table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Arc {
    /// The node at the opposite end of the edge.
    pub other: NodeIndex,
    /// Index of the edge in [`Graph`].
    pub edge: EdgeIndex,
    /// Category tag of the edge.
    pub kind: EdgeKind,
    /// `true` when the edge leaves the owning node, `false` when it enters.
    pub out: bool,
}

/// Compressed sparse row (CSR) bidirectional incidence table for a [`Graph`].
///
/// Each valid edge contributes an outgoing arc at `from` and an incoming arc at `to`, in edge
/// index order. Edges with out-of-range endpoints are skipped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adjacency {
    start: Vec<u32>,
    arcs: Vec<Arc>,
}

impl Adjacency {
    /// Builds a CSR adjacency table for `graph`.
    pub fn new(graph: &Graph) -> Self {
        let n = graph.node_count();
        let mut count = vec![0u32; n + 1];
        for (_, e) in graph.edges() {
            if e.from.index() < n && e.to.index() < n {
                count[e.from.index() + 1] = count[e.from.index() + 1].saturating_add(1);
                count[e.to.index() + 1] = count[e.to.index() + 1].saturating_add(1);
            }
        }
        for i in 0..n {
            count[i + 1] = count[i + 1].saturating_add(count[i]);
        }
        let mut fill = count.clone();
        let mut arcs = vec![
            Arc {
                other: NodeIndex::new(0),
                edge: EdgeIndex::new(0),
                kind: EdgeKind::DEFAULT,
                out: false,
            };
            count[n] as usize
        ];
        for (edge, e) in graph.edges() {
            if e.from.index() >= n || e.to.index() >= n {
                continue;
            }
            let a = e.from.index();
            let b = e.to.index();
            arcs[fill[a] as usize] = Arc {
                other: e.to,
                edge,
                kind: e.kind,
                out: true,
            };
            fill[a] += 1;
            arcs[fill[b] as usize] = Arc {
                other: e.from,
                edge,
                kind: e.kind,
                out: false,
            };
            fill[b] += 1;
        }
        Self { start: count, arcs }
    }

    /// Number of nodes indexed by this table.
    #[inline]
    pub fn len(&self) -> usize {
        self.start.len().saturating_sub(1)
    }

    /// Returns `true` when the table indexes zero nodes.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Incident arcs for `node` (empty slice when `node` is out of bounds).
    #[inline]
    pub fn of(&self, node: NodeIndex) -> &[Arc] {
        let i = node.index();
        if i + 1 >= self.start.len() {
            return &[];
        }
        &self.arcs[self.start[i] as usize..self.start[i + 1] as usize]
    }
}

/// Nodes reachable within `hops` undirected steps of a starting node, bounded by `cap`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Neighbourhood {
    /// Visited nodes in deterministic BFS order (`start` first, arcs in edge order).
    pub nodes: Vec<NodeIndex>,
    /// Hop distance from `start`, parallel to `nodes`.
    pub dist: Vec<u32>,
    /// `true` when `cap` truncated discovery before exhausting all reachable nodes.
    pub truncated: bool,
}

/// Collects up to `cap` nodes within `hops` edges (either direction) of `start` along edges
/// accepted by `take(edge_index, edge_kind)`.
pub fn neighbourhood(
    adj: &Adjacency,
    start: NodeIndex,
    hops: u32,
    cap: usize,
    take: impl Fn(EdgeIndex, EdgeKind) -> bool,
) -> Neighbourhood {
    if start.index() >= adj.len() {
        return Neighbourhood {
            nodes: Vec::new(),
            dist: Vec::new(),
            truncated: false,
        };
    }
    if cap == 0 {
        return Neighbourhood {
            nodes: Vec::new(),
            dist: Vec::new(),
            truncated: true,
        };
    }
    let mut seen = HashSet::from([start]);
    let mut nodes = vec![start];
    let mut dist = vec![0u32];
    let mut truncated = false;
    let mut head = 0usize;
    'bfs: while head < nodes.len() {
        let v = nodes[head];
        let d = dist[head];
        head += 1;
        if d == hops {
            continue;
        }
        for a in adj.of(v) {
            if !take(a.edge, a.kind) || seen.contains(&a.other) {
                continue;
            }
            if nodes.len() >= cap {
                truncated = true;
                break 'bfs;
            }
            seen.insert(a.other);
            nodes.push(a.other);
            dist.push(d + 1);
        }
    }
    Neighbourhood {
        nodes,
        dist,
        truncated,
    }
}

/// One step along a shortest path (`edge` is `None` for the origin node).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    /// Visited node at this step along the path.
    pub node: NodeIndex,
    /// Edge traversed to reach `node`, or `None` for the starting node.
    pub edge: Option<EdgeIndex>,
}

/// Finds a deterministic shortest path from `from` to `to` along edges accepted by
/// `take(edge_index, edge_kind)`.
///
/// Follows edge direction when `directed` is `true`, otherwise traverses either direction. Among
/// equal-length shortest paths, returns the first discovered in edge index order.
pub fn shortest_path(
    adj: &Adjacency,
    from: NodeIndex,
    to: NodeIndex,
    directed: bool,
    take: impl Fn(EdgeIndex, EdgeKind) -> bool,
) -> Option<Vec<Step>> {
    if from.index() >= adj.len() || to.index() >= adj.len() {
        return None;
    }
    let mut back: HashMap<NodeIndex, (NodeIndex, EdgeIndex)> = HashMap::new();
    let mut queue = VecDeque::from([from]);
    let mut seen = HashSet::from([from]);
    while let Some(v) = queue.pop_front() {
        if v == to {
            let mut steps = Vec::new();
            let mut at = to;
            while let Some(&(prev, edge)) = back.get(&at) {
                steps.push(Step {
                    node: at,
                    edge: Some(edge),
                });
                at = prev;
            }
            steps.push(Step {
                node: from,
                edge: None,
            });
            steps.reverse();
            return Some(steps);
        }
        for a in adj.of(v) {
            if (directed && !a.out) || !take(a.edge, a.kind) || !seen.insert(a.other) {
                continue;
            }
            back.insert(a.other, (v, a.edge));
            queue.push_back(a.other);
        }
    }
    None
}
