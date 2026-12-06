# `nativeview-http-hyper`

Thin Tokio + Hyper leaf adapter for `nativeview-server` and `nativeview-rpc`: the server speaks HTTP/1.1 and HTTP/2 (`hyper_util` `auto::Builder`), the client plain HTTP/1.1. The server takes plaintext connections, so browsers reach it over HTTP/1.1 and HTTP/2 serves h2c peers (reverse proxies, gRPC-style clients); browser HTTP/2 needs TLS with ALPN in front (a proxy, or in-process like `examples/studio-workspace/server`). QUIC/HTTP/3 lives in `nativeview-wire`. `h2` pulls `fnv`, the one exemption from the `fnv` ban (`deny.toml` wrapper, `check_zero_fnv_crate_dep`; see `docs/UPSTREAM.md`).

## Role & API

- **`NvHyperService`** (`server` feature): wraps `nativeview_server::Server` in a `Clone + Send + Sync + 'static` service implementing both `hyper::service::Service` and `tower_service::Service`, running route/CSRF/auth preflight BEFORE reading any body bytes. Use `NvHyperService::new(server)` for full paths or `axum::Router::route_service("/rpc/{*rest}", ...)`, and `NvHyperService::nested(server)` for `axum::Router::nest_service("/rpc", ...)`.
- **`collect_body_limited` / `collect_body_limited_timeout`**: enforces streaming per-frame byte limits (`413 Payload Too Large`) and body read deadlines (`408 Request Timeout`) with zero heap allocation on single-frame bodies.
- **`serve_service_with_shutdown` / `serve_service_with_config` / `serve_rpc_with_shutdown`**: runs Hyper HTTP/1.1 + HTTP/2 over a `tokio::net::TcpListener` with `TCP_NODELAY`, header-read timeout, connection concurrency semaphore, transient `accept()` error backoff, and `GracefulShutdown` connection draining.
- **`HyperTransport`** (`client` feature): native plain HTTP/1.1 (`http://`) `nativeview_rpc::Transport` with `TCP_NODELAY`, connect/request timeouts, bounded idle pool timer, and response byte caps.

```rust,no_run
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

## Invariants

- Zero `serde_json` or runtime `axum` dependency (`axum` is a dev-dependency solely to verify `Router::nest_service` and `Router::route_service` mountability).
- Preflight rejects `405`/`404`/`403`/`415`/`401` before polling a single body frame; streaming body cap + timeout abort oversized or stalled payloads immediately.

## Verification

```bash
cargo test -p nativeview-http-hyper
cargo bench -p nativeview-http-hyper --bench perf -- --quick
```
