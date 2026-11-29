# `nve-linking`

Standalone opt-in deep linking and external URL opening capability module (`packages/modules/linking`, **Capability Module layer**) with lock-free `ServiceSlots` dispatch, wire-free Direct-First C-ABI ops, and URL validation.

## Key Public API

- `NVE_MOD_LINKING_SERVICE_ID`, `LinkingBackend`, `MemoryLinking`, `NativeLinking`, `LinkingEvent`
- `METHOD_OPEN_URL`, `METHOD_CAN_OPEN_URL`, `METHOD_INITIAL_URL`, `METHOD_TAKE_PENDING_URL`, `EVENT_URL_RECEIVED`
- `MAX_PENDING_URLS`, `MemoryLinking::enqueue_pending_url`, `validate_url`, `DirectLinkingClient`, `NveModLinkingHostOps`, `emit_linking_url_received`, `decode_linking_url_received`, `decode_linking_event`

## Deep-Link Delivery Contract

Every host leaf validates and enqueues each incoming URL onto a bounded FIFO (`MAX_PENDING_URLS = 16`, oldest evicted, tagged with a target surface where `0` = any surface) **before** emitting `url_received`. Consumers drain `take_pending_url()` (bounded to `MAX_PENDING_URLS`) on bind/mount and on every `url_received`. The event is only a wake-up, so cold-start URLs, bursts while unbound and coalesced events are delivered exactly once, in order. The C++/ObjC++/JNI leaves share `nve::linking_cxx::PendingUrlQueue` (`cxx/include/nve/linking/linking_validate.hpp`).

```rust
use nve_linking::{LinkingBackend, MemoryLinking};

let linking = MemoryLinking::new();
assert!(linking.can_open_url("https://example.com").unwrap());
```

## Dependency Invariants

- **Depends on**: `nve-abi`, `nve-host-services`.
- **Must NOT depend on**: `nve-backend-*`, `web-sys`, `skia-safe`, `dioxus*`, `serde_json`, or `hosts/*`.

## Verification

```bash
cargo test -p nve-linking
```
