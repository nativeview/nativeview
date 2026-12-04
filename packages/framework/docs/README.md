# `nativeview-docs`

Reusable documentation site framework (`packages/framework/docs`, **Framework layer**) built on `nativeview-ui`, `nativeview-router`, `nativeview-mdx`, `nativeview-clipboard`, and `nativeview-system-env` with search modal, sidebar, TOC, and playground registry.

## Key Public API

- `DocsApp`, `create_docs_surface`, `create_docs_surface_at_route`, `create_docs_surface_with_pages`
- `DocsSiteConfig`, `DocsNavSection`, `DocsRoute`, `DocsAppState` (themed by the unified OKLCH `nativeview_ui::Theme` with `AppBrand::Docs`, following the OS appearance live)
- `DocsShell`, `DocsNavbar`, `DocsSidebar`, `DocsToc`, `Breadcrumbs`, `SearchModal`, `PlaygroundRegistry`

```rust
use nativeview_docs::{DocsRoute, DocsSiteConfig};

let route = DocsRoute::new("/getting-started");
let _ = (route, DocsSiteConfig::default);
```

## Dependency Invariants

- **Depends on**: `nativeview-abi`, `nativeview-reactive`, `nativeview-style`, `nativeview-tables`, `nativeview-view`, `nativeview-interop`, `nativeview-mdx`, `nativeview-router`, `nativeview-host-services`, `nativeview-clipboard`, `nativeview-system-env`, `nativeview-ui`.
- **Must NOT depend on**: `skia-safe`, `serde_json`, `dioxus-*`, `nativeview-dioxus`, or `hosts/*`.

## Verification

```bash
cargo test -p nativeview-docs
```
