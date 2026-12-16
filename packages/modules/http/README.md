# `nativeview-http`

Standalone Direct-FFI outbound HTTP capability module for **[Native View Engine](https://nativeview.org)**.

`nativeview-http` provides a unified SSRF-hardened HTTP/1.1 + `rustls` client (`HttpClient`), an off-UI bounded worker-pool Direct-FFI engine (`DirectHttpEngine`), a browser `fetch()` leaf (`packages/modules/http/web`), and an optional `nativeview-rpc` `Transport` adapter (`HttpRpcTransport`).

## Quickstart

```rust
use nativeview_http::{HttpClient, HttpRequest, SsrfPolicy};

fn fetch_example() -> Result<(), nativeview_http::HttpError> {
    let client = HttpClient::with_ssrf_policy(SsrfPolicy::BlockNonGlobal);
    let resp = client.send(&HttpRequest::get("https://example.com/"))?;
    println!("{} ({} bytes)", resp.status, resp.body.len());
    Ok(())
}
```

## Features

- `https` enables TLS for `https://` requests on native targets. Android uses the installed system CA files, and iOS evaluates server trust through Security.framework.
- `rpc`: Enables `HttpRpcTransport`, adapting any `HttpAsyncBackend` (including `DirectHttpEngine` and `WireHttpClient<T>`) to `nativeview_rpc::Transport`.

## Security Controls

- **SSRF IP filtering (`SsrfPolicy::BlockNonGlobal`)**: Blocks loopback, RFC 1918 private ranges, RFC 6598 CGNAT (`100.64.0.0/10`), link-local / cloud metadata (`169.254.0.0/16`, `fe80::/10`), ULA (`fc00::/7`), multicast, broadcast, reserved ranges, and IPv4-mapped / IPv4-translated / NAT64 IPv6 addresses wrapping denied IPv4 ranges.
- **DNS-rebinding defense**: Resolves DNS once per hop, validates every resolved IP before dialing, and connects directly to the validated `SocketAddr` while passing the original hostname for TLS SNI and the `Host` header.
- **Per-hop redirect checks**: Re-validates scheme, DNS, and SSRF policy on every 3xx hop (max 5 redirects) and strips `Authorization`, `Proxy-Authorization`, and `Cookie` headers on cross-origin redirects.
- **Streaming byte & decompression caps**: Enforces `max_response_bytes` (hard cap 16 MiB) on raw wire payloads and while streaming `br`, `gzip`, and `deflate` decompression.

## Platforms

- **iOS, macOS, Android, Windows, Linux**: `HttpClient` / `DirectHttpEngine` (HTTP/1.1 + `rustls`) plus generated Direct-FFI bindings under `apple/`, `android/`, `cxx/`, and `dart/`.
- **Web (WASM / Browser)**: `packages/modules/http/web` (`fetch()` with `AbortController` timeouts, cancellation, and streaming `ReadableStream` byte caps).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
