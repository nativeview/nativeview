<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-select`

[![crates.io](https://img.shields.io/crates/v/nativeview-select.svg)](https://crates.io/crates/nativeview-select)
[![docs.rs](https://docs.rs/nativeview-select/badge.svg)](https://docs.rs/nativeview-select)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/select) · [API Reference](https://docs.rs/nativeview-select) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/select)

Native dropdown / select picker schema (`nv.select`), flat [`SelectOptions`](https://docs.rs/nativeview-select/latest/nativeview_select/?search=SelectOptions) resource,
[`SelectEvent`](https://docs.rs/nativeview-select/latest/nativeview_select/?search=SelectEvent) ABI, shared [`policy::SELECT_POLICY`](https://docs.rs/nativeview-select/latest/nativeview_select/?search=policy%3A%3ASELECT_POLICY), and opt-in `SelectMeasureHook`
(`feature = "layout"`) for [Native View Engine](https://docs.rs/nativeview).

`nativeview-select` is a pure-spec capability module with zero backend or UI-kit dependencies.
Platform host adapters render native dropdowns across Web (`<select>`), macOS (`NSPopUpButton`),
iOS (`UIButton` + `UIMenu`), SwiftUI (`Menu`), Android (`Spinner` / Compose `ExposedDropdownMenuBox`),
Windows (`WC_COMBOBOXW`), Linux (`GtkDropDown`), Qt Widgets (`QComboBox`), Flutter (`DropdownButton`),
and paint-only Skia (`nativeview-select-skia`).

# Quickstart

```rust
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_select::{
    Select, SelectEvent, SelectEventBufExt, SelectIndex, SelectOptionItem, SelectOptions,
    SelectValue, read_select_options, select_event_index,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

let mut store = NodeStore::new();
let mut tx = store.tx();
let node = tx.create();
tx.set_children(NodeId::ROOT, &[node]);

let options = SelectOptions::new(vec![
    SelectOptionItem::new("us", "United States"),
    SelectOptionItem::new("de", "Germany"),
]);
SelectValue {
    sizing_labels: options.sizing_labels(),
    options: Some(options),
    selected_index: SelectIndex(1),
    placeholder: "Choose a country".to_owned(),
    disabled: false,
    label: "Country".to_owned(),
    tint: None,
}
.write(&mut tx, node);
tx.edit::<Select>(node).listen(SelectEvent::Change);
tx.commit_into(&mut ChangeSet::default());

let row = store.try_row::<Select>(node).expect("select row");
let opts = read_select_options(&store, row.options()).expect("options view");
assert_eq!(opts.get(1).map(|o| o.label), Some("Germany"));

let mut events = EventBatchBuf::new();
events.push_select_change(SurfaceId::ROOT, node, TimestampUs(100), Some(0));
let validated = events.as_validated();
assert_eq!(select_event_index(&validated.get(0).unwrap()), Some(Some(0)));
```

See the guides in `packages/modules/select/docs/` for `view!` integration (`NativeSelect`),
options and accessibility details, and headless testing.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
