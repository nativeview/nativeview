//! Hierarchical graph presets, layout computation (`overview`, `focus`, `bundles`,
//! `shortest_path`), and `XXH64`-verified binary `encode`/`decode` cache state.

use std::sync::Arc;

use nativeview_graph_layout::{
    Adjacency, Bundle, EdgeKind, FocusLayout, FocusParams, Forest, Graph, NodeIndex,
    OverviewLayout, OverviewParams, Step, bundles, decode, encode, focus, layout_digest, overview,
    shortest_path,
};

/// Semantic edge categories exercised across LOD bundling and Sugiyama routing.
pub const EDGE_DATAFLOW: EdgeKind = EdgeKind::new(0);
pub const EDGE_CONTROL: EdgeKind = EdgeKind::new(1);
pub const EDGE_BRIDGE: EdgeKind = EdgeKind::new(2);

/// Available hierarchical graph presets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GraphPreset {
    EngineDag,
    MicroservicesMesh,
    OrgTree,
}

impl GraphPreset {
    pub const ALL: [Self; 3] = [Self::EngineDag, Self::MicroservicesMesh, Self::OrgTree];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::EngineDag => "Engine DAG",
            Self::MicroservicesMesh => "Microservices Mesh",
            Self::OrgTree => "Org Tree",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::EngineDag => "preset-btn-engine-dag",
            Self::MicroservicesMesh => "preset-btn-microservices",
            Self::OrgTree => "preset-btn-org-tree",
        }
    }

    #[must_use]
    pub const fn cache_key(self) -> &'static str {
        match self {
            Self::EngineDag => "engine-dag-v1",
            Self::MicroservicesMesh => "microservices-mesh-v1",
            Self::OrgTree => "org-tree-v1",
        }
    }

    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::EngineDag => "4 clusters · 24 nodes · layered engine pipeline DAG",
            Self::MicroservicesMesh => {
                "5 clusters · 32 nodes · distributed service mesh with feedback loop"
            }
            Self::OrgTree => {
                "3 hierarchy levels · 20 nodes · nested divisions & cross-team dependencies"
            }
        }
    }
}

/// Active layout visualization mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViewMode {
    Overview,
    Focus,
}

impl ViewMode {
    pub const ALL: [Self; 2] = [Self::Overview, Self::Focus];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Focus => "Focus (Sugiyama)",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Overview => "mode-btn-overview",
            Self::Focus => "mode-btn-focus",
        }
    }
}

/// Metadata parallel to `Graph` node indices for labels and palette grouping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeMeta {
    pub name: &'static str,
    pub palette_slot: u8,
    pub is_cluster: bool,
}

/// Built hierarchical graph preset with precomputed `Forest` and CSR `Adjacency`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetGraph {
    pub preset: GraphPreset,
    pub graph: Graph,
    pub forest: Forest,
    pub adj: Adjacency,
    pub meta: Vec<NodeMeta>,
    pub focus_candidates: Vec<NodeIndex>,
    pub path_start: NodeIndex,
    pub path_end: NodeIndex,
}

impl PresetGraph {
    #[must_use]
    pub fn name(&self, ix: NodeIndex) -> &'static str {
        self.meta.get(ix.index()).map_or("?", |m| m.name)
    }

    #[must_use]
    pub fn palette_slot(&self, ix: NodeIndex) -> u8 {
        self.meta.get(ix.index()).map_or(0, |m| m.palette_slot)
    }

    #[must_use]
    pub fn cluster_count(&self) -> usize {
        self.meta.iter().filter(|m| m.is_cluster).count()
    }

    #[must_use]
    pub fn leaf_count(&self) -> usize {
        self.meta.iter().filter(|m| !m.is_cluster).count()
    }
}

/// Result of `encode`/`decode` binary cache round-trip and `layout_digest` verification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheVerification {
    pub bytes_len: usize,
    pub roundtrip_ok: bool,
    pub digest: u64,
}

