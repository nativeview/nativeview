<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-http-hyper`

[![crates.io](https://img.shields.io/crates/v/nativeview-http-hyper.svg)](https://crates.io/crates/nativeview-http-hyper)
[![docs.rs](https://docs.rs/nativeview-http-hyper/badge.svg)](https://docs.rs/nativeview-http-hyper)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-http-hyper) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/http-hyper)

Thin Tokio + Hyper HTTP/1.1 & HTTP/2 server adapter and native HTTP/1.1 & HTTP/2 (`h2c`)
client transport for `nativeview-server` and [`nativeview_rpc`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/).

`nativeview-http-hyper` bridges the sans-I/O `nativeview-server` core onto Tokio TCP listeners
or any `tower_service::Service`-compatible router (such as Axum) while enforcing route, CSRF,
`Content-Type`, and auth preflight **before** polling request body bytes. On the client side,
`HyperTransport` implements [`nativeview_rpc::Transport`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=Transport) over plain HTTP/1.1 or multiplexed
prior-knowledge HTTP/2 (`h2c`) with `TCP_NODELAY`, bounded connection pooling, adaptive flow
control, HTTP/2 keep-alive pings, timeouts, and response byte caps.

Most fullstack applications access this crate through the
[`nativeview`](https://crates.io/crates/nativeview) umbrella crate with the `rpc` or `ssr`
feature.

**Rust-only crate:** `nativeview-http-hyper` is a Rust Tokio + Hyper server adapter and
`nativeview_rpc::Transport` implementation with no Swift, Kotlin, Dart, C++, or TypeScript
client bindings. Multi-language apps making HTTP requests or cached RPC queries should use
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
use nativeview_http_hyper::NvHyperService;
use nativeview_server::{AnonymousAuth, CsrfPolicy, RpcRegistry, Server, ServerConfig};

let server = Server::new(
    (),
    RpcRegistry::<(), ()>::builder().build(),
    AnonymousAuth,
    CsrfPolicy::allow_origins(["http://127.0.0.1:8080"]),
    ServerConfig::default(),
);
let _svc = NvHyperService::new(server);
```

## Feature Flags

| Feature | Default | Enables |
| :--- | :---: | :--- |
| `server` | yes | `NvHyperService`, `ServeConfig`, `serve_service_with_config`, `serve_connections_with_config`, `serve_rpc_with_shutdown`, and `tower_service::Service` support |
| `client` | yes | `HyperTransport` & `HttpProtocol` implementing [`nativeview_rpc::Transport`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=Transport) over HTTP/1.1 or prior-knowledge HTTP/2 (`h2c`) |
| `client-tls` | no | Enables `https://` TLS client support in `HyperTransport` via `rustls` + `tokio-rustls` + OS native root certificates |

## Key Types & Architecture

- [`HttpBody`](https://docs.rs/nativeview-http-hyper/latest/nativeview_http_hyper/?search=HttpBody) & [`ChannelBody`](https://docs.rs/nativeview-http-hyper/latest/nativeview_http_hyper/?search=ChannelBody): Unified response body supporting zero-overhead buffered
  [`HttpBody::Full`](https://docs.rs/nativeview-http-hyper/latest/nativeview_http_hyper/?search=HttpBody%3A%3AFull) replies and backpressured streaming [`HttpBody::Stream`](https://docs.rs/nativeview-http-hyper/latest/nativeview_http_hyper/?search=HttpBody%3A%3AStream) channels (used by
  `nativeview-ssr` and `nativeview-sync-server`).
- [`collect_body_limited`](https://docs.rs/nativeview-http-hyper/latest/nativeview_http_hyper/?search=collect_body_limited) & [`collect_body_limited_timeout`](https://docs.rs/nativeview-http-hyper/latest/nativeview_http_hyper/?search=collect_body_limited_timeout): Per-frame bounded body readers
  with zero extra allocation on single-frame payloads.
- `NvHyperService` (`server` feature): Implements both `hyper::service::Service` and
  `tower_service::Service` with preflight-before-body-read enforcement.
- `HyperTransport` (`client` feature): Native HTTP/1.1 & HTTP/2 (`h2c`)
  [`nativeview_rpc::Transport`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=Transport) usable both inside Tokio tasks and from non-Tokio UI threads
  via `with_runtime` / `with_background_runtime`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
