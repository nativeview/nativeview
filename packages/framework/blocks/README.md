<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-blocks`

[![crates.io](https://img.shields.io/crates/v/nativeview-blocks.svg)](https://crates.io/crates/nativeview-blocks)
[![docs.rs](https://docs.rs/nativeview-blocks/badge.svg)](https://docs.rs/nativeview-blocks)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-blocks) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/blocks)

Compiled starter blocks, reactive hooks, OKLCH theme packs, and motion/visual effects
built directly on `nativeview-ui`, `nativeview-primitives`, and `nativeview-motion`.

Every item in this crate compiles and is tested against `nativeview-ui`'s live component API,
serving as both a directly importable crate and the single source of truth for `nv add`
(`source-catalog` feature).

## Catalog

- **Blocks** (`blocks::*`): `AuthCard`, `SidebarShell`, `SettingsPanel`, `DashboardShell`,
  `DataTableView`, `AiChatThread`, `FileDropzone`, `CommandDialog`, `PricingCard`.
- **Hooks** (`hooks::*`): `use_debounce` (`DebouncedState`), `use_media_query`
  (`MediaBreakpoint`, `use_size_class`, `use_prefers_reduced_motion`,
  `use_media_query_for_width`).
- **Theme packs** (`themes::*`): `ShadcnZincThemeProvider`, `RoseThemeProvider`,
  `EmeraldThemeProvider`, and their portable `nv1:` preset codes.
- **Effects** (`effects::*`): `NumberTicker`, `AnimatedTabsPill`, `Marquee`,
  `BentoGrid` / `BentoTile`, `ShimmerButton`, `SpotlightCard`.

## Usage

Depend on `nativeview-blocks` directly or copy any item into your app's `src/ui/` via
`nv add <name>` (for example `nv add auth-card`, `nv add use-debounce`, `nv add number-ticker`).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
