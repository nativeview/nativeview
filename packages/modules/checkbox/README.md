# `nativeview-checkbox`

Pure-spec capability module defining the `nv.checkbox` node table (`Checkbox`), tri-state `CheckboxState` vocabulary (`Unchecked`, `Checked`, `Indeterminate`), cross-host `CHECKBOX_POLICY`, and opt-in zero-allocation `CheckboxMeasureHook` (`feature = "layout"`).

## Usage

```rust
use nativeview_checkbox::{Checkbox, CheckboxState, CheckboxValue};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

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
assert_eq!(row.label(), "Select all");
```
