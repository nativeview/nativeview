//! Declarative Hybrid FFI specification for `nativeview-graph-layout`.
//!
//! Deterministic hierarchical graph layout (nested hex/Barnes-Hut overview, layered Sugiyama
//! k-hop focus, bounded BFS neighbourhood, shortest-path routing, cluster-level LOD edge
//! bundling, and XXH64 binary cache codec) shared across Rust, C++20, Swift 6, Kotlin, Dart,
//! and TypeScript via a single Rust implementation.

#![allow(missing_docs)]

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "graph_layout")]
pub mod ffi {
    /// Opaque handle to an immutable hierarchical graph with precomputed forest and adjacency tables.
    #[nv_hybrid_handle(close = "destroy_graph")]
    pub struct GraphHandle;

    /// 2D point in world coordinates.
    #[nv_hybrid_struct]
    pub struct Pt {
        /// Horizontal coordinate.
        pub x: f32,
        /// Vertical coordinate.
        pub y: f32,
    }

    /// Structure-of-Arrays hierarchical directed graph input.
    #[nv_hybrid_struct]
    pub struct GraphInput {
        /// Parent node index for each node (`0xFFFF_FFFF` marks a root node without a parent).
        pub parents: Vec<u32>,
        /// Deterministic sibling sort keys parallel to `parents`; shorter lists default missing entries to `0`.
        pub orders: Vec<u64>,
        /// Source node index for each directed edge.
        pub edge_from: Vec<u32>,
        /// Target node index for each directed edge.
        pub edge_to: Vec<u32>,
        /// Opaque numeric category tag for each directed edge.
        pub edge_kind: Vec<u32>,
    }

    /// Summary counts for a stored hierarchical graph.
    #[nv_hybrid_struct]
    pub struct GraphStats {
        /// Total number of nodes in the graph.
        pub node_count: u32,
        /// Total number of directed edges in the graph.
        pub edge_count: u32,
        /// Number of top-level root nodes in the resolved forest.
        pub root_count: u32,
    }

    /// Tuning parameters for the Barnes-Hut circle force solver.
    #[nv_hybrid_struct]
    pub struct ForceParams {
        /// Number of velocity-Verlet simulation iterations.
        pub iterations: u32,
        /// Barnes-Hut opening angle (`side / distance < theta`).
        pub theta: f32,
        /// Repulsion coefficient scaled by `1 + r^2`.
        pub charge: f32,
        /// Preferred gap beyond touching between linked circles.
        pub link_gap: f32,
        /// Pull toward the origin keeping disconnected clusters nearby.
        pub gravity: f32,
        /// Fractional velocity damping per step in `[0.0, 1.0]`.
        pub velocity_decay: f32,
        /// Minimum clearance kept between circle perimeters.
        pub padding: f32,
        /// Deterministic PRNG seed for initial phyllotaxis jitter.
        pub seed: u64,
    }

    /// Parameters controlling the nested hierarchical overview layout.
    #[nv_hybrid_struct]
    pub struct OverviewParams {
        /// Circle radius assigned to every leaf node.
        pub leaf_radius: f32,
        /// Minimum edge-to-edge gap separating packed leaf siblings.
        pub leaf_gap: f32,
        /// Padding between a cluster's children and its enclosing perimeter.
        pub cluster_pad: f32,
        /// Barnes-Hut force solver tuning used for non-leaf sibling groups.
        pub force: ForceParams,
    }

    /// World-space circle centres and radii for every node in a graph.
    #[nv_hybrid_struct]
    pub struct OverviewLayout {
        /// World-space centre position for each node, indexed by node index.
        pub pos: Vec<Pt>,
        /// Circle radius for each node (enclosing perimeter for clusters, leaf radius for leaves).
        pub radius: Vec<f32>,
    }

    /// Parameters controlling the layered Sugiyama k-hop focus layout.
    #[nv_hybrid_struct]
    pub struct FocusParams {
        /// Maximum undirected BFS hop distance included around the focus node.
        pub hops: u32,
        /// Maximum number of nodes admitted into the neighbourhood before truncation.
        pub cap: u32,
        /// Circle radius assigned to each node in the focus view.
        pub node_radius: f32,
        /// Horizontal distance between consecutive layers.
        pub layer_gap: f32,
        /// Vertical distance between sibling centres in a layer.
        pub node_gap: f32,
        /// Maximum effective node count per sub-column before wrapping a layer.
        pub max_per_col: u32,
    }

    /// One routed edge in a layered focus layout.
    #[nv_hybrid_struct]
    pub struct FocusEdge {
        /// Original edge index in the graph.
        pub edge: u32,
        /// Category tag of the edge.
        pub kind: u32,
        /// Source index into the focus layout node array.
        pub from: u32,
        /// Target index into the focus layout node array.
        pub to: u32,
        /// True when reversed during layering to break a cycle.
        pub reversed: bool,
        /// Polyline waypoints from `from` to `to` (at least 2 points).
        pub points: Vec<Pt>,
    }

