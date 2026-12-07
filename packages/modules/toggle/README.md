<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-toggle`

[![crates.io](https://img.shields.io/crates/v/nativeview-toggle.svg)](https://crates.io/crates/nativeview-toggle)
[![docs.rs](https://docs.rs/nativeview-toggle/badge.svg)](https://docs.rs/nativeview-toggle)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-toggle) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/toggle)

Semantic toggle switch schema (`nv.toggle`) for [Native View Engine](https://docs.rs/nativeview).

`nativeview-toggle` is a pure-spec capability module with zero backend or UI-kit dependencies.
It defines the [`Toggle`](https://docs.rs/nativeview-toggle/latest/nativeview_toggle/?search=Toggle) word table (`#[derive(NvTable)]`) and [`ToggleValue`](https://docs.rs/nativeview-toggle/latest/nativeview_toggle/?search=ToggleValue) authoring
struct consumed by the Skia, Web, Apple, Android, GTK, Qt, Windows, and Flutter host leaves.
Carrying `label` and `tint` directly on the published row lets native widget lowerers read every
toggle property in O(1) and skip synthetic fallback children.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-toggle-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-toggle-light.svg">
  <img alt="nativeview-toggle Switch, Checkbox, and Radio Styles" src="https://nativeview.org/assets/docs/module-toggle-light.svg">
</picture>

## Quick Start

Author a [`Toggle`](https://docs.rs/nativeview-toggle/latest/nativeview_toggle/?search=Toggle) row into a `NodeStore` using [`ToggleValue`](https://docs.rs/nativeview-toggle/latest/nativeview_toggle/?search=ToggleValue) and read it back via the
generated typed row handle:

```rust
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_toggle::{Toggle, ToggleValue};

let mut store = NodeStore::new();
let mut tx = store.tx();
let node = tx.create();
tx.set_children(NodeId::ROOT, &[node]);

ToggleValue {
    checked: true,
    disabled: false,
    label: "Airplane Mode".to_owned(),
    tint: Some(Rgba::rgb(52, 199, 89)),
}
.write(&mut tx, node);
tx.commit_into(&mut ChangeSet::default());

let row = store.try_row::<Toggle>(node).expect("toggle row");
assert!(row.checked());
assert!(!row.disabled());
assert_eq!(row.label(), "Airplane Mode");
assert_eq!(row.tint(), Some(Rgba::rgb(52, 199, 89)));
```

## Key Types

- [`Toggle`](https://docs.rs/nativeview-toggle/latest/nativeview_toggle/?search=Toggle) — published sparse `nv.toggle` table schema with `checked`, `disabled`, `label`,
  and optional `tint` columns.
- [`ToggleValue`](https://docs.rs/nativeview-toggle/latest/nativeview_toggle/?search=ToggleValue) — ergonomic owned value struct for writing a complete [`Toggle`](https://docs.rs/nativeview-toggle/latest/nativeview_toggle/?search=Toggle) row in a
  single `Transaction` call.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