/// Complete deterministic layout snapshot driving both the SVG renderer and telemetry bar.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphSnapshot {
    pub preset_graph: Arc<PresetGraph>,
    pub preset: GraphPreset,
    pub view_mode: ViewMode,
    pub hops: u32,
    pub focus_slot: usize,
    pub focus_node: NodeIndex,
    pub show_shortest_path: bool,
    pub overview: OverviewLayout,
    pub bundles: Vec<Bundle>,
    pub focus_layout: FocusLayout,
    pub shortest_path_steps: Vec<Step>,
    pub cache: CacheVerification,
}

impl GraphSnapshot {
    #[must_use]
    pub fn focus_name(&self) -> &'static str {
        self.preset_graph.name(self.focus_node)
    }

    #[must_use]
    pub fn path_summary(&self) -> String {
        if self.shortest_path_steps.is_empty() {
            return "No route".to_owned();
        }
        let names: Vec<&str> = self
            .shortest_path_steps
            .iter()
            .map(|step| self.preset_graph.name(step.node))
            .collect();
        let hops = self.shortest_path_steps.len().saturating_sub(1);
        format!("{} ({hops} hops)", names.join(" -> "))
    }

    #[must_use]
    pub fn focus_layer_count(&self) -> usize {
        self.focus_layout
            .layer
            .iter()
            .copied()
            .max()
            .map_or(0, |m| m as usize + 1)
    }
}

struct GraphBuilder {
    graph: Graph,
    meta: Vec<NodeMeta>,
}

impl GraphBuilder {
    fn new() -> Self {
        Self {
            graph: Graph::new(),
            meta: Vec::new(),
        }
    }

    fn cluster(&mut self, parent: Option<NodeIndex>, name: &'static str, slot: u8) -> NodeIndex {
        let ix = self.graph.add_node_ordered(parent, self.meta.len() as u64);
        self.meta.push(NodeMeta { name, palette_slot: slot, is_cluster: true });
        ix
    }

    fn leaf(&mut self, parent: Option<NodeIndex>, name: &'static str, slot: u8) -> NodeIndex {
        let ix = self.graph.add_node_ordered(parent, self.meta.len() as u64);
        self.meta.push(NodeMeta { name, palette_slot: slot, is_cluster: false });
        ix
    }

    fn edges(&mut self, list: &[(NodeIndex, NodeIndex, EdgeKind)]) {
        for &(from, to, kind) in list {
            self.graph.add_edge(from, to, kind);
        }
    }

    fn finish(
        self,
        preset: GraphPreset,
        focus_candidates: Vec<NodeIndex>,
        path_start: NodeIndex,
        path_end: NodeIndex,
    ) -> PresetGraph {
        let forest = Forest::new(&self.graph);
        let adj = Adjacency::new(&self.graph);
        PresetGraph {
            preset,
            graph: self.graph,
            forest,
            adj,
            meta: self.meta,
            focus_candidates,
            path_start,
            path_end,
        }
    }
}

/// Builds the selected hierarchical [`PresetGraph`].
#[must_use]
pub fn build_preset_graph(preset: GraphPreset) -> PresetGraph {
    match preset {
        GraphPreset::EngineDag => build_engine_dag(),
        GraphPreset::MicroservicesMesh => build_microservices_mesh(),
        GraphPreset::OrgTree => build_org_tree(),
    }
}

