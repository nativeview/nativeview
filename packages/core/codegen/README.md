<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-codegen`

[![crates.io](https://img.shields.io/crates/v/nativeview-codegen.svg)](https://crates.io/crates/nativeview-codegen)
[![docs.rs](https://docs.rs/nativeview-codegen/badge.svg)](https://docs.rs/nativeview-codegen)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-codegen) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/codegen)

Bi-directional & multi-target Native View Engine (NV) code generator.

`nativeview-codegen` turns Rust-first ABI descriptors (`nativeview-abi`), word-table schemas
(`TableDesc`), policy tables (`nv_policy!`), React Native Fabric/TurboModule specs, and
declarative `#[nativeview_hybrid_spec]` / `#[nv_hybrid_view]` specifications into matching
C11/C++20, Swift 6, Kotlin/Java, Dart/Flutter, and TypeScript/Web bindings (plus `import-rn`
Rust bindings; Rust hybrid specs expand inline via `#[nativeview_hybrid_spec]`).

Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
crate (`features = ["codegen"]` re-exports this crate under `nativeview::codegen::generator`).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-platform-host-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-platform-host-light.svg">
  <img alt="Module Platform Host Pipeline" src="https://nativeview.org/assets/docs/module-platform-host-light.svg">
</picture>

## Quick Start

Parse a declarative `#[nativeview_hybrid_spec]` source string and export its view contract to
SwiftUI, Jetpack Compose, Flutter, React Native Fabric, Nitro UI, or Web Components:

```rust
use nativeview_codegen::{
    ExportTarget, export_target, generate_hybrid_target, parse_hybrid_rust_spec, HybridTarget,
};

let spec = parse_hybrid_rust_spec(r#"
    #[nativeview_hybrid_spec(namespace = "badge")]
    pub mod ffi {
        #[nv_hybrid_view(name = "StatusBadge", binding = "vtable")]
        pub trait StatusBadgeSpec {
            #[prop]
            fn label(&self) -> String;
            #[prop(default = false)]
            fn pulsing(&self) -> bool;
            #[event]
            fn on_tap(&self);
        }
    }
"#).expect("valid hybrid spec");

// Generate Swift Hybrid FFI bindings:
let swift_ffi = generate_hybrid_target(&spec, HybridTarget::Swift).expect("swift ffi");
assert!(!swift_ffi.files.is_empty());

// Export the view as a SwiftUI View wrapper:
let swiftui = export_target(&spec, ExportTarget::SwiftUi).expect("swiftui export");
assert_eq!(swiftui.files.len(), 1);
assert!(swiftui.files[0].content.contains("StatusBadge"));
```

## Compiler Architecture

- [`abi`](https://docs.rs/nativeview-codegen/latest/nativeview_codegen/?search=abi): Askama-rendered host ABI data (Core + Runtime C ABI, word-table field specs,
  scene facts, shared policies, flat-op codecs, and golden XXH64 vectors) for all host targets.
- [`schema`](https://docs.rs/nativeview-codegen/latest/nativeview_codegen/?search=schema): Intermediate representations and validation ([`schema::export`](https://docs.rs/nativeview-codegen/latest/nativeview_codegen/?search=schema%3A%3Aexport), [`schema::hybrid`](https://docs.rs/nativeview-codegen/latest/nativeview_codegen/?search=schema%3A%3Ahybrid)).
- [`frontend`](https://docs.rs/nativeview-codegen/latest/nativeview_codegen/?search=frontend): Specification parsers for React Native specs ([`parse_rn_spec`](https://docs.rs/nativeview-codegen/latest/nativeview_codegen/?search=parse_rn_spec)) and Rust
  Hybrid FFI specs ([`parse_hybrid_rust_spec`](https://docs.rs/nativeview-codegen/latest/nativeview_codegen/?search=parse_hybrid_rust_spec)).
- [`targets`](https://docs.rs/nativeview-codegen/latest/nativeview_codegen/?search=targets): Per-language emitters (`c_cpp`, `rust`, `swift`, `kotlin_java`, `dart`,
  `typescript`, `nitro_ui`, `export_pkg`) plus unified dispatchers ([`generate_hybrid_all`](https://docs.rs/nativeview-codegen/latest/nativeview_codegen/?search=generate_hybrid_all),
  [`export_target`](https://docs.rs/nativeview-codegen/latest/nativeview_codegen/?search=export_target), [`export_all_targets`](https://docs.rs/nativeview-codegen/latest/nativeview_codegen/?search=export_all_targets)).
- [`direct_specs`](https://docs.rs/nativeview-codegen/latest/nativeview_codegen/?search=direct_specs) & [`module_catalog`](https://docs.rs/nativeview-codegen/latest/nativeview_codegen/?search=module_catalog): Discovery of `packages/modules/*/src/spec.rs`
  Direct-FFI specs, leaf directories, and CMake module catalog generation.
- [`embedded_templates`](https://docs.rs/nativeview-codegen/latest/nativeview_codegen/?search=embedded_templates): Compile-time Askama template drift detection.
- [`error`](https://docs.rs/nativeview-codegen/latest/nativeview_codegen/?search=error): Structured [`CodegenError`](https://docs.rs/nativeview-codegen/latest/nativeview_codegen/?search=CodegenError) diagnostics.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
