//! Nested hierarchical overview layout.
//!
//! Leaf-only sibling groups are packed on a hexagonal disc ([`crate::pack::hex`]); groups
//! containing sub-clusters are placed by the Barnes–Hut circle force solver ([`crate::force`])
//! using edges lifted to the siblings below their lowest common ancestor; every parent receives an
//! enclosing circle around its children plus `cluster_pad`.

use core::cmp::Reverse;

use crate::force::{self, ForceParams, Link};
use crate::forest::Forest;
use crate::geom::{Pt, enclosing};
use crate::pack;
use crate::types::{Graph, NodeIndex};

/// Parameters controlling the nested overview layout.
#[derive(Clone, Debug, PartialEq)]
pub struct OverviewParams {
    /// Circle radius assigned to every leaf node.
    pub leaf_radius: f32,
    /// Minimum edge-to-edge gap separating packed leaf siblings.
    pub leaf_gap: f32,
    /// Padding between a cluster's children and its enclosing perimeter.
    pub cluster_pad: f32,
    /// Barnes–Hut force solver tuning used for non-leaf sibling groups.
    pub force: ForceParams,
}

impl Default for OverviewParams {
    fn default() -> Self {
        Self {
            leaf_radius: 1.0,
            leaf_gap: 0.8,
            cluster_pad: 1.5,
            force: ForceParams::default(),
        }
    }
}

/// World-space circle positions and radii for every node in a [`Graph`] (indexed by [`NodeIndex`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OverviewLayout {
    /// World-space centre position for each node.
    pub pos: Vec<Pt>,
    /// Circle radius for each node (enclosing perimeter for clusters, `leaf_radius` for leaves).
    pub radius: Vec<f32>,
}

/// Lifts every cross-branch edge to the two siblings directly below their lowest common ancestor
/// (`None` for root-level siblings), returning sorted `(parent_group, sibling_lo, sibling_hi)`.
fn sibling_links(graph: &Graph, forest: &Forest) -> Vec<(Option<NodeIndex>, NodeIndex, NodeIndex)> {
    let n = forest.len();
    let mut ca = Vec::new();
    let mut cb = Vec::new();
    let mut out = Vec::with_capacity(graph.edge_count());
    for (_, e) in graph.edges() {
        if e.from.index() >= n || e.to.index() >= n {
            continue;
        }
        forest.chain(e.from, &mut ca);
        forest.chain(e.to, &mut cb);
        let k = ca.iter().zip(&cb).take_while(|(x, y)| x == y).count();
        if k == ca.len() || k == cb.len() {
            continue;
        }
        let group = if k == 0 { None } else { Some(ca[k - 1]) };
        let (x, y) = (ca[k].min(cb[k]), ca[k].max(cb[k]));
        out.push((group, x, y));
    }
    out.sort_unstable();
    out
}

/// Computes the deterministic nested overview layout for `graph` and its resolved `forest`.
pub fn overview(graph: &Graph, forest: &Forest, params: &OverviewParams) -> OverviewLayout {
    let n = forest.len();
    let leaf_radius = if params.leaf_radius.is_finite() && params.leaf_radius > 0.0 {
        params.leaf_radius
    } else {
        1.0
    };
    let leaf_gap = if params.leaf_gap.is_finite() && params.leaf_gap >= 0.0 {
        params.leaf_gap
    } else {
        0.0
    };
    let cluster_pad = if params.cluster_pad.is_finite() && params.cluster_pad >= 0.0 {
        params.cluster_pad
    } else {
        0.0
    };
    let sanitized = OverviewParams {
        leaf_radius,
        leaf_gap,
        cluster_pad,
        force: params.force.clone(),
    };

    let mut offset = vec![Pt::ZERO; n];
    let mut radius = vec![leaf_radius; n];
    let links = sibling_links(graph, forest);

    // Bottom-up order: deepest clusters first so every child radius is known before its parent.
    let mut order: Vec<NodeIndex> = (0..n)
        .map(|i| NodeIndex::new(i as u32))
        .filter(|&ix| !forest.is_leaf(ix))
        .collect();
    order.sort_by_key(|&ix| (Reverse(forest.depth[ix.index()]), ix));

    for group in order.iter().copied().map(Some).chain(core::iter::once(None)) {
        let kids: &[NodeIndex] = match group {
            Some(g) => &forest.children[g.index()],
            None => &forest.roots,
        };
        let placed = place(kids, group, &links, forest, &radius, &sanitized);
        let (centre, r) = enclosing(
            placed
                .iter()
                .zip(kids)
                .map(|(&q, &k)| (q, radius[k.index()])),
        );
        for (&k, &q) in kids.iter().zip(&placed) {
            offset[k.index()] = q - centre;
        }
        if let Some(g) = group {
            radius[g.index()] = (r + cluster_pad).max(leaf_radius);
        }
    }

    let mut pos = vec![Pt::ZERO; n];
    let mut stack: Vec<NodeIndex> = forest.roots.clone();
    for &r in &forest.roots {
        pos[r.index()] = offset[r.index()];
    }
    while let Some(v) = stack.pop() {
        let parent_pos = pos[v.index()];
        for &c in &forest.children[v.index()] {
            pos[c.index()] = parent_pos + offset[c.index()];
            stack.push(c);
        }
    }

    OverviewLayout { pos, radius }
}

/// Places sibling nodes `kids` under `group` relative to each other.
fn place(
    kids: &[NodeIndex],
    group: Option<NodeIndex>,
    links: &[(Option<NodeIndex>, NodeIndex, NodeIndex)],
    forest: &Forest,
    radius: &[f32],
    params: &OverviewParams,
) -> Vec<Pt> {
    if kids.iter().all(|&k| forest.is_leaf(k)) {
        return pack::hex(kids.len(), params.leaf_radius, params.leaf_gap);
    }
    let mut local: Vec<(NodeIndex, u32)> = kids
        .iter()
        .enumerate()
        .map(|(j, &k)| (k, j as u32))
        .collect();
    local.sort_unstable();
    let at = |k: NodeIndex| {
        local
            .binary_search_by_key(&k, |x| x.0)
            .ok()
            .map(|j| local[j].1)
    };
    let lo = links.partition_point(|l| l.0 < group);
    let hi = lo + links[lo..].partition_point(|l| l.0 == group);
    let mut ls: Vec<Link> = Vec::new();
    for w in links[lo..hi].chunk_by(|x, y| (x.1, x.2) == (y.1, y.2)) {
        if let (Some(a), Some(b)) = (at(w[0].1), at(w[0].2)) {
            ls.push(Link {
                a,
                b,
                w: 1.0 + (w.len() as f32).ln(),
            });
        }
    }
    let r: Vec<f32> = kids.iter().map(|&k| radius[k.index()]).collect();
    let mut fp = params.force.clone();
    fp.padding = fp.padding.max(params.leaf_gap);
    force::layout(&r, &ls, &fp)
}
