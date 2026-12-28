<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-animated-icons-macros`

[![crates.io](https://img.shields.io/crates/v/nativeview-animated-icons-macros.svg)](https://crates.io/crates/nativeview-animated-icons-macros)
[![docs.rs](https://docs.rs/nativeview-animated-icons-macros/badge.svg)](https://docs.rs/nativeview-animated-icons-macros)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-animated-icons-macros) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/animated-icons/macros)

Compile-time zero-cost [`animated_icon!`](https://docs.rs/nativeview-animated-icons-macros/latest/nativeview_animated_icons_macros/?search=animated_icon) and [`animated_icon_pack!`](https://docs.rs/nativeview-animated-icons-macros/latest/nativeview_animated_icons_macros/?search=animated_icon_pack) proc-macros for
**Native View Engine**.

Resolves animated icons from local `NVAP` v1 `.nvapack` files at compile time and embeds only
the validated `nv.res.lottie` (`NVLT` v2) `u32` word blobs as `const` items — zero runtime JSON
parsing, zero runtime validation, zero hashing, and zero heap allocations.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
