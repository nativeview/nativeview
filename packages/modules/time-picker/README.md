# `nativeview-time-picker`

Standalone capability module defining the `nv.time_picker` node table (`TimePicker`), stack-only wall-clock time helpers (`pack_time`, `unpack_time`, `clamp_time`, `step_time_seconds`, `format_iso_time`, `format_display_time`, `parse_iso_time`), `TimePickerEvent` (`Change`), cross-host `TIME_PICKER_POLICY`, and opt-in `TimePickerMeasureHook` (`feature = "layout"`).

## Usage

```rust
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_time_picker::{
    TimePicker, TimePickerEvent, TimePickerEventBufExt, TimePickerValue, format_iso_time,
    pack_time, time_picker_event_value,
};

let mut store = NodeStore::new();
let mut tx = store.tx();
let node = tx.create();
tx.set_children(NodeId::ROOT, &[node]);

let t = pack_time(14, 30, 0).expect("valid time");
TimePickerValue {
    value: t,
    min: pack_time(9, 0, 0).unwrap(),
    max: pack_time(17, 0, 0).unwrap(),
    step_seconds: 60,
    use_24h: true,
    disabled: false,
    placeholder: "HH:MM".to_owned(),
    label: "Meeting time".to_owned(),
    tint: None,
}
.write(&mut tx, node);
tx.edit::<TimePicker>(node).listen(TimePickerEvent::Change);
tx.commit_into(&mut ChangeSet::default());

let row = store.try_row::<TimePicker>(node).expect("time picker row");
let mut buf = [0u8; 8];
assert_eq!(format_iso_time(row.value(), false, &mut buf), Some("14:30"));

let mut events = EventBatchBuf::new();
events.push_time_picker_change(SurfaceId::ROOT, node, TimestampUs(100), t);
let validated = events.as_validated();
assert_eq!(time_picker_event_value(&validated.get(0).unwrap()), Some(Some(t)));
```
