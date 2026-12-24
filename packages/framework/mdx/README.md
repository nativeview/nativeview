<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-mdx`

[![crates.io](https://img.shields.io/crates/v/nativeview-mdx.svg)](https://crates.io/crates/nativeview-mdx)
[![docs.rs](https://docs.rs/nativeview-mdx/badge.svg)](https://docs.rs/nativeview-mdx)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/mdx) · [API Reference](https://docs.rs/nativeview-mdx) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/mdx)

Pure-Rust Markdown & declarative `.mdx` compiler, syntax highlighter, `_meta.toml` navigation
builder, compile-time validator, and compact binary full-text [`SearchIndex`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=SearchIndex).

`nativeview-mdx` parses full CommonMark + GFM (reference links/images, Setext headings,
indented & fenced code blocks, recursive nested lists & blockquotes, pipe tables with
code-span/escaped pipes, task lists, autolink literals, single/double-tilde strikethrough, and
HTML5 character references), fenced `:::` directives (`callout`, `tabs`, `steps`, `cards`,
`demo`), and typed `<Component prop=... />` MDX tags with zero runtime JavaScript. Re-exported
from the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate as `nativeview::mdx`
(behind the `docs` feature).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/framework-docs-mdx-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/framework-docs-mdx-light.svg">
  <img alt="MDX and NativeView Docs Pipeline" src="https://nativeview.org/assets/docs/framework-docs-mdx-light.svg">
</picture>

## Quick Start

Add `nativeview-mdx` directly or enable `features = ["docs"]` on `nativeview`:

```toml
[dependencies]
nativeview-mdx = "0.1"
```

Compile a single `.mdx` document or build an entire documentation site with navigation and a
ranked full-text [`SearchIndex`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=SearchIndex):

```rust
use nativeview_mdx::{
    CompileOptions, ComponentRegistry, SiteSource, compile_document, compile_site_with_validation,
};

let page = compile_document(
    "/intro",
    "intro.mdx",
    "---\ntitle: Introduction\n---\n\n# Welcome\n\nBuild **native** docs in Rust.",
);
assert_eq!(page.title, "Introduction");
assert!(!page.blocks.is_empty());

let mut source = SiteSource::new();
source.insert("index.mdx", "---\ntitle: Home\n---\n\n# Home\n\nSearchable content.");
let (site, diagnostics) = compile_site_with_validation(
    &source,
    &CompileOptions::default(),
    &ComponentRegistry::with_default_docs_components(),
);
assert!(diagnostics.is_empty());
assert!(!site.search_index.query("searchable", 5).is_empty());
```

## Architecture & Key Modules

- **Compilation entrypoints**: [`compile_document`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=compile_document), [`compile_site`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=compile_site), and
  [`compile_site_with_validation`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=compile_site_with_validation) produce [`CompiledPage`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=CompiledPage) and [`CompiledSite`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=CompiledSite).
- **AST & Frontmatter** ([`ast`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=ast), [`frontmatter`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=frontmatter), [`parser`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=parser), [`inline`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=inline)): typed [`Block`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=Block),
  [`Inline`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=Inline), [`DirectiveBlock`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=DirectiveBlock), [`ComponentNode`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=ComponentNode), and YAML/TOML [`Frontmatter`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=Frontmatter).
- **Incremental Streaming** ([`stream`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=stream)): [`StreamingMarkdownParser`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=StreamingMarkdownParser) with `O(tail)` per-chunk
  updates, immutable committed prefix, speculative inline closing, and exact `finish()` parity.
- **Syntax Highlighting** ([`highlight`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=highlight)): bytecode-driven [`limn-hl`](https://crates.io/crates/limn-hl)
  highlighter supporting ~85 languages ([`Language`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=Language)) with owned line output ([`highlight_code`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=highlight_code))
  and zero-allocation token streaming ([`each_highlight_token`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=each_highlight_token), [`HighlightTokenRef`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=HighlightTokenRef)).
- **Navigation & Codegen** ([`nav`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=nav), [`codegen`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=codegen)): Nextra-style `_meta.toml` [`NavTree`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=NavTree)
  builder ([`build_navigation`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=build_navigation)) and deterministic Rust module emitter ([`generate_rust_module`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=generate_rust_module)).
- **Binary Full-Text Search** ([`search`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=search)): zero-server [`SearchIndex`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=SearchIndex) with prefix + trigram
  ranking, zero-alloc [`SearchQueryScratch`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=SearchQueryScratch) queries, and XXH64-checked binary encoding.
- **Compile-Time Validation** ([`validate`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=validate)): [`ComponentRegistry`](https://docs.rs/nativeview-mdx/latest/nativeview_mdx/?search=ComponentRegistry) prop schema checks plus
  internal link, heading anchor, and `_meta.toml` manifest validation.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
