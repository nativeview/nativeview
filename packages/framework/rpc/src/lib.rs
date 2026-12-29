//! Composable, transport-agnostic RPC contracts, schema-evolvable CBOR (`minicbor`) payload
//! codec, zero-allocation cache invalidation tags, and bounded HTML form decoding.
//!
//! `nativeview-rpc` is the Layer-0 contract crate shared by clients (`nativeview-query`,
//! `nativeview-http-hyper`, `nativeview-http-web`, `nativeview-rpc-wire`) and servers
//! (`nativeview-server`, `nativeview-http-wasip2`). It defines typed [`Procedure`] contracts with
//! explicit stable wire names, a pluggable [`RpcCodec`] defaulting to RFC 8949 integer-keyed CBOR
//! ([`CborCodec`]) guarded by a zero-allocation iterative validator ([`validate_cbor`]),
//! [`Tag64`] invalidation keys carried in `Nv-Invalidate` headers, and [`FormDecode`] for
//! progressive zero-JS HTML `<form>` submissions.
//!
//! Most fullstack applications access this crate through the
//! [`nativeview`](https://crates.io/crates/nativeview) umbrella crate with the `rpc` or
//! `fullstack` feature.
//!
//! **Rust-only crate:** `nativeview-rpc` defines compile-time generic Rust RPC traits
//! (`Procedure`, `procedures!`, `minicbor` codecs, `Transport`, `FormDecode`) and does not ship
//! Swift, Kotlin, Dart, C++, or TypeScript client bindings. Multi-language apps call
//! `nativeview-server` RPC endpoints through
//! [`nativeview-query`](https://github.com/nativeview/nativeview/tree/main/packages/framework/query)
//! (`QueryClient`, byte-erased CBOR payloads) or
//! [`nativeview-http`](https://nativeview.org/docs/modules/http) (`HttpClient`).
//!
//! ![Native View Engine Fullstack Architecture](https://nativeview.org/assets/docs/fullstack-flow.svg)
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_rpc::{procedures, DomainStatus, EffectKind, Procedure, Tag64};
//!
//! #[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
//! #[cbor(map)]
//! pub struct PingInput {
//!     #[n(0)]
//!     pub msg: String,
//! }
//!
//! #[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
//! #[cbor(map)]
//! pub struct PingOutput {
//!     #[n(0)]
//!     pub reply: String,
//! }
//!
//! #[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
//! pub enum PingError {
//!     #[n(0)]
//!     Empty,
//! }
//! impl DomainStatus for PingError {}
//!
//! procedures! {
//!     pub query Ping = "demo.v1.Health/Ping" (PingInput) -> PingOutput, PingError;
//! }
//!
//! assert_eq!(Ping::NAME, "demo.v1.Health/Ping");
//! assert!(<Ping as Procedure>::Effect::IS_QUERY);
//! let _tag = Tag64::keyed("ping", 1u64);
//! ```
//!
//! ## Key Types & Architecture
//!
//! - [`Procedure`], [`EffectKind`] ([`Query`] / [`Action`]), [`ProcId`], and [`procedures!`]:
//!   Zero-sized typed RPC contracts with compile-time wire-name validation and `xxh64` dispatch IDs.
//! - [`RpcCodec`], [`CborCodec`], [`CborLimits`], and [`validate_cbor`]: Pluggable binary payload
//!   encoding with iterative, zero-allocation stack validation of untrusted CBOR ingress.
//! - [`Tag64`], [`CacheTag`], and [`TagSink`]: Zero-allocation cache invalidation tags with
//!   explicit `*` wildcard overflow in `Nv-Invalidate` headers.
//! - [`Transport`], [`call`], [`call_with_codec`], and [`classify_http_reply`]: Bytes-only async
//!   transport seam portable across multi-threaded native runtimes and single-threaded `wasm32`.
//! - [`RpcStatus`], [`RpcError`], [`DomainStatus`], and [`TransportError`]: HTTP-native status
//!   classification and Connect-compatible JSON protocol errors.
//! - [`FormDecode`], [`FormPairs`], and [`FieldErrors`]: Bounded `application/x-www-form-urlencoded`
//!   decoding for progressive zero-JS HTML forms.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod cbor;
/// Opt-in RPC DevTools transport wrapper, call recorder, fault simulator, and NativeView plugin.
#[cfg(feature = "devtools")]
pub mod devtools;
pub mod form;
pub mod get_query;
pub mod procedure;
pub mod protocol_json;
pub mod status;
pub mod tag;
pub mod transport;

pub use bytes::Bytes;
pub use nativeview_codec::raster;
pub use cbor::{validate_cbor, CborCodec, CborLimits, CodecFormat, RpcCodec, CONTENT_TYPE_CBOR};
#[cfg(feature = "devtools")]
pub use devtools::{
    rpc_devtools_plugin, DevToolsRpcTransport, RpcDevToolsRecorder, RpcFaultConfig, RpcTraceEntry,
};
pub use form::{
    decode_form_urlencoded_limited, FieldError, FieldErrors, FormDecode, FormPairs,
    CONTENT_TYPE_FORM_URLENCODED, DEFAULT_MAX_FORM_FIELDS,
};
pub use get_query::{
    decode_get_query_param, encode_get_query_param, encode_get_query_param_into,
    encoded_base64url_len, format_etag_xxh64, format_rpc_get_url, format_rpc_get_url_into,
    if_none_match_matches, GetQueryError, QueryCachePolicy, DEFAULT_MAX_GET_QUERY_BYTES,
    GET_QUERY_PARAM_NAME,
};
pub use procedure::{
    assert_valid_procedure_name, is_valid_procedure_name, Action, Effect, EffectKind, ProcId,
    Procedure, Query, PROC_ID_SEED,
};
pub use status::{
    decode_protocol_error_json, encode_protocol_error_json, validate_bearer_token, CodecError,
    DomainStatus, RpcError, RpcStatus, TransportError, TransportErrorKind, CONTENT_TYPE_ERROR_JSON,
    ERROR_KIND_DOMAIN, ERROR_KIND_FORM_VALIDATION, ERROR_KIND_PROTOCOL, HEADER_ERROR_KIND,
    STATUS_TABLE,
};
pub use tag::{
    format_invalidate_header, format_invalidate_header_into, format_invalidate_sink,
    parse_invalidate_header, CacheTag, InvalidateParse, Tag64, TagSink, HEADER_INVALIDATE,
    INVALIDATE_ALL_WILDCARD, MAX_INVALIDATE_HEADER_SEGMENTS, MAX_INVALIDATE_HEADER_TAGS, TAG_SEED,
};
pub use transport::{
    call, call_with_codec, classify_http_reply, decode_reply, encode_args, format_rpc_path,
    format_rpc_path_into, BoxFuture, CallReply, MaybeSend, MaybeSync, RawCall, RawReply,
    ReplyKind, Transport, DEFAULT_RPC_PREFIX,
};