fn build_engine_dag() -> PresetGraph {
    let mut b = GraphBuilder::new();
    // 4 clusters + 20 leaf crates = 24 nodes
    let c_core = b.cluster(None, "Core", 0);
    let [abi, store, reactive, style, view] =
        ["abi", "store", "reactive", "style", "view"].map(|n| b.leaf(Some(c_core), n, 0));

    let c_layout = b.cluster(None, "Layout", 1);
    let [taffy, text_run, hit_test, scroll, graph] =
        ["taffy", "text-run", "hit-test", "scroll", "graph"].map(|n| b.leaf(Some(c_layout), n, 1));

    let c_render = b.cluster(None, "Render", 2);
    let [scene, svg, canvas, skia, wgpu] =
        ["scene", "svg", "canvas", "skia", "wgpu"].map(|n| b.leaf(Some(c_render), n, 2));

    let c_hosts = b.cluster(None, "Hosts", 3);
    let [desktop, web_dom, apple, android, flutter] =
        ["desktop", "web-dom", "apple", "android", "flutter"].map(|n| b.leaf(Some(c_hosts), n, 3));

    b.edges(&[
        (abi, store, EDGE_DATAFLOW),
        (store, reactive, EDGE_DATAFLOW),
        (abi, style, EDGE_DATAFLOW),
        (reactive, view, EDGE_CONTROL),
        (style, view, EDGE_DATAFLOW),
        (taffy, hit_test, EDGE_DATAFLOW),
        (text_run, taffy, EDGE_DATAFLOW),
        (scroll, hit_test, EDGE_CONTROL),
        (graph, hit_test, EDGE_DATAFLOW),
        (scene, skia, EDGE_DATAFLOW),
        (scene, wgpu, EDGE_DATAFLOW),
        (svg, scene, EDGE_DATAFLOW),
        (canvas, scene, EDGE_DATAFLOW),
        (store, taffy, EDGE_DATAFLOW),
        (style, taffy, EDGE_DATAFLOW),
        (style, text_run, EDGE_DATAFLOW),
        (view, scroll, EDGE_CONTROL),
        (store, graph, EDGE_DATAFLOW),
        (store, scene, EDGE_DATAFLOW),
        (view, svg, EDGE_CONTROL),
        (view, canvas, EDGE_CONTROL),
        (taffy, scene, EDGE_DATAFLOW),
        (hit_test, scene, EDGE_CONTROL),
        (graph, svg, EDGE_DATAFLOW),
        (skia, desktop, EDGE_BRIDGE),
        (wgpu, desktop, EDGE_BRIDGE),
        (scene, web_dom, EDGE_BRIDGE),
        (svg, web_dom, EDGE_BRIDGE),
        (scene, apple, EDGE_BRIDGE),
        (scene, android, EDGE_BRIDGE),
        (scene, flutter, EDGE_BRIDGE),
        (abi, apple, EDGE_BRIDGE),
        (abi, android, EDGE_BRIDGE),
    ]);
    b.finish(GraphPreset::EngineDag, vec![scene, taffy, view, store], abi, flutter)
}

fn build_microservices_mesh() -> PresetGraph {
    let mut b = GraphBuilder::new();
    // 5 clusters + 27 service leaves = 32 nodes
    let c_edge = b.cluster(None, "Edge", 0);
    let [cdn, waf, api_gw, rate_lim, router] =
        ["cdn", "waf", "api-gw", "rate-lim", "router"].map(|n| b.leaf(Some(c_edge), n, 0));

    let c_id = b.cluster(None, "Identity", 1);
    let [oauth, sso, token, rbac, audit] =
        ["oauth", "sso", "token", "rbac", "audit"].map(|n| b.leaf(Some(c_id), n, 1));

    let c_com = b.cluster(None, "Commerce", 2);
    let [catalog, cart, pricing, promo, checkout, orders] =
        ["catalog", "cart", "pricing", "promo", "checkout", "orders"]
            .map(|n| b.leaf(Some(c_com), n, 2));

    let c_pay = b.cluster(None, "Payments", 3);
    let [risk, stripe, ledger, invoice, payout] =
        ["risk", "stripe", "ledger", "invoice", "payout"].map(|n| b.leaf(Some(c_pay), n, 3));

    let c_plat = b.cluster(None, "Platform", 4);
    let [kafka, redis, pg_core, search, metrics, traces] =
        ["kafka", "redis", "pg-core", "search", "metrics", "traces"]
            .map(|n| b.leaf(Some(c_plat), n, 4));

    b.edges(&[
        (cdn, waf, EDGE_DATAFLOW),
        (waf, api_gw, EDGE_DATAFLOW),
        (api_gw, rate_lim, EDGE_CONTROL),
        (api_gw, router, EDGE_DATAFLOW),
        (oauth, token, EDGE_CONTROL),
        (sso, oauth, EDGE_CONTROL),
        (token, rbac, EDGE_CONTROL),
        (rbac, audit, EDGE_DATAFLOW),
        (catalog, cart, EDGE_DATAFLOW),
        (pricing, cart, EDGE_DATAFLOW),
        (promo, pricing, EDGE_CONTROL),
        (cart, checkout, EDGE_DATAFLOW),
        (checkout, orders, EDGE_DATAFLOW),
        (risk, stripe, EDGE_CONTROL),
        (stripe, ledger, EDGE_DATAFLOW),
        (ledger, invoice, EDGE_DATAFLOW),
        (ledger, payout, EDGE_DATAFLOW),
        (api_gw, oauth, EDGE_CONTROL),
        (api_gw, token, EDGE_CONTROL),
        (router, catalog, EDGE_DATAFLOW),
        (router, cart, EDGE_DATAFLOW),
        (router, checkout, EDGE_DATAFLOW),
        (rate_lim, redis, EDGE_BRIDGE),
        (checkout, rbac, EDGE_CONTROL),
        (checkout, risk, EDGE_CONTROL),
        (orders, ledger, EDGE_DATAFLOW),
        (orders, kafka, EDGE_BRIDGE),
        (catalog, search, EDGE_BRIDGE),
        (cart, redis, EDGE_BRIDGE),
        // Feedback cycle exercising Sugiyama cycle breaking
        (risk, orders, EDGE_CONTROL),
        (orders, checkout, EDGE_CONTROL),
        (audit, kafka, EDGE_BRIDGE),
        (ledger, pg_core, EDGE_BRIDGE),
        (orders, pg_core, EDGE_BRIDGE),
        (kafka, metrics, EDGE_DATAFLOW),
        (api_gw, traces, EDGE_BRIDGE),
        (checkout, traces, EDGE_BRIDGE),
        (stripe, metrics, EDGE_BRIDGE),
    ]);
    b.finish(GraphPreset::MicroservicesMesh, vec![checkout, api_gw, orders, ledger], cdn, payout)
}

