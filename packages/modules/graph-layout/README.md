<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-graph-layout`

[![crates.io](https://img.shields.io/crates/v/nativeview-graph-layout.svg)](https://crates.io/crates/nativeview-graph-layout)
[![docs.rs](https://docs.rs/nativeview-graph-layout/badge.svg)](https://docs.rs/nativeview-graph-layout)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/graph-layout) · [API Reference](https://docs.rs/nativeview-graph-layout) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/graph-layout)

Pure-Rust deterministic hierarchical graph layout engine for **Native View Engine**.

`nativeview-graph-layout` computes byte-for-byte reproducible 2D layouts for hierarchical
directed graphs across all targets — combining hexagonal leaf packing, Barnes–Hut circle force
placement, layered Sugiyama k-hop focus views, shortest-path routing, cluster-level LOD edge
bundling, and an `XXH64`-verified binary cache codec. Pair it with
[`nativeview-gpu-canvas`](https://docs.rs/nativeview-gpu-canvas) (feature `graph-layout`) or
[`nativeview-svg`](https://docs.rs/nativeview-svg) to render layouts in
[`nativeview`](https://crates.io/crates/nativeview) apps.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-graph-layout-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-graph-layout-light.svg">
  <img alt="nativeview-graph-layout DAG and Force-Directed Layouts" src="https://nativeview.org/assets/docs/module-graph-layout-light.svg">
</picture>

## Quick Start

```rust
use nativeview_graph_layout::{
    Adjacency, CodecError, EdgeKind, FocusParams, Forest, Graph, OverviewParams, decode, encode,
    focus, overview,
};

fn main() -> Result<(), CodecError> {
    let mut graph = Graph::new();
    let cluster = graph.add_node(None);
    let a = graph.add_node(Some(cluster));
    let b = graph.add_node(Some(cluster));
    let c = graph.add_node(None);
    graph.add_edge(a, b, EdgeKind::DEFAULT);
    graph.add_edge(b, c, EdgeKind::DEFAULT);

    let forest = Forest::new(&graph);
    let layout = overview(&graph, &forest, &OverviewParams::default());
    assert_eq!(layout.pos.len(), graph.node_count());

    let bytes = encode("demo-graph", &layout);
    let (key, decoded) = decode(&bytes)?;
    assert_eq!(key, "demo-graph");
    assert_eq!(decoded, layout);

    let adj = Adjacency::new(&graph);
    let view = focus(&adj, a, &FocusParams::default(), |_, _| true);
    assert!(view.nodes.contains(&a));
    assert!(view.nodes.contains(&b));
    Ok(())
}
```

## Platforms & Guides

Runs as pure Rust with zero OS dependencies or host FFI bindings across macOS, iOS, Windows,
Linux, Android, Web (`wasm32`), Flutter/Dart (via Rust core), and headless tests.

See the guides at [nativeview.org/docs/modules/graph-layout](https://nativeview.org/docs/modules/graph-layout)
(source in `docs/`) for full walkthroughs of [`overview()`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=overview), [`focus()`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=focus), [`bundles`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=bundles),
[`shortest_path`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=shortest_path), and [`codec`](https://docs.rs/nativeview-graph-layout/latest/nativeview_graph_layout/?search=codec).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
