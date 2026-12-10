<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-color-picker`

[![crates.io](https://img.shields.io/crates/v/nativeview-color-picker.svg)](https://crates.io/crates/nativeview-color-picker)
[![docs.rs](https://docs.rs/nativeview-color-picker/badge.svg)](https://docs.rs/nativeview-color-picker)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/color-picker) · [API Reference](https://docs.rs/nativeview-color-picker) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/color-picker)

Semantic native color picker primitive (`nv.color_picker`), packed RGBA8888 hex codec,
[`ColorPickerEvent`](https://docs.rs/nativeview-color-picker/latest/nativeview_color_picker/?search=ColorPickerEvent) ABI, shared policy, and optional layout hook for
[Native View Engine](https://docs.rs/nativeview).

Write a [`ColorPickerValue`](https://docs.rs/nativeview-color-picker/latest/nativeview_color_picker/?search=ColorPickerValue) row to any [`nativeview_store::NodeStore`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=NodeStore) node to render a
platform-native color swatch and picker dialog across Web (`<input type="color">`), macOS
(`NSColorWell`), iOS (`UIColorWell`), SwiftUI, Android Views & Compose, Windows (`ChooseColorW`),
Linux GTK4, Qt, Flutter, and Skia. Enable `feature = "layout"` for `ColorPickerMeasureHook`.

# Quickstart

```rust
use nativeview_color_picker::{ColorPicker, ColorPickerValue, format_hex_rgb, parse_hex_color};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

let mut store = NodeStore::new();
let mut tx = store.tx();
let node = tx.create();
tx.set_children(NodeId::ROOT, &[node]);
ColorPickerValue {
    value: Rgba::rgb(0x25, 0x63, 0xEB),
    supports_alpha: false,
    disabled: false,
    label: "Accent color".to_owned(),
    tint: None,
}
.write(&mut tx, node);
tx.commit_into(&mut ChangeSet::default());

let row = store.try_row::<ColorPicker>(node).expect("color picker row");
let mut buf = [0u8; 7];
assert_eq!(format_hex_rgb(row.value(), &mut buf), "#2563eb");
assert_eq!(parse_hex_color("#2563EB"), Some(Rgba::rgb(0x25, 0x63, 0xEB)));
```

See `docs/index.mdx` for full guides on alpha handling, `Change` vs. `Commit` events,
`ColorPickerMeasureHook`, and platform behavior.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
