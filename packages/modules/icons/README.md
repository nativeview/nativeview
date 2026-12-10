<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-icons`

[![crates.io](https://img.shields.io/crates/v/nativeview-icons.svg)](https://crates.io/crates/nativeview-icons)
[![docs.rs](https://docs.rs/nativeview-icons/badge.svg)](https://docs.rs/nativeview-icons)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/icons) · [API Reference](https://docs.rs/nativeview-icons) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/icons)

Iconify-compatible vector icon definitions, deterministic `NVIP` v1 binary packs, and a
memory-pressure-aware runtime [`IconRegistry`](https://docs.rs/nativeview-icons/latest/nativeview_icons/?search=IconRegistry) built on [`nativeview_svg`](https://docs.rs/nativeview-svg/latest/nativeview_svg/) (`nv.svg`), with
zero runtime XML/JSON parsing dependencies.

Most applications access icons through the [`nativeview`](https://crates.io/crates/nativeview)
umbrella crate (`features = ["ui"]`) or pair `nativeview-icons` with
[`nativeview-icons-macros`](https://docs.rs/nativeview-icons-macros) (`icon!()` / `icon_pack!()`).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-icons-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-icons-light.svg">
  <img alt="nativeview-icons Compile-Time Vector Icons" src="https://nativeview.org/assets/docs/module-icons-light.svg">
</picture>

## Quick Start

Encode validated `SvgPicture` icons into a deterministic `NVIP` v1 pack and resolve them via
[`IconPack`](https://docs.rs/nativeview-icons/latest/nativeview_icons/?search=IconPack) or [`IconRegistry`](https://docs.rs/nativeview-icons/latest/nativeview_icons/?search=IconRegistry):

```rust
use nativeview_icons::{IconFlags, IconPack, IconPackBuilder, IconRegistry, OwnedIconPack};
use nativeview_svg::SvgPicture;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let pic = SvgPicture::from_markup(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="11" cy="11" r="8"/></svg>"#,
    )?;

    let mut builder = IconPackBuilder::new("lucide").license_spdx("ISC");
    builder.add_icon("search", &pic, IconFlags::NONE)?;
    builder.add_icon("arrow-right", &pic, IconFlags::MIRROR_RTL)?;
    let bytes = builder.build()?;

    let pack = IconPack::parse(&bytes)?;
    let arrow = pack.get("lucide:arrow-right").expect("icon");
    assert!(arrow.mirror_rtl());
    assert_eq!(pack.suggest("serch", 1), vec!["search"]);

    let registry = IconRegistry::new();
    registry.mount_pack(OwnedIconPack::from_bytes(bytes)?);
    assert!(registry.resolve("lucide:search").is_some());
    Ok(())
}
```

## Platforms & Guides

`nativeview-icons` is pure Rust and renders through `nv.svg` across Web (WASM), Skia desktop,
iOS/macOS, Android, Linux/Windows, Flutter, and headless tests.

Full guides live in `packages/modules/icons/docs/` (and on
[nativeview.org/docs/modules/icons](https://nativeview.org/docs/modules/icons)):

- [`IconDef`](https://docs.rs/nativeview-icons/latest/nativeview_icons/?search=IconDef) / [`IconFlags`](https://docs.rs/nativeview-icons/latest/nativeview_icons/?search=IconFlags) / [`ResolvedIcon`](https://docs.rs/nativeview-icons/latest/nativeview_icons/?search=ResolvedIcon) — `Copy` compile-time icon handle and resolved `SvgPicture` + RTL/multicolor flags.
- [`IconPackBuilder`](https://docs.rs/nativeview-icons/latest/nativeview_icons/?search=IconPackBuilder) — Deterministic `NVIP` v1 encoder with content-hash blob deduplication and XXH64 sealing.
- [`IconPack`](https://docs.rs/nativeview-icons/latest/nativeview_icons/?search=IconPack) / [`OwnedIconPack`](https://docs.rs/nativeview-icons/latest/nativeview_icons/?search=OwnedIconPack) / [`StaticIconPack`](https://docs.rs/nativeview-icons/latest/nativeview_icons/?search=StaticIconPack) — Borrowed, `Arc<[u8]>`, and word-aligned `'static` readers.
- [`IconRegistry`](https://docs.rs/nativeview-icons/latest/nativeview_icons/?search=IconRegistry) — Thread-safe resolver combining static defs, static/owned packs, and lazy asset loading.
- [`split_icon_id`](https://docs.rs/nativeview-icons/latest/nativeview_icons/?search=split_icon_id) / [`icon_key`](https://docs.rs/nativeview-icons/latest/nativeview_icons/?search=icon_key) / [`is_directional_icon_name`](https://docs.rs/nativeview-icons/latest/nativeview_icons/?search=is_directional_icon_name) — Canonical Iconify identifier helpers.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
