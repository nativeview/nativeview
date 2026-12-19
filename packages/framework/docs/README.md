<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-docs`

[![crates.io](https://img.shields.io/crates/v/nativeview-docs.svg)](https://crates.io/crates/nativeview-docs)
[![docs.rs](https://docs.rs/nativeview-docs/badge.svg)](https://docs.rs/nativeview-docs)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-docs) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/docs)

Fumadocs-inspired documentation site framework built natively on Native View Engine.

`nativeview-docs` renders a responsive 3-column documentation shell — sticky navbar,
collapsible sidebar, article renderer, scroll-spy "On This Page" table of contents, `⌘K`
full-text search modal, clipboard copy buttons with timed reset, and interactive live
playgrounds — identically across Web SSR + progressive hydration and native Desktop/Mobile
hosts. Re-exported from the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate
as `nativeview::docs` (behind the `docs` feature).

**Rust-only crate:** `nativeview-docs` is a Rust `view!` and `nativeview-ui` documentation site
application framework and does not ship Swift, Kotlin, Dart, C++, or TypeScript client
bindings. Multi-language apps that need Markdown/MDX compilation, incremental streaming
parsing, syntax highlighting, or binary full-text search should use the
[`nativeview-mdx`](https://github.com/nativeview/nativeview/tree/main/packages/framework/mdx)
SDK (`MdxClient`); see [Language SDKs](https://nativeview.org/docs/sdks).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/framework-docs-mdx-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/framework-docs-mdx-light.svg">
  <img alt="MDX and NativeView Docs Pipeline" src="https://nativeview.org/assets/docs/framework-docs-mdx-light.svg">
</picture>

## Quick Start

Add `nativeview-docs` directly or enable `features = ["docs"]` on `nativeview`:

```toml
[dependencies]
nativeview-docs = "0.1"
```

Compile a site with `nativeview-mdx`, configure [`DocsSiteConfig`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=DocsSiteConfig), register interactive
playgrounds via [`PlaygroundRegistry`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=PlaygroundRegistry), and mount a [`ReactiveSurface`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=ReactiveSurface) with
[`create_docs_surface`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=create_docs_surface):

```rust
use std::sync::Arc;
use nativeview_abi::SurfaceId;
use nativeview_docs::{
    DocsHostServices, DocsRoute, DocsSiteConfig, PlaygroundRegistry, create_docs_surface,
};
use nativeview_mdx::{CompileOptions, SiteSource, compile_site};

let mut source = SiteSource::new();
source.insert("index.mdx", "---\ntitle: Welcome\n---\n\n# Welcome\n\nHello docs!");
let site = Arc::new(compile_site(&source, &CompileOptions::default()));

let config = DocsSiteConfig::new("My Docs")
    .with_tagline("Fast cross-platform docs");
let route = DocsRoute::new("/getting-started/");
assert_eq!(route.as_str(), "/getting-started");

let _surface = create_docs_surface(
    SurfaceId::ROOT,
    config,
    site,
    Arc::new(PlaygroundRegistry::new()),
    DocsHostServices::new(),
);
```

## Architecture & Key Modules

- **Entrypoints**: [`DocsApp`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=DocsApp), [`create_docs_surface`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=create_docs_surface), [`create_docs_surface_at_route`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=create_docs_surface_at_route),
  [`create_docs_surface_with_viewport`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=create_docs_surface_with_viewport), and [`create_docs_surface_with_pages`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=create_docs_surface_with_pages).
- **Configuration & Routes** ([`config`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=config), [`route`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=route)): [`DocsSiteConfig`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=DocsSiteConfig), [`DocsNavSection`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=DocsNavSection),
  and normalized [`DocsRoute`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=DocsRoute).
- **Application State & Hooks** ([`state`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=state), [`hooks`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=hooks), [`scroll_spy`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=scroll_spy), [`search_helpers`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=search_helpers)):
  [`DocsAppState`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=DocsAppState), fine-grained [`DocsState`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=DocsState), host-thread-safe [`DocsStateHandle`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=DocsStateHandle), and
  cross-platform [`DocsScrollSpyState`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=DocsScrollSpyState).
- **Shell & AST Rendering** ([`shell`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=shell), [`render`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=render), [`registry`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=registry), [`theme`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=theme)): [`DocsShell`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=DocsShell),
  [`DocsNavbar`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=DocsNavbar), [`DocsSidebar`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=DocsSidebar), [`DocsToc`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=DocsToc), [`SearchModal`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=SearchModal), [`MarkdownView`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=MarkdownView),
  [`StreamingMarkdownView`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=StreamingMarkdownView), [`StreamingMarkdownHandle`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=StreamingMarkdownHandle), [`MarkdownCallbacks`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=MarkdownCallbacks),
  [`PlaygroundRegistry`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=PlaygroundRegistry), [`CustomPageRegistry`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=CustomPageRegistry), and [`DocsHostServices`](https://docs.rs/nativeview-docs/latest/nativeview_docs/?search=DocsHostServices).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
