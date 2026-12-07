# `nativeview-bench`

Deterministic fixture library and Criterion benchmark harness (`packages/tools/bench`, **Tools layer**) measuring ABI, backend, reactive `view!`, interop, render-sink handoff, and WASM bundle size metrics.

## Key Public API

- `DEFAULT_VIEWPORT`, `build_row_tree_cmd`, `build_node_tree_cmd`, `build_card_scene_cmd`, `build_event_batch`
- `BenchReactiveCounterApp`, `BenchFfiApp`
- `wasm_bundle_size`

```rust
use nativeview_abi::FrameId;
use nativeview_bench::build_row_tree_cmd;

let cmd_bytes = build_row_tree_cmd(100, FrameId(1));
assert!(!cmd_bytes.is_empty());
```

## Dependency Invariants

- **Depends on**: `nativeview-abi`, `nativeview-view`, `nativeview-engine` (plus dev/bench backends and `criterion`).
- **Must NOT be depended on by**: any library crate under `packages/{core,backends,framework,modules}/`.

## Verification

```bash
cargo test -p nativeview-bench
cargo bench -p nativeview-bench --no-run
# Hardware GPU Skia benchmark driver (Metal on macOS; also supports `skia-vulkan` and `skia-d3d`):
cargo bench -p nativeview-bench --features skia-metal --bench skia_gpu
```
