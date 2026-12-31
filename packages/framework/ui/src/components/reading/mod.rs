//! Domain-neutral reading & progressive web-document primitives:
//!
//! - [`persist_region`], [`persist_region_with_active_class`], and [`hard_nav`]: persistent
//!   layout region markers (`data-nv-persist`, `data-nv-active-class`, `data-nv-hard-nav`)
//!   preserved across progressive soft navigations.
//! - [`BleedTable`], [`BleedTableOptions`], and [`bleed_table_modifier`]: full-bleed scrollable
//!   and fullscreen-expandable data table wrapper (`data-nv-bleed-table`).
//! - [`FootnoteRef`], [`FootnoteList`], [`FootnoteEntry`], [`footnote_ref_modifier`], and
//!   [`footnote_item_modifier`]: accessible footnote references with anchored top-layer popover
//!   previews and zero-JS anchor/backlink fallbacks.

pub mod anchored_margin;
pub mod bleed_table;
pub mod footnotes;
pub mod persist_region;

pub use anchored_margin::{
    AnchoredMargin, AnchoredMarginEntry, AnchoredMarginHandle, DEFAULT_MARGIN_ESTIMATED_HEIGHT_PX,
    DEFAULT_MARGIN_GAP_PX, MarginAnchorItem, MarginSelectSource, ResolvedMarginItem,
    resolve_margin_positions, use_anchored_margin,
};
pub use bleed_table::{BleedTable, BleedTableOptions, bleed_table_modifier};
pub use footnotes::{
    FootnoteEntry, FootnoteList, FootnoteRef, footnote_item_modifier, footnote_ref_modifier,
};
pub use persist_region::{hard_nav, persist_region, persist_region_with_active_class};

use nativeview_store::{NodeId, Transaction};
use nativeview_view::ModifierList;
#[cfg(feature = "web-html")]
use nativeview_view::table_fn;
#[cfg(feature = "web-html")]
use nativeview_web_html::{DataAttrList, HtmlDataAttrs};

/// Merges `updates` into `node`'s [`HtmlDataAttrs`] without clobbering unrelated `data-*` pairs.
///
/// A `Some(val)` entry inserts or replaces `key`; a `None` entry removes `key`.
#[cfg(feature = "web-html")]
pub fn merge_data_attrs(
    tx: &mut Transaction<'_>,
    node: NodeId,
    updates: &[(&str, Option<&str>)],
) {
    if updates.is_empty() {
        return;
    }
    let mut pairs: Vec<(String, String)> = tx
        .store()
        .try_row::<HtmlDataAttrs>(node)
        .and_then(|row| {
            let res = row.entries();
            (!res.is_none())
                .then(|| tx.store().resource::<DataAttrList>(res))
                .flatten()
        })
        .map(|view| {
            view.iter()
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect()
        })
        .unwrap_or_default();

    for &(key, val) in updates {
        pairs.retain(|(existing, _)| existing != key);
        if let Some(v) = val {
            pairs.push((key.to_owned(), v.to_owned()));
        }
    }

    if pairs.is_empty() {
        if tx.store().has::<HtmlDataAttrs>(node) {
            tx.detach::<HtmlDataAttrs>(node);
        }
    } else {
        let list = DataAttrList::from_pairs(pairs);
        tx.edit::<HtmlDataAttrs>(node).entries(Some(&list));
    }
}

/// Merges `updates` into `node`'s HTML `data-*` attributes (no-op without the `web-html` feature).
#[cfg(not(feature = "web-html"))]
#[inline]
#[allow(dead_code)]
pub fn merge_data_attrs(
    _tx: &mut Transaction<'_>,
    _node: NodeId,
    _updates: &[(&str, Option<&str>)],
) {
}

/// Builds a [`ModifierList`] that merges static `data-*` pairs onto a node.
#[cfg(feature = "web-html")]
pub fn static_data_attrs_mod(pairs: Vec<(String, String)>) -> ModifierList {
    if pairs.is_empty() {
        return ModifierList::new();
    }
    ModifierList::new().with(table_fn(move |tx, node| {
        let borrowed: Vec<(&str, Option<&str>)> = pairs
            .iter()
            .map(|(k, v)| (k.as_str(), Some(v.as_str())))
            .collect();
        merge_data_attrs(tx, node, &borrowed);
    }))
}

/// Builds a [`ModifierList`] that merges static `data-*` pairs onto a node (no-op without `web-html`).
#[cfg(not(feature = "web-html"))]
#[inline]
pub fn static_data_attrs_mod(_pairs: Vec<(String, String)>) -> ModifierList {
    ModifierList::new()
}
