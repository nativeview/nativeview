<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-date-picker`

[![crates.io](https://img.shields.io/crates/v/nativeview-date-picker.svg)](https://crates.io/crates/nativeview-date-picker)
[![docs.rs](https://docs.rs/nativeview-date-picker/badge.svg)](https://docs.rs/nativeview-date-picker)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/date-picker) · [API Reference](https://docs.rs/nativeview-date-picker) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/date-picker)

Native date picker primitive (`nv.date_picker`), packed `YYYYMMDD` Gregorian civil date math,
ISO-8601 formatting/parsing, [`DatePickerEvent`](https://docs.rs/nativeview-date-picker/latest/nativeview_date_picker/?search=DatePickerEvent) ABI, visual policy defaults, and opt-in
intrinsic layout measurement (`feature = "layout"`) for
[Native View Engine](https://docs.rs/nativeview).

## Quickstart

```rust
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_date_picker::{
    DatePicker, DatePickerEvent, DatePickerEventBufExt, DatePickerValue,
    date_picker_event_value, format_iso_date, pack_date,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

let mut store = NodeStore::new();
let mut tx = store.tx();
let node = tx.create();
tx.set_children(NodeId::ROOT, &[node]);

let date = pack_date(2026, 12, 7).expect("valid date");
DatePickerValue {
    value: date,
    min: pack_date(2026, 1, 1).expect("valid min"),
    max: pack_date(2026, 12, 31).expect("valid max"),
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
events.push_date_picker_change(SurfaceId::ROOT, node, TimestampUs(100), date);
let validated = events.as_validated();
assert_eq!(date_picker_event_value(&validated.get(0).unwrap()), Some(Some(date)));
```

Supported across Web (`<input type="date">`), macOS AppKit (`NSDatePicker`), iOS UIKit
(`UIDatePicker`), SwiftUI (`DatePicker`), Android Views (`DatePickerDialog`), Jetpack Compose
(Material 3 `DatePickerDialog`), Windows (`SysDateTimePick32` / Direct2D), Linux GTK4
(`GtkCalendar`), Qt Widgets (`QDateEdit`) / Qt Quick, Flutter (`showDatePicker`), and Skia.
See the [Date Picker guide](https://nativeview.org/docs/modules/date-picker) for platform details,
bounds clamping, and layout recipes.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
