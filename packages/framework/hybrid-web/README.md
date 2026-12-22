<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-hybrid-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-hybrid-web.svg)](https://crates.io/crates/nativeview-hybrid-web)
[![docs.rs](https://docs.rs/nativeview-hybrid-web/badge.svg)](https://docs.rs/nativeview-hybrid-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-hybrid-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/hybrid-web)

`wasm32` runtime shared by every generated `export_<module>_web_host!` binding (ADR-018): an
`impl = "host"` hybrid module whose browser implementation is a JS object (`Hybrid<Cap>Host`,
`packages/modules/<cap>/web/js/host.js`) reached through `wasm-bindgen` structural
externs.

**Rust-only crate:** `nativeview-hybrid-web` is internal `wasm32` FFI glue called by generated
macro expansions and does not expose a standalone app SDK in Swift, Kotlin, Dart, C++, or
TypeScript. App developers use the generated per-module clients documented in
[Language SDKs](https://nativeview.org/docs/sdks) and
[Bi-Directional Codegen](https://nativeview.org/docs/reference/codegen).

- **Errors**: a JS host signals failure by throwing an object whose numeric `code` is a
  negative `NvModStatus` ([`status_of`](https://docs.rs/nativeview-hybrid-web/latest/nativeview_hybrid_web/?search=status_of)); anything else maps to `InternalError`.
- **Async**: one token table and one completion closure for every module ([`settle`](https://docs.rs/nativeview-hybrid-web/latest/nativeview_hybrid_web/?search=settle),
  [`cancel`](https://docs.rs/nativeview-hybrid-web/latest/nativeview_hybrid_web/?search=cancel)): a method's result (a value or a thenable) settles through a single JS
  `Promise.resolve(..).then(..)`; the Rust callback runs outside any table borrow.
- **Events**: one JS host per module emits into its [`EventSinks`](https://docs.rs/nativeview-hybrid-web/latest/nativeview_hybrid_web/?search=EventSinks), which fans each event out
  to every live [`EventSubscription`](https://docs.rs/nativeview-hybrid-web/latest/nativeview_hybrid_web/?search=EventSubscription) (one per mounted surface / app host).
- **Marshaling**: scalars, strings and bytes cross as `wasm-bindgen` natives; structs, `Vec`s
  and optional scalars as plain JS values built and read by generated code over [`marshal`](https://docs.rs/nativeview-hybrid-web/latest/nativeview_hybrid_web/?search=marshal).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
