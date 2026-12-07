# `nativeview-select`

Pure-spec capability module defining the `nv.select` node table (`Select`), flat `SelectOptions` resource (`nv.res.select_options`), `SelectEvent` (`Change`), zero-allocation index encoding (`encode_select_index` / `decode_select_index`), cross-host `SELECT_POLICY`, and opt-in zero-allocation `SelectMeasureHook` (`feature = "layout"`).

## Usage

```rust
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_select::{
    Select, SelectEvent, SelectEventBufExt, SelectOptionItem, SelectOptions, SelectValue,
    read_select_options, select_event_index,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

let mut store = NodeStore::new();
let mut tx = store.tx();
let node = tx.create();
tx.set_children(NodeId::ROOT, &[node]);

SelectValue {
    options: Some(SelectOptions::new(vec![
        SelectOptionItem::new("us", "United States"),
        SelectOptionItem::new("de", "Germany"),
    ])),
    selected_index: 1,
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
assert_eq!(opts.len(), 2);
assert_eq!(opts.get(1).map(|o| o.label), Some("Germany"));

let mut events = EventBatchBuf::new();
events.push_select_change(SurfaceId::ROOT, node, TimestampUs(100), Some(0));
let validated = events.as_validated();
assert_eq!(select_event_index(&validated.get(0).unwrap()), Some(Some(0)));
```
