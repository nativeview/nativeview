<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-style-macros`

[![crates.io](https://img.shields.io/crates/v/nativeview-style-macros.svg)](https://crates.io/crates/nativeview-style-macros)
[![docs.rs](https://docs.rs/nativeview-style-macros/badge.svg)](https://docs.rs/nativeview-style-macros)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-style-macros) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/style-macros)

Compile-time procedural macros for `nativeview-style`: [`tw!`](https://docs.rs/nativeview-style-macros/latest/nativeview_style_macros/?search=tw), [`define_tokens!`](https://docs.rs/nativeview-style-macros/latest/nativeview_style_macros/?search=define_tokens),
[`create_theme!`](https://docs.rs/nativeview-style-macros/latest/nativeview_style_macros/?search=create_theme), [`css_theme!`](https://docs.rs/nativeview-style-macros/latest/nativeview_style_macros/?search=css_theme), [`include_css_theme!`](https://docs.rs/nativeview-style-macros/latest/nativeview_style_macros/?search=include_css_theme), and [`recipe!`](https://docs.rs/nativeview-style-macros/latest/nativeview_style_macros/?search=recipe).

All utility parsing, CSS `@theme` / `@variant` resolution, and slot recipe compilation run at
Rust compile time using `nativeview-style-syntax` and `nativeview-hash` (`xxh64`), leaving zero
CSS parsing code in runtime binaries.

## Macros at a Glance

| Macro | Output | Purpose |
| :--- | :--- | :--- |
| [`tw!`](https://docs.rs/nativeview-style-macros/latest/nativeview_style_macros/?search=tw) | `StyleSpec` | Compile Tailwind CSS v4 + Uniwind utility strings into static or `xxh64`-cached themed styles |
| [`define_tokens!`](https://docs.rs/nativeview-style-macros/latest/nativeview_style_macros/?search=define_tokens) | `mod <name>` | Define custom typed `TokenId`s, `ColorRef`/`LengthExpr` constants, and `defaults() -> ThemeOverride` |
| [`create_theme!`](https://docs.rs/nativeview-style-macros/latest/nativeview_style_macros/?search=create_theme) | `ThemeOverride` | Build partial semantic & custom token theme overrides with compile-time OKLCH/hex conversion |
| [`include_css_theme!`](https://docs.rs/nativeview-style-macros/latest/nativeview_style_macros/?search=include_css_theme) | `CssThemePack` | Import Tailwind v4 / shadcn / Uniwind `.css` theme files at compile time with Cargo rebuild tracking |
| [`css_theme!`](https://docs.rs/nativeview-style-macros/latest/nativeview_style_macros/?search=css_theme) | `CssThemePack` | Compile an inline CSS `@theme` / `@variant` string into a `CssThemePack` |
| [`recipe!`](https://docs.rs/nativeview-style-macros/latest/nativeview_style_macros/?search=recipe) | `struct <Name>` | Compile multi-part component slot recipes (`slots`, `base`, `variants`, `compound_*`, `extends`) |

## Example

```rust
use nativeview_style::{tw, SemanticColor, StyleEnv, ThemeValues};

let button = tw!("flex-row items-center gap-2 px-4 py-2 rounded-md bg-primary hover:bg-primary/90 text-primary-foreground");
let resolved = button.resolve(&ThemeValues::light(), &StyleEnv::default());
assert_eq!(resolved.style().background, ThemeValues::light().color(SemanticColor::Primary));
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
