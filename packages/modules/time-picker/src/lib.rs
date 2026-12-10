//! Native wall-clock time picker primitive (`nv.time_picker`) for
//! [Native View Engine](https://docs.rs/nativeview).
//!
//! `nativeview-time-picker` defines the [`TimePicker`] node table (`0..=86_399` seconds since
//! midnight, `TIME_NONE = -1`), stack-only wall-clock formatting/parsing/stepping helpers,
//! [`TimePickerEvent::Change`] ABI, cross-host [`policy::TIME_PICKER_POLICY`] defaults, and the
//! opt-in `TimePickerMeasureHook` (`feature = "layout"`).
//!
//! # Quickstart
//!
//! ```rust
//! use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
//! use nativeview_store::{ChangeSet, NodeId, NodeStore};
//! use nativeview_time_picker::{
//!     TimePicker, TimePickerEvent, TimePickerEventBufExt, TimePickerValue, format_iso_time,
//!     pack_time, time_picker_event_value,
//! };
//!
//! fn main() {
//!     let mut store = NodeStore::new();
//!     let mut tx = store.tx();
//!     let node = tx.create();
//!     tx.set_children(NodeId::ROOT, &[node]);
//!
//!     let t = pack_time(14, 30, 0).expect("valid time");
//!     TimePickerValue {
//!         value: t,
//!         min: pack_time(9, 0, 0).expect("valid min"),
//!         max: pack_time(17, 0, 0).expect("valid max"),
//!         step_seconds: 60,
//!         use_24h: true,
//!         disabled: false,
//!         placeholder: "HH:MM".to_owned(),
//!         label: "Meeting time".to_owned(),
//!         tint: None,
//!     }
//!     .write(&mut tx, node);
//!     tx.edit::<TimePicker>(node).listen(TimePickerEvent::Change);
//!     tx.commit_into(&mut ChangeSet::default());
//!
//!     let row = store.try_row::<TimePicker>(node).expect("time picker row");
//!     let mut buf = [0u8; 8];
//!     assert_eq!(format_iso_time(row.value(), false, &mut buf), Some("14:30"));
//!
//!     let mut events = EventBatchBuf::new();
//!     events.push_time_picker_change(SurfaceId::ROOT, node, TimestampUs(100), t);
//!     let validated = events.as_validated();
//!     assert_eq!(time_picker_event_value(&validated.get(0).unwrap()), Some(Some(t)));
//! }
//! ```
//!
//! # Platform Support
//!
//! Platform leaves render `<input type="time">` on Web, `NSDatePicker` on macOS, `UIDatePicker`
//! on iOS/visionOS, `TimePickerDialog` on Android Views, Material 3 `TimePicker` on Jetpack
//! Compose, `SysDateTimePick32` (+ Direct2D fallback) on Windows, `GtkSpinButton` + AM/PM toggle
//! on GTK4, `QTimeEdit` / `QQuickPaintedItem` on Qt, `showTimePicker` on Flutter, and a painted
//! trigger box with keyboard/pointer helpers on Skia. See the full guide in `docs/index.mdx`.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}
}

#[cfg(feature = "layout")]
pub mod layout_hooks;
pub mod policy;
mod types;

use nativeview_abi::{
    EventBatchBuf, EventFlags, Key64, NodeId, SurfaceId, TimestampUs, ValidatedEvent,
};
use nativeview_store::{NvTable, Rgba, Str};

#[cfg(feature = "layout")]
pub use layout_hooks::TimePickerMeasureHook;
pub use types::{
    DEFAULT_STEP_SECONDS, MAX_TIME_SECONDS, TIME_NONE, TIME_PAYLOAD_NONE, TimePickerEvent,
    clamp_time, decode_time_payload, encode_time_payload, format_display_time, format_iso_time,
    normalize_step_seconds, normalize_time_bounds, pack_time, parse_iso_time, shows_seconds,
    step_time_seconds, unpack_time,
};

