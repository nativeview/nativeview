<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-checkbox`

[![crates.io](https://img.shields.io/crates/v/nativeview-checkbox.svg)](https://crates.io/crates/nativeview-checkbox)
[![docs.rs](https://docs.rs/nativeview-checkbox/badge.svg)](https://docs.rs/nativeview-checkbox)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/checkbox) · [API Reference](https://docs.rs/nativeview-checkbox) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/checkbox)

Tri-state native checkbox primitive (`nv.checkbox`) for
[Native View Engine](https://docs.rs/nativeview).

`nativeview-checkbox` defines the [`Checkbox`](https://docs.rs/nativeview-checkbox/latest/nativeview_checkbox/?search=Checkbox) node table (`state`, `disabled`, `label`,
`tint`), the [`CheckboxState`](https://docs.rs/nativeview-checkbox/latest/nativeview_checkbox/?search=CheckboxState) tri-state enum (`Unchecked`, `Checked`, `Indeterminate`),
shared cross-host geometry and color defaults in [`policy`](https://docs.rs/nativeview-checkbox/latest/nativeview_checkbox/?search=policy), and the opt-in
`CheckboxMeasureHook` (`feature = "layout"`).

## Quickstart

```rust
use nativeview_checkbox::{Checkbox, CheckboxState, CheckboxValue};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

fn main() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);

    CheckboxValue {
        state: CheckboxState::Indeterminate,
        disabled: false,
        label: "Select all".to_owned(),
        tint: Some(Rgba::rgb(37, 99, 235)),
    }
    .write(&mut tx, node);
    tx.commit_into(&mut ChangeSet::default());

    let row = store.try_row::<Checkbox>(node).expect("checkbox row");
    assert_eq!(row.state(), CheckboxState::Indeterminate);
    assert_eq!(row.state().as_aria_str(), "mixed");
    assert_eq!(row.state().toggled(), CheckboxState::Checked);
    assert!(!row.disabled());
    assert_eq!(row.label(), "Select all");
    assert_eq!(row.tint(), Some(Rgba::rgb(37, 99, 235)));
}
```

## Platform Support

Supported across macOS (AppKit `NSButton` / SwiftUI `Toggle`), iOS (UIKit / SwiftUI SF Symbol
`Button`), Android (`CheckBox` / Jetpack Compose `TriStateCheckbox`), Windows (Win32
`BS_3STATE` / Direct2D fallback), Linux (GTK4 `GtkCheckButton`, Qt Widgets `QCheckBox`, Qt
Quick `QQuickPaintedItem`), Web (`<input type="checkbox">` with ARIA and IDL sync), Flutter
(Material `Checkbox` overlay / `Canvas` fallback), Skia, and headless `NodeStore` tests.

See the [Checkbox Guide](https://nativeview.org/docs/modules/checkbox) (`docs/index.mdx`) for
`view!` integration (`NativeCheckbox`), accessibility rules, `CheckboxMeasureHook`, host
registration, and troubleshooting.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
