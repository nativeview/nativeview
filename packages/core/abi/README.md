# `nativeview-abi`

Zero-copy `#[repr(C)]` C ABI and binary wire definitions (`packages/core/abi`, **Core Foundation layer**) shared across Rust engines, codegen targets, and every native/web host.

## Key Public API

- `ffi::{NvAppHandle, NvComponentApi, NvDevApi, NvBufferSlice}`, `host::{NvHostApi, NvHostCallbacks, NvHostStatus}`
- `runtime::{NvRuntimeApi, NvSceneView, NvNodeRow, NvLayoutRect, NvScrollOffset, NV_RUNTIME_SCHEMA_HASH}`: the one scene ABI every host reads (`scene_acquire` / `scene_release`)
- `table::{NvTableView, NV_PRIMARY_SLOT_NONE, TableDesc, FieldDesc, FieldKind, compute_table_schema_hash}`
- `event::{NvEvent, NvEventBatch, RawEventBytes, EventEnum, EventSet, ValidatedEvents, EventBatchBuf}`
- `value::{NvValue, NvValueRef, BinValueView}`, `sink::{SurfaceToken, NvBytesSink, NvAsyncBytesDone, BytesSinkError, AsyncBytesDoneGuard, with_bytes_sink, try_with_bytes_sink, invoke_bytes_sink}`, `schema`, `NvAbi`

```rust
use core::mem::{offset_of, size_of};
use nativeview_abi::{NvNodeRow, NvSceneView, NV_NODE_ROW_SIZE, NV_RUNTIME_SCHEMA_HASH};

// `libnv_runtime` publishes `NodeStore`'s 32-byte rows straight into the scene view.
assert_eq!(size_of::<NvNodeRow>(), NV_NODE_ROW_SIZE);
assert_eq!(offset_of!(NvSceneView, rows), 72);
let empty = NvSceneView { schema_hash: NV_RUNTIME_SCHEMA_HASH, ..NvSceneView::default() };
assert_eq!(empty.node_capacity, 0);
```

## Dependency Invariants

- **Depends on**: `nativeview-abi-macros`, `nativeview-hash`, `serde`, `rustc-hash`.
- **Must NOT depend on**: `dioxus*`, `serde_json`, `web-sys`, `js-sys`, `wasm-bindgen`, `skia-safe`, `packages/modules/*`, or `hosts/*`.

## Verification

```bash
cargo test -p nativeview-abi
```
