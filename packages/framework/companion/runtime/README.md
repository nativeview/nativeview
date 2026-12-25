<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-companion-runtime`

[![crates.io](https://img.shields.io/crates/v/nativeview-companion-runtime.svg)](https://crates.io/crates/nativeview-companion-runtime)
[![docs.rs](https://docs.rs/nativeview-companion-runtime/badge.svg)](https://docs.rs/nativeview-companion-runtime)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-companion-runtime) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/companion/runtime)

Unified `staticlib` / `rlib` re-exporting `nv_runtime_get_interface` (from `nativeview-runtime`)
alongside every `nv_companion_*` C ABI symbol (from `nativeview-companion`) in a single archive
so native OS Companion shells avoid duplicate Rust `std` / panic-handler collisions.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
