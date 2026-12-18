<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-backend-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-backend-web.svg)](https://crates.io/crates/nativeview-backend-web)
[![docs.rs](https://docs.rs/nativeview-backend-web/badge.svg)](https://docs.rs/nativeview-backend-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-backend-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/backends/web)

Unified Web DOM, WASM, SSR, Streaming Declarative Shadow DOM, and Hydration
[`nativeview_engine::StoreBackend`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=StoreBackend) for Native View Engine.

`nativeview-backend-web` renders [`NodeStore`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=NodeStore) word tables directly into Semantic HTML5 +
deduplicated XXH64 CSS on the server (SSR / SSG / out-of-order Declarative Shadow DOM
streaming) and reconciles live browser DOM trees on `wasm32` with zero-flicker positional
hydration and pre-hydration event replay.

The backend has **zero dependencies** on optional capability modules: any capability
registers a [`WebTableSystem`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=WebTableSystem) onto [`WebBackend::register_table_system`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=WebBackend%3A%3Aregister_table_system) to participate
uniformly in live DOM commits, SSR, streaming SSR, and hydration.

Plugins can use `WebSystemCommitCtx::set_inner_html` for trusted or sanitized markup.
The browser backend reuses parsed fragments across matching tags and namespaces on
the same surface when the parser context and browser policy allow it. Each target
gets independent children. The backend preserves IDs in your markup, so give each
instance distinct IDs and update local references. Matching server-rendered
children stay in place during hydration. Use `clear_inner_html` to return the node's
text and children to the renderer.

Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
crate with `features = ["web"]` or `features = ["ssr"]` (re-exported as `nativeview::web`).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/backends-pipeline-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
  <img alt="Backends Pipeline" src="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
</picture>

## Quick Start

Commit a [`NodeStore`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=NodeStore) into [`WebBackend`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=WebBackend); enable `features = ["ssr"]` for deterministic HTML5
fragments and standalone documents with generated CSS.

```rust
use nativeview_abi::SurfaceId;
use nativeview_backend_web::WebBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Layout, TextContent};

let mut store = NodeStore::new();
let mut changes = ChangeSet::default();
{
    let mut tx = store.tx();
    let heading = tx.create();
    tx.set_children(NodeId::ROOT, &[heading]);
    tx.edit::<Layout>(heading).padding_left(Length::points(16.0));
    tx.edit::<TextContent>(heading).text("Hello from WebBackend");
    tx.commit_into(&mut changes);
}

let mut backend = WebBackend::new();
backend.set_viewport(
    SurfaceId::ROOT,
    Viewport { width: 1280.0, height: 720.0, scale_factor: 1.0 },
);
backend.commit(&store, &changes).expect("commit");

// Requires `features = ["ssr"]`:
let fragment = backend.renderer().render_ssr(&store, NodeId::ROOT);
assert!(fragment.contains("Hello from WebBackend"));
let doc = backend.render_ssr_document(&store, &nativeview_backend_web::SsrDocumentOptions {
    title: "NativeView Web".into(),
    ..Default::default()
});
assert!(doc.starts_with("<!doctype html>"));
```

## Feature Flags

| Feature | Enables | Key Items |
| :--- | :--- | :--- |
| `ssr` *(opt-in)* | Semantic HTML5 SSR, SSG shell injection, out-of-order DSD streaming, and snapshot bootstrap tags | `WebBackend::render_ssr`, `SsrOutput`, `StreamingSsrSession`, `snapshot_bootstrap_script_tag` |
| `hydrate` *(opt-in)* | Zero-flicker positional SSR hydration, 3-way dirty form-control reconciliation, event replay, and 0ms browser `WebSnapshotStore` persistence | `HydrationReport`, `HydrationMismatch`, `WebSnapshotStore` |

## Key Modules

- [`table`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=table): [`WebTableSystem`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=WebTableSystem) plugin trait, [`WebTableRegistry`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=WebTableRegistry), [`WebStoreRenderer`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=WebStoreRenderer), and
  [`DomOverlayLayer`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=DomOverlayLayer).
- [`css`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=css): Content-addressed structural CSS, `@media` / `@container` compilation, and native
  CSS pseudo-state rules ([`StyleSheetCache`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=StyleSheetCache)).
- [`events`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=events): Per-surface [`WebEventState`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=WebEventState), WAI-ARIA arrow-key ownership ([`ArrowOwner`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=ArrowOwner)),
  key dispatch ([`WebKeyDispatcher`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=WebKeyDispatcher)), and pre-hydration event replay.
- [`caps`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=caps): [`WebCaps`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=WebCaps), the browser feature bitset probed once per document.
- [`aria`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=aria), [`html`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=html), [`sanitize`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=sanitize), [`document_host`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=document_host), and [`overlay_anchor`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=overlay_anchor): Shared WAI-ARIA,
  HTML escaping, scoping, and anchoring utilities.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
