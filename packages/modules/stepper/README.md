# `nativeview-stepper`

Standalone capability module defining the `nv.stepper` node table (`Stepper`), bounded/wrapping step helpers (`normalize_stepper_bounds`, `clamp_stepper_value`, `step_stepper_value`, `can_decrement`, `can_increment`, `resolve_stepper_nav_key`), `StepperEvent` (`Change`, `Commit`), cross-host `STEPPER_POLICY`, and opt-in `StepperMeasureHook` (`feature = "layout"`).

## Usage

```rust
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_stepper::{
    Stepper, StepperEvent, StepperEventBufExt, StepperValue, step_stepper_value,
    stepper_event_value,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

let mut store = NodeStore::new();
let mut tx = store.tx();
let node = tx.create();
tx.set_children(NodeId::ROOT, &[node]);

StepperValue {
    value: 2.0,
    min: 0.0,
    max: 10.0,
    step: 1.0,
    wraps: false,
    disabled: false,
    label: "Quantity".to_owned(),
    tint: None,
}
.write(&mut tx, node);
tx.edit::<Stepper>(node).listen(StepperEvent::Change);
tx.commit_into(&mut ChangeSet::default());

let row = store.try_row::<Stepper>(node).expect("stepper row");
let next = step_stepper_value(row.value(), row.min(), row.max(), row.step(), row.wraps(), 1)
    .expect("stepped value");
assert_eq!(next, 3.0);

let mut events = EventBatchBuf::new();
events.push_stepper_change(SurfaceId::ROOT, node, TimestampUs(100), next);
let validated = events.as_validated();
assert_eq!(
    stepper_event_value(&validated.get(0).unwrap()),
    Some((StepperEvent::Change, 3.0))
);
```
