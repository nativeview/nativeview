<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-web-element`

[![crates.io](https://img.shields.io/crates/v/nativeview-web-element.svg)](https://crates.io/crates/nativeview-web-element)
[![docs.rs](https://docs.rs/nativeview-web-element/badge.svg)](https://docs.rs/nativeview-web-element)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/web-element) · [API Reference](https://docs.rs/nativeview-web-element) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/web-element)

Custom HTML and Web Component tag interop (`WebElement`, `WebElementAttrs`) for Native View Engine.

Register `WebElementWebSystem` from `nativeview-web-element-web` on `WebTableRegistry` to
render HTML tags, CSS classes and sanitized attributes in the browser and during SSR.
Use `.classes("status-card is-idle")` to match an existing stylesheet. Omit `.tag(...)`
to keep the node's usual tag. Use `.classes("")` to clear the app's classes.

**Rust-only crate:** `nativeview-web-element` is a Web and SSR-only `NodeStore` escape hatch
ignored by native hosts and ships no Swift, Kotlin, Dart, C++, or TypeScript client bindings.
For embedded web content on native platforms across all SDK languages, use
[`nativeview-webview`](https://nativeview.org/docs/modules/webview); for TypeScript browser
host embedding, see [TypeScript SDK](https://nativeview.org/docs/sdks/typescript).

# Quickstart

```rust
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_web_element::{WebElement, WebElementAttrs};

fn main() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);

    let attrs = WebElementAttrs::from_pairs(vec![
        ("tone".into(), "info".into()),
        ("count".into(), "1".into()),
    ]);
    tx.edit::<WebElement>(node)
        .tag("nv-status-card")
        .classes("status-card is-idle")
        .attrs(Some(&attrs));

    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let row = store.try_row::<WebElement>(node).expect("WebElement row");
    assert_eq!(row.tag(), "nv-status-card");
    assert_eq!(row.classes(), "status-card is-idle");
    let view = store.resource::<WebElementAttrs>(row.attrs()).expect("attrs");
    assert_eq!(view.iter().collect::<Vec<_>>(), vec![("count", "1"), ("tone", "info")]);
}
```

# Platforms

- **Web (WASM DOM) & Web SSR:** rendered by `nativeview-web-element-web` (`WebElementWebSystem`).
- **Native / Skia / Flutter:** table rows compile and store cleanly in `NodeStore` and are
  ignored by non-Web backends.

See `packages/modules/web-element/docs/index.mdx` for full guides, ADR-019 ownership rules,
sanitization details, and the runnable showcase in `packages/modules/web-element/example/`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
