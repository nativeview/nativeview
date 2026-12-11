//! Semantic native color picker primitive (`nv.color_picker`), packed RGBA8888 hex codec,
//! [`ColorPickerEvent`] ABI, shared policy, and optional layout hook for
//! [Native View Engine](https://docs.rs/nativeview).
//!
//! Write a [`ColorPickerValue`] row to any [`nativeview_store::NodeStore`] node to render a
//! platform-native color swatch and picker dialog across Web (`<input type="color">`), macOS
//! (`NSColorWell`), iOS (`UIColorWell`), SwiftUI, Android Views & Compose, Windows (`ChooseColorW`),
//! Linux GTK4, Qt, Flutter, and Skia. Enable `feature = "layout"` for `ColorPickerMeasureHook`.
//!
//! # Quickstart
//!
//! ```rust
//! use nativeview_color_picker::{ColorPicker, ColorPickerValue, format_hex_rgb, parse_hex_color};
//! use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
//!
//! let mut store = NodeStore::new();
//! let mut tx = store.tx();
//! let node = tx.create();
//! tx.set_children(NodeId::ROOT, &[node]);
//! ColorPickerValue {
//!     value: Rgba::rgb(0x25, 0x63, 0xEB),
//!     supports_alpha: false,
//!     disabled: false,
//!     label: "Accent color".to_owned(),
//!     tint: None,
//! }
//! .write(&mut tx, node);
//! tx.commit_into(&mut ChangeSet::default());
//!
//! let row = store.try_row::<ColorPicker>(node).expect("color picker row");
//! let mut buf = [0u8; 7];
//! assert_eq!(format_hex_rgb(row.value(), &mut buf), "#2563eb");
//! assert_eq!(parse_hex_color("#2563EB"), Some(Rgba::rgb(0x25, 0x63, 0xEB)));
//! ```
//!
//! See `docs/index.mdx` for full guides on alpha handling, `Change` vs. `Commit` events,
//! `ColorPickerMeasureHook`, and platform behavior.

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
pub use layout_hooks::ColorPickerMeasureHook;
pub use types::{
    ColorPickerEvent, decode_color_payload, encode_color_payload, format_hex_rgb, format_hex_rgba,
    hsv_to_rgba, normalize_color_alpha, nudge_color_hue, parse_hex_color, rgba_to_hsv,
    rgba_to_hsv_f32,
};

/// Semantic native color picker node table (`nv.color_picker`).
#[derive(NvTable)]
#[nv_table(
    name = "nv.color_picker",
    storage = "sparse",
    flags = "publish",
    priority = 99,
    events = ColorPickerEvent
)]
pub struct ColorPicker {
    /// Selected color stored as a packed RGBA8888 word (defaults to opaque black `Rgba::BLACK`).
    #[effect(paint, semantics)]
    #[default(Rgba::BLACK)]
    pub value: Rgba,
    /// Whether the picker exposes and preserves the alpha channel (when `false`, alpha is `0xFF`).
    #[effect(paint, semantics)]
    pub supports_alpha: bool,
    /// Whether user interaction is disabled.
    #[effect(paint, semantics)]
    pub disabled: bool,
    /// Accessible fallback label attached directly to the color picker row.
    #[effect(measure, paint, semantics)]
    pub label: Str,
    /// Optional custom accent tint color.
    #[effect(paint)]
    pub tint: Option<Rgba>,
}

/// Decodes a [`ValidatedEvent`] targeting [`ColorPicker::KEY`] as `Some((kind, color))`, or
/// `None` if the event is not a [`ColorPickerEvent`].
#[inline]
pub fn color_picker_event(ev: &ValidatedEvent<'_>) -> Option<(ColorPickerEvent, Rgba)> {
    let kind = ev.as_event::<ColorPickerEvent>(ColorPicker::KEY)?;
    Some((kind, decode_color_payload(ev.payload()[0])))
}

/// Extension helpers for emitting [`ColorPickerEvent`] records into an [`EventBatchBuf`].
pub trait ColorPickerEventBufExt {
    /// Appends a [`ColorPickerEvent::Change`] event carrying packed RGBA8888 `color` in
    /// `payload[0]`.
    fn push_color_picker_change(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        color: Rgba,
    );

    /// Appends a [`ColorPickerEvent::Commit`] event carrying packed RGBA8888 `color` in
    /// `payload[0]`.
    fn push_color_picker_commit(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        color: Rgba,
    );
}

impl ColorPickerEventBufExt for EventBatchBuf {
    #[inline]
    fn push_color_picker_change(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        color: Rgba,
    ) {
        self.push_event(nativeview_abi::TableEventInput { table: ColorPicker::KEY, surface, node, timestamp, flags: EventFlags::EMPTY, payload: [color.to_word(), 0, 0, 0, 0, 0] }, ColorPickerEvent::Change, &[]);
    }

