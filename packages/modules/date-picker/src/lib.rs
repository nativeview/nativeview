//! Native date picker primitive (`nv.date_picker`), packed `YYYYMMDD` Gregorian civil date math,
//! ISO-8601 formatting/parsing, [`DatePickerEvent`] ABI, visual policy defaults, and opt-in
//! intrinsic layout measurement (`feature = "layout"`) for
//! [Native View Engine](https://docs.rs/nativeview).
//!
//! ## Quickstart
//!
//! ```rust
//! use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
//! use nativeview_date_picker::{
//!     DatePicker, DatePickerEvent, DatePickerEventBufExt, DatePickerValue,
//!     date_picker_event_value, format_iso_date, pack_date,
//! };
//! use nativeview_store::{ChangeSet, NodeId, NodeStore};
//!
//! let mut store = NodeStore::new();
//! let mut tx = store.tx();
//! let node = tx.create();
//! tx.set_children(NodeId::ROOT, &[node]);
//!
//! let date = pack_date(2026, 12, 7).expect("valid date");
//! DatePickerValue {
//!     value: date,
//!     min: pack_date(2026, 1, 1).expect("valid min"),
//!     max: pack_date(2026, 12, 31).expect("valid max"),
//!     disabled: false,
//!     placeholder: "YYYY-MM-DD".to_owned(),
//!     label: "Start date".to_owned(),
//!     tint: None,
//! }
//! .write(&mut tx, node);
//! tx.edit::<DatePicker>(node).listen(DatePickerEvent::Change);
//! tx.commit_into(&mut ChangeSet::default());
//!
//! let row = store.try_row::<DatePicker>(node).expect("date picker row");
//! let mut buf = [0u8; 10];
//! assert_eq!(format_iso_date(row.value(), &mut buf), Some("2026-12-07"));
//!
//! let mut events = EventBatchBuf::new();
//! events.push_date_picker_change(SurfaceId::ROOT, node, TimestampUs(100), date);
//! let validated = events.as_validated();
//! assert_eq!(date_picker_event_value(&validated.get(0).unwrap()), Some(Some(date)));
//! ```
//!
//! Supported across Web (`<input type="date">`), macOS AppKit (`NSDatePicker`), iOS UIKit
//! (`UIDatePicker`), SwiftUI (`DatePicker`), Android Views (`DatePickerDialog`), Jetpack Compose
//! (Material 3 `DatePickerDialog`), Windows (`SysDateTimePick32` / Direct2D), Linux GTK4
//! (`GtkCalendar`), Qt Widgets (`QDateEdit`) / Qt Quick, Flutter (`showDatePicker`), and Skia.
//! See the [Date Picker guide](https://nativeview.org/docs/modules/date-picker) for platform details,
//! bounds clamping, and layout recipes.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[cfg(feature = "layout")]
pub mod layout_hooks;
pub mod policy;
mod types;

use nativeview_abi::{
    EventBatchBuf, EventFlags, Key64, NodeId, SurfaceId, TimestampUs, ValidatedEvent,
};
use nativeview_store::{NvTable, Rgba, Str};

#[cfg(feature = "layout")]
pub use layout_hooks::DatePickerMeasureHook;
pub use types::{
    DATE_NONE, DatePickerEvent, MAX_YEAR, MIN_YEAR, add_days_packed, add_months_packed, clamp_date,
    days_from_civil, days_in_month, decode_date_payload, encode_date_payload, format_iso_date,
    is_leap_year, iso_weekday, normalize_date_bounds, pack_date, parse_iso_date, unpack_date,
};

