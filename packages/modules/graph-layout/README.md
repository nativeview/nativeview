<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-graph-layout`

[![crates.io](https://img.shields.io/crates/v/nativeview-graph-layout.svg)](https://crates.io/crates/nativeview-graph-layout)
[![docs.rs](https://docs.rs/nativeview-graph-layout/badge.svg)](https://docs.rs/nativeview-graph-layout)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-graph-layout) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/graph-layout)

Pure-Rust deterministic hierarchical graph layout engine for **Native View Engine**.

`nativeview-graph-layout` computes byte-for-byte reproducible 2D layouts for large hierarchical
graphs across every platform — combining hexagonal leaf packing, Barnes–Hut force-directed
cluster placement, layered Sugiyama k-hop focus views, shortest-path routing, LOD edge
bundling, and an `XXH64`-verified binary cache codec.

Pair this crate with [`nativeview-gpu-canvas`](https://docs.rs/nativeview-gpu-canvas) (feature
`graph-layout`) for 60–120 FPS instanced GPU visualization inside
[`nativeview`](https://crates.io/crates/nativeview) apps.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-graph-layout-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-graph-layout-light.svg">
  <img alt="nativeview-graph-layout DAG and Force-Directed Layouts" src="https://nativeview.org/assets/docs/module-graph-layout-light.svg">
</picture>

## Quick Start

Build a hierarchical [`Graph`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=Graph), compute a nested [`overview()`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=overview) layout and a k-hop Sugiyama
[`focus()`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=focus) view, and round-trip through the `XXH64`-verified binary [`codec`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=codec):

```rust
use nativeview_graph_layout::{
    decode, encode, focus, overview, Adjacency, EdgeKind, FocusParams, Forest, Graph,
    OverviewParams,
};

let mut graph = Graph::new();
let cluster = graph.add_node(None);
let a = graph.add_node(Some(cluster));
let b = graph.add_node(Some(cluster));
let c = graph.add_node(None);
graph.add_edge(a, b, EdgeKind::DEFAULT);
graph.add_edge(b, c, EdgeKind::DEFAULT);

// Nested overview layout (hex leaf packing + Barnes-Hut cluster separation):
let forest = Forest::new(&graph);
let layout = overview(&graph, &forest, &OverviewParams::default());
assert_eq!(layout.pos.len(), graph.node_count());

// Deterministic binary cache round-trip protected by XXH64:
let bytes = encode("demo-graph", &layout);
let (key, decoded) = decode(&bytes).expect("valid cache");
assert_eq!(key, "demo-graph");
assert_eq!(decoded, layout);

// Layered Sugiyama k-hop focus layout around `a`:
let adj = Adjacency::new(&graph);
let view = focus(&adj, a, &FocusParams::default(), |_, _| true);
assert!(view.nodes.contains(&a));
assert!(view.nodes.contains(&b));
```

## Modules & Key Types

- [`types`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=types) — Flat SoA [`Graph`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=Graph) and typed handles ([`NodeIndex`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=NodeIndex), [`EdgeIndex`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=EdgeIndex), [`EdgeKind`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=EdgeKind), [`Edge`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=Edge)).
- [`forest`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=forest) — Cycle-safe parent/child hierarchy ([`Forest`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=Forest)).
- [`adjacency`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=adjacency) — Compressed-row incidence ([`Adjacency`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=Adjacency)), bounded BFS [`neighbourhood`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=neighbourhood), and [`shortest_path`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=shortest_path).
- [`mod@overview`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=overview) — Nested hierarchical overview ([`overview()`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=overview), [`OverviewParams`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=OverviewParams), [`OverviewLayout`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=OverviewLayout)).
- [`mod@focus`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=focus) — Layered Sugiyama k-hop focus layout ([`focus()`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=focus), [`FocusParams`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=FocusParams), [`FocusLayout`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=FocusLayout), [`FocusEdge`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=FocusEdge)).
- [`force`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=force) / [`pack`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=pack) — Barnes–Hut circle force solver and hexagonal disc leaf packing.
- [`bundle`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=bundle) — Cluster-level LOD edge aggregation ([`bundles`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=bundles), [`Bundle`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=Bundle)).
- [`codec`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=codec) — `XXH64`-sealed deterministic binary layout cache ([`encode`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=encode), [`decode`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=decode), [`layout_digest`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=layout_digest)).
- [`geom`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=geom) — 2D point ([`Pt`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=Pt)), enclosing circles, and deterministic `splitmix64` PRNG.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
