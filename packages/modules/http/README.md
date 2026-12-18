<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-http`

[![crates.io](https://img.shields.io/crates/v/nativeview-http.svg)](https://crates.io/crates/nativeview-http)
[![docs.rs](https://docs.rs/nativeview-http/badge.svg)](https://docs.rs/nativeview-http)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/http) · [API Reference](https://docs.rs/nativeview-http) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/http)

Standalone Direct-FFI outbound HTTP capability module (`interface_id = 0x0023`, `impl = "rust"`).

`nativeview-http` provides a unified SSRF-hardened HTTP/1.1 + `rustls` client shared across
`DirectHttpEngine`, `nativeview-image` (`StdHttpTransport`), and `nativeview-rpc` (via the
optional `rpc` feature).

## Security & Resource Controls

- **SSRF defense ([`SsrfPolicy::BlockNonGlobal`](https://docs.rs/nativeview-http/latest/nativeview_http/?search=SsrfPolicy%3A%3ABlockNonGlobal))**: Denies loopback, RFC 1918 private networks,
  RFC 6598 CGNAT (`100.64.0.0/10`), link-local / cloud metadata (`169.254.0.0/16`, `fe80::/10`),
  ULA (`fc00::/7`), 6to4 (`2002::/16`), IETF protocol assignments (`2001::/23`), deprecated
  IPv4-compatible (`::/96`), SIIT IPv4-translated (`::ffff:0:0:0/96`), unspecified/documentation/
  multicast/broadcast blocks, and IPv4-mapped (`::ffff:0:0/96`) / NAT64 (`64:ff9b::/96`) wrappers
  of any denied IPv4 address.
- **DNS-rebinding defense**: Resolves DNS once per hop, validates every resolved `SocketAddr`,
  connects directly to the validated IP, and passes the original hostname strictly for TLS SNI
  and the `Host` header.
- **Per-hop redirect validation**: Re-validates scheme, URL length, DNS, and `SsrfPolicy` on
  every 3xx hop (capped at [`MAX_REDIRECTS`](https://docs.rs/nativeview-http/latest/nativeview_http/?search=MAX_REDIRECTS)), and strips `Authorization`, `Proxy-Authorization`,
  and `Cookie` headers on cross-origin redirects.
- **Streaming byte & decompression cap**: Enforces `max_response_bytes` (hard cap
  [`MAX_RESPONSE_BYTES`](https://docs.rs/nativeview-http/latest/nativeview_http/?search=MAX_RESPONSE_BYTES) = 16 MiB) both on raw wire bytes and while streaming `br`, `gzip`, and
  `deflate` decompression.

## Quickstart

```rust
use nativeview_http::{HttpHeader, HttpMethod, HttpRequest, SsrfPolicy, is_ip_allowed};
use std::net::{IpAddr, Ipv4Addr};

let req = HttpRequest::get("https://example.com/data.json");
assert_eq!(req.method, HttpMethod::Get);
assert!(!is_ip_allowed(IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)), SsrfPolicy::BlockNonGlobal));
assert!(is_ip_allowed(IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)), SsrfPolicy::BlockNonGlobal));
let _hdr = HttpHeader { name: "Accept".into(), value: "application/json".into() };
```

## Feature Flags

| Feature | Default | Description |
| :--- | :---: | :--- |
| `https` | No | Enables TLS for `https://` requests on native targets using OS trust roots. |
| `rpc` | No | Enables [`HttpRpcTransport`](https://docs.rs/nativeview-http/latest/nativeview_http/?search=HttpRpcTransport) implementing `nativeview_rpc::Transport` over any [`HttpAsyncBackend`](https://docs.rs/nativeview-http/latest/nativeview_http/?search=HttpAsyncBackend). |
| `devtools` | No | Enables [`HttpDevToolsRecorder`](https://docs.rs/nativeview-http/latest/nativeview_http/?search=HttpDevToolsRecorder), [`DevToolsHttpClient`](https://docs.rs/nativeview-http/latest/nativeview_http/?search=DevToolsHttpClient), and [`http_devtools_plugin`](https://docs.rs/nativeview-http/latest/nativeview_http/?search=http_devtools_plugin) (`"nv.http"`). |

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
