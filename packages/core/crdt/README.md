<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-crdt`

[![crates.io](https://img.shields.io/crates/v/nativeview-crdt.svg)](https://crates.io/crates/nativeview-crdt)
[![docs.rs](https://docs.rs/nativeview-crdt/badge.svg)](https://docs.rs/nativeview-crdt)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-crdt) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/crdt)

Portable state- and delta-based CRDT primitives and `XXH64`-verified binary `NvCrdtDelta`
wire framing for Native View Engine.

`nativeview-crdt` has zero UI, async runtime, or `serde` dependencies and compiles identically
on native desktop/mobile targets, `wasm32-unknown-unknown`, and `wasm32-wasip2`. It depends
only on `nativeview-codec` and `nativeview-hash`.

Most applications consume higher-level multiplayer rooms through `nativeview-sync` or the
[`nativeview`](https://crates.io/crates/nativeview) umbrella crate. Depend on `nativeview-crdt`
directly when building custom offline-first replicas, delta codecs, or local-first tools.

## Quick Start

Create two peers, apply concurrent edits, serialize an `XXH64`-verified [`NvCrdtDelta`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=NvCrdtDelta)
frame, and merge deterministically:

```rust
use nativeview_crdt::{
    CrdtRecord, CrdtValue, HlcClock, LwwRegister, NvCrdtDelta, OpId, OrSet, PeerId, PnCounter,
    RgaList, VersionVector,
};

let peer_a = PeerId(1);
let mut clock = HlcClock::with_initial(peer_a, 1_700_000_000_000);
let op = OpId::new(peer_a, 1);
let ts = clock.tick(1_700_000_000_010);

let mut title = LwwRegister::default();
title.set("Architecture Spec".to_owned(), ts);

let mut votes = PnCounter::new();
votes.increment(peer_a, 2);

let mut tags = OrSet::new();
tags.add("local-first".to_owned(), op);

let mut items = RgaList::new();
items.insert_after(None, op, "First item".to_owned());

let mut vv = VersionVector::new();
vv.observe(op);
let delta = NvCrdtDelta::new(
    peer_a,
    vv,
    vec![CrdtRecord::LwwSet {
        namespace: 1,
        entity_id: 1,
        field_id: 1,
        op_id: op,
        timestamp: ts,
        value: CrdtValue::Utf8("Architecture Spec".to_owned()),
    }],
);
let wire = delta.encode().expect("encode delta");
let decoded = NvCrdtDelta::decode(&wire).expect("decode delta");
assert_eq!(decoded, delta);
```

## Primitives & Wire Protocol

- [`hlc`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=hlc) — [`HlcClock`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=HlcClock), [`HlcTimestamp`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=HlcTimestamp), [`OpId`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=OpId), [`PeerId`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=PeerId), and [`VersionVector`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=VersionVector) for
  causal wall-clock ordering with deterministic peer tie-breaking.
- [`lww`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=lww) — [`LwwRegister`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=LwwRegister), [`GCounter`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=GCounter), and [`PnCounter`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=PnCounter) for scalar registers and
  per-peer monotonic counters.
- [`orset`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=orset) — add-wins [`OrSet`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=OrSet) and [`OrSetDelta`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=OrSetDelta) supporting concurrent add and remove.
- [`rga`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=rga) — causal ordered sequence [`RgaList`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=RgaList) with O(1) warm visible-ID slice reads,
  [`RgaDelta`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=RgaDelta), and [`RgaBatch`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=RgaBatch).
- [`text`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=text) — [`TextSeq`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=TextSeq), text that merges by character, with formatting marks and stable
  anchors.
- [`says`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=says) & [`history`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=history) — [`Says`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=Says), who says that which operations are in effect, and undo of
  one's own edits on top of it ([`History`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=History)).
- [`records`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=records) & [`wire`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=wire) — bounded, `XXH64`-verified binary [`NvCrdtDelta`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=NvCrdtDelta) frames carrying
  typed [`CrdtRecord`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=CrdtRecord) and [`CrdtValue`](https://docs.rs/nativeview-crdt/latest/nativeview_crdt/?search=CrdtValue) payloads.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
