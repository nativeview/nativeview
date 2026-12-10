<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-time-picker`

[![crates.io](https://img.shields.io/crates/v/nativeview-time-picker.svg)](https://crates.io/crates/nativeview-time-picker)
[![docs.rs](https://docs.rs/nativeview-time-picker/badge.svg)](https://docs.rs/nativeview-time-picker)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/time-picker) · [API Reference](https://docs.rs/nativeview-time-picker) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/time-picker)

Native wall-clock time picker primitive (`nv.time_picker`) for
[Native View Engine](https://docs.rs/nativeview).

`nativeview-time-picker` defines the [`TimePicker`](https://docs.rs/nativeview-time-picker/latest/nativeview_time_picker/?search=TimePicker) node table (`0..=86_399` seconds since
midnight, `TIME_NONE = -1`), stack-only wall-clock formatting/parsing/stepping helpers,
[`TimePickerEvent::Change`](https://docs.rs/nativeview-time-picker/latest/nativeview_time_picker/?search=TimePickerEvent%3A%3AChange) ABI, cross-host [`policy::TIME_PICKER_POLICY`](https://docs.rs/nativeview-time-picker/latest/nativeview_time_picker/?search=policy%3A%3ATIME_PICKER_POLICY) defaults, and the
opt-in `TimePickerMeasureHook` (`feature = "layout"`).

# Quickstart

```rust
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_time_picker::{
    TimePicker, TimePickerEvent, TimePickerEventBufExt, TimePickerValue, format_iso_time,
    pack_time, time_picker_event_value,
};

fn main() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);

    let t = pack_time(14, 30, 0).expect("valid time");
    TimePickerValue {
        value: t,
        min: pack_time(9, 0, 0).expect("valid min"),
        max: pack_time(17, 0, 0).expect("valid max"),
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
}
```

# Platform Support

Platform leaves render `<input type="time">` on Web, `NSDatePicker` on macOS, `UIDatePicker`
on iOS/visionOS, `TimePickerDialog` on Android Views, Material 3 `TimePicker` on Jetpack
Compose, `SysDateTimePick32` (+ Direct2D fallback) on Windows, `GtkSpinButton` + AM/PM toggle
on GTK4, `QTimeEdit` / `QQuickPaintedItem` on Qt, `showTimePicker` on Flutter, and a painted
trigger box with keyboard/pointer helpers on Skia. See the full guide in `docs/index.mdx`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