    /// Deterministic layered Sugiyama k-hop focus layout result.
    #[nv_hybrid_struct]
    pub struct FocusLayout {
        /// Focal node index around which the neighbourhood was collected.
        pub focus: u32,
        /// Graph node indices included in this view (index 0 is `focus` when non-empty).
        pub nodes: Vec<u32>,
        /// Assigned Sugiyama layer per node, parallel to `nodes`.
        pub layer: Vec<u32>,
        /// World position per node, parallel to `nodes`.
        pub pos: Vec<Pt>,
        /// Circle radius per node, parallel to `nodes`.
        pub radius: Vec<f32>,
        /// Induced admitted edges among `nodes`, sorted by original edge index.
        pub edges: Vec<FocusEdge>,
        /// True when `cap` cut the neighbourhood short.
        pub truncated: bool,
    }

    /// Bounded undirected BFS neighbourhood around a starting node.
    #[nv_hybrid_struct]
    pub struct Neighbourhood {
        /// Visited node indices in deterministic BFS order.
        pub nodes: Vec<u32>,
        /// Hop distance from the starting node, parallel to `nodes`.
        pub dist: Vec<u32>,
        /// True when `cap` truncated discovery before exhausting all reachable nodes.
        pub truncated: bool,
    }

    /// One step along a shortest path.
    #[nv_hybrid_struct]
    pub struct PathStep {
        /// Visited node index at this step.
        pub node: u32,
        /// Edge index traversed to reach `node`, or empty for the origin node.
        pub edge: Option<u32>,
    }

    /// Aggregated inter-cluster edge bundle for low-zoom level-of-detail rendering.
    #[nv_hybrid_struct]
    pub struct EdgeBundle {
        /// Source cluster node index.
        pub from_cluster: u32,
        /// Target cluster node index.
        pub to_cluster: u32,
        /// Shared edge category tag for all bundled edges.
        pub kind: u32,
        /// Number of individual edges aggregated into this bundle.
        pub count: u32,
    }

    /// Decoded layout cache payload containing its sanitized cache key and node geometry.
    #[nv_hybrid_struct]
    pub struct DecodedOverview {
        /// Cache key stored in the binary header.
        pub key: String,
        /// Decoded overview layout geometry.
        pub layout: OverviewLayout,
    }

    /// Stateful deterministic hierarchical graph layout and binary cache service.
    #[nv_hybrid_module(name = "GraphLayout", binding = "direct", impl = "rust")]
    pub trait GraphLayoutSpec {
        /// Creates a graph handle with precomputed cycle-safe forest and bidirectional CSR adjacency.
        fn create_graph(&self, input: GraphInput) -> Result<GraphHandle, NvModStatus>;

        /// Destroys a graph handle and releases its stored graph, forest, and adjacency tables.
        fn destroy_graph(&self, graph: GraphHandle) -> Result<(), NvModStatus>;

        /// Returns node, edge, and root counts for a live graph handle.
        fn graph_stats(&self, graph: GraphHandle) -> Result<GraphStats, NvModStatus>;

        /// Returns the count of currently open graph handles.
        fn live_graph_count(&self) -> u32;

        /// Returns the default nested overview layout parameters.
        fn default_overview_params(&self) -> OverviewParams;

        /// Returns the default layered Sugiyama focus layout parameters.
        fn default_focus_params(&self) -> FocusParams;

        /// Computes the deterministic nested hex/Barnes-Hut overview layout for `graph`.
        fn compute_overview(
            &self,
            graph: GraphHandle,
            params: OverviewParams,
        ) -> Result<OverviewLayout, NvModStatus>;

        /// Computes a deterministic layered Sugiyama k-hop focus layout around `center`.
        /// Pass an empty `allowed_edge_kinds` list to allow all edge kinds.
        fn compute_focus(
            &self,
            graph: GraphHandle,
            center: u32,
            params: FocusParams,
            allowed_edge_kinds: Vec<u32>,
        ) -> Result<FocusLayout, NvModStatus>;

        /// Collects up to `cap` nodes within `hops` undirected steps of `center`.
        /// Pass an empty `allowed_edge_kinds` list to allow all edge kinds.
        fn neighbourhood(
            &self,
            graph: GraphHandle,
            center: u32,
            hops: u32,
            cap: u32,
            allowed_edge_kinds: Vec<u32>,
        ) -> Result<Neighbourhood, NvModStatus>;

        /// Finds a deterministic shortest path from `from` to `to`, optionally respecting edge direction.
        /// Pass an empty `allowed_edge_kinds` list to allow all edge kinds.
        /// Returns empty when no path exists or either endpoint is out of range.
        fn shortest_path(
            &self,
            graph: GraphHandle,
            from: u32,
            to: u32,
            directed: bool,
            allowed_edge_kinds: Vec<u32>,
        ) -> Result<Option<Vec<PathStep>>, NvModStatus>;

        /// Computes sorted cluster-level LOD edge bundles across `graph`.
        fn compute_bundles(&self, graph: GraphHandle) -> Result<Vec<EdgeBundle>, NvModStatus>;

        /// Encodes `key` and `layout` into a deterministic XXH64-verified binary cache buffer.
        fn encode_layout(&self, key: String, layout: OverviewLayout) -> Vec<u8>;

        /// Decodes and validates a binary layout cache buffer produced by `encode_layout`.
        fn decode_layout(&self, bytes: Vec<u8>) -> Result<DecodedOverview, NvModStatus>;

        /// Computes a deterministic 64-bit XXH64 digest of an overview layout.
        fn layout_digest(&self, layout: OverviewLayout) -> u64;
    }
}

pub use ffi::*;
