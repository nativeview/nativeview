<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-web-html`

[![crates.io](https://img.shields.io/crates/v/nativeview-web-html.svg)](https://crates.io/crates/nativeview-web-html)
[![docs.rs](https://docs.rs/nativeview-web-html/badge.svg)](https://docs.rs/nativeview-web-html)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/web-html) · [API Reference](https://docs.rs/nativeview-web-html) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/web-html)

Semantic HTML5 element, form, data-attribute, trusted raw HTML, and Declarative Shadow DOM
streaming SSR boundary tables for [Native View Engine](https://docs.rs/nativeview).

`nativeview-web-html` keeps browser-only HTML5 schemas out of the cross-platform
`nativeview-tables` crate while letting Web and SSR apps author `<dialog>`, `[popover]`,
`<details>`, `<form>`, `<table>`, `data-*` attributes, trusted raw HTML fragments, and
streaming SSR slots directly in `NodeStore`. Register the companion
[`nativeview-web-html-web`](https://docs.rs/nativeview-web-html-web) crate via
`register_web_html_systems` to realize every table across live WASM DOM and SSR HTML.

**Rust-only crate:** `nativeview-web-html` provides Web and SSR-only `NodeStore` schemas and
`view!` builders ignored by native hosts, with no Swift, Kotlin, Dart, C++, or TypeScript
client bindings. For embedded browser content across all SDK languages, use
[`nativeview-webview`](https://nativeview.org/docs/modules/webview); for cross-platform UI
controls, see [Native OS Controls](https://nativeview.org/docs/guides/native-controls) and
[Language SDKs](https://nativeview.org/docs/sdks).

## Quick Start

```rust
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_web_html::{
    ClosedBy, DataAttrList, HtmlDataAttrs, HtmlSemantics, SemanticElement, StreamBoundary,
    StreamSlotRole,
};

fn main() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let dialog = tx.create();
    let slot = tx.create();
    tx.set_children(NodeId::ROOT, &[dialog, slot]);

    tx.edit::<HtmlSemantics>(dialog)
        .element(Some(SemanticElement::Dialog))
        .closed_by(Some(ClosedBy::Any))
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
}
```

## Platform Scope & Guides

| Target | Support |
| :--- | :--- |
| Web (WASM live DOM & SSR) | Full realization via `nativeview-web-html-web::register_web_html_systems` |
| Headless / Host Rust | Pure `NodeStore` tables and wire round-trips on every target |
| Native Desktop & Mobile | Schema-only; compiles portably and ignored by non-web renderers |

- Feature flag `view`: enables `RawHtml`, `StreamSlot`, `StreamBoundaryView`, and direct
  `nativeview-view` modifiers.
- Full app-developer guides: `packages/modules/web-html/docs/` (Overview, Getting Started &
  View Builders, Elements, Forms & Streaming SSR, Testing & Platform Scope).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
