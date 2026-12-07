<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-linking`

[![crates.io](https://img.shields.io/crates/v/nativeview-linking.svg)](https://crates.io/crates/nativeview-linking)
[![docs.rs](https://docs.rs/nativeview-linking/badge.svg)](https://docs.rs/nativeview-linking)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-linking) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/linking)

Cross-platform deep linking, external URL launching, and `nv.link` hyperlink primitives for **Native View Engine**.

`nativeview-linking` unifies external URL opening (`open_url`, `can_open_url`), incoming
deep-link validation and bounded FIFO queuing (`take_pending_url`, `url_received`), and the
cross-platform [`Link`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=Link) (`nv.link`) hyperlink table + drag payload contributor.

Most applications access linking via the [`nativeview`](https://crates.io/crates/nativeview)
umbrella crate (`features = ["ui"]`), or depend on `nativeview-linking` directly when
implementing custom hosts, deep-link routers, or platform adapters.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-platform-host-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-platform-host-light.svg">
  <img alt="Platform Host Capability Architecture" src="https://nativeview.org/assets/docs/module-platform-host-light.svg">
</picture>

## Quick Start

Validate URLs with the shared contract, queue incoming deep links, and test URL opening
deterministically using [`MemoryLinking`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=MemoryLinking):

```rust
use nativeview_linking::{
    is_safe_external_link_url, validate_linking_url, LinkingBackend, MemoryLinking,
};

// Strict URL validation shared across Rust, C++, Swift, and Dart leaves:
assert_eq!(validate_linking_url("  nv://doc/42 \n").unwrap(), "nv://doc/42");
assert!(is_safe_external_link_url("https://nativeview.org/docs"));
assert!(!is_safe_external_link_url("javascript:alert(1)"));

// Deterministic in-memory backend for headless tests:
let linking = MemoryLinking::new();
linking.enqueue_url("nv://item/7").expect("enqueue");
assert_eq!(linking.take_pending_url().unwrap().as_deref(), Some("nv://item/7"));

linking.open_url("https://nativeview.org").expect("open");
assert_eq!(linking.opened_urls(), vec!["https://nativeview.org"]);
```

## Feature Flags

| Feature | Default | Enables |
| :--- | :---: | :--- |
| `spec` | Yes | C-ABI spec types, [`LinkingBackend`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=LinkingBackend), [`DirectLinkingClient`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=DirectLinkingClient), [`contract`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=contract), [`Link`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=Link) table, [`MemoryLinking`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=MemoryLinking) |
| `native` | No | OS-native `native::NativeLinking` and `native::OsDeepLinkHookGuard` (macOS/iOS, Windows, Linux) |

## Key Types

- [`LinkingBackend`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=LinkingBackend) / [`DirectLinkingClient`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=DirectLinkingClient) — Core URL launcher and pending-link consumer (`NV_MOD_LINKING_SERVICE_ID`).
- [`MemoryLinking`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=MemoryLinking) — Deterministic in-memory backend for tests and headless environments.
- [`contract`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=contract) / [`PendingUrlQueue`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=PendingUrlQueue) / [`validate_linking_url`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=validate_linking_url) / [`validate_external_link_url`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=validate_external_link_url) — Single-source URL validation and bounded 16-entry FIFO queue.
- [`Link`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=Link) / [`LinkValue`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=LinkValue) / [`LinkTarget`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=LinkTarget) / [`LinkRel`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=LinkRel) — Cross-platform `nv.link` hyperlink table.
- [`LinkingEvent`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=LinkingEvent) / [`decode_linking_event`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=decode_linking_event) — Payload-free host push wake-up (`url_received`).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
