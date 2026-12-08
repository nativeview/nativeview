# `nativeview-example-graph-layout-showcase`

Standalone interactive hierarchical graph layout showcase under `packages/modules/graph-layout/example/`, built on `nativeview-graph-layout`, `nativeview-svg`, `nativeview-ui`, and `nativeview-view` (`view!`) across Skia desktop/headless and Web/WASM inline `<svg>`.

## What It Exercises

- **3 hierarchical graph presets** built with `Graph`, `Forest::new`, and `Adjacency::new`:
  - `Engine DAG` — 4 clusters, 24 nodes, layered engine dependency pipeline with multi-kind edges.
  - `Microservices Mesh` — 5 clusters, 32 nodes, cross-service topology including a feedback loop that exercises Sugiyama cycle breaking.
  - `Org Tree` — 3 hierarchy levels (root corporation, 3 division sub-clusters, 16 leaf teams = 20 nodes) with cross-division dependencies.
- **Interactive layout controls**:
  - Preset selector (`Engine DAG`, `Microservices Mesh`, `Org Tree`).
  - View mode toggle: `Overview` (`overview()` nested cluster circles + hex-packed leaves + `bundles()` LOD inter-cluster edge arcs) vs `Focus (Sugiyama)` (`focus()` k-hop layered DAG around a selectable focus node).
  - Hop depth selector (`k=1`, `k=2`, `k=3`) and `Focus` node cycler.
  - `Shortest Path` toggle highlighting the `shortest_path()` route between preset root and target nodes.
- **Live telemetry bar**:
  - Active node, edge, and cluster counts.
  - Deterministic 64-bit `layout_digest(&overview)` hex digest.
  - `encode()` / `decode()` binary layout cache byte size and `XXH64` round-trip verification status.
- **Targets**:
  - Desktop Skia binary (`graph-layout-showcase`): runs an interactive Skia desktop window via `nativeview-backend-skia-desktop` + `SvgSkiaSystem`, or runs headless CPU-Skia pixel verification via `--headless-smoke` (with optional `--screenshot <path>`).
  - Web/WASM (`--features web`): mounts `WebBackend` + `SvgWebSystem` into [`web/index.html`](./web/index.html).

## Build, Run & Verify

```bash
# Unit tests + headless CPU-Skia pixel verification across presets, modes, hops, and shortest path
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/graph-layout/example/Cargo.toml

# Clippy (-D warnings)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/graph-layout/example/Cargo.toml --no-deps --all-targets -- -D warnings

# Headless CPU-Skia smoke test (with optional PNG screenshot output)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/graph-layout/example/Cargo.toml -- --headless-smoke --screenshot /tmp/nv-graph-layout-showcase.png

# Interactive Skia desktop window
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/graph-layout/example/Cargo.toml

# Web / wasm32-unknown-unknown clippy check (WebBackend + SvgWebSystem)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/graph-layout/example/Cargo.toml --target wasm32-unknown-unknown --features web --no-deps --all-targets -- -D warnings

# Build browser WASM bundle for web/index.html
(cd packages/modules/graph-layout/example && wasm-pack build --target web --out-dir web/pkg -- --features web)

# Live headless-Chrome wasm-bindgen-test browser verification
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/graph-layout/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```
