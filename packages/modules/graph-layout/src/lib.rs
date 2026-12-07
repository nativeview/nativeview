//! Pure-Rust deterministic hierarchical graph layout engine.
//!
//! Every algorithm is platform-independent and byte-for-byte deterministic: the same [`Graph`] and
//! parameters always produce identical coordinates and [`codec::encode`] bytes.
//!
//! - [`types`]: SoA [`Graph`] input and typed `#[repr(transparent)]` handles ([`NodeIndex`],
//!   [`EdgeIndex`], [`EdgeKind`]).
//! - [`forest`]: cycle-safe parent/child hierarchy ([`Forest`]).
//! - [`adjacency`]: compressed-row incidence table ([`Adjacency`]), bounded BFS
//!   [`neighbourhood`], and directed/undirected [`shortest_path`].
//! - [`overview`]: nested hierarchical layout combining hexagonal leaf packing ([`pack::hex`]),
//!   Barnes–Hut force-directed sibling placement ([`force`]), exact non-overlap separation, and
//!   parent bounding circles.
//! - [`focus`]: deterministic layered (Sugiyama) k-hop focus layout with edge-kind filtering and
//!   multi-layer polyline routing.
//! - [`bundle`]: cluster-level edge aggregation ([`bundles`]) for low-zoom LOD rendering.
//! - [`codec`]: deterministic binary cache encoding/decoding protected by a 64-bit `XXH64`
//!   checksum ([`nativeview_hash::xxh64`]).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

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
