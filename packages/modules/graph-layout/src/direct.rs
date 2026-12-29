//! Stateful Direct-First [`GraphLayoutHybrid`](crate::spec::GraphLayoutHybrid) implementation
//! backed by `nativeview-graph-layout`'s deterministic overview, Sugiyama focus, BFS, routing,
//! bundling, and XXH64 cache codec primitives.

use std::collections::HashMap;

use nativeview_abi::NvModStatus;

use crate::force::ForceParams as CrateForceParams;
use crate::spec::{
    DecodedOverview, EdgeBundle, FocusEdge as WireFocusEdge, FocusLayout as WireFocusLayout,
    FocusParams as WireFocusParams, ForceParams as WireForceParams, GraphHandle, GraphInput,
    GraphLayoutHybrid, GraphStats, Neighbourhood as WireNeighbourhood,
    OverviewLayout as WireOverviewLayout, OverviewParams as WireOverviewParams, PathStep,
    Pt as WirePt,
};
use crate::{Adjacency, EdgeKind, Forest, Graph, NodeIndex};

struct StoredGraph {
    graph: Graph,
    forest: Forest,
    adj: Adjacency,
}

/// Stateful Direct-FFI engine owning precomputed [`Graph`], [`Forest`], and [`Adjacency`] tables
/// behind opaque [`GraphHandle`] IDs.
pub struct DirectGraphLayoutEngine {
    next_id: GraphHandle,
    graphs: HashMap<u64, StoredGraph>,
}

impl Default for DirectGraphLayoutEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DirectGraphLayoutEngine {
    /// Creates an empty graph layout engine with handle IDs starting at `1`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            next_id: GraphHandle(1),
            graphs: HashMap::new(),
        }
    }
}

#[inline]
fn allow_edge_kind(allowed: &[u32], kind: EdgeKind) -> bool {
    allowed.is_empty() || allowed.contains(&kind.raw())
}

#[inline]
const fn to_wire_pt(p: crate::Pt) -> WirePt {
    WirePt { x: p.x, y: p.y }
}

#[inline]
const fn from_wire_pt(p: WirePt) -> crate::Pt {
    crate::Pt { x: p.x, y: p.y }
}

macro_rules! map_symmetric_struct {
    (
        $from_fn:ident, $to_fn:ident: $wire:path => $crate_ty:path {
            direct: [$($direct:ident),* $(,)?],
            nested: [$($nested:ident: $from_sub:ident / $to_sub:ident),* $(,)?],
        }
    ) => {
        #[inline]
        fn $from_fn(src: &$wire) -> $crate_ty {
            $crate_ty {
                $($direct: src.$direct,)*
                $($nested: $from_sub(&src.$nested),)*
            }
        }

        #[inline]
        fn $to_fn(src: &$crate_ty) -> $wire {
            $wire {
                $($direct: src.$direct,)*
                $($nested: $to_sub(&src.$nested),)*
            }
        }
    };
}

map_symmetric_struct! {
    from_wire_force_params, to_wire_force_params: WireForceParams => CrateForceParams {
        direct: [iterations, theta, charge, link_gap, gravity, velocity_decay, padding, seed],
        nested: [],
    }
}

map_symmetric_struct! {
    from_wire_overview_params, to_wire_overview_params: WireOverviewParams => crate::OverviewParams {
        direct: [leaf_radius, leaf_gap, cluster_pad],
        nested: [force: from_wire_force_params / to_wire_force_params],
    }
}

#[inline]
fn from_wire_focus_params(p: &WireFocusParams) -> crate::FocusParams {
    crate::FocusParams {
        hops: p.hops,
        cap: p.cap as usize,
        node_radius: p.node_radius,
        layer_gap: p.layer_gap,
        node_gap: p.node_gap,
        max_per_col: p.max_per_col as usize,
    }
}

