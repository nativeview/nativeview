<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-web-html-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-web-html-web.svg)](https://crates.io/crates/nativeview-web-html-web)
[![docs.rs](https://docs.rs/nativeview-web-html-web/badge.svg)](https://docs.rs/nativeview-web-html-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-web-html-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/web-html/web)

Web DOM and Streaming SSR [`WebTableSystem`](https://docs.rs/nativeview-web-html-web/latest/nativeview_web_html_web/?search=WebTableSystem) plugins for
[`nativeview-web-html`](https://docs.rs/nativeview-web-html) in
[Native View Engine](https://docs.rs/nativeview).

`nativeview-web-html-web` registers uniform live-DOM (`commit_node`) and SSR (`write_ssr_*`)
adapters onto [`WebTableRegistry`](https://docs.rs/nativeview-web-html-web/latest/nativeview_web_html_web/?search=WebTableRegistry) for every `nativeview-web-html` table—including `<dialog>` /
`[popover]` top-layer management, `<form>` submission delegation, `<th>`/`<td>` attributes,
`data-*` attributes, trusted raw HTML fragments, and Declarative Shadow DOM streaming slots—with
zero special-casing inside `nativeview-backend-web`.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/fullstack-flow-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
  <img alt="Native View Engine Fullstack Flow" src="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
</picture>

## Quick Start

Install every HTML5 and streaming SSR plugin onto a [`WebTableRegistry`](https://docs.rs/nativeview-web-html-web/latest/nativeview_web_html_web/?search=WebTableRegistry) with one call to
[`register_web_html_systems`](https://docs.rs/nativeview-web-html-web/latest/nativeview_web_html_web/?search=register_web_html_systems):

```rust
use nativeview_backend_web::WebStoreRenderer;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_web_html::{HtmlSemantics, SemanticElement};
use nativeview_web_html_web::register_web_html_systems;

let mut store = NodeStore::new();
let mut changes = ChangeSet::default();
let mut tx = store.tx();
let nav = tx.create();
tx.set_children(NodeId::ROOT, &[nav]);
tx.edit::<HtmlSemantics>(nav).element(Some(SemanticElement::Nav));
tx.commit_into(&mut changes);

let mut renderer = WebStoreRenderer::new();
register_web_html_systems(renderer.registry_mut());
renderer.commit(&store, &changes).expect("commit");
assert_eq!(renderer.realized(nav).unwrap().tag, "nav");
```

## Key Types & Functions

- [`register_web_html_systems`](https://docs.rs/nativeview-web-html-web/latest/nativeview_web_html_web/?search=register_web_html_systems) — installs all 9 HTML5, overlay & streaming plugins onto a [`WebTableRegistry`](https://docs.rs/nativeview-web-html-web/latest/nativeview_web_html_web/?search=WebTableRegistry).
- [`WebHtmlWebSystem`](https://docs.rs/nativeview-web-html-web/latest/nativeview_web_html_web/?search=WebHtmlWebSystem) — renders trusted [`WebHtml`](https://docs.rs/nativeview-web-html-web/latest/nativeview_web_html_web/?search=WebHtml) fragments and wrapper tags.
- [`HtmlSemanticsWebSystem`](https://docs.rs/nativeview-web-html-web/latest/nativeview_web_html_web/?search=HtmlSemanticsWebSystem) — maps semantic tags, `<dialog>`/`<details>` `open`, `[popover]`
  top-layer state, and emulated outside-press light dismiss.
- [`PlainOverlayWebSystem`](https://docs.rs/nativeview-web-html-web/latest/nativeview_web_html_web/?search=PlainOverlayWebSystem) — routes close requests (`Escape`, Android back) to `Overlay` rows
  on plain elements and to every overlay the browser does not watch (`CloseWatcher`).
- [`HtmlFormWebSystem`](https://docs.rs/nativeview-web-html-web/latest/nativeview_web_html_web/?search=HtmlFormWebSystem) & [`HtmlFormControlWebSystem`](https://docs.rs/nativeview-web-html-web/latest/nativeview_web_html_web/?search=HtmlFormControlWebSystem) — `<form>` and submit-control attributes
  plus lazy `submit` delegation.
- [`HtmlInvokerWebSystem`](https://docs.rs/nativeview-web-html-web/latest/nativeview_web_html_web/?search=HtmlInvokerWebSystem), [`HtmlTableCellWebSystem`](https://docs.rs/nativeview-web-html-web/latest/nativeview_web_html_web/?search=HtmlTableCellWebSystem), [`HtmlDataAttrsWebSystem`](https://docs.rs/nativeview-web-html-web/latest/nativeview_web_html_web/?search=HtmlDataAttrsWebSystem), and
  [`StreamBoundaryWebSystem`](https://docs.rs/nativeview-web-html-web/latest/nativeview_web_html_web/?search=StreamBoundaryWebSystem) — invoker commands, table cells, `data-*` pairs, and SSR slots.
- [`ClientRect`](https://docs.rs/nativeview-web-html-web/latest/nativeview_web_html_web/?search=ClientRect) — viewport border-box geometry helper for overlay hit-testing.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