fn build_org_tree() -> PresetGraph {
    let mut b = GraphBuilder::new();
    // 3 hierarchy levels: 1 root + 3 divisions + 16 leaf teams = 20 nodes
    let corp = b.cluster(None, "Acme Corp", 4);

    let eng = b.cluster(Some(corp), "Engineering", 0);
    let [platform, runtime, mobile, web_ui, infra, security] =
        ["platform", "runtime", "mobile", "web-ui", "infra", "security"]
            .map(|n| b.leaf(Some(eng), n, 0));

    let prod = b.cluster(Some(corp), "Product", 1);
    let [research, design, growth, analytics, docs] =
        ["research", "design", "growth", "analytics", "docs"].map(|n| b.leaf(Some(prod), n, 1));

    let ops = b.cluster(Some(corp), "Operations", 2);
    let [sre, support, finance, legal, people] =
        ["sre", "support", "finance", "legal", "people"].map(|n| b.leaf(Some(ops), n, 2));

    b.edges(&[
        (research, design, EDGE_DATAFLOW),
        (research, growth, EDGE_DATAFLOW),
        (analytics, growth, EDGE_DATAFLOW),
        (design, docs, EDGE_CONTROL),
        (design, web_ui, EDGE_DATAFLOW),
        (design, mobile, EDGE_DATAFLOW),
        (growth, web_ui, EDGE_CONTROL),
        (docs, platform, EDGE_CONTROL),
        (web_ui, runtime, EDGE_DATAFLOW),
        (mobile, runtime, EDGE_DATAFLOW),
        (runtime, platform, EDGE_DATAFLOW),
        (platform, infra, EDGE_DATAFLOW),
        (security, infra, EDGE_CONTROL),
        (security, platform, EDGE_CONTROL),
        (infra, sre, EDGE_BRIDGE),
        (platform, sre, EDGE_BRIDGE),
        (security, legal, EDGE_CONTROL),
        (sre, support, EDGE_DATAFLOW),
        (finance, legal, EDGE_CONTROL),
        (people, support, EDGE_CONTROL),
        (support, analytics, EDGE_BRIDGE),
    ]);
    b.finish(GraphPreset::OrgTree, vec![runtime, design, infra, sre], research, support)
}

