//! Native segmented control primitive (`nv.segmented_control`), flat [`SegmentedOptions`]
//! resource, and [`SegmentedControlEvent`] ABI for [Native View Engine](https://docs.rs/nativeview).
//!
//! `nativeview-segmented-control` defines the [`SegmentedControl`] node table, the zero-allocation
//! [`SegmentedOptions`] resource (`nv.res.segmented_options`), [`SegmentedControlEvent::Change`],
//! RTL-aware keyboard and pointer navigation helpers ([`resolve_segment_nav_key`],
//! [`segment_index_from_norm`]), shared light/dark geometry and color defaults
//! ([`policy::SEGMENTED_CONTROL_POLICY`]), and an opt-in layout measure hook
//! (`SegmentedControlMeasureHook` behind `feature = "layout"`).
//!
//! Full usage recipes, platform notes, and troubleshooting live in
//! `packages/modules/segmented-control/docs/index.mdx`.
//!
//! ## Quickstart
//!
//! ```rust
//! use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
//! use nativeview_segmented_control::{
//!     SegmentIndex, SegmentOptionItem, SegmentedControl, SegmentedControlEventBufExt,
//!     SegmentedControlValue, SegmentedOptions, read_segmented_options,
//!     segmented_control_event_index,
//! };
//! use nativeview_store::{ChangeSet, NodeId, NodeStore};
//!
//! fn main() {
//!     let mut store = NodeStore::new();
//!     let mut tx = store.tx();
//!     let node = tx.create();
//!     tx.set_children(NodeId::ROOT, &[node]);
//!     let options = SegmentedOptions::new(vec![
//!         SegmentOptionItem::new("day", "Day"),
//!         SegmentOptionItem::new("week", "Week"),
//!         SegmentOptionItem::new("month", "Month"),
//!     ]);
//!     SegmentedControlValue {
//!         sizing_labels: options.sizing_labels(),
//!         options: Some(options),
//!         selected_index: SegmentIndex(1),
//!         disabled: false,
//!         label: "Calendar view".to_owned(),
//!         tint: None,
//!     }
//!     .write(&mut tx, node);
//!     tx.commit_into(&mut ChangeSet::default());
//!
//!     let row = store.try_row::<SegmentedControl>(node).expect("segmented control row");
//!     let opts = read_segmented_options(&store, row.options()).expect("options resource");
//!     assert_eq!(opts.get(row.selected_index().as_usize().unwrap()).unwrap().label, "Week");
//!
//!     let mut batch = EventBatchBuf::new();
//!     batch.push_segmented_control_change(SurfaceId::ROOT, node, TimestampUs(1), Some(2));
//!     let validated = batch.as_validated();
//!     assert_eq!(segmented_control_event_index(&validated.get(0).unwrap()), Some(Some(2)));
//! }
//! ```
//!
//! ## Platform Adapters
//!
//! Platform rendering and input adapters live in sibling leaf packages under
//! `packages/modules/segmented-control/`: Web DOM/SSR (`web/`), Skia (`skia/`), Apple AppKit/UIKit
//! (`apple/`), SwiftUI (`swiftui/`), Android Views (`android/`), Jetpack Compose (`compose/`),
//! Windows Win32/Direct2D (`windows/`), GTK4 (`gtk/`), Qt Widgets/Quick (`qt/`), and Flutter/Dart
//! (`flutter/`, `dart/`).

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
use nativeview_store::{NodeStore, NvTable, Res, ResourceId, Rgba, Str};

#[cfg(feature = "layout")]
pub use layout_hooks::SegmentedControlMeasureHook;
pub use types::{
    MAX_SEGMENT_STR_BYTES, MAX_SEGMENTS, SEGMENT_NONE, SEGMENT_OPTION_FLAG_DISABLED, SegmentIndex,
    SegmentOptionItem, SegmentOptionRef, SegmentedControlEvent, SegmentedOptions,
    SegmentedOptionsIter, SegmentedOptionsKind, SegmentedOptionsView, decode_segment_index,
    encode_segment_index, resolve_segment_nav_key, segment_index_from_norm,
};

/// Semantic native segmented control node table (`nv.segmented_control`).
#[derive(NvTable)]
#[nv_table(
    name = "nv.segmented_control",
    storage = "sparse",
    flags = "publish",
    priority = 98,
    events = SegmentedControlEvent
)]
pub struct SegmentedControl {
    /// Ordered segment option list flat resource (`nv.res.segmented_options`).
    #[effect(measure, paint, semantics)]
    pub options: Res<SegmentedOptions>,
    /// Every segment label, one per line ([`SegmentedOptions::sizing_labels`]): segments are sized
    /// to fit the widest. Carried on the row because native host measurers read row words, not
    /// resources.
    #[effect(measure)]
    pub sizing_labels: Str,
    /// Zero-based index of the currently selected segment (`< 0` = none selected).
    #[effect(measure, paint, semantics)]
    #[default(SegmentIndex::NONE)]
    pub selected_index: SegmentIndex,
    /// Whether user interaction is disabled.
    #[effect(paint, semantics)]
    pub disabled: bool,
    /// Accessible group label attached directly to the segmented control row.
    #[effect(paint, semantics)]
    pub label: Str,
    /// Optional custom accent tint color.
    #[effect(paint)]
    pub tint: Option<Rgba>,
}

