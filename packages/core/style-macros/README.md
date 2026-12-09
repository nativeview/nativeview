# `nativeview-style-macros`

Compile-time procedural macros for `nativeview-style`, powered by `nativeview-style-syntax` and `nativeview-hash` (`xxh64`).

All utility parsing, CSS `@theme` / `@variant` evaluation, and slot recipe lowering run at Rust compile time so runtime binaries contain zero CSS string parsers.

## Macros

- `tw!("...")` — compiles Tailwind CSS v4 and Uniwind utility classes into a `nativeview_style::StyleSpec` (static `TypedStyle` fast path or `xxh64`-keyed themed/environment resolver).
- `define_tokens! { ... }` — defines custom typed `TokenId`s, `ColorRef` / `LengthExpr` constants, and a `defaults() -> ThemeOverride` builder.
- `create_theme! { ... }` — builds a `ThemeOverride` with semantic colors, spacing/radius scales, and custom tokens.
- `include_css_theme!("path/to/theme.css")` & `css_theme!("...")` — parses Tailwind CSS v4 / shadcn / Uniwind stylesheets at compile time into a `CssThemePack`.
- `recipe! { ... }` — compiles multi-part component slot recipes (`slots`, `base`, `variants`, `compound_variants`, `compound_slots`, `default_variants`, `extends`) with typed `<Name>Props`, `<Name>Slots`, `<Name>Resolved`, and `SlotRecipe` implementations.

## Example

```rust
use nativeview_style::{tw, StyleEnv, ThemeValues};

let button = tw!("flex-row items-center gap-2 px-4 py-2 rounded-md bg-primary hover:bg-primary/90 text-primary-foreground");
let resolved = button.resolve(&ThemeValues::light(), &StyleEnv::default());
assert_eq!(resolved.style().background, ThemeValues::light().color(nativeview_style::SemanticColor::Primary));
```
