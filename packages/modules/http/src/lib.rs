//! Standalone Direct-FFI outbound HTTP capability module (`interface_id = 0x0023`, `impl = "rust"`).
//!
//! `nativeview-http` provides a unified SSRF-hardened HTTP/1.1 + `rustls` client shared across
//! `DirectHttpEngine`, `nativeview-image` (`StdHttpTransport`), and `nativeview-rpc` (via the
//! optional `rpc` feature).
//!
//! ## Security & Resource Controls
//!
//! - **SSRF defense ([`SsrfPolicy::BlockNonGlobal`])**: Denies loopback, RFC 1918 private networks,
//!   RFC 6598 CGNAT (`100.64.0.0/10`), link-local / cloud metadata (`169.254.0.0/16`, `fe80::/10`),
//!   ULA (`fc00::/7`), 6to4 (`2002::/16`), IETF protocol assignments (`2001::/23`), deprecated
//!   IPv4-compatible (`::/96`), SIIT IPv4-translated (`::ffff:0:0:0/96`), unspecified/documentation/
//!   multicast/broadcast blocks, and IPv4-mapped (`::ffff:0:0/96`) / NAT64 (`64:ff9b::/96`) wrappers
//!   of any denied IPv4 address.
//! - **DNS-rebinding defense**: Resolves DNS once per hop, validates every resolved `SocketAddr`,
//!   connects directly to the validated IP, and passes the original hostname strictly for TLS SNI
//!   and the `Host` header.
//! - **Per-hop redirect validation**: Re-validates scheme, URL length, DNS, and `SsrfPolicy` on
//!   every 3xx hop (capped at [`MAX_REDIRECTS`]), and strips `Authorization`, `Proxy-Authorization`,
//!   and `Cookie` headers on cross-origin redirects.
//! - **Streaming byte & decompression cap**: Enforces `max_response_bytes` (hard cap
//!   [`MAX_RESPONSE_BYTES`] = 16 MiB) both on raw wire bytes and while streaming `br`, `gzip`, and
//!   `deflate` decompression.
//!
//! ## Quickstart
//!
//! ```rust
//! use nativeview_http::{HttpHeader, HttpMethod, HttpRequest, SsrfPolicy, is_ip_allowed};
//! use std::net::{IpAddr, Ipv4Addr};
//!
//! let req = HttpRequest::get("https://example.com/data.json");
//! assert_eq!(req.method, HttpMethod::Get);
//! assert!(!is_ip_allowed(IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)), SsrfPolicy::BlockNonGlobal));
//! assert!(is_ip_allowed(IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)), SsrfPolicy::BlockNonGlobal));
//! let _hdr = HttpHeader { name: "Accept".into(), value: "application/json".into() };
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Default | Description |
//! | :--- | :---: | :--- |
//! | `https` | No | Enables TLS for `https://` requests on native targets using OS trust roots. |
//! | `rpc` | No | Enables [`HttpRpcTransport`] implementing `nativeview_rpc::Transport` over any [`HttpAsyncBackend`]. |
//! | `devtools` | No | Enables [`HttpDevToolsRecorder`], [`DevToolsHttpClient`], and [`http_devtools_plugin`] (`"nv.http"`). |

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

/// Direct-FFI specification (`HttpSpec`, `HttpMethod`, `HttpHeader`, `HttpRequest`, `HttpResponse`).
#[macro_use]
pub mod spec;

/// Unified SSRF-hardened synchronous HTTP/1.1 + `rustls` client (non-`wasm32`).
#[cfg(not(target_arch = "wasm32"))]
pub mod client;
/// Opt-in Network DevTools recorder, fault simulator, and runtime NativeView `view!` plugin.
#[cfg(feature = "devtools")]
pub mod devtools;
/// Off-UI Direct-FFI worker-pool engine, [`HttpAsyncBackend`], and wire dispatcher.
pub mod direct;
/// Runtime-router Direct-FFI wire bridge registration (non-`wasm32`).
#[cfg(not(target_arch = "wasm32"))]
pub mod runtime_service;
#[cfg(all(feature = "cdylib", nv_runtime_module))]
mod cdylib_exports;
/// Typed [`HttpError`] and Direct-FFI [`NvModStatus`](nativeview_abi::NvModStatus) mapping.
pub mod error;
/// Single-source [`HTTP_POLICY`](policy::HTTP_POLICY) limits shared across native and Web leaves.
pub mod policy;
/// Optional [`nativeview_rpc::Transport`] adapter over [`HttpAsyncBackend`].
#[cfg(feature = "rpc")]
pub mod rpc_transport;
/// SSRF IPv4/IPv6 CIDR deny-lists and scheme policies.
pub mod ssrf;
/// Strict HTTP/HTTPS URL parsing, redirect resolution, origin checks, and header validation.
pub mod url;
#[cfg(not(target_arch = "wasm32"))]
mod connect;
#[cfg(not(target_arch = "wasm32"))]
mod framing;
#[cfg(all(feature = "https", target_os = "ios"))]
mod ios_trust;
#[cfg(not(target_arch = "wasm32"))]
mod stream;

