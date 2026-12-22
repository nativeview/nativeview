<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-query`

[![crates.io](https://img.shields.io/crates/v/nativeview-query.svg)](https://crates.io/crates/nativeview-query)
[![docs.rs](https://docs.rs/nativeview-query/badge.svg)](https://docs.rs/nativeview-query)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/query) · [API Reference](https://docs.rs/nativeview-query) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/query)

Runtime-agnostic, sans-I/O data-oriented query & mutation cache with `Tag64` invalidation,
in-flight deduplication, rebaseable optimistic layers, and `NV0Q` v2 streaming SSR hydration.

`nativeview-query` is the headless data-fetching engine beneath `nativeview-query-view` and
`nativeview-ssr`. It packs hot per-query metadata into 64-byte cache-line-aligned [`QueryMeta`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=QueryMeta)
slabs, indexes cache tags in a flat doubly-linked edge pool for O(k) invalidation and O(1)
wildcard `*` invalidation, separates server-committed truth from ordered optimistic patch
layers, and serializes settled or streaming-pending entries into compact binary `NV0Q` v2
snapshots without `serde_json`.

Most fullstack applications access this crate through the
[`nativeview`](https://crates.io/crates/nativeview) umbrella crate with the `query`, `ssr`, or
`fullstack` feature.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/fullstack-flow-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
  <img alt="Native View Engine Fullstack Architecture" src="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
</picture>

## Quick Start

```rust
use nativeview_query::{ManualClock, QueryClient, QueryClientConfig, QueryOptions, Shared};
use nativeview_rpc::{
    procedures, BoxFuture, CborCodec, RawCall, RawReply, ReplyKind, Transport, TransportError,
};

procedures! {
    query Echo = "demo.v1.Echo/Ping" (u64) -> u64, ();
}

struct MockTransport;
impl Transport for MockTransport {
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        Box::pin(async move {
            Ok(RawReply {
                http_status: 200,
                kind: ReplyKind::Ok,
                invalidated_tags: Vec::new(),
                invalidate_all: false,
                body: req.body,
            })
        })
    }
}

let client = QueryClient::with_clock(
    MockTransport,
    CborCodec::default(),
    Shared::new(ManualClock::new(1_000)),
    QueryClientConfig::default(),
);
let handle = client.subscribe::<Echo>(&42, QueryOptions::default()).unwrap();
assert!(client.read::<Echo>(handle).is_pending());
client.unsubscribe(handle);
```

## Key Types & Architecture

- [`QueryClient`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=QueryClient), [`ErasedQueryClient`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=ErasedQueryClient), & [`QueryHandle`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=QueryHandle): Thread-safe (native) /
  single-threaded (`wasm32`) cache supporting subscriptions, zero-clone [`Shared`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=Shared) reads,
  in-flight fetch deduplication, stale-response generation guards, and bounded GC sweeps.
- [`QueryOptions`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=QueryOptions), [`QueryClientConfig`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=QueryClientConfig), & [`QuerySnapshot`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=QuerySnapshot): Freshness (`stale_time_ms`),
  GC retention, exponential retry backoff, focus/reconnect flags, and point-in-time reads.
- [`OptimisticTx`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=OptimisticTx) & [`OptimisticHandle`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=OptimisticHandle): Lock-free layered optimistic updates that rebase
  across concurrent mutations and retire automatically once post-action refetches commit.
- [`DehydrateCursor`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=DehydrateCursor), [`DehydrateError`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=DehydrateError), & [`nv0q_entry_count`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=nv0q_entry_count): Zero-reencode `NV0Q` v2
  SSR dehydration and monotonic fill-only streaming hydration.
- [`QueryPersister`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=QueryPersister), [`PersistConfig`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=PersistConfig), [`PersistError`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=PersistError), & [`MemoryPersister`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=MemoryPersister): Versioned
  `NVQP` v1 offline query persistence wrapping `NV0Q` v2 payloads with `xxh64` buster checks,
  offline elapsed-time age adjustment, and native atomic `FilePersister` (browser `localStorage`
  / `sessionStorage` adapter lives in `nativeview-http-web`).
- [`QuerySyncBridge`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=QuerySyncBridge), [`QuerySyncHandle`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=QuerySyncHandle), [`QuerySyncTransport`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=QuerySyncTransport), & [`MemoryBroadcastBus`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=MemoryBroadcastBus):
  Versioned `NVQB` v1 binary multi-tab cache sync (tag/wildcard invalidations, settled data
  propagation, slot removal) with zero-overhead unattached hot paths, self-echo/loop
  suppression, and conflict guards (browser `BroadcastChannel` adapter lives in
  `nativeview-http-web`).
- [`SsrBoundaryRegistry`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=SsrBoundaryRegistry), [`BoundaryQuerySet`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=BoundaryQuerySet), & [`SuspenseIdAllocator`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=SuspenseIdAllocator): Per-boundary query
  handle attribution for out-of-order Declarative Shadow DOM SSR streaming.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
