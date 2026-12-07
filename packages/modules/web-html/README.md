<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-web-html`

[![crates.io](https://img.shields.io/crates/v/nativeview-web-html.svg)](https://crates.io/crates/nativeview-web-html)
[![docs.rs](https://docs.rs/nativeview-web-html/badge.svg)](https://docs.rs/nativeview-web-html)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-web-html) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/web-html)

Semantic HTML5 element, form, data-attribute, and streaming SSR boundary tables for
[Native View Engine](https://docs.rs/nativeview).

`nativeview-web-html` keeps strictly Web/HTML5 table schemas out of the cross-platform
`nativeview-tables` crate while letting SSR and browser apps author native `<dialog>`,
`[popover]`, `<form>`, `<table>`, `data-*`, trusted raw HTML fragments, and Declarative Shadow
DOM streaming boundaries directly in `NodeStore`. Its companion web leaf,
[`nativeview-web-html-web`](https://docs.rs/nativeview-web-html-web), realizes every table
uniformly across live WASM DOM and streaming SSR through `WebTableSystem`.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/fullstack-flow-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
  <img alt="Native View Engine Fullstack Flow" src="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
</picture>

## Quick Start

Attach HTML5 semantics, custom `data-*` attributes, and streaming SSR boundary metadata to
`NodeStore` nodes:

```rust
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_web_html::{
    DataAttrList, HtmlDataAttrs, HtmlSemantics, SemanticElement, StreamBoundary, StreamSlotRole,
};

let mut store = NodeStore::new();
let mut tx = store.tx();
let dialog = tx.create();
let slot = tx.create();
tx.set_children(NodeId::ROOT, &[dialog, slot]);

tx.edit::<HtmlSemantics>(dialog)
    .element(Some(SemanticElement::Dialog))
    .open(true);
let attrs = DataAttrList::from_pairs(vec![("state".into(), "open".into())]);
tx.edit::<HtmlDataAttrs>(dialog).entries(Some(&attrs));
tx.edit::<StreamBoundary>(slot)
    .stream_slot("feed")
    .slot_role(Some(StreamSlotRole::Output));
tx.commit_into(&mut ChangeSet::default());

assert_eq!(
    store.try_row::<HtmlSemantics>(dialog).unwrap().element(),
    Some(SemanticElement::Dialog),
);
assert_eq!(
    store.try_row::<StreamBoundary>(slot).unwrap().stream_slot(),
    "feed",
);
```

## Feature Flags

| Feature | Enables |
| :--- | :--- |
| `view` | Direct `nativeview-view` builders (`RawHtml`, `StreamSlot`, `StreamBoundaryView`) and modifiers in `view`. |

## Key Tables & Types

- [`WebHtml`](https://docs.rs/nativeview-web-html/latest/nativeview_web_html/?search=WebHtml) (`nv.web_html`) — trusted inner-HTML fragment escape hatch with wrapper tag.
- [`HtmlSemantics`](https://docs.rs/nativeview-web-html/latest/nativeview_web_html/?search=HtmlSemantics) (`nv.html.semantics`) & [`SemanticElement`](https://docs.rs/nativeview-web-html/latest/nativeview_web_html/?search=SemanticElement) — HTML5 element overrides,
  `<dialog>`/`<details>` `open`, [`ClosedBy`](https://docs.rs/nativeview-web-html/latest/nativeview_web_html/?search=ClosedBy), and [`PopoverMode`](https://docs.rs/nativeview-web-html/latest/nativeview_web_html/?search=PopoverMode).
- [`HtmlInvoker`](https://docs.rs/nativeview-web-html/latest/nativeview_web_html/?search=HtmlInvoker) (`nv.html.invoker`) — HTML5 Declarative Invoker Commands (`command`, `commandfor`, `popovertarget`).
- [`HtmlForm`](https://docs.rs/nativeview-web-html/latest/nativeview_web_html/?search=HtmlForm) (`nv.html.form`) & [`HtmlFormControl`](https://docs.rs/nativeview-web-html/latest/nativeview_web_html/?search=HtmlFormControl) (`nv.html.form_control`) — native `<form>`
  metadata, [`HtmlFormEvent`](https://docs.rs/nativeview-web-html/latest/nativeview_web_html/?search=HtmlFormEvent), and form-associated button controls.
- [`HtmlTableCell`](https://docs.rs/nativeview-web-html/latest/nativeview_web_html/?search=HtmlTableCell) (`nv.html.table_cell`) & [`HtmlCellScope`](https://docs.rs/nativeview-web-html/latest/nativeview_web_html/?search=HtmlCellScope) — `<th>`/`<td>` attributes (`scope`, `colspan`, `rowspan`).
- [`HtmlDataAttrs`](https://docs.rs/nativeview-web-html/latest/nativeview_web_html/?search=HtmlDataAttrs) (`nv.html.data_attrs`) & [`DataAttrList`](https://docs.rs/nativeview-web-html/latest/nativeview_web_html/?search=DataAttrList) — zero-copy sorted `data-*` attribute pairs.
- [`StreamBoundary`](https://docs.rs/nativeview-web-html/latest/nativeview_web_html/?search=StreamBoundary) (`nv.stream_boundary`) & [`StreamSlotRole`](https://docs.rs/nativeview-web-html/latest/nativeview_web_html/?search=StreamSlotRole) — Declarative Shadow DOM
  out-of-order streaming slot and suspense markers.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
