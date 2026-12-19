<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-http-wasip2`

[![crates.io](https://img.shields.io/crates/v/nativeview-http-wasip2.svg)](https://crates.io/crates/nativeview-http-wasip2)
[![docs.rs](https://docs.rs/nativeview-http-wasip2/badge.svg)](https://docs.rs/nativeview-http-wasip2)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-http-wasip2) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/http-wasip2)

Thin `wasi:http/incoming-handler` edge/serverless adapter and compact single-threaded
`wasi:io/poll` reactor for sans-I/O [`nativeview_server`](https://docs.rs/nativeview-server/latest/nativeview_server/).

`nativeview-http-wasip2` runs any `nativeview-server` RPC service on WASI Preview 2 edge
runtimes (such as Wasmtime `wasi:http/proxy`) without `wstd`, `tokio`, `hyper`, `tower`,
`axum`, or `serde_json`. It enforces header and URI ceilings, executes zero-body-read
preflight (`Server::preflight_request`) before consuming `IncomingBody`, streams bounded
request bodies with `monotonic-clock` deadlines, chunks outgoing writes safely via
`check_write` + `subscribe`, and exports the component entrypoint declaratively with
[`export_nv_wasip2_handler!`](https://docs.rs/nativeview-http-wasip2/latest/nativeview_http_wasip2/?search=export_nv_wasip2_handler).

Most fullstack applications access this crate through the
[`nativeview`](https://crates.io/crates/nativeview) umbrella crate with the `rpc-wasip2`
feature.

**Rust-only crate:** `nativeview-http-wasip2` is a Rust WASI Preview 2 edge server adapter for
`nativeview-server` and does not ship Swift, Kotlin, Dart, C++, or TypeScript client bindings.
Multi-language client apps calling HTTP or RPC endpoints should use
[`nativeview-http`](https://nativeview.org/docs/modules/http) (`HttpClient`) or
[`nativeview-query`](https://github.com/nativeview/nativeview/tree/main/packages/framework/query)
(`QueryClient`).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/fullstack-flow-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
  <img alt="Native View Engine Fullstack Architecture" src="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
</picture>

## Quick Start

```rust
use core::time::Duration;
use nativeview_http_wasip2::WasiHttpConfig;

let cfg = WasiHttpConfig::new()
    .with_max_header_count(64)
    .with_max_header_bytes(32 * 1024)
    .with_body_read_timeout(Some(Duration::from_secs(15)));

assert!(!cfg.nested_rpc);
assert_eq!(cfg.max_header_count, 64);
assert_eq!(cfg.max_header_bytes, 32 * 1024);
```

## Key Types & Architecture

- [`handle_exchange`](https://docs.rs/nativeview-http-wasip2/latest/nativeview_http_wasip2/?search=handle_exchange) / [`handle_exchange_async`](https://docs.rs/nativeview-http-wasip2/latest/nativeview_http_wasip2/?search=handle_exchange_async) (and `handle_wasi_request` on
  `wasm32-wasip2`): Translates request metadata, runs `Server::preflight_request` before reading
  body bytes, reads bounded bodies, executes the procedure, and streams the outgoing response.
- [`block_on`](https://docs.rs/nativeview-http-wasip2/latest/nativeview_http_wasip2/?search=block_on), [`wait_pollable`](https://docs.rs/nativeview-http-wasip2/latest/nativeview_http_wasip2/?search=wait_pollable), & [`wait_either_pollable`](https://docs.rs/nativeview-http-wasip2/latest/nativeview_http_wasip2/?search=wait_either_pollable): Compact single-threaded
  `wasi:io/poll` reactor with zero heap allocation on ready-first-poll and `<= 4` pollables.
- [`WasiHttpExchange`](https://docs.rs/nativeview-http-wasip2/latest/nativeview_http_wasip2/?search=WasiHttpExchange) & [`ResponseOutparamGuard`](https://docs.rs/nativeview-http-wasip2/latest/nativeview_http_wasip2/?search=ResponseOutparamGuard): Zero-cost monomorphized abstraction
  implemented by `wasip2` on `wasm32-wasip2` and by `testing::MockWasiExchange` on native hosts.
- [`WasiHttpConfig`](https://docs.rs/nativeview-http-wasip2/latest/nativeview_http_wasip2/?search=WasiHttpConfig) & [`export_nv_wasip2_handler!`](https://docs.rs/nativeview-http-wasip2/latest/nativeview_http_wasip2/?search=export_nv_wasip2_handler): Header/URI/body timeout configuration and
  macro-only WASI Component Model proxy export.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
