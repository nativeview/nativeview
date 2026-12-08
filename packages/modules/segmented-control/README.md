# `nativeview-segmented-control`

Semantic segmented control primitive (`nv.segmented_control`) for Native View Engine.

This crate defines the `SegmentedControl` node table, the flat `SegmentedOptions` resource, the `SegmentedControlEvent` ABI, shared default geometry and light/dark colors (`policy::SEGMENTED_CONTROL_POLICY`), and an opt-in layout measure hook (`SegmentedControlMeasureHook` behind `feature = "layout"`).

## Usage

```rust
use nativeview_segmented_control::{
    SegmentOptionItem, SegmentedControl, SegmentedControlValue, SegmentedOptions,
    read_segmented_options,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

let mut store = NodeStore::new();
let mut tx = store.tx();
let node = tx.create();
tx.set_children(NodeId::ROOT, &[node]);
SegmentedControlValue {
    options: Some(SegmentedOptions::new(vec![
        SegmentOptionItem::new("day", "Day"),
        SegmentOptionItem::new("week", "Week"),
        SegmentOptionItem::new("month", "Month"),
    ])),
    selected_index: 1,
    disabled: false,
    label: "Calendar view".to_owned(),
    tint: None,
}
.write(&mut tx, node);
tx.commit_into(&mut ChangeSet::default());

let row = store.try_row::<SegmentedControl>(node).expect("segmented control row");
let opts = read_segmented_options(&store, row.options()).expect("options resource");
assert_eq!(opts.get(row.selected_index() as usize).unwrap().label, "Week");
```
