//! Native dropdown / select picker schema (`nv.select`), flat [`SelectOptions`] resource,
//! [`SelectEvent`] ABI, shared [`policy::SELECT_POLICY`], and opt-in `SelectMeasureHook`
//! (`feature = "layout"`) for [Native View Engine](https://docs.rs/nativeview).
//!
//! `nativeview-select` is a pure-spec capability module with zero backend or UI-kit dependencies.
//! Platform host adapters render native dropdowns across Web (`<select>`), macOS (`NSPopUpButton`),
//! iOS (`UIButton` + `UIMenu`), SwiftUI (`Menu`), Android (`Spinner` / Compose `ExposedDropdownMenuBox`),
//! Windows (`WC_COMBOBOXW`), Linux (`GtkDropDown`), Qt Widgets (`QComboBox`), Flutter (`DropdownButton`),
//! and paint-only Skia (`nativeview-select-skia`).
//!
//! # Quickstart
//!
//! ```rust
//! use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
//! use nativeview_select::{
//!     Select, SelectEvent, SelectEventBufExt, SelectIndex, SelectOptionItem, SelectOptions,
//!     SelectValue, read_select_options, select_event_index,
//! };
//! use nativeview_store::{ChangeSet, NodeId, NodeStore};
//!
//! let mut store = NodeStore::new();
//! let mut tx = store.tx();
//! let node = tx.create();
//! tx.set_children(NodeId::ROOT, &[node]);
//!
//! let options = SelectOptions::new(vec![
//!     SelectOptionItem::new("us", "United States"),
//!     SelectOptionItem::new("de", "Germany"),
//! ]);
//! SelectValue {
//!     sizing_labels: options.sizing_labels(),
//!     options: Some(options),
//!     selected_index: SelectIndex(1),
//!     placeholder: "Choose a country".to_owned(),
//!     disabled: false,
//!     label: "Country".to_owned(),
//!     tint: None,
//! }
//! .write(&mut tx, node);
//! tx.edit::<Select>(node).listen(SelectEvent::Change);
//! tx.commit_into(&mut ChangeSet::default());
//!
//! let row = store.try_row::<Select>(node).expect("select row");
//! let opts = read_select_options(&store, row.options()).expect("options view");
//! assert_eq!(opts.get(1).map(|o| o.label), Some("Germany"));
//!
//! let mut events = EventBatchBuf::new();
//! events.push_select_change(SurfaceId::ROOT, node, TimestampUs(100), Some(0));
//! let validated = events.as_validated();
//! assert_eq!(select_event_index(&validated.get(0).unwrap()), Some(Some(0)));
//! ```
//!
//! See the guides in `packages/modules/select/docs/` for `view!` integration (`NativeSelect`),
//! options and accessibility details, and headless testing.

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
pub use layout_hooks::SelectMeasureHook;
pub use types::{
    MAX_SELECT_OPTIONS, MAX_SELECT_STR_BYTES, SELECT_NONE, SELECT_OPTION_FLAG_DISABLED,
    SelectEvent, SelectIndex, SelectOptionItem, SelectOptionRef, SelectOptions, SelectOptionsIter,
    SelectOptionsKind, SelectOptionsView, decode_select_index, encode_select_index,
};

/// Semantic native select node table (`nv.select`).
#[derive(NvTable)]
#[nv_table(
    name = "nv.select",
    storage = "sparse",
    flags = "publish",
    priority = 96,
    events = SelectEvent
)]
pub struct Select {
    /// Ordered option list flat resource (`nv.res.select_options`).
    #[effect(measure, paint, semantics)]
    pub options: Res<SelectOptions>,
    /// Zero-based index of the currently selected option (`< 0` = unselected / placeholder).
    #[effect(measure, paint, semantics)]
    #[default(SelectIndex::NONE)]
    pub selected_index: SelectIndex,
    /// Placeholder text displayed when `selected_index < 0` or out of bounds.
    #[effect(measure, paint, semantics)]
    pub placeholder: Str,
    /// Every option label, one per line ([`SelectOptions::sizing_labels`]): the trigger is sized
    /// to fit the widest. Carried on the row because native host measurers read row words, not
    /// resources.
    #[effect(measure)]
    pub sizing_labels: Str,
    /// Whether user interaction is disabled.
    #[effect(paint, semantics)]
    pub disabled: bool,
    /// Accessible fallback label attached directly to the select row.
    #[effect(paint, semantics)]
    pub label: Str,
    /// Optional custom accent tint color.
    #[effect(paint)]
    pub tint: Option<Rgba>,
}