#[inline]
fn to_wire_focus_params(p: &crate::FocusParams) -> WireFocusParams {
    WireFocusParams {
        hops: p.hops,
        cap: u32::try_from(p.cap).unwrap_or(u32::MAX),
        node_radius: p.node_radius,
        layer_gap: p.layer_gap,
        node_gap: p.node_gap,
        max_per_col: u32::try_from(p.max_per_col).unwrap_or(u32::MAX),
    }
}

#[inline]
fn to_wire_overview_layout(layout: crate::OverviewLayout) -> WireOverviewLayout {
    WireOverviewLayout {
        pos: layout.pos.into_iter().map(to_wire_pt).collect(),
        radius: layout.radius,
    }
}

#[inline]
fn from_wire_overview_layout(layout: WireOverviewLayout) -> crate::OverviewLayout {
    crate::OverviewLayout {
        pos: layout.pos.into_iter().map(from_wire_pt).collect(),
        radius: layout.radius,
    }
}

impl GraphLayoutHybrid for DirectGraphLayoutEngine {
    fn create_graph(&mut self, input: GraphInput) -> Result<GraphHandle, NvModStatus> {
        let parents: Vec<Option<NodeIndex>> = input
            .parents
            .into_iter()
            .map(|p| {
                if p == u32::MAX {
                    None
                } else {
                    Some(NodeIndex::new(p))
                }
            })
            .collect();
        let edge_from: Vec<NodeIndex> = input.edge_from.into_iter().map(NodeIndex::new).collect();
        let edge_to: Vec<NodeIndex> = input.edge_to.into_iter().map(NodeIndex::new).collect();
        let edge_kind: Vec<EdgeKind> = input.edge_kind.into_iter().map(EdgeKind::new).collect();
        let graph = Graph::from_parts(parents, input.orders, edge_from, edge_to, edge_kind);
        let forest = Forest::new(&graph);
        let adj = Adjacency::new(&graph);

        let id = self.next_id.0;
        let next = self.next_id.0.checked_add(1).unwrap_or(1);
        self.next_id = GraphHandle(if next == 0 { 1 } else { next });
        self.graphs.insert(id, StoredGraph { graph, forest, adj });
        Ok(GraphHandle(id))
    }

    fn destroy_graph(&mut self, graph: GraphHandle) -> Result<(), NvModStatus> {
        if self.graphs.remove(&graph.raw()).is_some() {
            Ok(())
        } else {
            Err(NvModStatus::NullHandle)
        }
    }

    fn graph_stats(&mut self, graph: GraphHandle) -> Result<GraphStats, NvModStatus> {
        let stored = self.graphs.get(&graph.raw()).ok_or(NvModStatus::NullHandle)?;
        Ok(GraphStats {
            node_count: u32::try_from(stored.graph.node_count()).unwrap_or(u32::MAX),
            edge_count: u32::try_from(stored.graph.edge_count()).unwrap_or(u32::MAX),
            root_count: u32::try_from(stored.forest.roots.len()).unwrap_or(u32::MAX),
        })
    }

    fn live_graph_count(&mut self) -> u32 {
        u32::try_from(self.graphs.len()).unwrap_or(u32::MAX)
    }

    fn default_overview_params(&mut self) -> WireOverviewParams {
        to_wire_overview_params(&crate::OverviewParams::default())
    }

    fn default_focus_params(&mut self) -> WireFocusParams {
        to_wire_focus_params(&crate::FocusParams::default())
    }

    fn compute_overview(
        &mut self,
        graph: GraphHandle,
        params: WireOverviewParams,
    ) -> Result<WireOverviewLayout, NvModStatus> {
        let stored = self.graphs.get(&graph.raw()).ok_or(NvModStatus::NullHandle)?;
        let cp = from_wire_overview_params(&params);
        let layout = crate::overview(&stored.graph, &stored.forest, &cp);
        Ok(to_wire_overview_layout(layout))
    }

