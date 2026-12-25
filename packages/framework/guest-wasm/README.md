<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-guest-wasm`

[![crates.io](https://img.shields.io/crates/v/nativeview-guest-wasm.svg)](https://crates.io/crates/nativeview-guest-wasm)
[![docs.rs](https://docs.rs/nativeview-guest-wasm/badge.svg)](https://docs.rs/nativeview-guest-wasm)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-guest-wasm) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/guest-wasm)

Sandboxed `wasmi` 2.0.x guest runner, per-origin Direct-FFI policy proxy, `NV02` URI
sanitizer, and manifest loader for Native View Companion Shell.

**Rust-only crate:** `nativeview-guest-wasm` is an internal Rust `RuntimeApp` sandbox embedded
inside `nativeview-companion` to run `wasm32` guest bundles; it does not ship Swift, Kotlin,
Dart, C++, or TypeScript client bindings. See
[Platform Hosts Overview](https://nativeview.org/docs/hosts/overview) and
[Language SDKs](https://nativeview.org/docs/sdks).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
