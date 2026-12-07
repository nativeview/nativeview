# `nativeview-date-picker`

Pure-spec capability module defining the `nv.date_picker` node table (`DatePicker`), packed `YYYYMMDD` civil date calendar math and ISO-8601 formatting/parsing (`pack_date`, `unpack_date`, `format_iso_date`, `parse_iso_date`, `clamp_date`, `add_days_packed`, `add_months_packed`), `DatePickerEvent` (`Change`), cross-host `DATE_PICKER_POLICY`, and opt-in zero-allocation `DatePickerMeasureHook` (`feature = "layout"`).

## Usage

```rust
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_date_picker::{
    DatePicker, DatePickerEvent, DatePickerEventBufExt, DatePickerValue, date_picker_event_value,
    format_iso_date, pack_date,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

let mut store = NodeStore::new();
let mut tx = store.tx();
let node = tx.create();
tx.set_children(NodeId::ROOT, &[node]);

let d = pack_date(2026, 12, 7).expect("valid date");
DatePickerValue {
    value: d,
    min: pack_date(2026, 1, 1).unwrap(),
    max: pack_date(2026, 12, 31).unwrap(),
    disabled: false,
    placeholder: "YYYY-MM-DD".to_owned(),
    label: "Start date".to_owned(),
    tint: None,
}
.write(&mut tx, node);
tx.edit::<DatePicker>(node).listen(DatePickerEvent::Change);
tx.commit_into(&mut ChangeSet::default());

let row = store.try_row::<DatePicker>(node).expect("date picker row");
let mut buf = [0u8; 10];
assert_eq!(format_iso_date(row.value(), &mut buf), Some("2026-12-07"));

let mut events = EventBatchBuf::new();
events.push_date_picker_change(SurfaceId::ROOT, node, TimestampUs(100), d);
let validated = events.as_validated();
assert_eq!(date_picker_event_value(&validated.get(0).unwrap()), Some(Some(d)));
```
