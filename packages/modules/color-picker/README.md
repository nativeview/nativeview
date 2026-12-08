# `nativeview-color-picker`

Semantic color picker primitive (`nv.color_picker`) for Native View Engine.

This crate defines the `ColorPicker` node table, the `ColorPickerEvent` ABI (`Change` and `Commit`), zero-allocation hex color formatting and parsing (`format_hex_rgb`, `format_hex_rgba`, `parse_hex_color`), shared default geometry and light/dark colors (`policy::COLOR_PICKER_POLICY`), and an opt-in layout measure hook (`ColorPickerMeasureHook` behind `feature = "layout"`).

## Usage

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
