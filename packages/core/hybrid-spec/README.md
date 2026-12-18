<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-hybrid-spec`

[![crates.io](https://img.shields.io/crates/v/nativeview-hybrid-spec.svg)](https://crates.io/crates/nativeview-hybrid-spec)
[![docs.rs](https://docs.rs/nativeview-hybrid-spec/badge.svg)](https://docs.rs/nativeview-hybrid-spec)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-hybrid-spec) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/hybrid-spec)

Lean declarative Direct-FFI / Hybrid FFI specification IR, `syn` 2 frontend,
shared Direct / `#[batchable]` lowering model, and Rust bindings emitter.

`nativeview-hybrid-spec` is the dependency-light core shared by the
[`nativeview-hybrid-macros`](https://docs.rs/nativeview-hybrid-macros) proc-macro crate
and the multi-language [`nativeview-codegen`](https://docs.rs/nativeview-codegen) compiler.
Keeping it strictly on `nativeview-hash`, `proc-macro2`, and `syn` lets proc-macro
expansion compile in parallel with `nativeview-abi` and `nativeview-codec` without pulling
in Askama templates, TOML parsing, or foreign-host emitters.

Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
crate (`features = ["codegen"]` re-exports this crate under `nativeview::codegen::hybrid_spec`).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-platform-host-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-platform-host-light.svg">
  <img alt="Module Platform Host Pipeline" src="https://nativeview.org/assets/docs/module-platform-host-light.svg">
</picture>

## Quick Start

Parse a declarative `#[nativeview_hybrid_spec]` Rust source string into a validated
[`HybridFileSpec`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=HybridFileSpec) and expand the Rust module body produced by the proc macro:

```rust
use nativeview_hybrid_spec::{
    generate_hybrid_rust_body, parse_hybrid_rust_spec,
};

let source = r#"
    #[nativeview_hybrid_spec(namespace = "echo")]
    pub mod ffi {
        #[nv_hybrid_module(name = "Echo", binding = "direct", impl = "rust", stateless = true)]
        pub trait EchoSpec {
            fn ping(value: i32) -> i32;
        }
    }
"#;

let spec = parse_hybrid_rust_spec(source).expect("valid hybrid spec");
assert_eq!(spec.stem_snake(), "echo");
assert_eq!(spec.modules.len(), 1);

let body = generate_hybrid_rust_body(&spec).expect("expand rust bindings");
assert!(body.contains("EchoHybrid"));
```

## Architecture & Key Modules

- [`schema`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=schema): Intermediate representation ([`HybridFileSpec`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=HybridFileSpec), [`HybridModuleSpec`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=HybridModuleSpec),
  [`HybridViewSpec`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=HybridViewSpec), [`HybridStructSpec`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=HybridStructSpec), [`HybridEnumSpec`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=HybridEnumSpec), [`HybridType`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=HybridType)),
  deterministic XXH64 schema hashing, [`InterfaceId`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=InterfaceId) derivation, and strict validation.
- [`frontend`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=frontend): `syn` 2 parser supporting inline proc-macro modules ([`parse_hybrid_mod`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=parse_hybrid_mod))
  and standalone `.rs` spec files ([`parse_hybrid_rust_spec`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=parse_hybrid_rust_spec), [`parse_hybrid_rust_spec_file`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=parse_hybrid_rust_spec_file)).
- [`model`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=model): Shared Direct-First ([`model::direct`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=model%3A%3Adirect)) and `#[batchable]` command-buffer
  ([`model::batch`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=model%3A%3Abatch)) lowering consumed by Rust and all foreign-host emitters.
- [`rust_emit`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=rust_emit): Proc-macro Rust expansion engine ([`generate_hybrid_rust_body`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=generate_hybrid_rust_body),
  [`generate_hybrid_rust_body_validated`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=generate_hybrid_rust_body_validated), [`wrap_rust_module`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=wrap_rust_module)).
- [`naming`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=naming) & [`writer`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=writer): Cross-language identifier/casing helpers and [`CodeWriter`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=CodeWriter).
- [`error`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=error): Span-preserving [`SpecError`](https://docs.rs/nativeview-hybrid-spec/latest/nativeview_hybrid_spec/?search=SpecError) diagnostics.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
