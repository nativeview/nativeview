<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-icons-lucide`

[![crates.io](https://img.shields.io/crates/v/nativeview-icons-lucide.svg)](https://crates.io/crates/nativeview-icons-lucide)
[![docs.rs](https://docs.rs/nativeview-icons-lucide/badge.svg)](https://docs.rs/nativeview-icons-lucide)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-icons-lucide) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/icons/lucide)

Official opt-in bundled Lucide `0.511.0` `NVIP` v1 binary icon pack and typed [`IconId`](https://docs.rs/nativeview-icons-lucide/latest/nativeview_icons_lucide/?search=IconId)
constants built on top of [`nativeview_icons`](https://docs.rs/nativeview-icons/latest/nativeview_icons/).

All 134 canonical icons are 24x24 `currentColor` stroked vector paths (`stroke-width="2"`,
round caps and joins) precompiled into a 4-byte-aligned [`StaticIconPack`](https://docs.rs/nativeview-icons-lucide/latest/nativeview_icons_lucide/?search=StaticIconPack)
(`assets/pack.nvpack`). Steady-state lookups perform zero heap allocations and require zero
runtime XML or JSON parsing. Ergonomic v0.x / Feather aliases (`EDIT`, `FILTER`, `HOME`,
`CHECK_CIRCLE`, `SIDEBAR`, `SORT_ASC`, etc.) point directly to their canonical `0.511.0`
[`IconId`](https://docs.rs/nativeview-icons-lucide/latest/nativeview_icons_lucide/?search=IconId)s (`SQUARE_PEN`, `FUNNEL`, `HOUSE`, `CIRCLE_CHECK`, `PANEL_LEFT`,
`ARROW_UP_NARROW_WIDE`).

## Quick Start

```rust
use nativeview_icons::IconRegistry;
use nativeview_icons_lucide::{self as icons, ARROW_RIGHT, CHECK, EDIT, SEARCH, SQUARE_PEN};

let check = CHECK.resolve().expect("bundled check icon");
assert!(!check.mirror_rtl());
assert!(check.picture.as_static_words().is_some());

assert_eq!(EDIT, SQUARE_PEN);
let arrow = icons::get(ARROW_RIGHT).expect("bundled arrow-right icon");
assert!(arrow.mirror_rtl());

let registry = IconRegistry::new();
icons::mount(&registry);
assert!(registry.resolve(SEARCH.id()).is_some());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
