# `nativeview-runtime`

Framework-agnostic host runtime for `native-view-engine`.

## Responsibilities

- Owns the per-surface lifecycle (`SurfaceRuntime` / `RuntimeBuilder`) over `NodeStore` and
  `nativeview_layout::LaidOutScene<DynLayoutEngine>`, with zero dependency on any UI framework or any
  optional capability module.
- Publishes zero-copy `NvSceneView` snapshots (`rows: *const NvNodeRow`,
  `rects: *const NvLayoutRect` (absolute, pre-scroll), `text_slab`, `children_slab`,
  `dirty_indices`, `removed_ids`, `NvTableView` descriptors, and node-sorted `NvScrollOffset`
  visual shifts (scroll offset minus `virtual_top_spacer`, republished on the tick after
  `scroll_by`) guarded by a per-surface reader/writer lock (`scene_acquire` / `scene_release`).
  While a reader holds the scene, `resource_payload` borrows any published resource's canonical
  bytes + kind (codec-less module kinds stay opaque exact wire bytes).
- Embedding-host hooks: `set_paragraph_measurer` (native multi-run attributed paragraph
  measurement and optional visual hit-testing via `NvTextParagraphView` + `NvTextRun`:
  per-run family, size, weight, style, letter spacing, decoration, color, background, plus
  paragraph line height, white-space, word-break / overflow-wrap, max lines, align, direction;
  `nowrap` / `pre` get an unconstrained width; NULL restores the heuristic), and app capabilities `set_props` (`NV_IFACE_COMPONENT`), `drain_emitted_events`,
  `snapshot_state` / `restore_state`, `apply_hot_patch` (`NV_IFACE_DEV`); an app without the
  capability yields `RuntimeError::Unsupported` / `NV_RUNTIME_UNSUPPORTED`.
- Exposes generic `WakeBridge`, `RuntimeApp`, and `FrameTickHook` extension points so hosts can
  attach in-process Rust apps (such as `nativeview_app::ReactiveRuntimeApp`), cross-boundary `NvApp` /
  `nv_get_interface` modules, custom layout engines (`TaffyStoreLayout`, `YogaLayoutEngine`),
  and frame-tick hooks without coupling core to any UI framework or animation engine.
- Embeds `nativeview-wire` (`features = ["client"]`) behind default `feature = "wire"` (opt-outable via
  `--no-default-features`) to drive live `pair_connect`/`pair_disconnect`/`pair_is_connected`
  sessions on a single `current_thread` Tokio worker thread with exponential-backoff reconnect,
  automatic `KeyframeRequest` recovery, and `WakeBridge` integration.
- Exports the single versioned C ABI entry point `nv_runtime_get_interface(uint32_t abi_version)`
  returning `const NvRuntimeApi*`. Link from native C/C++ hosts via `cxx/cmake/NvRuntime.cmake`
  (`nv::runtime`) + `packages/core/host-cxx/include/nv/host/runtime_session.hpp`, or build on
  demand with `cargo rustc -p nativeview-runtime --lib --crate-type staticlib`; dynamically loading
  hosts (`dart:ffi`, JNI) use the `libnv_runtime` cdylib of `nativeview-runtime-cdylib` (`cargo build -p nativeview-runtime-cdylib`).

```rust
use nativeview_abi::SurfaceId;
use nativeview_engine::Viewport;
use nv_runtime::{RuntimeBuilder, SurfaceRuntime};

let mut rt: SurfaceRuntime = RuntimeBuilder::new()
    .surface_id(SurfaceId::ROOT)
    .viewport(Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 })
    .build();
let _ = rt.tick(1.0 / 60.0);
let guard = rt.acquire_scene().expect("scene available");
assert_eq!(guard.view().schema_hash, nativeview_abi::NV_RUNTIME_SCHEMA_HASH);
```
