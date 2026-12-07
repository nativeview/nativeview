<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-store`

[![crates.io](https://img.shields.io/crates/v/nativeview-store.svg)](https://crates.io/crates/nativeview-store)
[![docs.rs](https://docs.rs/nativeview-store/badge.svg)](https://docs.rs/nativeview-store)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-store) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/store)

Data-oriented word-table scene graph ([`NodeStore`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=NodeStore)), transactional diffs ([`ChangeSet`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=ChangeSet)),
flat deduplicated blobs ([`ResourceStore`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=ResourceStore)), and the `NV02` table-major binary wire codec for
Native View Engine.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/nodestore-layout-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/nodestore-layout-light.svg">
  <img alt="NodeStore Data-Oriented Layout" src="https://nativeview.org/assets/docs/nodestore-layout-light.svg">
</picture>

Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
crate. Depend on `nativeview-store` directly when defining custom `#[derive(NvTable)]`
capability tables, implementing layout/render backends that read `&NodeStore` + `&ChangeSet`
zero-copy, or streaming scene frames across process/network boundaries via [`wire`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=wire).

## Quick Start

Define a typed word table, mutate nodes inside a [`Transaction`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=Transaction), commit into a reusable
[`ChangeSet`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=ChangeSet), and read back typed rows with zero heap allocations:

```rust
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, Rgba};

#[derive(NvTable)]
#[nv_table(name = "docs.box_style", storage = "dense")]
struct BoxStyle {
    #[effect(paint)]
    fill: Rgba,
    #[effect(layout)]
    padding: f32,
}

let mut store = NodeStore::new();
let mut changes = ChangeSet::default();

let card = {
    let mut tx = store.tx();
    let card = tx.create();
    tx.append_child(NodeId::ROOT, card);
    tx.edit::<BoxStyle>(card)
        .fill(Rgba::rgb(30, 64, 175))
        .padding(12.0);
    tx.commit_into(&mut changes);
    card
};

assert_eq!(changes.created, &[NodeId::ROOT, card]);
let row = store.row::<BoxStyle>(card);
assert_eq!(row.fill(), Rgba::rgb(30, 64, 175));
assert_eq!(row.padding(), 12.0);
```

## Architecture & Key Types

- [`NodeStore`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=NodeStore) — Single owner of every 32-byte [`NodeRow`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=NodeRow), dense/sparse word columns,
  contiguous child [`SpanPool`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=SpanPool), UTF-8 [`StrArena`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=StrArena), and refcounted [`ResourceStore`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=ResourceStore).
- [`Transaction`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=Transaction) / [`TxCore`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=TxCore) / [`NodeMut`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=NodeMut) — Branchless word writes, per-row dirty bitmasks,
  and effect accumulation committed into a reusable [`ChangeSet`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=ChangeSet).
- [`NvTable`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=NvTable) / [`Prop`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=Prop) / [`StrProp`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=StrProp) / [`ResProp`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=ResProp) — Compile-time packed word schemas (`<= 32`
  `u32` words per row) with typed zero-copy [`RowRef`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=RowRef) readers and [`RowPatch`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=RowPatch) overlays.
- [`FlatResource`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=FlatResource) / [`ResourceStore`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=ResourceStore) — Refcounted, `xxh64`-deduplicated 4-byte-aligned word
  blobs with transitive child tracking and zero dynamic trait objects.
- [`wire`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=wire) — Closed, 4-byte-aligned `NV02` binary framing ([`wire::WireEncoder`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=wire%3A%3AWireEncoder) /
  [`wire::WireDecoder`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=wire%3A%3AWireDecoder)) for replicating committed frames across processes or networks.
- [`lru`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=lru) / [`NodeSlotTable`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=NodeSlotTable) — Zero-allocation intrusive LRU caches and generational node maps.
- [`events::SurfaceEventTracker`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=events%3A%3ASurfaceEventTracker) — Incremental surface-level listener interest bitsets.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
