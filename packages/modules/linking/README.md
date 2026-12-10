<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-linking`

[![crates.io](https://img.shields.io/crates/v/nativeview-linking.svg)](https://crates.io/crates/nativeview-linking)
[![docs.rs](https://docs.rs/nativeview-linking/badge.svg)](https://docs.rs/nativeview-linking)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/linking) · [API Reference](https://docs.rs/nativeview-linking) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/linking)

Cross-platform deep linking, external URL launching, and `nv.link` hyperlink primitives for **Native View Engine**.

`nativeview-linking` opens external URLs (`open_url`, `can_open_url`), validates and queues
incoming deep links in a bounded FIFO (`take_pending_url`, `url_received`), and provides the
cross-platform [`Link`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=Link) (`nv.link`) hyperlink table and drag-payload contributor.

Keep the default `spec` feature in app crates and hot-reloadable dynamic libraries; enable
`features = ["native"]` only in host executables that link the macOS/iOS, Windows, or Linux
C/ObjC cores.

## Quick Start

Validate URLs with the shared contract, open an external URL, and drain a queued deep link
using [`MemoryLinking`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=MemoryLinking):

```rust
use nativeview_linking::{
    is_safe_external_link_url, validate_linking_url, LinkingBackend, MemoryLinking,
};

// Shared URL validation across Rust, C/C++, Swift, Kotlin/Java, and Dart:
assert_eq!(validate_linking_url("  myapp://docs/42 \n").unwrap(), "myapp://docs/42");
assert!(is_safe_external_link_url("https://nativeview.org/docs"));
assert!(!is_safe_external_link_url("javascript:alert(1)"));

// Deterministic in-memory backend for headless tests:
let linking = MemoryLinking::new();
linking.enqueue_url("myapp://items/7").expect("enqueue");
assert_eq!(linking.take_pending_url().unwrap().as_deref(), Some("myapp://items/7"));

linking.open_url("https://nativeview.org").expect("open");
assert_eq!(linking.opened_urls(), vec!["https://nativeview.org"]);
```

## Feature Flags

| Feature | Default | Enables |
| :--- | :---: | :--- |
| `spec` | Yes | [`LinkingBackend`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=LinkingBackend), [`DirectLinkingClient`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=DirectLinkingClient), [`LinkingService`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=LinkingService), [`contract`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=contract), [`Link`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=Link) table, [`MemoryLinking`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=MemoryLinking) |
| `native` | No | OS-native `native::NativeLinking` and `native::OsDeepLinkHookGuard` (macOS/iOS, Windows, Linux) |

## Key Types

- [`LinkingBackend`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=LinkingBackend) / [`DirectLinkingClient`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=DirectLinkingClient) / [`LinkingService`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=LinkingService) — Core URL launcher and pending-link consumer.
- [`MemoryLinking`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=MemoryLinking) — Deterministic in-memory backend for unit and UI tests.
- [`contract`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=contract) / [`PendingUrlQueue`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=PendingUrlQueue) / [`validate_linking_url`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=validate_linking_url) / [`validate_external_link_url`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=validate_external_link_url) — Single-source URL validation and bounded 16-entry FIFO queue.
- [`Link`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=Link) / [`LinkValue`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=LinkValue) / [`LinkTarget`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=LinkTarget) / [`LinkRel`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=LinkRel) / [`LinkDragContributor`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=LinkDragContributor) — Cross-platform `nv.link` hyperlink table and drag payload contributor.
- [`LinkingEvent`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=LinkingEvent) / [`decode_linking_event`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=decode_linking_event) — Payload-free host push wake-up (`url_received`).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
