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

## Authentication and shared cookies

Use `HttpClient::with_auth_handler` to answer a Basic challenge on the request worker. Check the challenge kind, host, port and realm before returning `AuthResponse::Basic`. Return `Decline` to read the refusal or `Cancel` to end the request. Each hop allows up to five replies per side. One-shot uploads are never repeated. Use HTTPS for origin credentials.

Sessions created through the Rust Direct service emit `auth_challenge` and accept `respond_auth_challenge`. Session zero stays noninteractive by default. With the `https` feature, the Rust client can also check a host's leaf SPKI digest after normal certificate validation and use an unencrypted PKCS#8 client identity with a PEM certificate chain.

A host can pass the WebView's shared `Arc<CookieJar>` to `DirectHttpEngine::with_webview_cookie_jar`. Only sessions explicitly requesting `SharedWithWebView` participate. Without a host jar, the Rust engine refuses that mode. Ephemeral and persistent sessions keep their own jars.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
