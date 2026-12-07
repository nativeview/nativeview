<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-icons-macros`

[![crates.io](https://img.shields.io/crates/v/nativeview-icons-macros.svg)](https://crates.io/crates/nativeview-icons-macros)
[![docs.rs](https://docs.rs/nativeview-icons-macros/badge.svg)](https://docs.rs/nativeview-icons-macros)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-icons-macros) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/icons/macros)

Compile-time zero-cost [`icon!`](https://docs.rs/nativeview-icons-macros/latest/nativeview_icons_macros/?search=icon) and [`icon_pack!`](https://docs.rs/nativeview-icons-macros/latest/nativeview_icons_macros/?search=icon_pack) proc-macros for **Native View Engine**.

`nativeview-icons-macros` resolves Iconify vector icons from local `NVIP` v1 `.nvpack` files at
compile time and embeds only the validated `u32` word blobs as `const` items — zero runtime
XML/JSON parsing, zero hashing, and zero heap allocations.

Most applications depend on [`nativeview`](https://crates.io/crates/nativeview) or
[`nativeview-icons`](https://crates.io/crates/nativeview-icons) alongside these macros.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-icons-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-icons-light.svg">
  <img alt="nativeview-icons Compile-Time Vector Icons" src="https://nativeview.org/assets/docs/module-icons-light.svg">
</picture>

## Quick Start

Bake a single icon into a `const IconDef` (32 bytes, `Copy`, zero runtime cost) or embed an
entire 4-byte-aligned `StaticIconPack` for O(log N) dynamic lookup:

```rust
use nativeview_icons::{IconDef, StaticIconPack};
use nativeview_icons_macros::{icon, icon_pack};

// Embeds ONLY the single icon's canonical `SvgPicture` words:
pub const SEARCH: IconDef = icon!("lucide:search");
pub const CHEVRON: IconDef = icon!("lucide:chevron-right", pack = "assets/icons/lucide.nvpack");

// Embeds an entire validated pack for zero-allocation dynamic lookup:
pub const LUCIDE: StaticIconPack = icon_pack!("assets/icons/lucide.nvpack");

let resolved = LUCIDE.get("lucide:search").expect("icon in pack");
```

## Macros

- [`icon!`](https://docs.rs/nativeview-icons-macros/latest/nativeview_icons_macros/?search=icon) — Resolves `"<prefix>:<name>"` at compile time into a `const` `nativeview_icons::IconDef`
  with Levenshtein typo suggestions on missing names.
- [`icon_pack!`](https://docs.rs/nativeview-icons-macros/latest/nativeview_icons_macros/?search=icon_pack) — Validates and embeds an entire `.nvpack` file as a 4-byte-aligned `const`
  `nativeview_icons::StaticIconPack`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