/// Computes the deterministic [`GraphSnapshot`] for the given interactive showcase parameters.
#[must_use]
pub fn compute_snapshot(
    preset: GraphPreset,
    view_mode: ViewMode,
    hops: u32,
    focus_slot: usize,
    show_shortest_path: bool,
) -> GraphSnapshot {
    let preset_graph = Arc::new(build_preset_graph(preset));
    let clamped_hops = hops.clamp(1, 3);
    let focus_node = if preset_graph.focus_candidates.is_empty() {
        NodeIndex::new(0)
    } else {
        preset_graph.focus_candidates[focus_slot % preset_graph.focus_candidates.len()]
    };

    let overview_params = OverviewParams {
        leaf_radius: 1.0,
        leaf_gap: 0.85,
        cluster_pad: 1.65,
        ..OverviewParams::default()
    };
    let overview_layout = overview(&preset_graph.graph, &preset_graph.forest, &overview_params);
    let edge_bundles = bundles(&preset_graph.graph, &preset_graph.forest);

    let cache_bytes = encode(preset.cache_key(), &overview_layout);
    let digest = layout_digest(&overview_layout);
    let roundtrip_ok = match decode(&cache_bytes) {
        Ok((decoded_key, decoded_layout)) => {
            decoded_key == preset.cache_key()
                && decoded_layout == overview_layout
                && layout_digest(&decoded_layout) == digest
        }
        Err(_) => false,
    };
    let cache = CacheVerification {
        bytes_len: cache_bytes.len(),
        roundtrip_ok,
        digest,
    };

    let focus_params = FocusParams {
        hops: clamped_hops,
        cap: 64,
        node_radius: 1.0,
        layer_gap: 14.0,
        node_gap: 4.8,
        max_per_col: 12,
    };
    let focus_layout = focus(&preset_graph.adj, focus_node, &focus_params, |_, _| true);

    let shortest_path_steps = shortest_path(
        &preset_graph.adj,
        preset_graph.path_start,
        preset_graph.path_end,
        true,
        |_, _| true,
    )
    .unwrap_or_default();

    GraphSnapshot {
        preset_graph,
        preset,
        view_mode,
        hops: clamped_hops,
        focus_slot,
        focus_node,
        show_shortest_path,
        overview: overview_layout,
        bundles: edge_bundles,
        focus_layout,
        shortest_path_steps,
        cache,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_presets_compute_valid_layouts_bundles_paths_and_xxh64_cache_roundtrip() {
        let mut digests = Vec::new();
        for preset in GraphPreset::ALL {
            let snap = compute_snapshot(preset, ViewMode::Overview, 2, 0, true);
            assert!(snap.preset_graph.graph.node_count() >= 20);
            assert!(snap.preset_graph.cluster_count() >= 4);
            assert!(!snap.bundles.is_empty());
            assert!(snap.shortest_path_steps.len() >= 3);
            assert!(snap.cache.roundtrip_ok);
            assert!(snap.cache.bytes_len > 64);
            assert_eq!(snap.overview.pos.len(), snap.preset_graph.graph.node_count());
            assert!(snap.focus_layout.nodes.contains(&snap.focus_node));
            assert!(snap.focus_layer_count() >= 2);
            digests.push(snap.cache.digest);
        }
        assert_ne!(digests[0], digests[1]);
        assert_ne!(digests[1], digests[2]);
        assert_ne!(digests[0], digests[2]);
    }

    #[test]
    fn increasing_focus_hops_expands_sugiyama_neighbourhood() {
        let k1 = compute_snapshot(GraphPreset::EngineDag, ViewMode::Focus, 1, 0, false);
        let k2 = compute_snapshot(GraphPreset::EngineDag, ViewMode::Focus, 2, 0, false);
        let k3 = compute_snapshot(GraphPreset::EngineDag, ViewMode::Focus, 3, 0, false);
        assert!(k1.focus_layout.nodes.len() < k2.focus_layout.nodes.len());
        assert!(k2.focus_layout.nodes.len() <= k3.focus_layout.nodes.len());
    }

    #[test]
    fn microservices_mesh_focus_exercises_cycle_breaking() {
        let snap = compute_snapshot(GraphPreset::MicroservicesMesh, ViewMode::Focus, 2, 0, false);
        assert!(snap.focus_layout.edges.iter().any(|e| e.reversed));
    }
}