    #[inline]
    fn push_color_picker_commit(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        color: Rgba,
    ) {
        self.push_event(nativeview_abi::TableEventInput { table: ColorPicker::KEY, surface, node, timestamp, flags: EventFlags::EMPTY, payload: [color.to_word(), 0, 0, 0, 0, 0] }, ColorPickerEvent::Commit, &[]);
    }
}

const _: () = assert!(ColorPicker::DESC.key.0 == Key64::of("nv.color_picker").0);
const _: () = assert!(ColorPicker::DESC.fields.len() == 5);
const _: () = assert!(core::mem::size_of::<ColorPickerEvent>() == 1);

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeStore};

    #[test]
    fn color_picker_table_defaults_roundtrip_and_events() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let def_n = tx.create();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[def_n, n]);
        let _ = tx.edit::<ColorPicker>(def_n);
        ColorPickerValue {
            value: Rgba::new(0x25, 0x63, 0xEB, 0x80),
            supports_alpha: true,
            disabled: true,
            label: "Fill color".to_owned(),
            tint: Some(Rgba::rgb(0x10, 0xB9, 0x81)),
        }
        .write(&mut tx, n);
        tx.commit_into(&mut ChangeSet::default());

        let def_row = store.try_row::<ColorPicker>(def_n).expect("default row");
        assert_eq!(def_row.value(), Rgba::BLACK);
        assert!(!def_row.supports_alpha());
        assert!(!def_row.disabled());
        assert_eq!(def_row.label(), "");
        assert_eq!(def_row.tint(), None);

        let row = store.try_row::<ColorPicker>(n).expect("written row");
        assert_eq!(row.value(), Rgba::new(0x25, 0x63, 0xEB, 0x80));
        assert!(row.supports_alpha());
        assert!(row.disabled());
        assert_eq!(row.label(), "Fill color");
        assert_eq!(row.tint(), Some(Rgba::rgb(0x10, 0xB9, 0x81)));

        let c1 = Rgba::new(0x11, 0x22, 0x33, 0x80);
        let c2 = Rgba::rgb(0xAA, 0xBB, 0xCC);
        let mut batch = EventBatchBuf::new();
        batch.push_color_picker_change(SurfaceId::ROOT, n, TimestampUs(10), c1);
        batch.push_color_picker_commit(SurfaceId::ROOT, n, TimestampUs(20), c2);
        let validated = batch.as_validated();
        assert_eq!(
            color_picker_event(&validated.get(0).unwrap()),
            Some((ColorPickerEvent::Change, c1))
        );
        assert_eq!(
            color_picker_event(&validated.get(1).unwrap()),
            Some((ColorPickerEvent::Commit, c2))
        );
    }

    #[test]
    fn hex_codec_alpha_normalization_and_hue_nudge_edge_cases() {
        let mut rgb_buf = [0u8; 7];
        let mut rgba_buf = [0u8; 9];
        let sample = Rgba::new(0x0A, 0xBC, 0xEF, 0x80);
        assert_eq!(format_hex_rgb(sample, &mut rgb_buf), "#0abcef");
        assert_eq!(format_hex_rgba(sample, &mut rgba_buf), "#0abcef80");

        assert_eq!(parse_hex_color("#0abcef"), Some(Rgba::rgb(0x0A, 0xBC, 0xEF)));
        assert_eq!(parse_hex_color(" #0ABCEF80 "), Some(sample));
        assert_eq!(parse_hex_color("#f0a"), Some(Rgba::rgb(0xFF, 0x00, 0xAA)));
        assert_eq!(parse_hex_color("#f0a8"), Some(Rgba::new(0xFF, 0x00, 0xAA, 0x88)));
        assert_eq!(parse_hex_color("0abcef"), None);
        assert_eq!(parse_hex_color("#12345"), None);
        assert_eq!(parse_hex_color("#gggggg"), None);
        assert_eq!(parse_hex_color(""), None);

        assert_eq!(normalize_color_alpha(sample, false), Rgba::rgb(0x0A, 0xBC, 0xEF));
        assert_eq!(normalize_color_alpha(sample, true), sample);
        assert_eq!(
            decode_color_payload(encode_color_payload(sample, false)),
            Rgba::rgb(0x0A, 0xBC, 0xEF)
        );
        assert_eq!(decode_color_payload(encode_color_payload(sample, true)), sample);

        // Hue nudge transitions black to a visible chromatic swatch and shifts chromatic colors.
        let from_black = nudge_color_hue(Rgba::BLACK, 15.0, false);
        assert_ne!(from_black, Rgba::BLACK);
        assert_eq!(from_black.a(), 0xFF);
        let shifted = nudge_color_hue(Rgba::new(0xFF, 0x00, 0x00, 0x80), 120.0, true);
        assert_eq!(shifted, Rgba::new(0x00, 0xFF, 0x00, 0x80));
        let shifted_opaque = nudge_color_hue(Rgba::new(0xFF, 0x00, 0x00, 0x80), 120.0, false);
        assert_eq!(shifted_opaque, Rgba::rgb(0x00, 0xFF, 0x00));
    }
}
