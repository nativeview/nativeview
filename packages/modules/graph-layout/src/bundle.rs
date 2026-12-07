//! Cluster-level LOD edge bundling for low-zoom graph rendering.
//!
//! Aggregates every edge whose endpoints lie in different clusters ([`Forest::cluster`]), counted
//! once per `(from_cluster, to_cluster, kind)` triple.

use crate::forest::Forest;
use crate::types::{EdgeKind, Graph, NodeIndex};

/// One aggregated cluster-to-cluster edge bundle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Bundle {
    /// Source cluster node index.
    pub from: NodeIndex,
    /// Target cluster node index.
    pub to: NodeIndex,
    /// Shared edge category tag for all bundled edges.
    pub kind: EdgeKind,
    /// Number of individual edges aggregated into this bundle.
    pub count: u32,
}

/// Computes all inter-cluster edge bundles of `graph`, sorted by `(from, to, kind)`.
pub fn bundles(graph: &Graph, forest: &Forest) -> Vec<Bundle> {
    let n = forest.len();
    let mut raw: Vec<(NodeIndex, NodeIndex, EdgeKind)> = graph
        .edges()
        .filter_map(|(_, e)| {
            if e.from.index() >= n || e.to.index() >= n {
                return None;
            }
            let a = forest.cluster(e.from);
            let b = forest.cluster(e.to);
            (a != b).then_some((a, b, e.kind))
        })
        .collect();
    raw.sort_unstable();
    raw.chunk_by(|x, y| x == y)
        .map(|g| Bundle {
            from: g[0].0,
            to: g[0].1,
            kind: g[0].2,
            count: u32::try_from(g.len()).unwrap_or(u32::MAX),
        })
        .collect()
}