/// Reads an `nv.res.segmented_options` flat resource from `store` with zero heap allocations.
#[inline]
pub fn read_segmented_options(
    store: &NodeStore,
    id: ResourceId,
) -> Option<SegmentedOptionsView<'_>> {
    if id.is_none() {
        return None;
    }
    store.resource::<SegmentedOptions>(id)
}

/// Decodes a [`ValidatedEvent`] targeting [`SegmentedControl::KEY`] as `Some(Option<usize>)`,
/// returning `Some(None)` when `payload[0] == SEGMENT_NONE` and `None` when the event is not a
/// [`SegmentedControlEvent`].
#[inline]
pub fn segmented_control_event_index(ev: &ValidatedEvent<'_>) -> Option<Option<usize>> {
    let _kind = ev.as_event::<SegmentedControlEvent>(SegmentedControl::KEY)?;
    Some(decode_segment_index(ev.payload()[0]))
}

/// Extension helpers for emitting [`SegmentedControlEvent`] records into an [`EventBatchBuf`].
pub trait SegmentedControlEventBufExt {
    /// Appends a [`SegmentedControlEvent::Change`] event carrying `index` in `payload[0]`.
    fn push_segmented_control_change(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        index: Option<usize>,
    );
}

impl SegmentedControlEventBufExt for EventBatchBuf {
    #[inline]
    fn push_segmented_control_change(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        index: Option<usize>,
    ) {
        self.push_event(nativeview_abi::TableEventInput { table: SegmentedControl::KEY, surface, node, timestamp, flags: EventFlags::EMPTY, payload: [encode_segment_index(index), 0, 0, 0, 0, 0] }, SegmentedControlEvent::Change, &[]);
    }
}

