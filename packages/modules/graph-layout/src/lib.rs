//! Pure-Rust deterministic hierarchical graph layout engine for **Native View Engine**.
//!
//! `nativeview-graph-layout` computes byte-for-byte reproducible 2D layouts for hierarchical
//! directed graphs across all targets — combining hexagonal leaf packing, Barnes–Hut circle force
//! placement, layered Sugiyama k-hop focus views, shortest-path routing, cluster-level LOD edge
//! bundling, and an `XXH64`-verified binary cache codec. Pair it with
//! [`nativeview-gpu-canvas`](https://docs.rs/nativeview-gpu-canvas) (feature `graph-layout`) or
//! [`nativeview-svg`](https://docs.rs/nativeview-svg) to render layouts in
//! [`nativeview`](https://crates.io/crates/nativeview) apps.
//!
//! ![nativeview-graph-layout DAG and Force-Directed Layouts](https://nativeview.org/assets/docs/module-graph-layout.svg)
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_graph_layout::{
//!     Adjacency, CodecError, EdgeKind, FocusParams, Forest, Graph, OverviewParams, decode, encode,
//!     focus, overview,
//! };
//!
//! fn main() -> Result<(), CodecError> {
//!     let mut graph = Graph::new();
//!     let cluster = graph.add_node(None);
//!     let a = graph.add_node(Some(cluster));
//!     let b = graph.add_node(Some(cluster));
//!     let c = graph.add_node(None);
//!     graph.add_edge(a, b, EdgeKind::DEFAULT);
//!     graph.add_edge(b, c, EdgeKind::DEFAULT);
//!
//!     let forest = Forest::new(&graph);
//!     let layout = overview(&graph, &forest, &OverviewParams::default());
//!     assert_eq!(layout.pos.len(), graph.node_count());
//!
//!     let bytes = encode("demo-graph", &layout);
//!     let (key, decoded) = decode(&bytes)?;
//!     assert_eq!(key, "demo-graph");
//!     assert_eq!(decoded, layout);
//!
//!     let adj = Adjacency::new(&graph);
//!     let view = focus(&adj, a, &FocusParams::default(), |_, _| true);
//!     assert!(view.nodes.contains(&a));
//!     assert!(view.nodes.contains(&b));
//!     Ok(())
//! }
//! ```
//!
//! ## Platforms & Guides
//!
//! Runs as pure Rust with zero OS dependencies or host FFI bindings across macOS, iOS, Windows,
//! Linux, Android, Web (`wasm32`), Flutter/Dart (via Rust core), and headless tests.
//!
//! See the guides at [nativeview.org/docs/modules/graph-layout](https://nativeview.org/docs/modules/graph-layout)
//! (source in `docs/`) for full walkthroughs of [`overview()`], [`focus()`], [`bundles`],
//! [`shortest_path`], and [`codec`].

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[macro_use]
pub mod spec;

pub mod adjacency;
pub mod bundle;
pub mod codec;
pub mod direct;
pub mod focus;
pub mod force;
pub mod forest;
pub mod geom;
pub mod overview;
pub mod pack;
mod quadtree;
pub mod runtime_service;
pub mod types;

#[cfg(all(feature = "cdylib", nv_runtime_module))]
mod cdylib_exports;

pub use adjacency::{Adjacency, Arc, Neighbourhood, Step, neighbourhood, shortest_path};
pub use bundle::{Bundle, bundles};
pub use codec::{CodecError, FORMAT, decode, encode, layout_digest};
pub use direct::DirectGraphLayoutEngine;
pub use focus::{FocusEdge, FocusLayout, FocusParams, focus};
pub use forest::Forest;
pub use geom::Pt;
pub use overview::{OverviewLayout, OverviewParams, overview};
pub use runtime_service::{
    GraphLayoutRuntimeServiceHandle, GraphLayoutRuntimeServiceOps, graph_layout_runtime_service,
    register_graph_layout_direct_service, unregister_graph_layout_direct_service,
    wire_to_direct_graph_layout_service,
};
pub use types::{Edge, EdgeIndex, EdgeKind, Graph, NodeIndex};

#[cfg(doctest)]
#[allow(rustdoc::invalid_codeblock_attributes)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}

    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}

    #[doc = include_str!("../docs/focus-and-caching.mdx")]
    mod focus_and_caching {}

    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}