/// Semantic native time picker node table (`nv.time_picker`).
#[derive(NvTable)]
#[nv_table(
    name = "nv.time_picker",
    storage = "sparse",
    flags = "publish",
    priority = 100,
    events = TimePickerEvent
)]
pub struct TimePicker {
    /// Selected wall-clock time in seconds since midnight (`0..=86_399`, `-1` = unset).
    #[effect(paint, semantics)]
    #[default(-1)]
    pub value: i32,
    /// Minimum selectable wall-clock time in seconds since midnight (`-1` = unbounded).
    #[effect(paint, semantics)]
    #[default(-1)]
    pub min: i32,
    /// Maximum selectable wall-clock time in seconds since midnight (`-1` = unbounded).
    #[effect(paint, semantics)]
    #[default(-1)]
    pub max: i32,
    /// Step interval in seconds (`60` = 1-minute steps; `0` normalized to `60`; non-minute steps
    /// where `normalized % 60 != 0` show seconds).
    #[effect(measure, paint, semantics)]
    #[default(60)]
    pub step_seconds: u32,
    /// Whether to display time using a 24-hour clock (`true`) or 12-hour clock (`false`).
    #[effect(measure, paint, semantics)]
    pub use_24h: bool,
    /// Whether user interaction is disabled.
    #[effect(paint, semantics)]
    pub disabled: bool,
    /// Placeholder text displayed when `value == TIME_NONE`.
    #[effect(measure, paint, semantics)]
    pub placeholder: Str,
    /// Accessible fallback label attached directly to the time picker row.
    #[effect(paint, semantics)]
    pub label: Str,
    /// Optional custom accent tint color.
    #[effect(paint)]
    pub tint: Option<Rgba>,
}

/// Decodes a [`ValidatedEvent`] targeting [`TimePicker::KEY`] as:
/// - `Some(None)` when cleared (`payload[0] == TIME_PAYLOAD_NONE`),
/// - `Some(Some(secs))` for valid wall-clock seconds (`0..=86_399`),
/// - `None` if the event is not a [`TimePickerEvent`] or carries a corrupt time payload.
#[inline]
pub fn time_picker_event_value(ev: &ValidatedEvent<'_>) -> Option<Option<i32>> {
    let _kind = ev.as_event::<TimePickerEvent>(TimePicker::KEY)?;
    let decoded = decode_time_payload(ev.payload()[0])?;
    Some((decoded != TIME_NONE).then_some(decoded))
}

/// Extension helpers for emitting [`TimePickerEvent`] records into an [`EventBatchBuf`].
pub trait TimePickerEventBufExt {
    /// Appends a [`TimePickerEvent::Change`] event carrying `secs` (`TIME_NONE` = cleared) in
    /// `payload[0]`.
    fn push_time_picker_change(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        secs: i32,
    );
}

impl TimePickerEventBufExt for EventBatchBuf {
    #[inline]
    fn push_time_picker_change(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        secs: i32,
    ) {
        self.push_event(nativeview_abi::TableEventInput { table: TimePicker::KEY, surface, node, timestamp, flags: EventFlags::EMPTY, payload: [encode_time_payload(secs), 0, 0, 0, 0, 0] }, TimePickerEvent::Change, &[]);
    }
}