const _: () = assert!(SegmentedControl::DESC.key.0 == Key64::of("nv.segmented_control").0);
const _: () = assert!(SegmentedControl::DESC.fields.len() == 6);
const _: () = assert!(core::mem::size_of::<SegmentedControlEvent>() == 1);

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    pub mod index {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, FlatResource, NodeStore};

    #[test]
    fn segmented_control_table_defaults_roundtrip_and_events() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let def_n = tx.create();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[def_n, n]);
        let _ = tx.edit::<SegmentedControl>(def_n);
        let options = SegmentedOptions::new(vec![
            SegmentOptionItem::new("day", "Day"),
            SegmentOptionItem::new("week", "Week").disabled(true),
            SegmentOptionItem::new("month", "Μήνας"),
        ]);
        SegmentedControlValue {
            sizing_labels: options.sizing_labels(),
            options: Some(options),
            selected_index: SegmentIndex(2),
            disabled: true,
            label: "Time range".to_owned(),
            tint: Some(Rgba::rgb(37, 99, 235)),
        }
        .write(&mut tx, n);
        tx.commit_into(&mut ChangeSet::default());

        let def_row = store
            .try_row::<SegmentedControl>(def_n)
            .expect("default segmented control row");
        assert!(def_row.options().is_none());
        assert_eq!(def_row.selected_index(), SegmentIndex::NONE);
        assert!(!def_row.disabled());
        assert_eq!(def_row.label(), "");
        assert_eq!(def_row.tint(), None);

        let row = store
            .try_row::<SegmentedControl>(n)
            .expect("written segmented control row");
        assert_eq!(row.selected_index(), SegmentIndex(2));
        assert_eq!(row.sizing_labels(), "Day\nWeek\nΜήνας");
        assert!(row.disabled());
        assert_eq!(row.label(), "Time range");
        assert_eq!(row.tint(), Some(Rgba::rgb(37, 99, 235)));

        let view = read_segmented_options(&store, row.options()).expect("options view");
        assert_eq!(view.len(), 3);
        assert!(!view.is_empty());
        assert_eq!(view.disabled_mask(), 1u32 << 1);
        assert_eq!(
            view.get(0),
            Some(SegmentOptionRef {
                value: "day",
                label: "Day",
                disabled: false
            })
        );
        assert_eq!(
            view.get(1),
            Some(SegmentOptionRef {
                value: "week",
                label: "Week",
                disabled: true
            })
        );
        assert_eq!(
            view.get(2),
            Some(SegmentOptionRef {
                value: "month",
                label: "Μήνας",
                disabled: false
            })
        );
        assert_eq!(view.get(3), None);

        let mut batch = EventBatchBuf::new();
        batch.push_segmented_control_change(SurfaceId::ROOT, n, TimestampUs(10), Some(1));
        batch.push_segmented_control_change(SurfaceId::ROOT, n, TimestampUs(20), None);
        let validated = batch.as_validated();
        assert_eq!(
            segmented_control_event_index(&validated.get(0).unwrap()),
            Some(Some(1))
        );
        assert_eq!(
            segmented_control_event_index(&validated.get(1).unwrap()),
            Some(None)
        );
    }

    #[test]
    fn segmented_options_validation_and_navigation_edge_cases() {
        assert!(!SegmentedOptions::validate(&[]));
        assert!(SegmentedOptions::validate(&[0]));
        assert!(!SegmentedOptions::validate(&[(MAX_SEGMENTS as u32) + 1]));

        let sample = SegmentedOptions::new(vec![
            SegmentOptionItem::new("v", "L").disabled(true),
        ]);
        let mut words = Vec::new();
        assert!(sample.write_words(&mut words));
        assert!(SegmentedOptions::validate(&words));

        // Upper flag bits rejected.
        let mut bad_flags = words.clone();
        bad_flags[1] = 0b10;
        assert!(!SegmentedOptions::validate(&bad_flags));

        // Non-zero trailing padding byte rejected.
        let mut bad_pad = words.clone();
        bad_pad[3] |= 0xFF00;
        assert!(!SegmentedOptions::validate(&bad_pad));

        // Invalid UTF-8 rejected.
        let mut bad_utf8 = words.clone();
        bad_utf8[3] = 0x0000_00FF;
        assert!(!SegmentedOptions::validate(&bad_utf8));

        // Trailing extra word rejected.
        let mut extra_word = words.clone();
        extra_word.push(0);
        assert!(!SegmentedOptions::validate(&extra_word));

        // Truncated buffer rejected.
        assert!(!SegmentedOptions::validate(&words[..words.len() - 1]));

        // Overlong list (> MAX_SEGMENTS) fails write_words cleanly.
        let too_many = SegmentedOptions::new(
            (0..=MAX_SEGMENTS)
                .map(|i| SegmentOptionItem::new(format!("v{i}"), format!("L{i}")))
                .collect(),
        );
        let mut scratch = vec![7u32];
        assert!(!too_many.write_words(&mut scratch));
        assert_eq!(scratch, vec![7u32]);

        // Overlong string fails write_words cleanly without leaving partial words.
        let overlong = SegmentedOptions::new(vec![SegmentOptionItem::new(
            "x".repeat(MAX_SEGMENT_STR_BYTES + 1),
            "ok",
        )]);
        assert!(!overlong.write_words(&mut scratch));
        assert_eq!(scratch, vec![7u32]);

        // Hit-testing from normalized coordinate (LTR and RTL).
        assert_eq!(segment_index_from_norm(0.0, 3, false), Some(0));
        assert_eq!(segment_index_from_norm(0.5, 3, false), Some(1));
        assert_eq!(segment_index_from_norm(1.0, 3, false), Some(2));
        assert_eq!(segment_index_from_norm(0.0, 3, true), Some(2));
        assert_eq!(segment_index_from_norm(0.99, 3, true), Some(0));
        assert_eq!(segment_index_from_norm(f32::NAN, 3, false), None);
        assert_eq!(segment_index_from_norm(0.5, 0, false), None);

        // Keyboard navigation skips disabled segment 1 and wraps cleanly in LTR and RTL.
        let mask = 1u32 << 1;
        assert_eq!(resolve_segment_nav_key("ArrowRight", Some(0), mask, 3, false), Some(2));
        assert_eq!(resolve_segment_nav_key("ArrowRight", Some(2), mask, 3, false), Some(0));
        assert_eq!(resolve_segment_nav_key("ArrowLeft", Some(0), mask, 3, false), Some(2));
        assert_eq!(resolve_segment_nav_key("ArrowLeft", Some(0), mask, 3, true), Some(2));
        assert_eq!(resolve_segment_nav_key("ArrowRight", Some(0), mask, 3, true), Some(2));
        assert_eq!(resolve_segment_nav_key("Home", Some(2), 1u32 << 0, 3, false), Some(1));
        assert_eq!(resolve_segment_nav_key("End", Some(0), 1u32 << 2, 3, false), Some(1));
        assert_eq!(resolve_segment_nav_key("ArrowRight", Some(0), 0b111, 3, false), None);
    }
}
