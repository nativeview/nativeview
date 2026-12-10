<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-toggle`

[![crates.io](https://img.shields.io/crates/v/nativeview-toggle.svg)](https://crates.io/crates/nativeview-toggle)
[![docs.rs](https://docs.rs/nativeview-toggle/badge.svg)](https://docs.rs/nativeview-toggle)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/toggle) · [API Reference](https://docs.rs/nativeview-toggle) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/toggle)

Semantic switch and toggle schema (`nv.toggle`) for [Native View Engine](https://docs.rs/nativeview).

`nativeview-toggle` defines the [`Toggle`](https://docs.rs/nativeview-toggle/latest/nativeview_toggle/?search=Toggle) sparse table, [`ToggleValue`](https://docs.rs/nativeview-toggle/latest/nativeview_toggle/?search=ToggleValue) authoring struct,
single-source default capsule geometry ([`TOGGLE_CAPSULE_WIDTH`](https://docs.rs/nativeview-toggle/latest/nativeview_toggle/?search=TOGGLE_CAPSULE_WIDTH), [`TOGGLE_CAPSULE_HEIGHT`](https://docs.rs/nativeview-toggle/latest/nativeview_toggle/?search=TOGGLE_CAPSULE_HEIGHT)),
and optional `ToggleMeasureHook` (behind the `layout` feature) consumed by the Apple
(`NSSwitch`/`UISwitch`/SwiftUI/WidgetKit), Android (`Switch`/Compose/`RemoteViews`), Web
(`<input type="checkbox" role="switch">`), Skia, GTK4 (`GtkSwitch`), Qt, Windows, and Flutter
host leaves.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-toggle-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-toggle-light.svg">
  <img alt="nativeview-toggle Switch, Checkbox, and Radio Styles" src="https://nativeview.org/assets/docs/module-toggle-light.svg">
</picture>

## Quickstart

```rust
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_toggle::{Toggle, ToggleValue};

fn main() {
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
}
```

## Platforms & Guides

Standalone `nv.toggle` nodes (no visual children) lower to native OS switches on macOS, iOS,
Android, Compose, Web, GTK4, Qt, Windows, Flutter, and Skia; nodes with visual children defer
rendering to their child tree while keeping accessibility state synced. See the
[Toggle module guide](https://nativeview.org/docs/modules/toggle) for recipes, intrinsic layout
sizing, host registration, and headless testing.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