/// Whether a select trigger shows its placeholder: no option selected (`selected_index < 0`) or
/// the index is out of the `option_count` options. Measurers size to the placeholder only then.
#[inline]
#[must_use]
pub const fn select_shows_placeholder(selected_index: i32, option_count: u32) -> bool {
    selected_index < 0 || selected_index as u32 >= option_count
}

/// Reads an `nv.res.select_options` flat resource from `store` with zero heap allocations.
#[inline]
pub fn read_select_options(store: &NodeStore, id: ResourceId) -> Option<SelectOptionsView<'_>> {
    if id.is_none() {
        return None;
    }
    store.resource::<SelectOptions>(id)
}

/// Decodes a [`ValidatedEvent`] targeting [`Select::KEY`] as `Some(Option<usize>)`, returning
/// `Some(None)` when `payload[0] == SELECT_NONE` and `None` when the event is not a `SelectEvent`.
#[inline]
pub fn select_event_index(ev: &ValidatedEvent<'_>) -> Option<Option<usize>> {
    let _kind = ev.as_event::<SelectEvent>(Select::KEY)?;
    Some(decode_select_index(ev.payload()[0]))
}

/// Extension helpers for emitting [`SelectEvent`] records into an [`EventBatchBuf`].
pub trait SelectEventBufExt {
    /// Appends a [`SelectEvent::Change`] event carrying `index` in `payload[0]`.
    fn push_select_change(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        index: Option<usize>,
    );
}

impl SelectEventBufExt for EventBatchBuf {
    #[inline]
    fn push_select_change(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        index: Option<usize>,
    ) {
        self.push_event(nativeview_abi::TableEventInput { table: Select::KEY, surface, node, timestamp, flags: EventFlags::EMPTY, payload: [encode_select_index(index), 0, 0, 0, 0, 0] }, SelectEvent::Change, &[]);
    }
}