    fn compute_focus(
        &mut self,
        graph: GraphHandle,
        center: u32,
        params: WireFocusParams,
        allowed_edge_kinds: Vec<u32>,
    ) -> Result<WireFocusLayout, NvModStatus> {
        let stored = self.graphs.get(&graph.raw()).ok_or(NvModStatus::NullHandle)?;
        let fp = from_wire_focus_params(&params);
        let layout = crate::focus(&stored.adj, NodeIndex::new(center), &fp, |_, kind| {
            allow_edge_kind(&allowed_edge_kinds, kind)
        });
        Ok(WireFocusLayout {
            focus: layout.focus.raw(),
            nodes: layout.nodes.into_iter().map(NodeIndex::raw).collect(),
            layer: layout.layer,
            pos: layout.pos.into_iter().map(to_wire_pt).collect(),
            radius: layout.radius,
            edges: layout
                .edges
                .into_iter()
                .map(|e| WireFocusEdge {
                    edge: e.edge.raw(),
                    kind: e.kind.raw(),
                    from: u32::try_from(e.from).unwrap_or(u32::MAX),
                    to: u32::try_from(e.to).unwrap_or(u32::MAX),
                    reversed: e.reversed,
                    points: e.points.into_iter().map(to_wire_pt).collect(),
                })
                .collect(),
            truncated: layout.truncated,
        })
    }

    fn neighbourhood(
        &mut self,
        graph: GraphHandle,
        center: u32,
        hops: u32,
        cap: u32,
        allowed_edge_kinds: Vec<u32>,
    ) -> Result<WireNeighbourhood, NvModStatus> {
        let stored = self.graphs.get(&graph.raw()).ok_or(NvModStatus::NullHandle)?;
        let nb = crate::neighbourhood(
            &stored.adj,
            NodeIndex::new(center),
            hops,
            cap as usize,
            |_, kind| allow_edge_kind(&allowed_edge_kinds, kind),
        );
        Ok(WireNeighbourhood {
            nodes: nb.nodes.into_iter().map(NodeIndex::raw).collect(),
            dist: nb.dist,
            truncated: nb.truncated,
        })
    }

    fn shortest_path(
        &mut self,
        graph: GraphHandle,
        from: u32,
        to: u32,
        directed: bool,
        allowed_edge_kinds: Vec<u32>,
    ) -> Result<Option<Vec<PathStep>>, NvModStatus> {
        let stored = self.graphs.get(&graph.raw()).ok_or(NvModStatus::NullHandle)?;
        let path = crate::shortest_path(
            &stored.adj,
            NodeIndex::new(from),
            NodeIndex::new(to),
            directed,
            |_, kind| allow_edge_kind(&allowed_edge_kinds, kind),
        );
        Ok(path.map(|steps| {
            steps
                .into_iter()
                .map(|s| PathStep {
                    node: s.node.raw(),
                    edge: s.edge.map(crate::EdgeIndex::raw),
                })
                .collect()
        }))
    }

    fn compute_bundles(&mut self, graph: GraphHandle) -> Result<Vec<EdgeBundle>, NvModStatus> {
        let stored = self.graphs.get(&graph.raw()).ok_or(NvModStatus::NullHandle)?;
        let raw = crate::bundles(&stored.graph, &stored.forest);
        Ok(raw
            .into_iter()
            .map(|b| EdgeBundle {
                from_cluster: b.from.raw(),
                to_cluster: b.to.raw(),
                kind: b.kind.raw(),
                count: b.count,
            })
            .collect())
    }

    fn encode_layout(&mut self, key: &str, layout: WireOverviewLayout) -> Vec<u8> {
        let native = from_wire_overview_layout(layout);
        crate::encode(key, &native)
    }

    fn decode_layout(&mut self, bytes: &[u8]) -> Result<DecodedOverview, NvModStatus> {
        let (key, layout) = crate::decode(bytes).map_err(|err| match err {
            crate::CodecError::InvalidNodeGeometry { .. } => NvModStatus::InvalidArg,
            _ => NvModStatus::Codec,
        })?;
        Ok(DecodedOverview {
            key,
            layout: to_wire_overview_layout(layout),
        })
    }

    fn layout_digest(&mut self, layout: WireOverviewLayout) -> u64 {
        let native = from_wire_overview_layout(layout);
        crate::layout_digest(&native)
    }
}
