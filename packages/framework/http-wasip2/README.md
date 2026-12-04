# `nativeview-http-wasip2`

Thin `wasi:http/incoming-handler` edge/serverless adapter and compact single-threaded `wasi:io/poll` reactor for sans-I/O `nativeview-server`.

## Role & Design

- **Zero `wstd`, zero `tokio`, zero `hyper`, zero `tower`, zero `axum`, zero `serde_json`, zero `fnv`**: binds directly to Bytecode Alliance's `wasip2` crate under `cfg(all(target_arch = "wasm32", target_os = "wasi"))`, keeping native builds free of WASI linker stubs.
- **Sync `Guest::handle` + Composable `block_on` Async Entrypoints**: ships `handle_wasi_request` / `handle_exchange` alongside composable async `handle_wasi_request_async` / `handle_exchange_async` driven by this crate's compact `wasi:io/poll` reactor (`block_on`, `wait_pollable`, `wait_either_pollable`). Ready-on-first-poll futures resolve with zero heap allocations and zero WASI syscalls; `<= 4` concurrent pollables dispatch with zero reactor heap allocations; polling `WaitPollable`/`WaitEitherPollable` outside `block_on` never blocks inside `Future::poll` and returns `ExecutorError::NoActiveReactor`; stalled futures fail closed with HTTP `500 Internal Server Error` (preserving prepared CORS headers).
- **Zero-Body-Read Preflight & Header Integrity**: translates method, URI (including RFC 9110 `OPTIONS *` asterisk-form), and headers using `HeaderMap::append` (preserving duplicate `Authorization`, `Origin`, `Sec-Fetch-Site`, `Content-Type`, and `Cookie` headers for `nativeview-server`'s fail-closed security checks), enforces `max_header_count` / `max_header_bytes` / `max_uri_bytes`, and runs `Server::preflight_request` before ever calling `IncomingRequest::consume()`.
- **Bounded Streaming Body & Safe Chunked Writes**: enforces `ServerConfig::max_body_bytes` and optional `monotonic-clock` deadlines before reading and between chunks, reuses the first chunk's allocation, calls `ResponseOutparam::set` strictly once before writing body bytes, chunks outgoing writes via `check_write()` + `write()` + `subscribe()` (avoiding the 4 KiB `blocking_write_and_flush` trap), waits for flush completion, and always drops child `Pollable`s and streams before `finish(body)`.
- **Declarative Component Export & WASI World Imports**: `export_nv_wasip2_handler!` wraps `wasip2::http::proxy::export!` without proc macros or a direct `wasip2` dependency in caller crates. Because `nativeview_server::Server` is `?Send + ?Sync` on `wasm32`, cache per-instance servers in `thread_local! { static SERVER: OnceCell<MyServer> = const { OnceCell::new() }; }` and return `cell.get_or_init(build).clone()` (O(1) `Arc::clone`). `nativeview-http-wasip2` itself imports only `wasi:http/types`, `wasi:io/{poll,streams,error}`, and `wasi:clocks/monotonic-clock`; components compiled with Rust `std` on `wasm32-wasip2` additionally import `wasi:cli/*` and `wasi:random/insecure-seed` from `libstd` (so run under Wasmtime with `wasmtime serve -S common`).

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

## Verification

```bash
cargo test --locked -p nativeview-http-wasip2
cargo test --locked -p nativeview-http-wasip2 --test zero_alloc -- --test-threads=1
cargo clippy --locked -p nativeview-http-wasip2 --target wasm32-wasip2 -- -D warnings
cargo bench --locked -p nativeview-http-wasip2 -- --test
```
