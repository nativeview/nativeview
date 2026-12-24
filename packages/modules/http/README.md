<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-http`

[![crates.io](https://img.shields.io/crates/v/nativeview-http.svg)](https://crates.io/crates/nativeview-http)
[![docs.rs](https://docs.rs/nativeview-http/badge.svg)](https://docs.rs/nativeview-http)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/http) · [API Reference](https://docs.rs/nativeview-http) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/http)

Standalone Direct-FFI outbound HTTP capability module (`interface_id = 0x0023`, `impl = "rust"`).

`nativeview-http` v2 provides a pooled, SSRF-hardened HTTP/1.1 + `rustls` client with
isolated sessions, credit-gated streaming, zero-RAM file and multipart uploads, resumable
disk downloads/uploads, pure-Rust `SseStream` (`EventSource`) and `NdjsonStream` adapters,
RFC 9111 HTTP caching, RFC 6265 cookie jar management, W3C trace propagation, and per-phase
[`HttpTransactionMetrics`](https://docs.rs/nativeview-http/latest/nativeview_http/?search=HttpTransactionMetrics) wired into `http::devtools`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
