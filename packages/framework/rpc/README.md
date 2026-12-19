<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-rpc`

[![crates.io](https://img.shields.io/crates/v/nativeview-rpc.svg)](https://crates.io/crates/nativeview-rpc)
[![docs.rs](https://docs.rs/nativeview-rpc/badge.svg)](https://docs.rs/nativeview-rpc)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-rpc) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/rpc)

Composable, transport-agnostic RPC contracts, schema-evolvable CBOR (`minicbor`) payload
codec, zero-allocation cache invalidation tags, and bounded HTML form decoding.

`nativeview-rpc` is the Layer-0 contract crate shared by clients (`nativeview-query`,
`nativeview-http-hyper`, `nativeview-http-web`, `nativeview-rpc-wire`) and servers
(`nativeview-server`, `nativeview-http-wasip2`). It defines typed [`Procedure`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=Procedure) contracts with
explicit stable wire names, a pluggable [`RpcCodec`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=RpcCodec) defaulting to RFC 8949 integer-keyed CBOR
([`CborCodec`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=CborCodec)) guarded by a zero-allocation iterative validator ([`validate_cbor`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=validate_cbor)),
[`Tag64`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=Tag64) invalidation keys carried in `Nv-Invalidate` headers, and [`FormDecode`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=FormDecode) for
progressive zero-JS HTML `<form>` submissions.

Most fullstack applications access this crate through the
[`nativeview`](https://crates.io/crates/nativeview) umbrella crate with the `rpc` or
`fullstack` feature.

**Rust-only crate:** `nativeview-rpc` defines compile-time generic Rust RPC traits
(`Procedure`, `procedures!`, `minicbor` codecs, `Transport`, `FormDecode`) and does not ship
Swift, Kotlin, Dart, C++, or TypeScript client bindings. Multi-language apps call
`nativeview-server` RPC endpoints through
[`nativeview-query`](https://github.com/nativeview/nativeview/tree/main/packages/framework/query)
(`QueryClient`, byte-erased CBOR payloads) or
[`nativeview-http`](https://nativeview.org/docs/modules/http) (`HttpClient`).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/fullstack-flow-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
  <img alt="Native View Engine Fullstack Architecture" src="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
</picture>

## Quick Start

```rust
use nativeview_rpc::{procedures, DomainStatus, EffectKind, Procedure, Tag64};

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
pub struct PingInput {
    #[n(0)]
    pub msg: String,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
pub struct PingOutput {
    #[n(0)]
    pub reply: String,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
pub enum PingError {
    #[n(0)]
    Empty,
}
impl DomainStatus for PingError {}

procedures! {
    pub query Ping = "demo.v1.Health/Ping" (PingInput) -> PingOutput, PingError;
}

assert_eq!(Ping::NAME, "demo.v1.Health/Ping");
assert!(<Ping as Procedure>::Effect::IS_QUERY);
let _tag = Tag64::keyed("ping", 1u64);
```

## Key Types & Architecture

- [`Procedure`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=Procedure), [`EffectKind`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=EffectKind) ([`Query`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=Query) / [`Action`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=Action)), [`ProcId`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=ProcId), and [`procedures!`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=procedures):
  Zero-sized typed RPC contracts with compile-time wire-name validation and `xxh64` dispatch IDs.
- [`RpcCodec`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=RpcCodec), [`CborCodec`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=CborCodec), [`CborLimits`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=CborLimits), and [`validate_cbor`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=validate_cbor): Pluggable binary payload
  encoding with iterative, zero-allocation stack validation of untrusted CBOR ingress.
- [`Tag64`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=Tag64), [`CacheTag`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=CacheTag), and [`TagSink`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=TagSink): Zero-allocation cache invalidation tags with
  explicit `*` wildcard overflow in `Nv-Invalidate` headers.
- [`Transport`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=Transport), [`call`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=call), [`call_with_codec`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=call_with_codec), and [`classify_http_reply`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=classify_http_reply): Bytes-only async
  transport seam portable across multi-threaded native runtimes and single-threaded `wasm32`.
- [`RpcStatus`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=RpcStatus), [`RpcError`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=RpcError), [`DomainStatus`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=DomainStatus), and [`TransportError`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=TransportError): HTTP-native status
  classification and Connect-compatible JSON protocol errors without `serde_json`.
- [`FormDecode`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=FormDecode), [`FormPairs`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=FormPairs), and [`FieldErrors`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=FieldErrors): Bounded `application/x-www-form-urlencoded`
  decoding for progressive zero-JS HTML forms.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