/// Semantic native date picker node table (`nv.date_picker`).
#[derive(NvTable)]
#[nv_table(
    name = "nv.date_picker",
    storage = "sparse",
    flags = "publish",
    priority = 97,
    events = DatePickerEvent
)]
pub struct DatePicker {
    /// Selected civil date packed as `YYYYMMDD` (`0` = unset).
    #[effect(paint, semantics)]
    #[default(0)]
    pub value: i32,
    /// Minimum selectable civil date packed as `YYYYMMDD` (`0` = unbounded).
    #[effect(paint, semantics)]
    #[default(0)]
    pub min: i32,
    /// Maximum selectable civil date packed as `YYYYMMDD` (`0` = unbounded).
    #[effect(paint, semantics)]
    #[default(0)]
    pub max: i32,
    /// Whether user interaction is disabled.
    #[effect(paint, semantics)]
    pub disabled: bool,
    /// Placeholder text displayed when `value == 0`.
    #[effect(measure, paint, semantics)]
    pub placeholder: Str,
    /// Accessible fallback label attached directly to the date picker row.
    #[effect(paint, semantics)]
    pub label: Str,
    /// Optional custom accent tint color.
    #[effect(paint)]
    pub tint: Option<Rgba>,
}

/// Decodes a [`ValidatedEvent`] targeting [`DatePicker::KEY`] as:
/// - `Some(None)` when cleared (`payload[0] == 0`),
/// - `Some(Some(packed))` for a valid packed `YYYYMMDD` date,
/// - `None` if the event is not a [`DatePickerEvent`] or carries a corrupt date payload.
#[inline]
pub fn date_picker_event_value(ev: &ValidatedEvent<'_>) -> Option<Option<i32>> {
    let _kind = ev.as_event::<DatePickerEvent>(DatePicker::KEY)?;
    let decoded = decode_date_payload(ev.payload()[0])?;
    Some((decoded != DATE_NONE).then_some(decoded))
}

/// Extension helpers for emitting [`DatePickerEvent`] records into an [`EventBatchBuf`].
pub trait DatePickerEventBufExt {
    /// Appends a [`DatePickerEvent::Change`] event carrying `packed` (`0` = cleared) in `payload[0]`.
    fn push_date_picker_change(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        packed: i32,
    );
}

impl DatePickerEventBufExt for EventBatchBuf {
    #[inline]
    fn push_date_picker_change(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        packed: i32,
    ) {
        self.push_event(nativeview_abi::TableEventInput { table: DatePicker::KEY, surface, node, timestamp, flags: EventFlags::EMPTY, payload: [encode_date_payload(packed), 0, 0, 0, 0, 0] }, DatePickerEvent::Change, &[]);
    }
}