const _: () = assert!(Select::DESC.key.0 == Key64::of("nv.select").0);
const _: () = assert!(Select::DESC.fields.len() == 7);
const _: () = assert!(core::mem::size_of::<SelectEvent>() == 1);

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    pub mod index {}

    #[doc = include_str!("../docs/getting-started.mdx")]
    pub mod getting_started {}

    #[doc = include_str!("../docs/options-and-accessibility.mdx")]
    pub mod options_and_accessibility {}

    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    pub mod testing_and_platforms {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, FlatResource, NodeStore};

    #[test]
    fn select_table_defaults_roundtrip_and_events() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let def_n = tx.create();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[def_n, n]);
        let _ = tx.edit::<Select>(def_n);
        SelectValue {
            options: Some(SelectOptions::new(vec![
                SelectOptionItem::new("a", "Alpha"),
                SelectOptionItem::new("b", "Beta").disabled(true),
                SelectOptionItem::new("c", "Γάμμα"),
            ])),
            selected_index: SelectIndex(2),
            placeholder: "Pick one".to_owned(),
            sizing_labels: "Alpha\nBeta\nΓάμμα".to_owned(),
            disabled: true,
            label: "Greek letter".to_owned(),
            tint: Some(Rgba::rgb(37, 99, 235)),
        }
        .write(&mut tx, n);
        tx.commit_into(&mut ChangeSet::default());

        let def_row = store.try_row::<Select>(def_n).expect("default select row");
        assert!(def_row.options().is_none());
        assert_eq!(def_row.selected_index(), SelectIndex::NONE);
        assert_eq!(def_row.placeholder(), "");
        assert_eq!(def_row.sizing_labels(), "");
        assert!(!def_row.disabled());
        assert_eq!(def_row.label(), "");
        assert_eq!(def_row.tint(), None);

        let row = store.try_row::<Select>(n).expect("written select row");
        assert_eq!(row.selected_index(), SelectIndex(2));
        assert_eq!(row.placeholder(), "Pick one");
        assert_eq!(row.sizing_labels(), "Alpha\nBeta\nΓάμμα");
        assert!(row.disabled());
        assert_eq!(row.label(), "Greek letter");
        assert_eq!(row.tint(), Some(Rgba::rgb(37, 99, 235)));

        let view = read_select_options(&store, row.options()).expect("options view");
        assert_eq!(view.len(), 3);
        assert!(!view.is_empty());
        assert_eq!(
            view.get(0),
            Some(SelectOptionRef { value: "a", label: "Alpha", disabled: false })
        );
        assert_eq!(
            view.get(1),
            Some(SelectOptionRef { value: "b", label: "Beta", disabled: true })
        );
        assert_eq!(
            view.get(2),
            Some(SelectOptionRef { value: "c", label: "Γάμμα", disabled: false })
        );
        assert_eq!(view.get(3), None);
        let collected: Vec<_> = view.iter().collect();
        assert_eq!(collected.len(), 3);
        assert_eq!(collected[2].label, "Γάμμα");

        let mut batch = EventBatchBuf::new();
        batch.push_select_change(SurfaceId::ROOT, n, TimestampUs(10), Some(1));
        batch.push_select_change(SurfaceId::ROOT, n, TimestampUs(20), None);
        let validated = batch.as_validated();
        assert_eq!(select_event_index(&validated.get(0).unwrap()), Some(Some(1)));
        assert_eq!(select_event_index(&validated.get(1).unwrap()), Some(None));
    }

    #[test]
    fn select_options_validation_rejects_malformed_words() {
        // Empty word slice rejected.
        assert!(!SelectOptions::validate(&[]));
        // Valid 0-option buffer.
        assert!(SelectOptions::validate(&[0]));
        // Count exceeding MAX_SELECT_OPTIONS rejected.
        assert!(!SelectOptions::validate(&[(MAX_SELECT_OPTIONS as u32) + 1]));

        let sample = SelectOptions::new(vec![
            SelectOptionItem::new("v", "L").disabled(true),
        ]);
        let mut words = Vec::new();
        assert!(sample.write_words(&mut words));
        assert!(SelectOptions::validate(&words));

        // Upper flag bits rejected.
        let mut bad_flags = words.clone();
        bad_flags[1] = 0b10;
        assert!(!SelectOptions::validate(&bad_flags));

        // Non-zero trailing padding byte rejected.
        let mut bad_pad = words.clone();
        // word[0]=count, word[1]=flags, word[2]=value_len(1), word[3]=value_word
        bad_pad[3] |= 0xFF00;
        assert!(!SelectOptions::validate(&bad_pad));

        // Invalid UTF-8 rejected.
        let mut bad_utf8 = words.clone();
        bad_utf8[3] = 0x0000_00FF;
        assert!(!SelectOptions::validate(&bad_utf8));

        // Trailing extra word rejected.
        let mut extra_word = words.clone();
        extra_word.push(0);
        assert!(!SelectOptions::validate(&extra_word));

        // Truncated buffer rejected.
        assert!(!SelectOptions::validate(&words[..words.len() - 1]));

        // Overlong string fails write_words cleanly without leaving partial words.
        let overlong = SelectOptions::new(vec![SelectOptionItem::new(
            "x".repeat(MAX_SELECT_STR_BYTES + 1),
            "ok",
        )]);
        let mut scratch = vec![123u32];
        assert!(!overlong.write_words(&mut scratch));
        assert_eq!(scratch, vec![123u32]);
    }
}