#[cfg(not(target_arch = "wasm32"))]
pub use client::{HttpClient, HttpClientConfig};
#[cfg(all(feature = "https", not(target_arch = "wasm32")))]
pub use client::tls_config_with_roots;
#[cfg(feature = "devtools")]
pub use devtools::{
    DevToolsHttpClient, HttpDevToolsRecorder, HttpFaultConfig, HttpTraceEntry, HttpTraceInput,
    http_devtools_plugin,
};
pub use direct::{DirectHttpEngine, HttpAsyncBackend, HttpDoneFn};
pub use spec::wire::dispatch_http_wire_async;
#[cfg(not(target_arch = "wasm32"))]
pub use runtime_service::{
    http_runtime_service_with_config, http_runtime_service_with_engine, http_service_config,
    register_http_direct_service, unregister_http_direct_service, wire_to_direct_http_service,
    HttpRuntimeServiceHandle, HttpRuntimeServiceOps,
};
pub use error::{HttpError, http_error_to_status};
pub use policy::{
    DEFAULT_CONNECT_TIMEOUT_MS, DEFAULT_MAX_INFLIGHT, DEFAULT_TIMEOUT_MS, DEFAULT_WORKER_THREADS,
    HTTP_POLICY, MAX_HEADER_LINE_BYTES, MAX_REDIRECTS, MAX_RESPONSE_BYTES, MAX_RESPONSE_HEADERS,
    MAX_URL_BYTES,
};
#[cfg(feature = "rpc")]
pub use rpc_transport::{HttpRpcConfig, HttpRpcTransport};
pub use spec::{
    HttpHeader, HttpHybrid, HttpMethod, HttpRequest, HttpResponse, NV_MOD_HTTP_METHOD_SEND,
    NV_MOD_HTTP_SCHEMA_HASH, NV_MOD_HTTP_SERVICE_ID,
};
pub use ssrf::{
    SchemePolicy, SsrfPolicy, extract_embedded_ipv4, is_ip_allowed, is_loopback_host,
    is_loopback_ip, is_non_global_ipv4, is_non_global_ipv6, validate_ip, validate_resolved_addrs,
    validate_scheme, validate_scheme_for_host,
};
pub use url::{
    ParsedUrl, is_sensitive_redirect_header, parse_url, resolve_redirect, validate_header_name,
    validate_header_value,
};

impl HttpMethod {
    /// Returns the canonical uppercase HTTP method token (e.g. `"GET"`, `"POST"`).
    #[must_use]
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
            Self::Head => "HEAD",
        }
    }
}

impl HttpRequest {
    /// Constructs a `GET` request with default timeout, default byte ceiling, and redirects enabled.
    #[must_use]
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            method: HttpMethod::Get,
            url: url.into(),
            headers: Vec::new(),
            body: Vec::new(),
            timeout_ms: 0,
            max_response_bytes: 0,
            follow_redirects: true,
        }
    }

    /// Constructs a `POST` request with the given body, default timeout, default byte ceiling, and redirects disabled.
    #[must_use]
    pub fn post(url: impl Into<String>, body: Vec<u8>) -> Self {
        Self {
            method: HttpMethod::Post,
            url: url.into(),
            headers: Vec::new(),
            body,
            timeout_ms: 0,
            max_response_bytes: 0,
            follow_redirects: false,
        }
    }
}

impl HttpResponse {
    /// Returns the first header value matching `name` ASCII case-insensitively.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(name))
            .map(|h| h.value.as_str())
    }

    /// Iterates over all header values matching `name` ASCII case-insensitively.
    pub fn header_values<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.headers
            .iter()
            .filter(move |h| h.name.eq_ignore_ascii_case(name))
            .map(|h| h.value.as_str())
    }
}
