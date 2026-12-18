<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-markdown`

[![crates.io](https://img.shields.io/crates/v/nativeview-markdown.svg)](https://crates.io/crates/nativeview-markdown)
[![docs.rs](https://docs.rs/nativeview-markdown/badge.svg)](https://docs.rs/nativeview-markdown)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-markdown) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/markdown)

Standalone CommonMark, GFM, MDX, incremental streaming Markdown, and native Markdown editor
components for Native View Engine.

`nativeview-markdown` renders `nativeview-mdx` ASTs onto `nativeview-view` + `nativeview-ui`
with compile-time `recipe!` slot styling ([`MarkdownRecipeTheme`](https://docs.rs/nativeview-markdown/latest/nativeview_markdown/?search=MarkdownRecipeTheme), [`MarkdownThemeProvider`](https://docs.rs/nativeview-markdown/latest/nativeview_markdown/?search=MarkdownThemeProvider))
and an optional ambient [`MarkdownHostContext`](https://docs.rs/nativeview-markdown/latest/nativeview_markdown/?search=MarkdownHostContext) extension seam for host shells such as
`nativeview-docs`. Re-exported from the `nativeview` umbrella crate as `nativeview::markdown`
behind the `markdown` feature.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
