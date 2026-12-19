<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-server`

[![crates.io](https://img.shields.io/crates/v/nativeview-server.svg)](https://crates.io/crates/nativeview-server)
[![docs.rs](https://docs.rs/nativeview-server/badge.svg)](https://docs.rs/nativeview-server)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-server) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/server)

Runtime-agnostic, sans-I/O HTTP RPC server core, sorted-slice procedure registry,
composable CSRF & CORS security layers, and Cookie/Bearer auth resolution.

`nativeview-server` implements request dispatch for [`nativeview_rpc`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/) procedures and
progressive zero-JS HTML `<form>` routes over standard `http::Request<Bytes>` /
`http::Response<Bytes>` values with zero `tokio`, `hyper`, `axum`, or `serde_json` runtime
dependencies. The same [`Server`](https://docs.rs/nativeview-server/latest/nativeview_server/?search=Server) compiles and runs identically behind `nativeview-http-hyper`,
Axum routers, `nativeview-http-wasip2` edge workers, `nativeview-rpc-wire`, and in-process SSR
loaders via [`DirectTransport`](https://docs.rs/nativeview-server/latest/nativeview_server/?search=DirectTransport).

Most fullstack applications access this crate through the
[`nativeview`](https://crates.io/crates/nativeview) umbrella crate with the `rpc` or `ssr`
feature.

**Rust-only crate:** `nativeview-server` is a Rust server-side HTTP RPC core for backend
binaries and edge workers and does not ship Swift, Kotlin, Dart, C++, or TypeScript client
bindings. Multi-language client apps call `nativeview-server` endpoints through
[`nativeview-query`](https://github.com/nativeview/nativeview/tree/main/packages/framework/query)
(`QueryClient`) or [`nativeview-http`](https://nativeview.org/docs/modules/http) (`HttpClient`).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/fullstack-flow-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
  <img alt="Native View Engine Fullstack Architecture" src="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
</picture>

## Quick Start

```rust
use nativeview_rpc::procedures;
use nativeview_server::{AnonymousAuth, CsrfPolicy, Cx, RpcRegistry, Server, ServerConfig};

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct AddReq { #[n(0)] a: i32, #[n(1)] b: i32 }

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct AddRes { #[n(0)] sum: i32 }

procedures! {
    query Add = "math.v1.Calc/Add" (AddReq) -> AddRes, ();
}

let mut reg = RpcRegistry::<(), ()>::builder();
reg.register::<Add, _, _>(|_cx: Cx<(), ()>, req: AddReq| async move {
    Ok(AddRes { sum: req.a + req.b })
});
let server = Server::new(
    (),
    reg.build(),
    AnonymousAuth,
    CsrfPolicy::allow_origins(["https://app.example.com"]),
    ServerConfig::default(),
);
assert_eq!(server.registry().len(), 1);
```

## Key Types & Architecture

- [`RpcRegistry`](https://docs.rs/nativeview-server/latest/nativeview_server/?search=RpcRegistry) & [`RpcRegistryBuilder`](https://docs.rs/nativeview-server/latest/nativeview_server/?search=RpcRegistryBuilder): Registers [`nativeview_rpc::Procedure`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=Procedure) handlers
  with by-value [`Cx`](https://docs.rs/nativeview-server/latest/nativeview_server/?search=Cx) contexts, sorts entries by `ProcId` for zero-allocation binary-search
  lookup, and panics on startup hash or wire-name collisions.
- [`Server`](https://docs.rs/nativeview-server/latest/nativeview_server/?search=Server), [`PreparedRequest`](https://docs.rs/nativeview-server/latest/nativeview_server/?search=PreparedRequest), & [`ServerConfig`](https://docs.rs/nativeview-server/latest/nativeview_server/?search=ServerConfig): Splits pre-body route/CSRF/CORS/auth
  validation ([`Server::preflight_request`](https://docs.rs/nativeview-server/latest/nativeview_server/?search=Server%3A%3Apreflight_request)) from bounded body execution
  ([`Server::execute_prepared`](https://docs.rs/nativeview-server/latest/nativeview_server/?search=Server%3A%3Aexecute_prepared)) and supports progressive [`FormRoute`](https://docs.rs/nativeview-server/latest/nativeview_server/?search=FormRoute) handlers.
- [`CsrfPolicy`](https://docs.rs/nativeview-server/latest/nativeview_server/?search=CsrfPolicy) & [`CorsPolicy`](https://docs.rs/nativeview-server/latest/nativeview_server/?search=CorsPolicy): Fail-closed origin, `Sec-Fetch-Site`, exact `Content-Type`,
  and explicit opt-in CORS policies plus hardened session cookie and redirect helpers.
- [`AuthResolver`](https://docs.rs/nativeview-server/latest/nativeview_server/?search=AuthResolver) & [`AnonymousAuth`](https://docs.rs/nativeview-server/latest/nativeview_server/?search=AnonymousAuth): Unified principal extraction separating
  `Authorization: Bearer` tokens from `HttpOnly; SameSite=Lax` cookies.
- [`DirectTransport`](https://docs.rs/nativeview-server/latest/nativeview_server/?search=DirectTransport): In-process [`nativeview_rpc::Transport`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=Transport) for trusted SSR loaders and
  strict HTTP integration tests.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
