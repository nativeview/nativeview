//! Runtime-agnostic, sans-I/O HTTP RPC server core, sorted-slice procedure registry,
//! composable CSRF & CORS security layers, and Cookie/Bearer auth resolution.
//!
//! `nativeview-server` implements request dispatch for [`nativeview_rpc`] procedures and
//! progressive zero-JS HTML `<form>` routes over standard `http::Request<Bytes>` /
//! `http::Response<Bytes>` values with zero `tokio`, `hyper`, or `axum` runtime
//! dependencies. The same [`Server`] compiles and runs identically behind `nativeview-http-hyper`,
//! Axum routers, `nativeview-http-wasip2` edge workers, `nativeview-rpc-wire`, and in-process SSR
//! loaders via [`DirectTransport`].
//!
//! Most fullstack applications access this crate through the
//! [`nativeview`](https://crates.io/crates/nativeview) umbrella crate with the `rpc` or `ssr`
//! feature.
//!
//! **Rust-only crate:** `nativeview-server` is a Rust server-side HTTP RPC core for backend
//! binaries and edge workers and does not ship Swift, Kotlin, Dart, C++, or TypeScript client
//! bindings. Multi-language client apps call `nativeview-server` endpoints through
//! [`nativeview-query`](https://github.com/nativeview/nativeview/tree/main/packages/framework/query)
//! (`QueryClient`) or [`nativeview-http`](https://nativeview.org/docs/modules/http) (`HttpClient`).
//!
//! ![Native View Engine Fullstack Architecture](https://nativeview.org/assets/docs/fullstack-flow.svg)
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_rpc::procedures;
//! use nativeview_server::{AnonymousAuth, CsrfPolicy, Cx, RpcRegistry, Server, ServerConfig};
//!
//! #[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
//! #[cbor(map)]
//! struct AddReq { #[n(0)] a: i32, #[n(1)] b: i32 }
//!
//! #[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
//! #[cbor(map)]
//! struct AddRes { #[n(0)] sum: i32 }
//!
//! procedures! {
//!     query Add = "math.v1.Calc/Add" (AddReq) -> AddRes, ();
//! }
//!
//! let mut reg = RpcRegistry::<(), ()>::builder();
//! reg.register::<Add, _, _>(|_cx: Cx<(), ()>, req: AddReq| async move {
//!     Ok(AddRes { sum: req.a + req.b })
//! });
//! let server = Server::new(
//!     (),
//!     reg.build(),
//!     AnonymousAuth,
//!     CsrfPolicy::allow_origins(["https://app.example.com"]),
//!     ServerConfig::default(),
//! );
//! assert_eq!(server.registry().len(), 1);
//! ```
//!
//! ## Key Types & Architecture
//!
//! - [`RpcRegistry`] & [`RpcRegistryBuilder`]: Registers [`nativeview_rpc::Procedure`] handlers
//!   with by-value [`Cx`] contexts, sorts entries by `ProcId` for zero-allocation binary-search
//!   lookup, and panics on startup hash or wire-name collisions.
//! - [`Server`], [`PreparedRequest`], & [`ServerConfig`]: Splits pre-body route/CSRF/CORS/auth
//!   validation ([`Server::preflight_request`]) from bounded body execution
//!   ([`Server::execute_prepared`]) and supports progressive [`FormRoute`] handlers.
//! - [`CsrfPolicy`] & [`CorsPolicy`]: Fail-closed origin, `Sec-Fetch-Site`, exact `Content-Type`,
//!   and explicit opt-in CORS policies plus hardened session cookie and redirect helpers.
//! - [`AuthResolver`] & [`AnonymousAuth`]: Unified principal extraction separating
//!   `Authorization: Bearer` tokens from `HttpOnly; SameSite=Lax` cookies.
//! - [`DirectTransport`]: In-process [`nativeview_rpc::Transport`] for trusted SSR loaders and
//!   strict HTTP integration tests.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod auth;
mod cache;
pub mod config;
mod controls;
pub use controls::{ResponseControl, ResponseEdits};
pub mod cors;
pub mod csrf;
pub mod direct;
mod routes;
pub use routes::{
    DispatchOptions, FormPart, HttpRouter, RequestEvent, RequestMetrics, ResponseBody, SseEvent,
    attachment, byte_range_response, multipart,
};
mod form_dispatch;
pub mod image_negotiation;
pub mod manifest;
mod media;
mod origin;
pub use origin::OriginPredicate;
pub mod persist;
mod prepared;
pub mod registry;
pub mod response;
pub mod server;

pub use auth::{
    extract_bearer_token_strict, extract_cookie_value, extract_credential, make_bearer_header,
    AnonymousAuth, AuthCredential, AuthError, AuthResolver,
};
pub use config::{ErrorSanitizer, FormRoute, InvalidationHook, ServerConfig};
pub use cors::CorsPolicy;
pub use csrf::{
    build_session_cookie, validate_same_origin_redirect, CsrfPolicy, CsrfVerdict, PolicyRejection,
};
pub use direct::DirectTransport;
pub use image_negotiation::{
    build_negotiated_image_response, negotiate_image_accept, negotiate_image_accept_str,
    select_manifest_variant, serve_manifest_image, validate_relative_image_path, DecodedFrame,
    DefaultImageCodec, ImageManifestIndex, ImageSourceError, ImageTransformCodec,
    ImageTransformConfig, ImageTransformService, ImageVariantEntry, ImageWidthPolicy,
    NegotiatedImageFormat, ResponsiveImageEntry,
};
pub use manifest::{
    manifest_response, manifest_response_for_request, serve_dynamic_manifest, validate_host_str,
    validated_request_host, WebManifest, WebManifestIcon, DEFAULT_MANIFEST_CACHE_CONTROL,
    WEB_MANIFEST_CONTENT_TYPE,
};
pub use nativeview_rpc::QueryCachePolicy;
pub use persist::{
    append_vary_persist, has_persisted_region, persist_reuse_placeholder_html,
    persisted_region_keys, DATA_NV_ACTIVE_HREF_ATTR, DATA_NV_PERSIST_ATTR,
    DATA_NV_PERSIST_REUSE_ATTR, MAX_PERSISTED_REGION_KEYS, MAX_PERSISTED_REGION_KEY_LEN,
    X_NV_PERSIST_HEADER, X_NV_PERSIST_VARY,
};
pub use registry::{Cx, ProcMeta, RpcRegistry, RpcRegistryBuilder};
pub use response::{
    form_outcome_to_response, parse_rpc_http_reply, protocol_error_response, FormOutcome,
    PreflightError,
};
pub use server::{PreparedCors, PreparedRequest, Server};