const _: () = assert!(DatePicker::DESC.key.0 == Key64::of("nv.date_picker").0);
const _: () = assert!(DatePicker::DESC.fields.len() == 7);
const _: () = assert!(core::mem::size_of::<DatePickerEvent>() == 1);

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeStore};

    #[test]
    fn date_picker_table_defaults_roundtrip_and_events() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let def_n = tx.create();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[def_n, n]);
        let _ = tx.edit::<DatePicker>(def_n);
        DatePickerValue {
            value: 20261207,
            min: 20260101,
            max: 20261231,
            disabled: true,
            placeholder: "Select date".to_owned(),
            label: "Birthday".to_owned(),
            tint: Some(Rgba::rgb(37, 99, 235)),
        }
        .write(&mut tx, n);
        tx.commit_into(&mut ChangeSet::default());

        let def_row = store.try_row::<DatePicker>(def_n).expect("default row");
        assert_eq!(def_row.value(), DATE_NONE);
        assert_eq!(def_row.min(), DATE_NONE);
        assert_eq!(def_row.max(), DATE_NONE);
        assert!(!def_row.disabled());
        assert_eq!(def_row.placeholder(), "");
        assert_eq!(def_row.label(), "");
        assert_eq!(def_row.tint(), None);

        let row = store.try_row::<DatePicker>(n).expect("written row");
        assert_eq!(row.value(), 20261207);
        assert_eq!(row.min(), 20260101);
        assert_eq!(row.max(), 20261231);
        assert!(row.disabled());
        assert_eq!(row.placeholder(), "Select date");
        assert_eq!(row.label(), "Birthday");
        assert_eq!(row.tint(), Some(Rgba::rgb(37, 99, 235)));

        let mut batch = EventBatchBuf::new();
        batch.push_date_picker_change(SurfaceId::ROOT, n, TimestampUs(10), 20261207);
        batch.push_date_picker_change(SurfaceId::ROOT, n, TimestampUs(20), DATE_NONE);
        batch.push_event(nativeview_abi::TableEventInput { table: DatePicker::KEY, surface: SurfaceId::ROOT, node: n, timestamp: TimestampUs(30), flags: EventFlags::EMPTY, payload: [20260230, 0, 0, 0, 0, 0] }, DatePickerEvent::Change, &[]);
        let validated = batch.as_validated();
        assert_eq!(date_picker_event_value(&validated.get(0).unwrap()), Some(Some(20261207)));
        assert_eq!(date_picker_event_value(&validated.get(1).unwrap()), Some(None));
        assert_eq!(date_picker_event_value(&validated.get(2).unwrap()), None);
    }

    #[test]
    fn calendar_math_iso_codec_and_bounds_edge_cases() {
        assert!(is_leap_year(2000));
        assert!(is_leap_year(2024));
        assert!(!is_leap_year(1900));
        assert!(!is_leap_year(2026));
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(days_in_month(2026, 13), 0);

        assert_eq!(pack_date(2024, 2, 29), Some(20240229));
        assert_eq!(pack_date(2026, 2, 29), None);
        assert_eq!(pack_date(0, 1, 1), None);
        assert_eq!(pack_date(10000, 1, 1), None);
        assert_eq!(unpack_date(0), None);
        assert_eq!(unpack_date(-20260101), None);
        assert_eq!(unpack_date(20260230), None);
        assert_eq!(unpack_date(20240229), Some((2024, 2, 29)));

        // Bounds normalization & clamping.
        assert_eq!(normalize_date_bounds(20261231, 20260101), (20260101, 20261231));
        assert_eq!(normalize_date_bounds(20260230, 20261231), (DATE_NONE, 20261231));
        assert_eq!(clamp_date(20250601, 20260101, 20261231), 20260101);
        assert_eq!(clamp_date(20270601, 20260101, 20261231), 20261231);
        assert_eq!(clamp_date(20260615, 20261231, 20260101), 20260615);
        assert_eq!(clamp_date(DATE_NONE, 20260101, 20261231), DATE_NONE);

        // Day and month arithmetic across leap years and month ends.
        assert_eq!(add_days_packed(20240228, 1), Some(20240229));
        assert_eq!(add_days_packed(20240229, 1), Some(20240301));
        assert_eq!(add_days_packed(20260101, -1), Some(20251231));
        assert_eq!(add_days_packed(10101, -1), None);
        assert_eq!(add_days_packed(99991231, 1), None);

        assert_eq!(add_months_packed(20240131, 1), Some(20240229));
        assert_eq!(add_months_packed(20260131, 1), Some(20260228));
        assert_eq!(add_months_packed(20260115, -1), Some(20251215));
        assert_eq!(add_months_packed(20261215, 1), Some(20270115));
        assert_eq!(add_months_packed(10115, -1), None);
        assert_eq!(add_months_packed(99991215, 1), None);

        // ISO formatting and parsing.
        let mut buf = [0u8; 10];
        assert_eq!(format_iso_date(20261207, &mut buf), Some("2026-12-07"));
        assert_eq!(format_iso_date(50304, &mut buf), Some("0005-03-04"));
        assert_eq!(format_iso_date(DATE_NONE, &mut buf), None);
        assert_eq!(parse_iso_date("2026-12-07"), Some(20261207));
        assert_eq!(parse_iso_date("0005-03-04"), Some(50304));
        assert_eq!(parse_iso_date("2026-02-29"), None);
        assert_eq!(parse_iso_date("2026/12/07"), None);
        assert_eq!(parse_iso_date(""), None);
        assert_eq!(parse_iso_date("2026-12-07 "), None);

        // Payload codec.
        assert_eq!(encode_date_payload(20261207), 20261207);
        assert_eq!(encode_date_payload(20260230), 0);
        assert_eq!(decode_date_payload(0), Some(DATE_NONE));
        assert_eq!(decode_date_payload(20261207), Some(20261207));
        assert_eq!(decode_date_payload(20260230), None);
        assert_eq!(decode_date_payload(u32::MAX), None);
    }
}

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}
}
