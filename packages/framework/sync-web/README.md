<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-sync-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-sync-web.svg)](https://crates.io/crates/nativeview-sync-web)
[![docs.rs](https://docs.rs/nativeview-sync-web/badge.svg)](https://docs.rs/nativeview-sync-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-sync-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/sync-web)

Browser WebTransport / WebSocket sync driver and `wasm32` bindings for
[`nativeview-sync`](https://docs.rs/nativeview-sync).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/fullstack-flow-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
  <img alt="Native View Engine Fullstack Architecture" src="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
</picture>

## Overview

`nativeview-sync-web` drives the `NvWireFrame` v2 binary protocol between a
browser client and a `nativeview-sync-server` room. Its protocol core —
[`WebSyncDriver`](https://docs.rs/nativeview-sync-web/latest/nativeview_sync_web/?search=WebSyncDriver), [`RoomDriverAdapter`](https://docs.rs/nativeview-sync-web/latest/nativeview_sync_web/?search=RoomDriverAdapter), [`WireStreamDeframer`](https://docs.rs/nativeview-sync-web/latest/nativeview_sync_web/?search=WireStreamDeframer), and
[`ReconnectBackoff`](https://docs.rs/nativeview-sync-web/latest/nativeview_sync_web/?search=ReconnectBackoff) — is completely sans-I/O so it compiles, benchmarks,
and tests deterministically on native hosts with zero `tokio`, `hyper`, or
`serde_json` dependencies.

On `wasm32-unknown-unknown`, [`BrowserSyncClient`](https://docs.rs/nativeview-sync-web/latest/nativeview_sync_web/?search=BrowserSyncClient) connects a
[`nativeview_sync::RoomHandle`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=RoomHandle) directly to `WebTransport` (with automatic
RFC 9221 presence datagrams and `WebSocket` fallback), wires `visibilitychange`
and `pagehide` lifecycle teardown, and drives 20–30 Hz presence ticks with
zero steady-state allocations.

Most web applications consume this crate indirectly through `nativeview` or
pair [`BrowserSyncClient`](https://docs.rs/nativeview-sync-web/latest/nativeview_sync_web/?search=BrowserSyncClient) with `nativeview-sync-view`'s `RoomProvider`.

**Rust-only crate:** `nativeview-sync-web` is a Rust `wasm32` WebTransport/WebSocket driver
binding `nativeview_sync::RoomHandle` to browser sockets and does not ship Swift, Kotlin, Dart,
C++, or TypeScript client bindings. Multi-language apps (including TypeScript) should use the
[`nativeview-sync`](https://github.com/nativeview/nativeview/tree/main/packages/framework/sync)
SDK (`SyncClient`) and its frame ingestion/polling methods; see
[Language SDKs](https://nativeview.org/docs/sdks).

## Quick Start

```rust
use nativeview_sync_web::{
    ActiveTransportKind, BrowserCapabilities, DriverPhase, WebSyncConfig, WebSyncDriver,
};

let config = WebSyncConfig::new("wss://example.com/nativeview-wire")
    .with_webtransport_url("https://example.com:4433/nativeview-wire")
    .with_bearer_token("session-token");

let mut driver = WebSyncDriver::new(config, BrowserCapabilities::webtransport_and_websocket());
let transport = driver.begin_connect().unwrap();
assert_eq!(transport, ActiveTransportKind::WebTransport);

let hello_bytes = driver.on_transport_open(transport, 1_000).unwrap();
assert!(!hello_bytes.is_empty());
assert_eq!(driver.phase(), DriverPhase::Handshaking { transport });
```

## Key Types & Architecture

- **Configuration & Selection**: [`WebSyncConfig`](https://docs.rs/nativeview-sync-web/latest/nativeview_sync_web/?search=WebSyncConfig), [`BrowserCapabilities`](https://docs.rs/nativeview-sync-web/latest/nativeview_sync_web/?search=BrowserCapabilities),
  [`ActiveTransportKind`](https://docs.rs/nativeview-sync-web/latest/nativeview_sync_web/?search=ActiveTransportKind), [`ReconnectBackoff`](https://docs.rs/nativeview-sync-web/latest/nativeview_sync_web/?search=ReconnectBackoff), and [`WebSyncError`](https://docs.rs/nativeview-sync-web/latest/nativeview_sync_web/?search=WebSyncError).
- **Sans-I/O Protocol Core**: [`WebSyncDriver`](https://docs.rs/nativeview-sync-web/latest/nativeview_sync_web/?search=WebSyncDriver) manages handshaking,
  heartbeats, reconnect backoff, reliable `SyncFrame` flushing, and presence
  datagrams; [`RoomDriverAdapter`](https://docs.rs/nativeview-sync-web/latest/nativeview_sync_web/?search=RoomDriverAdapter) binds it to a [`nativeview_sync::RoomHandle`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=RoomHandle).
- **Stream Deframing**: [`WireStreamDeframer`](https://docs.rs/nativeview-sync-web/latest/nativeview_sync_web/?search=WireStreamDeframer) incrementally deframes
  self-delimiting `NvWireFrame` v2 packets from byte-oriented WebTransport
  streams with header-first size validation and a zero-copy fast path.
- **Browser Bindings**: [`BrowserSyncClient`](https://docs.rs/nativeview-sync-web/latest/nativeview_sync_web/?search=BrowserSyncClient), [`BrowserSyncClock`](https://docs.rs/nativeview-sync-web/latest/nativeview_sync_web/?search=BrowserSyncClock), and
  [`detect_browser_capabilities`](https://docs.rs/nativeview-sync-web/latest/nativeview_sync_web/?search=detect_browser_capabilities) adapt the driver to browser APIs on
  `wasm32-unknown-unknown`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
