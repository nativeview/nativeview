//! Pure-Rust deterministic hierarchical graph layout engine for **Native View Engine**.
//!
//! `nativeview-graph-layout` computes byte-for-byte reproducible 2D layouts for large hierarchical
//! graphs across every platform — combining hexagonal leaf packing, Barnes–Hut force-directed
//! cluster placement, layered Sugiyama k-hop focus views, shortest-path routing, LOD edge
//! bundling, and an `XXH64`-verified binary cache codec.
//!
//! Pair this crate with [`nativeview-gpu-canvas`](https://docs.rs/nativeview-gpu-canvas) (feature
//! `graph-layout`) for 60–120 FPS instanced GPU visualization inside
//! [`nativeview`](https://crates.io/crates/nativeview) apps.
//!
//! ![nativeview-graph-layout DAG and Force-Directed Layouts](https://nativeview.org/assets/docs/module-graph-layout.svg)
//!
//! ## Quick Start
//!
//! Build a hierarchical [`Graph`], compute a nested [`overview()`] layout and a k-hop Sugiyama
//! [`focus()`] view, and round-trip through the `XXH64`-verified binary [`codec`]:
//!
//! ```rust
//! use nativeview_graph_layout::{
//!     decode, encode, focus, overview, Adjacency, EdgeKind, FocusParams, Forest, Graph,
//!     OverviewParams,
//! };
//!
//! let mut graph = Graph::new();
//! let cluster = graph.add_node(None);
//! let a = graph.add_node(Some(cluster));
//! let b = graph.add_node(Some(cluster));
//! let c = graph.add_node(None);
//! graph.add_edge(a, b, EdgeKind::DEFAULT);
//! graph.add_edge(b, c, EdgeKind::DEFAULT);
//!
//! // Nested overview layout (hex leaf packing + Barnes-Hut cluster separation):
//! let forest = Forest::new(&graph);
//! let layout = overview(&graph, &forest, &OverviewParams::default());
//! assert_eq!(layout.pos.len(), graph.node_count());
//!
//! // Deterministic binary cache round-trip protected by XXH64:
//! let bytes = encode("demo-graph", &layout);
//! let (key, decoded) = decode(&bytes).expect("valid cache");
//! assert_eq!(key, "demo-graph");
//! assert_eq!(decoded, layout);
//!
//! // Layered Sugiyama k-hop focus layout around `a`:
//! let adj = Adjacency::new(&graph);
//! let view = focus(&adj, a, &FocusParams::default(), |_, _| true);
//! assert!(view.nodes.contains(&a));
//! assert!(view.nodes.contains(&b));
//! ```
//!
//! ## Modules & Key Types
//!
//! - [`types`] — Flat SoA [`Graph`] and typed handles ([`NodeIndex`], [`EdgeIndex`], [`EdgeKind`], [`Edge`]).
//! - [`forest`] — Cycle-safe parent/child hierarchy ([`Forest`]).
//! - [`adjacency`] — Compressed-row incidence ([`Adjacency`]), bounded BFS [`neighbourhood`], and [`shortest_path`].
//! - [`mod@overview`] — Nested hierarchical overview ([`overview()`], [`OverviewParams`], [`OverviewLayout`]).
//! - [`mod@focus`] — Layered Sugiyama k-hop focus layout ([`focus()`], [`FocusParams`], [`FocusLayout`], [`FocusEdge`]).
//! - [`force`] / [`pack`] — Barnes–Hut circle force solver and hexagonal disc leaf packing.
//! - [`bundle`] — Cluster-level LOD edge aggregation ([`bundles`], [`Bundle`]).
//! - [`codec`] — `XXH64`-sealed deterministic binary layout cache ([`encode`], [`decode`], [`layout_digest`]).
//! - [`geom`] — 2D point ([`Pt`]), enclosing circles, and deterministic `splitmix64` PRNG.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod adjacency;
pub mod bundle;
pub mod codec;
pub mod focus;
pub mod force;
pub mod forest;
pub mod geom;
pub mod overview;
pub mod pack;
mod quadtree;
pub mod types;

pub use adjacency::{Adjacency, Arc, Neighbourhood, Step, neighbourhood, shortest_path};
pub use bundle::{Bundle, bundles};
pub use codec::{CodecError, FORMAT, decode, encode, layout_digest};
pub use focus::{FocusEdge, FocusLayout, FocusParams, focus};
pub use forest::Forest;
pub use geom::Pt;
pub use overview::{OverviewLayout, OverviewParams, overview};
pub use types::{Edge, EdgeIndex, EdgeKind, Graph, NodeIndex};
