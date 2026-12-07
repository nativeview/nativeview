<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-hybrid-macros`

[![crates.io](https://img.shields.io/crates/v/nativeview-hybrid-macros.svg)](https://crates.io/crates/nativeview-hybrid-macros)
[![docs.rs](https://docs.rs/nativeview-hybrid-macros/badge.svg)](https://docs.rs/nativeview-hybrid-macros)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-hybrid-macros) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/hybrid-macros)

Procedural attribute macro [`#[nativeview_hybrid_spec]`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/) for
declaring Native View Engine Direct-FFI / Hybrid FFI capability modules and views inline in
Rust.

Write one declarative `mod` describing your enums (`#[nv_hybrid_enum]`), structs
(`#[nv_hybrid_struct]`), host/Rust capability modules (`#[nv_hybrid_module]`), and native
views (`#[nv_hybrid_view]`). The macro expands directly into zero-copy C-ABI bindings,
typed Rust clients, batch command buffers, and host adapters — while `nv codegen hybrid`
parses the exact same `src/spec.rs` file to emit matching C++20, Swift, Kotlin/Java, Dart,
and TypeScript bindings.

Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
crate (`features = ["codegen"]` re-exports this crate under `nativeview::codegen::hybrid_macros`).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-platform-host-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-platform-host-light.svg">
  <img alt="Module Platform Host Pipeline" src="https://nativeview.org/assets/docs/module-platform-host-light.svg">
</picture>

## Quick Start

Add `nativeview-hybrid-macros` alongside `nativeview-abi` in your capability module crate:

```toml
[dependencies]
nativeview-abi = "0.1"
nativeview-hybrid-macros = "0.1"
```

Declare a Direct-FFI module inline with [`#[nativeview_hybrid_spec]`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/):

```rust
use nativeview_abi::NvModStatus;
use nativeview_hybrid_macros::nativeview_hybrid_spec;

#[nativeview_hybrid_spec(namespace = "greeter")]
pub mod ffi {
    /// Stateless Rust-implemented Direct-FFI module.
    #[nv_hybrid_module(name = "Greeter", binding = "direct", impl = "rust", stateless = true)]
    pub trait GreeterSpec {
        #[batchable]
        fn greet(name: &str) -> Result<String, NvModStatus>;
    }
}

use ffi::GreeterHybrid;

struct GreeterImpl;

impl GreeterHybrid for GreeterImpl {
    fn greet(name: &str) -> Result<String, NvModStatus> {
        Ok(format!("Hello, {name}!"))
    }
}

assert_ne!(ffi::NV_HYBRID_FILE_SCHEMA_HASH, 0);
assert_eq!(GreeterImpl::greet("NativeView"), Ok("Hello, NativeView!".into()));
```

## Supported Spec Attributes

Inside a `#[nativeview_hybrid_spec(namespace = "...")]` module you can declare:

- `#[nv_hybrid_enum]` on `#[repr(u8 | u32 | i32)] pub enum` — cross-language enums and
  signed domain error enums.
- `#[nv_hybrid_struct]` on `#[repr(C)] pub struct` (POD) or owned `pub struct` (with
  `String`, `Vec<u8>`, `Vec<T>`, `Option<T>`).
- `#[nv_hybrid_module(name = "...", binding = "direct" | "vtable", impl = "host" | "rust")]`
  on `pub trait` — capability APIs supporting sync methods, `async fn`, `#[optional]`,
  `#[batchable]` command buffers, and `#[event]` / `#[event(retained)]` push events.
- `#[nv_hybrid_view(name = "...", binding = "vtable")]` on `pub trait` — native view
  contracts with `#[prop]`, `#[prop(default = ...)]`, `#[event]`, and `#[method]`, ready to
  export to React Native Fabric, Nitro UI, Flutter, SwiftUI, Jetpack Compose, and Web Components.

Generated modules automatically carry `#[allow(missing_docs)]` so crates using
`#![warn(missing_docs)]` or `#![deny(missing_docs)]` compile cleanly without boilerplate.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
