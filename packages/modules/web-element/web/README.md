# `nativeview-web-element-web`

Thin Web (`nativeview-backend-web`) leaf adapter rendering `nativeview-web-element` custom HTML tags and attributes across SSR and WASM DOM.

## Role & API

- Exports `WebElementWebSystem`, a `WebTableSystem` plugin for `WebElement` registered via `registry.register(WebElementWebSystem)`.

## Use an existing stylesheet

Register the same system in the browser and during server rendering. The classes in this example match selectors in an app-provided CSS file. The renderer includes them alongside the generated classes for the node.

```rust
use nativeview_backend_web::{SsrDocumentOptions, WebBackend};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_web_element::WebElement;
use nativeview_web_element_web::WebElementWebSystem;

let mut store = NodeStore::new();
let mut tx = store.tx();
let node = tx.create();
tx.set_children(NodeId::ROOT, &[node]);
tx.edit::<WebElement>(node).tag("section").classes("card is-ready");
tx.commit_into(&mut ChangeSet::default());

let mut web = WebBackend::new();
web.register_table_system(WebElementWebSystem);
let opts = SsrDocumentOptions::default().with_stylesheet_link("/assets/app.css");
let document = web.render_ssr_document(&store, &opts);
assert!(document.contains(r#"<link rel="stylesheet" href="/assets/app.css">"#));
assert!(document.contains(r#"class="nv card is-ready""#));
```

The order of class names does not determine precedence. Normal unlayered CSS overrides the layered rules generated from `TypedStyle`. Inline values, including non-default opacity and transforms, win over normal stylesheet rules. See the [cascade example](../docs/index.mdx#how-classes-combine-with-typedstyle).

## Invariants

- Leaf backend adapter only; `nativeview-backend-web` has zero dependency on `nativeview-web-element`.
- Rejects raw `<script>`/event-handler attribute injection on both SSR and WASM paths.

## Verification

```bash
cargo test -p nativeview-web-element-web
```
