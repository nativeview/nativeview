# `nve-http-wasip2`

Thin `wasi:http/incoming-handler` edge/serverless adapter and compact single-threaded `wasi:io/poll` reactor for sans-I/O `nve-server`.

## Role & Design

- **Zero `wstd`, zero `tokio`, zero `hyper`, zero `tower`, zero `axum`, zero `serde_json`, zero `fnv`**: binds directly to Bytecode Alliance's `wasip2` crate under `cfg(all(target_arch = "wasm32", target_os = "wasi"))`, keeping native builds free of WASI linker stubs.
- **Sync `Guest::handle` + Executor-Agnostic `async fn`**: ships `handle_wasi_request_async` / `handle_exchange_async` for external executors alongside `handle_wasi_request` / `handle_exchange` backed by a compact `wasi:io/poll` reactor (`block_on`, `wait_pollable`, `wait_either_pollable`) with a zero-allocation ready-on-first-poll fast path and fail-closed `500 Internal Server Error` handling on stalled futures.
- **Zero-Body-Read Preflight & Header Integrity**: translates method, URI, and headers using `HeaderMap::append` (preserving duplicate `Authorization`, `Origin`, `Sec-Fetch-Site`, `Content-Type`, and `Cookie` headers for `nve-server`'s fail-closed security checks), enforces `max_header_count` / `max_header_bytes` / `max_uri_bytes`, and runs `Server::preflight_request` before ever calling `IncomingRequest::consume()`.
- **Bounded Streaming Body & Safe Chunked Writes**: enforces `ServerConfig::max_body_bytes` and optional `monotonic-clock` deadlines during streaming reads, calls `ResponseOutparam::set` strictly once before writing body bytes, chunks outgoing writes via `check_write()` + `write()` + `subscribe()` (avoiding the 4 KiB `blocking_write_and_flush` trap), waits for flush completion, and always drops child streams before `finish(body)`.
- **Declarative Component Export**: `export_nve_wasip2_handler!` wraps `wasip2::http::proxy::export!` without requiring a proc macro or a direct `wasip2` dependency in user crates. Because `nve_server::Server` is `?Send + ?Sync` on `wasm32`, cache the singleton server in `thread_local! { static SERVER: OnceCell<MyServer> = const { OnceCell::new() }; }` and return `cell.get_or_init(build).clone()` (O(1) `Arc::clone`).

```rust
use core::time::Duration;
use nve_http_wasip2::WasiHttpConfig;

let cfg = WasiHttpConfig::new()
    .with_max_header_count(64)
    .with_max_header_bytes(32 * 1024)
    .with_body_read_timeout(Some(Duration::from_secs(15)));

assert!(!cfg.nested_rpc);
assert_eq!(cfg.max_header_count, 64);
assert_eq!(cfg.max_header_bytes, 32 * 1024);
```

## Verification

```bash
cargo test --locked -p nve-http-wasip2
cargo test --locked -p nve-http-wasip2 --test zero_alloc -- --test-threads=1
cargo clippy --locked -p nve-http-wasip2 --target wasm32-wasip2 -- -D warnings
cargo bench --locked -p nve-http-wasip2 -- --test
```