const _: () = assert!(TimePicker::DESC.key.0 == Key64::of("nv.time_picker").0);
const _: () = assert!(TimePicker::DESC.fields.len() == 9);
const _: () = assert!(core::mem::size_of::<TimePickerEvent>() == 1);

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeStore};

    #[test]
    fn time_picker_table_defaults_roundtrip_and_events() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let def_n = tx.create();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[def_n, n]);
        let _ = tx.edit::<TimePicker>(def_n);
        TimePickerValue {
            value: 52_200,
            min: 32_400,
            max: 61_200,
            step_seconds: 15,
            use_24h: true,
            disabled: true,
            placeholder: "Select time".to_owned(),
            label: "Alarm".to_owned(),
            tint: Some(Rgba::rgb(37, 99, 235)),
        }
        .write(&mut tx, n);
        tx.commit_into(&mut ChangeSet::default());

        let def_row = store.try_row::<TimePicker>(def_n).expect("default row");
        assert_eq!(def_row.value(), TIME_NONE);
        assert_eq!(def_row.min(), TIME_NONE);
        assert_eq!(def_row.max(), TIME_NONE);
        assert_eq!(def_row.step_seconds(), 60);
        assert!(!def_row.use_24h());
        assert!(!def_row.disabled());
        assert_eq!(def_row.placeholder(), "");
        assert_eq!(def_row.label(), "");
        assert_eq!(def_row.tint(), None);

        let row = store.try_row::<TimePicker>(n).expect("written row");
        assert_eq!(row.value(), 52_200);
        assert_eq!(row.min(), 32_400);
        assert_eq!(row.max(), 61_200);
        assert_eq!(row.step_seconds(), 15);
        assert!(row.use_24h());
        assert!(row.disabled());
        assert_eq!(row.placeholder(), "Select time");
        assert_eq!(row.label(), "Alarm");
        assert_eq!(row.tint(), Some(Rgba::rgb(37, 99, 235)));

        let mut batch = EventBatchBuf::new();
        batch.push_time_picker_change(SurfaceId::ROOT, n, TimestampUs(10), 0);
        batch.push_time_picker_change(SurfaceId::ROOT, n, TimestampUs(15), 52_200);
        batch.push_time_picker_change(SurfaceId::ROOT, n, TimestampUs(20), TIME_NONE);
        batch.push_event(nativeview_abi::TableEventInput { table: TimePicker::KEY, surface: SurfaceId::ROOT, node: n, timestamp: TimestampUs(30), flags: EventFlags::EMPTY, payload: [90_000, 0, 0, 0, 0, 0] }, TimePickerEvent::Change, &[]);
        let validated = batch.as_validated();
        assert_eq!(time_picker_event_value(&validated.get(0).unwrap()), Some(Some(0)));
        assert_eq!(time_picker_event_value(&validated.get(1).unwrap()), Some(Some(52_200)));
        assert_eq!(time_picker_event_value(&validated.get(2).unwrap()), Some(None));
        assert_eq!(time_picker_event_value(&validated.get(3).unwrap()), None);
    }

    #[test]
    fn time_math_iso_display_codec_and_bounds_edge_cases() {
        assert_eq!(pack_time(0, 0, 0), Some(0));
        assert_eq!(pack_time(23, 59, 59), Some(MAX_TIME_SECONDS));
        assert_eq!(pack_time(24, 0, 0), None);
        assert_eq!(pack_time(12, 60, 0), None);
        assert_eq!(pack_time(12, 0, 60), None);

        assert_eq!(unpack_time(TIME_NONE), None);
        assert_eq!(unpack_time(-5), None);
        assert_eq!(unpack_time(86_400), None);
        assert_eq!(unpack_time(0), Some((0, 0, 0)));
        assert_eq!(unpack_time(MAX_TIME_SECONDS), Some((23, 59, 59)));
        assert_eq!(unpack_time(52_245), Some((14, 30, 45)));

        assert_eq!(normalize_step_seconds(0), 60);
        assert_eq!(normalize_step_seconds(15), 15);
        assert!(!shows_seconds(0));
        assert!(!shows_seconds(60));
        assert!(!shows_seconds(120));
        assert!(shows_seconds(30));
        assert!(shows_seconds(90));
        assert!(shows_seconds(1));

        // Bounds normalization & clamping.
        assert_eq!(normalize_time_bounds(61_200, 32_400), (32_400, 61_200));
        assert_eq!(normalize_time_bounds(90_000, 61_200), (TIME_NONE, 61_200));
        assert_eq!(clamp_time(0, 32_400, 61_200), 32_400);
        assert_eq!(clamp_time(80_000, 32_400, 61_200), 61_200);
        assert_eq!(clamp_time(45_000, 61_200, 32_400), 45_000);
        assert_eq!(clamp_time(TIME_NONE, 32_400, 61_200), TIME_NONE);

        // Stepping & boundary behavior.
        assert_eq!(step_time_seconds(TIME_NONE, 32_400, 61_200, 60, 1), Some(32_400));
        assert_eq!(step_time_seconds(TIME_NONE, TIME_NONE, TIME_NONE, 60, 1), Some(0));
        assert_eq!(step_time_seconds(32_400, 32_400, 61_200, 0, 1), Some(32_460));
        assert_eq!(step_time_seconds(32_400, 32_400, 61_200, 60, -1), None);
        assert_eq!(step_time_seconds(61_200, 32_400, 61_200, 60, 1), None);
        assert_eq!(step_time_seconds(61_170, 32_400, 61_200, 60, 1), Some(61_200));
        assert_eq!(step_time_seconds(52_200, TIME_NONE, TIME_NONE, 60, 0), None);
        assert_eq!(step_time_seconds(MAX_TIME_SECONDS, TIME_NONE, TIME_NONE, 60, 1), None);
        assert_eq!(step_time_seconds(0, TIME_NONE, TIME_NONE, 60, -1), None);

        // ISO formatting & parsing.
        let mut iso = [0u8; 8];
        assert_eq!(format_iso_time(0, false, &mut iso), Some("00:00"));
        assert_eq!(format_iso_time(0, true, &mut iso), Some("00:00:00"));
        assert_eq!(format_iso_time(52_245, false, &mut iso), Some("14:30"));
        assert_eq!(format_iso_time(52_245, true, &mut iso), Some("14:30:45"));
        assert_eq!(format_iso_time(TIME_NONE, false, &mut iso), None);

        assert_eq!(parse_iso_time("00:00"), Some(0));
        assert_eq!(parse_iso_time("00:00:00"), Some(0));
        assert_eq!(parse_iso_time("14:30"), Some(52_200));
        assert_eq!(parse_iso_time("14:30:45"), Some(52_245));
        assert_eq!(parse_iso_time("23:59:59"), Some(MAX_TIME_SECONDS));
        assert_eq!(parse_iso_time("24:00"), None);
        assert_eq!(parse_iso_time("12:60"), None);
        assert_eq!(parse_iso_time("12:00:60"), None);
        assert_eq!(parse_iso_time("12:00 "), None);
        assert_eq!(parse_iso_time(""), None);

        // Display formatting (12h & 24h, with and without seconds).
        let mut disp = [0u8; 11];
        assert_eq!(format_display_time(0, false, false, &mut disp), Some("12:00 AM"));
        assert_eq!(format_display_time(0, true, false, &mut disp), Some("00:00"));
        assert_eq!(format_display_time(3_905, false, true, &mut disp), Some("1:05:05 AM"));
        assert_eq!(format_display_time(43_200, false, false, &mut disp), Some("12:00 PM"));
        assert_eq!(format_display_time(52_245, false, true, &mut disp), Some("2:30:45 PM"));
        assert_eq!(format_display_time(MAX_TIME_SECONDS, false, true, &mut disp), Some("11:59:59 PM"));
        assert_eq!(format_display_time(MAX_TIME_SECONDS, true, true, &mut disp), Some("23:59:59"));
        assert_eq!(format_display_time(TIME_NONE, false, false, &mut disp), None);

        // Payload codec.
        assert_eq!(encode_time_payload(0), 0);
        assert_eq!(encode_time_payload(MAX_TIME_SECONDS), MAX_TIME_SECONDS as u32);
        assert_eq!(encode_time_payload(TIME_NONE), TIME_PAYLOAD_NONE);
        assert_eq!(encode_time_payload(90_000), TIME_PAYLOAD_NONE);
        assert_eq!(decode_time_payload(TIME_PAYLOAD_NONE), Some(TIME_NONE));
        assert_eq!(decode_time_payload(0), Some(0));
        assert_eq!(decode_time_payload(MAX_TIME_SECONDS as u32), Some(MAX_TIME_SECONDS));
        assert_eq!(decode_time_payload(86_400), None);
    }
}
