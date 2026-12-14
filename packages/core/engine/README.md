<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-engine`

[![crates.io](https://img.shields.io/crates/v/nativeview-engine.svg)](https://crates.io/crates/nativeview-engine)
[![docs.rs](https://docs.rs/nativeview-engine/badge.svg)](https://docs.rs/nativeview-engine)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-engine) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/engine)

Framework-agnostic scene engine traits, hot-reload `cdylib` loader, interaction and focus
trackers, 6-stage [`FrameProfiler`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=FrameProfiler), and crash-atomic Frame-0 / state persistence.

`nativeview-engine` sits between the reactive UI layer (`nativeview-view` / `nativeview-app`)
and concrete rendering backends (`nativeview-runtime` / Skia / Web / Apple / Android). It
defines the zero-copy [`StoreBackend`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=StoreBackend) and [`RuntimeApp`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=RuntimeApp) contracts, the cross-boundary
[`StoreWireReplica`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=StoreWireReplica) for `NV02` wire frames, the [`HotPatchMsg`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=HotPatchMsg) 2-tier hot-reload protocol,
and crash-atomic [`Frame0File`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=Frame0File) / [`StateFile`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=StateFile) persistence. Most application authors depend on
the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate rather than importing
`nativeview-engine` directly.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/nodestore-layout-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/nodestore-layout-light.svg">
  <img alt="Native View Engine NodeStore &amp; Pipeline Layout" src="https://nativeview.org/assets/docs/nodestore-layout-light.svg">
</picture>

## Quick Start

Drive a [`StoreBackend`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=StoreBackend) through [`SurfaceRunner`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=SurfaceRunner) and inspect exact per-stage timings via
[`FrameProfiler`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=FrameProfiler):

```rust
use nativeview_abi::{DurationUs, FrameId, NodeId, SurfaceId};
use nativeview_engine::{
    BackendApplyStats, BackendError, StoreBackend, SurfaceRunner, Viewport,
};
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_tables::tables::register_core_tables;

struct CountingBackend {
    commits: usize,
}

impl StoreBackend for CountingBackend {
    fn name(&self) -> &'static str { "counting" }
    fn set_viewport(&mut self, _surface: SurfaceId, _viewport: Viewport) {}
    fn commit(
        &mut self,
        _store: &NodeStore,
        changes: &ChangeSet,
    ) -> Result<BackendApplyStats, BackendError> {
        self.commits += 1;
        Ok(BackendApplyStats {
            op_count: changes.created.len() as u32,
            mutation_count: changes.created.len() as u32,
            decode_us: DurationUs(0),
            layout_us: DurationUs(12),
            diff_us: DurationUs(4),
            mount_us: DurationUs(6),
        })
    }
    fn reset(&mut self) { self.commits = 0; }
}

let mut runner = SurfaceRunner::new(
    SurfaceId::from_raw_or_null(1),
    Viewport::default(),
    CountingBackend { commits: 0 },
);
let mut store = NodeStore::new();
let mut changes = ChangeSet::default();
let mut tx = store.tx();
let child = tx.create();
tx.set_children(NodeId::ROOT, &[child]);
tx.commit_into(&mut changes);

let frame_id = runner.next_frame_id();
let timing = runner.commit_store(frame_id, 10, &store, &changes).unwrap();
assert_eq!(runner.backend().commits, 1);
assert_eq!(timing.total_us(), 32);
assert_eq!(runner.profiler().frames().len(), 1);
```

## Feature Flags

| Feature | Default | Description |
| :--- | :---: | :--- |
| `dynamic-loader` | **Yes** | Enables `loader` (`HotAppInstance` and `StagedDylib`) on non-WASM targets via `libloading`. |
| `serde` | No | Opt-in `serde` derives for profiler, layout, and ABI types. |
| `editing` | No | Opt-in UAX #29 grapheme and BiDi text-editing helpers (`editing::grapheme`, `editing::bidi`). |
| `physics` | No | Opt-in physics-backed VRR pacing and gesture arena velocity tracking (`ext::vrr`, `ext::gesture::GestureArenas`). |
| `devtools` | No | Opt-in binary DevTools protocol types and codec (`nativeview-store/devtools` + `serde`). |

## Architecture & Key Types

- [`StoreBackend`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=StoreBackend), [`SurfaceRunner`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=SurfaceRunner), & [`StoreWireReplica`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=StoreWireReplica) — direct zero-copy commit trait,
  surface frame sequencer, and `NV02` binary wire replica for cross-process / `cdylib` hosts.
- [`RuntimeApp`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=RuntimeApp) & [`NvApp`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=NvApp) — framework-agnostic application traits bridging reactive frontends
  and C-ABI `cdylib` modules into `nativeview-runtime`.
- [`InteractionTracker`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=InteractionTracker) & [`focus`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=focus) — zero-allocation `:hover`, `:active`, `:focus-visible`,
  multi-pointer W3C capture, and deterministic post-commit focus recovery.
- [`ext`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=ext) — host extension points (`FrameTickRegistry`, `VsyncPacer`, `InputChain`,
  `GestureArenas`, `SlotRegistry`, and `ScenePublishOverrides`).
- [`hotreload`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=hotreload) & `loader` — binary v2 [`HotPatchMsg`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=HotPatchMsg) wire framing and transactional
  `cdylib` hot-swap loading (`dynamic-loader` feature).
- [`persistence`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=persistence) — crash-atomic [`Frame0File`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=Frame0File) (`frame0.nv02`) and [`StateFile`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=StateFile) (`state.nv`)
  storage with `XXH64` integrity verification.
- [`FrameProfiler`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=FrameProfiler) & [`FrameTiming`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=FrameTiming) — 6-stage microsecond telemetry with Chrome/Perfetto JSON
  trace export.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
