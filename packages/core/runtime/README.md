<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-runtime`

[![crates.io](https://img.shields.io/crates/v/nativeview-runtime.svg)](https://crates.io/crates/nativeview-runtime)
[![docs.rs](https://docs.rs/nativeview-runtime/badge.svg)](https://docs.rs/nativeview-runtime)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-runtime) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/runtime)

Framework-agnostic host runtime for Native View Engine (`nv_runtime`).

`nativeview-runtime` owns the per-surface scene lifecycle on native hosts: coordinating
`NodeStore`, `LaidOutScene<DynLayoutEngine>`, coalesced [`WakeBridge`](https://docs.rs/nativeview-runtime/latest/nv_runtime/?search=WakeBridge) notifications,
[`FrameTickHook`](https://docs.rs/nativeview-runtime/latest/nv_runtime/?search=FrameTickHook) scheduling, input interception, zero-copy [`nativeview_abi::NvSceneView`](https://docs.rs/nativeview-abi/latest/nativeview_abi/?search=NvSceneView)
publication, optional `nativeview-wire` live pairing, and the single versioned C ABI entry
point [`nv_runtime_get_interface`](https://docs.rs/nativeview-runtime/latest/nv_runtime/?search=nv_runtime_get_interface). Most applications depend on the
[`nativeview`](https://crates.io/crates/nativeview) umbrella crate (`features = ["desktop"]`);
embedders and native host shells use `nv_runtime` directly.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/arch-overview-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/arch-overview-light.svg">
  <img alt="Native View Engine Architecture" src="https://nativeview.org/assets/docs/arch-overview-light.svg">
</picture>

## Quick Start

Create a [`SurfaceRuntime`](https://docs.rs/nativeview-runtime/latest/nv_runtime/?search=SurfaceRuntime), submit an `NV02` frame, run a tick, and inspect the published
zero-copy [`nativeview_abi::NvSceneView`](https://docs.rs/nativeview-abi/latest/nativeview_abi/?search=NvSceneView) through [`SceneReadGuard`](https://docs.rs/nativeview-runtime/latest/nv_runtime/?search=SceneReadGuard):

```rust
use nativeview_abi::SurfaceId;
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{register_core_tables, TextContent};
use nv_runtime::SurfaceRuntime;

let mut runtime = SurfaceRuntime::new(
    SurfaceId::ROOT,
    Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 },
);

// Encode a minimal NV02 frame and submit it into the runtime.
let mut store = NodeStore::new();
let mut changes = ChangeSet::default();
{
    let mut tx = store.tx();
    let text = tx.create();
    tx.set_children(NodeId::ROOT, &[text]);
    tx.edit::<TextContent>(text).text("Hello from nv_runtime");
    tx.commit_into(&mut changes);
}
let mut wire_bytes = Vec::new();
WireEncoder::default().encode(&store, &changes, &mut wire_bytes);

runtime.submit_nv02(&wire_bytes).expect("submit frame");
let outcome = runtime.tick_ex(0.016, 16).expect("tick");
assert!(outcome.changed || runtime.acquire_scene().is_ok());

let guard = runtime.acquire_scene().expect("acquire scene");
assert!(guard.view().node_capacity >= 2);
```

## Feature Flags

| Feature | Default | Description |
| :--- | :--- | :--- |
| `wire` | Yes | Enables remote `nv pair` thin-client pairing over `nativeview-wire` (non-`wasm32`) |

## Key Types & Modules

- [`SurfaceRuntime`](https://docs.rs/nativeview-runtime/latest/nv_runtime/?search=SurfaceRuntime) & [`RuntimeBuilder`](https://docs.rs/nativeview-runtime/latest/nv_runtime/?search=RuntimeBuilder) — per-surface owner-thread runtime facade and builder.
- [`SceneReadGuard`](https://docs.rs/nativeview-runtime/latest/nv_runtime/?search=SceneReadGuard) — cross-thread RAII read guard over published [`nativeview_abi::NvSceneView`](https://docs.rs/nativeview-abi/latest/nativeview_abi/?search=NvSceneView).
- [`RuntimeApp`](https://docs.rs/nativeview-runtime/latest/nv_runtime/?search=RuntimeApp), [`NvAppAdapter`](https://docs.rs/nativeview-runtime/latest/nv_runtime/?search=NvAppAdapter), & [`CAbiAppAdapter`](https://docs.rs/nativeview-runtime/latest/nv_runtime/?search=CAbiAppAdapter) — in-process and C ABI guest adapters.
- [`TickOutcome`](https://docs.rs/nativeview-runtime/latest/nv_runtime/?search=TickOutcome), [`FrameTickHook`](https://docs.rs/nativeview-runtime/latest/nv_runtime/?search=FrameTickHook), & [`WakeBridge`](https://docs.rs/nativeview-runtime/latest/nv_runtime/?search=WakeBridge) — frame pacing and coalesced wakeups.
- [`RuntimeInputInterceptor`](https://docs.rs/nativeview-runtime/latest/nv_runtime/?search=RuntimeInputInterceptor), [`RuntimeDefaultAction`](https://docs.rs/nativeview-runtime/latest/nv_runtime/?search=RuntimeDefaultAction), & [`InputDispatchOutcome`](https://docs.rs/nativeview-runtime/latest/nv_runtime/?search=InputDispatchOutcome) — input pipeline hooks.
- [`RuntimeModule`](https://docs.rs/nativeview-runtime/latest/nv_runtime/?search=RuntimeModule) & [`RuntimeHostRouter`](https://docs.rs/nativeview-runtime/latest/nv_runtime/?search=RuntimeHostRouter) — hot-reloadable module lifecycle and host-service routing.
- [`nv_runtime_get_interface`](https://docs.rs/nativeview-runtime/latest/nv_runtime/?search=nv_runtime_get_interface) — versioned single-entry C ABI table (`NvRuntimeApi`).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
