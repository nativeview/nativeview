<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-abi-macros`

[![crates.io](https://img.shields.io/crates/v/nativeview-abi-macros.svg)](https://crates.io/crates/nativeview-abi-macros)
[![docs.rs](https://docs.rs/nativeview-abi-macros/badge.svg)](https://docs.rs/nativeview-abi-macros)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-abi-macros) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/abi-macros)

Zero-dependency procedural macros powering Native View Engine's single-source C ABI schemas,
data-oriented `NodeStore` word tables, Tier-2 binary codecs, and integer-backed enums.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/nodestore-layout-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/nodestore-layout-light.svg">
  <img alt="NodeStore Data-Oriented Layout" src="https://nativeview.org/assets/docs/nodestore-layout-light.svg">
</picture>

Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
crate (which re-exports the derive macros through `nativeview::abi`, `nativeview::codec`, and
`nativeview::store`). Depend on `nativeview-abi-macros` directly only when authoring low-level
schema crates or custom ABI definitions without pulling in `syn` or `quote`.

## Quick Start

[`ReprEnum`](https://docs.rs/nativeview-abi-macros/latest/nativeview_abi_macros/?search=ReprEnum) expands strictly to `::core::*` items and works with zero runtime dependencies:

```rust
use nativeview_abi_macros::ReprEnum;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ReprEnum)]
#[repr(u8)]
#[repr_enum(fallback = Standard)]
pub enum Contrast {
    Standard = 0,
    High = 1,
}

assert_eq!(Contrast::COUNT, 2);
assert_eq!(Contrast::ALL, [Contrast::Standard, Contrast::High]);
assert_eq!(Contrast::High.as_u8(), 1);
assert_eq!(Contrast::try_from_u8(1), Some(Contrast::High));
assert_eq!(Contrast::try_from_u8(99), None);
assert_eq!(Contrast::from_u8(99), Contrast::Standard);
```

## Macro Overview

| Macro | Kind | Purpose |
| :--- | :--- | :--- |
| [`NvAbi`](https://docs.rs/nativeview-abi-macros/latest/nativeview_abi_macros/?search=NvAbi) | Derive | Emits `Nv*Schema` + `NvSchema` descriptors and compile-time size/align/offset asserts for C ABI types |
| [`abi_consts!`](https://docs.rs/nativeview-abi-macros/latest/nativeview_abi_macros/?search=abi_consts) | Function-like | Declares ABI constants alongside a `const &[AbiConstDescriptor]` slice |
| [`abi_aliases!`](https://docs.rs/nativeview-abi-macros/latest/nativeview_abi_macros/?search=abi_aliases) | Function-like | Declares ABI `pub type` aliases alongside a `const &[AbiAliasDescriptor]` slice |
| [`abi_callbacks!`](https://docs.rs/nativeview-abi-macros/latest/nativeview_abi_macros/?search=abi_callbacks) | Function-like | Declares ABI `extern "C" fn` typedefs alongside a `const &[AbiCallbackDescriptor]` slice |
| [`NvTable`](https://docs.rs/nativeview-abi-macros/latest/nativeview_abi_macros/?search=NvTable) | Derive | Bin-packs a word-table schema into `NvTable` + zero-copy `<T>Ref`, `<T>Mut`, and `<T>Value` |
| [`NvCodec`](https://docs.rs/nativeview-abi-macros/latest/nativeview_abi_macros/?search=NvCodec) | Derive | Generates bounds-checked little-endian `NvEncode` and `NvDecode` implementations |
| [`ReprEnum`](https://docs.rs/nativeview-abi-macros/latest/nativeview_abi_macros/?search=ReprEnum) | Derive | Emits `COUNT`, `ALL`, `as_<repr>`, `try_from_<repr>`, and optional `from_<repr>` on integer enums |
| [`WordEnum`](https://docs.rs/nativeview-abi-macros/latest/nativeview_abi_macros/?search=WordEnum) | Derive | Packs contiguous `0..N` `#[repr(u8)]` enums into `NvTable` bitfields (`WordValue` + `OptWord`) |
| [`macro@origins`](https://docs.rs/nativeview-abi-macros/latest/nativeview_abi_macros/?search=origins) | Attribute | Lets builders and writers record their caller |
| [`macro@without_origins`](https://docs.rs/nativeview-abi-macros/latest/nativeview_abi_macros/?search=without_origins) | Attribute | Stands in for `origins` in builds that record nothing |
| [`EventEnum`](https://docs.rs/nativeview-abi-macros/latest/nativeview_abi_macros/?search=EventEnum) | Derive | Derives `EventEnum`, `EventSet` bitmask helpers, and `BitOr` combinators for `0..N` (`<= 32`) event enums |

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
