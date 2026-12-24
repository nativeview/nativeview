<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-abi`

[![crates.io](https://img.shields.io/crates/v/nativeview-abi.svg)](https://crates.io/crates/nativeview-abi)
[![docs.rs](https://docs.rs/nativeview-abi/badge.svg)](https://docs.rs/nativeview-abi)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-abi) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/abi)

Single-source `#[repr(C)]` C ABI contracts, typed handles, cross-host policies, and
Direct-FFI runtime primitives for Native View Engine.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/nodestore-layout-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/nodestore-layout-light.svg">
  <img alt="NodeStore &amp; C ABI Layout" src="https://nativeview.org/assets/docs/nodestore-layout-light.svg">
</picture>

Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
crate. Depend on `nativeview-abi` directly when writing foreign hosts (C11/C++20, Swift,
Kotlin/Java, Dart, TypeScript/WASM), capability modules, or zero-copy scene/event bridges.
Every struct, union, enum, constant, and vtable in this crate derives compile-time schema
metadata via `#[derive(NvAbi)]`, driving code generation across all target languages with
deterministic compile-time XXH64 schema hashes ([`NV_CORE_ABI_SCHEMA_HASH`](https://docs.rs/nativeview-abi/latest/nativeview_abi/?search=NV_CORE_ABI_SCHEMA_HASH) and
[`NV_RUNTIME_SCHEMA_HASH`](https://docs.rs/nativeview-abi/latest/nativeview_abi/?search=NV_RUNTIME_SCHEMA_HASH)).

## Quick Start

Construct a sealed, cache-line-aligned [`EventBatchBuf`](https://docs.rs/nativeview-abi/latest/nativeview_abi/?search=EventBatchBuf), push typed interaction events, and
read them back through the zero-copy [`ValidatedEvents`](https://docs.rs/nativeview-abi/latest/nativeview_abi/?search=ValidatedEvents) ingress view:

```rust
use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, KeyEventInput, NodeId, SurfaceId, TimestampUs,
};

let mut batch = EventBatchBuf::new();
let button = NodeId::new(7, 1);
batch.push_press(SurfaceId::ROOT, button, TimestampUs(12_500), 120.0, 48.0);
batch.push_key_down(KeyEventInput {
    surface: SurfaceId::ROOT,
    node: button,
    timestamp: TimestampUs(13_000),
    key: "Enter",
    code: "Enter",
    flags: EventFlags::EMPTY,
    key_code: 13,
});

let validated = batch.as_validated();
assert_eq!(validated.len(), 2);

let press = validated.get(0).expect("press event");
assert_eq!(press.interaction(), Some(InteractionEvent::Press));
assert_eq!(press.node(), button);
assert_eq!((press.x(), press.y()), (120.0, 48.0));

let key = validated.get(1).expect("key event");
assert_eq!(key.interaction(), Some(InteractionEvent::KeyDown));
assert_eq!(key.key(), "Enter");
```

## Architecture & Key Modules

- [`ffi`](https://docs.rs/nativeview-abi/latest/nativeview_abi/?search=ffi) — Modular `nv_get_interface` vtables (`NvSurfaceApi`, `NvLayoutApi`,
  `NvComponentApi`, `NvDevApi`, `NvPointerApi`, `NvFrameApi`, `NvInspectApi`) and
  [`DispatchResult`](https://docs.rs/nativeview-abi/latest/nativeview_abi/?search=DispatchResult).
- [`runtime`](https://docs.rs/nativeview-abi/latest/nativeview_abi/?search=runtime) — Zero-copy host runtime C ABI (`NvRuntimeApi`, `NvSceneView`, `NvNodeRow`,
  `NvLayoutRect`, `SceneFact`, `NvTickHookVtable`, and `nv_wm_*` window manager records).
- [`table`](https://docs.rs/nativeview-abi/latest/nativeview_abi/?search=table) — Fixed-word `NvTableView` schema descriptors, compile-time first-fit word packing
  (`pack_table`), and effect/storage flags.
- [`event`](https://docs.rs/nativeview-abi/latest/nativeview_abi/?search=event) — Cache-line-aligned 64-byte `NvEvent`, `EventSet`, `EventBatchBuf`,
  `ValidatedEvents`, pointer extensions, and bounded drag-and-drop payloads.
- [`sink`](https://docs.rs/nativeview-abi/latest/nativeview_abi/?search=sink) — Direct-First Hybrid FFI runtime (`NvDirectHostApi`, `DirectHostRegistry`,
  `BatchReplyTable`, `DirectBatchBuf`, and wire-to-direct bridges).
- [`value`](https://docs.rs/nativeview-abi/latest/nativeview_abi/?search=value) — Borrowed C `NvValue` / `NvMapRef` trees and (under `feature = "wire"`) compact
  binary `BinValueView` / `BinWriter` codecs.
- [`external_frame`](https://docs.rs/nativeview-abi/latest/nativeview_abi/?search=external_frame) — Multi-planar, colorimetry-aware zero-copy `NvVideoFrame` C ABI.
- [`id`](https://docs.rs/nativeview-abi/latest/nativeview_abi/?search=id) & [`schema`](https://docs.rs/nativeview-abi/latest/nativeview_abi/?search=schema) — `#[repr(transparent)]` generational handles (`NodeId`, `SurfaceId`,
  `FrameId`, `InterfaceId`) and compile-time ABI reflection descriptors.
- [`policy`](https://docs.rs/nativeview-abi/latest/nativeview_abi/?search=policy) — Cross-host policy constant descriptors (`nv_policy!`).

## Feature Flags

| Feature | Default | Description |
|---|---|---|
| `wire` | Yes | Enables binary `NvBinValue` codecs (`BinValueView`, `BinWriter`, `NvValueTree`) and the `hybrid` binding runtime (zero `serde`). |
| `serde` | Yes | Adds `serde::Serialize` / `serde::Deserialize` derives on handles, events, appearance, and style types. |

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
