# `nativeview-linking`

Standalone opt-in deep linking and external URL opening capability module (`packages/modules/linking`, **Capability Module layer**) with lock-free `ServiceSlots` dispatch, wire-free Direct-First C-ABI ops, and URL validation.

## Key Public API

- `NV_MOD_LINKING_SERVICE_ID`, `LinkingBackend`, `MemoryLinking`, `NativeLinking`, `LinkingEvent`
- `METHOD_OPEN_URL`, `METHOD_CAN_OPEN_URL`, `METHOD_TAKE_PENDING_URL`, `EVENT_URL_RECEIVED` (payload-free)
- `contract::{validate_linking_url, PendingUrlQueue, MAX_PENDING_URLS, MAX_URL_BYTES, BROADCAST_SURFACE}` + conformance vectors
- `DirectLinkingClient`, `NvModLinkingHostOps`, `emit_linking_url_received`, `decode_linking_event`

## Deep-Link Delivery Contract

Defined once in [`src/contract.rs`](src/contract.rs); every leaf implements it and runs the generated conformance vectors (`nv codegen abi` renders them for C++, Swift and Dart):

- **Validation**: trim ASCII whitespace (`SP HT LF FF CR`); 1..=8 KiB of UTF-8; no byte `<= 0x20` or `0x7F`; RFC 3986 scheme; non-empty target.
- **Queue**: FIFO of at most 16 entries (a full queue evicts its oldest). Each entry targets one surface, or `0` = broadcast, claimed by whichever surface drains it first. `take(surface)` pops the oldest entry for that surface or broadcast. A launch-URL replay is a no-op while the identical entry is still pending. A destroyed surface's targeted entries are discarded.
- **Delivery**: a host queues every incoming URL **before** emitting the payload-free `url_received` wake-up. The wake-up is broadcast (routing lives in the queue, and hosts rarely know a surface's live reload generation). Consumers drain `take_pending_url()` on bind/mount and on every wake-up, so cold-start links, bursts while unbound and coalesced wake-ups route exactly once, in order.

Android: hosts forward `onCreate`/`onNewIntent`/`onSaveInstanceState`/`onDestroy` to `ActivityLinking`. It gives each Activity a unique surface id that survives recreation, replays the latest delivered link (persisted across process death) into the fresh runtime, keeps the queue across configuration changes and discards a finished Activity's links. R8 keep rules ship in `android/consumer-rules.pro`; hosts declare `<queries>` for `canOpenUrl` (both guarded by `nativeview-arch-invariants`).

Leaves: `cxx/include/nv/linking/{linking_validate,incoming_urls}.hpp` (shared C++ contract headers consumed by `apple/`, `gtk/`, `qt/`, `windows/`, and the Android Java + JNI leaf `android/`), Swift `apple/Sources/`, Dart `dart/`, Rust `MemoryLinking` and `web/`. Rust backends are single-surface (broadcast only): the generated thunk receives the caller's surface but drops it, because the generated Rust backend trait is shared with the forwarding Direct/Wire clients. If a Rust leaf ever needs targeting, add an opt-in host-only `LinkingSurfaceBackend` bound in `emit_box_host_ops`; the clients stay untouched.

```rust
use nativeview_linking::{LinkingBackend, MemoryLinking};

let linking = MemoryLinking::new();
assert!(linking.can_open_url("https://example.com").unwrap());
```

## Dependency Invariants

- **Depends on**: `nativeview-abi`, `nativeview-host-services`.
- **Must NOT depend on**: `nv-backend-*`, `web-sys`, `skia-safe`, `dioxus*`, `serde_json`, or `hosts/*`.

## Verification

```bash
cargo test -p nativeview-linking
swift test --package-path packages/modules/linking
(cd packages/modules/linking/dart && dart test)
```
