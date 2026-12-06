# `nativeview-graph-layout`

Pure-Rust, zero-platform-dependency, byte-for-byte deterministic hierarchical graph layout engine for `native-view-engine`.

## Capabilities

- **Hierarchical SoA `Graph` & cycle-safe `Forest`**: flat array graph representation with typed `#[repr(transparent)]` handles (`NodeIndex`, `EdgeIndex`, `EdgeKind`), deterministic sibling ordering, and safe handling of dangling parents or parent cycles.
- **Nested Overview Layout (`overview`)**: hexagonal disc leaf packing (`pack::hex`), Barnes–Hut quadtree force-directed sibling layout (`force`), exact sweep-and-prune non-overlap resolution, and enclosing parent circles.
- **Layered Focus Layout (`focus`)**: deterministic k-hop Sugiyama layout around any focus node with edge-kind filtering, DFS cycle breaking, longest-path layering with source tightening, dummy-node waypoint routing, barycenter crossing minimization, and sub-column hub wrapping.
- **Graph Queries & LOD Bundling (`adjacency`, `bundle`)**: compressed-row bidirectional adjacency, bounded BFS neighbourhoods, directed/undirected shortest-path routing, and cluster-level edge bundling for low-zoom rendering.
- **Deterministic Binary Cache Codec (`codec`)**: compact little-endian layout encoding with trailing 64-bit `XXH64` integrity checksum (`nativeview-hash`).
