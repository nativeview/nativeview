<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-style-syntax`

[![crates.io](https://img.shields.io/crates/v/nativeview-style-syntax.svg)](https://crates.io/crates/nativeview-style-syntax)
[![docs.rs](https://docs.rs/nativeview-style-syntax/badge.svg)](https://docs.rs/nativeview-style-syntax)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-style-syntax) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/style-syntax)

Zero-proc-macro Tailwind CSS v4 and Uniwind utility class parser and compile-time
`@theme` / `@variant` CSS stylesheet parser with exact byte spans and bounded edit-distance
error suggestions.

`nativeview-style-syntax` depends only on `nativeview-hash` (no `syn`, `proc-macro2`, or
`serde_json`), making it reusable across compile-time proc-macros, CLI/hot-reload tooling, and
build scripts.

## Quick Start

Parse composable Tailwind CSS v4 + Uniwind utility classes:

```rust
use nativeview_style_syntax::{
    parse_classes, ColorAlpha, ColorValue, GroupState, SemanticColor, UtilityDecl, Variant,
};

let list = parse_classes("dark:md:group-hover:bg-primary/80 ios:pt-safe")
    .expect("valid utility classes");
assert_eq!(list.len(), 2);

let first = &list.classes[0];
assert_eq!(first.variants.len(), 3);
assert!(matches!(first.variants[2].kind, Variant::Group(ref g) if g.state == GroupState::Hover));
assert!(matches!(
    first.utility,
    UtilityDecl::BgColor(ref spec)
        if spec.color == ColorValue::Semantic(SemanticColor::Primary)
        && spec.alpha == Some(ColorAlpha::Percent(80.0))
));
```

Parse a Tailwind CSS v4 / shadcn `@theme` stylesheet:

```rust
use nativeview_style_syntax::{parse_css_theme, CssColorExpr, CssValue, ThemeScope};

let css = r#"
    @theme inline {
        --color-primary: oklch(0.65 0.22 260);
        --radius-md: 0.5rem;
    }
    .dark {
        --color-primary: oklch(0.75 0.2 260);
    }
"#;
let sheet = parse_css_theme(css).expect("valid CSS theme");
assert_eq!(sheet.rules.len(), 2);
assert_eq!(sheet.rules[0].scope, ThemeScope::Theme { inline: true });
assert!(matches!(
    sheet.rules[0].declarations[0].value,
    CssValue::Color(CssColorExpr::Oklch { .. })
));
```

## Key Types & Functions

- [`parse_classes`](https://docs.rs/nativeview-style-syntax/latest/nativeview_style_syntax/?search=parse_classes) & [`parse_class_token`](https://docs.rs/nativeview-style-syntax/latest/nativeview_style_syntax/?search=parse_class_token) — parse whitespace-separated utility classes with
  variant stacks and exact [`ByteSpan`](https://docs.rs/nativeview-style-syntax/latest/nativeview_style_syntax/?search=ByteSpan)s.
- [`parse_css_theme`](https://docs.rs/nativeview-style-syntax/latest/nativeview_style_syntax/?search=parse_css_theme) & [`parse_color_expr`](https://docs.rs/nativeview-style-syntax/latest/nativeview_style_syntax/?search=parse_color_expr) — parse `@theme`, `@theme inline`, `:root`,
  `.dark`, `[data-theme="..."]`, `@layer theme`, and nested `@variant` blocks.
- [`StyleSyntaxError`](https://docs.rs/nativeview-style-syntax/latest/nativeview_style_syntax/?search=StyleSyntaxError) & [`CssParseError`](https://docs.rs/nativeview-style-syntax/latest/nativeview_style_syntax/?search=CssParseError) — structured diagnostics with byte spans, `line:col`
  locations, and bounded Damerau-Levenshtein `"Did you mean '...'?"` suggestions.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
