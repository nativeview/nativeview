//! Semantic HTML5 element, form, data-attribute, trusted raw HTML, and Declarative Shadow DOM
//! streaming SSR boundary tables for [Native View Engine](https://docs.rs/nativeview).
//!
//! `nativeview-web-html` keeps browser-only HTML5 schemas out of the cross-platform
//! `nativeview-tables` crate while letting Web and SSR apps author `<dialog>`, `[popover]`,
//! `<details>`, `<form>`, `<table>`, `data-*` attributes, trusted raw HTML fragments, and
//! streaming SSR slots directly in `NodeStore`. Register the companion
//! [`nativeview-web-html-web`](https://docs.rs/nativeview-web-html-web) crate via
//! `register_web_html_systems` to realize every table across live WASM DOM and SSR HTML.
//!
//! **Rust-only crate:** `nativeview-web-html` provides Web and SSR-only `NodeStore` schemas and
//! `view!` builders ignored by native hosts, with no Swift, Kotlin, Dart, C++, or TypeScript
//! client bindings. For embedded browser content across all SDK languages, use
//! [`nativeview-webview`](https://nativeview.org/docs/modules/webview); for cross-platform UI
//! controls, see [Native OS Controls](https://nativeview.org/docs/guides/native-controls) and
//! [Language SDKs](https://nativeview.org/docs/sdks).
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_store::{ChangeSet, NodeId, NodeStore};
//! use nativeview_web_html::{
//!     ClosedBy, DataAttrList, HtmlDataAttrs, HtmlSemantics, SemanticElement, StreamBoundary,
//!     StreamSlotRole,
//! };
//!
//! fn main() {
//!     let mut store = NodeStore::new();
//!     let mut tx = store.tx();
//!     let dialog = tx.create();
//!     let slot = tx.create();
//!     tx.set_children(NodeId::ROOT, &[dialog, slot]);
//!
//!     tx.edit::<HtmlSemantics>(dialog)
//!         .element(Some(SemanticElement::Dialog))
//!         .closed_by(Some(ClosedBy::Any))
//!         .open(true);
//!     let attrs = DataAttrList::from_pairs(vec![("state".into(), "open".into())]);
//!     tx.edit::<HtmlDataAttrs>(dialog).entries(Some(&attrs));
//!     tx.edit::<StreamBoundary>(slot)
//!         .stream_slot("feed")
//!         .slot_role(Some(StreamSlotRole::Output));
//!     tx.commit_into(&mut ChangeSet::default());
//!
//!     assert_eq!(
//!         store.try_row::<HtmlSemantics>(dialog).unwrap().element(),
//!         Some(SemanticElement::Dialog),
//!     );
//!     assert_eq!(
//!         store.try_row::<StreamBoundary>(slot).unwrap().stream_slot(),
//!         "feed",
//!     );
//! }
//! ```
//!
//! ## Platform Scope & Guides
//!
//! | Target | Support |
//! | :--- | :--- |
//! | Web (WASM live DOM & SSR) | Full realization via `nativeview-web-html-web::register_web_html_systems` |
//! | Headless / Host Rust | Pure `NodeStore` tables and wire round-trips on every target |
//! | Native Desktop & Mobile | Schema-only; compiles portably and ignored by non-web renderers |
//!
//! - Feature flag `view`: enables `RawHtml`, `StreamSlot`, `StreamBoundaryView`, and direct
//!   `nativeview-view` modifiers.
//! - Full app-developer guides: `packages/modules/web-html/docs/` (Overview, Getting Started &
//!   View Builders, Elements, Forms & Streaming SSR, Testing & Platform Scope).

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

mod form;
mod semantics;
pub mod stream_boundary;
#[cfg(feature = "view")]
pub mod view;

pub use form::{
    html_form_event, ButtonType, FormEnctype, FormMethod, HtmlForm, HtmlFormControl,
    HtmlFormControlMut, HtmlFormControlRef, HtmlFormControlValue, HtmlFormEvent,
    HtmlFormEventBufExt, HtmlFormMut, HtmlFormRef, HtmlFormValue,
};
pub use semantics::{
    ClosedBy, HtmlInvoker, HtmlInvokerMut, HtmlInvokerRef, HtmlInvokerValue, HtmlSemantics,
    HtmlSemanticsMut, HtmlSemanticsRef, HtmlSemanticsValue, PopoverAction, PopoverMode,
    SemanticElement,
};
pub use stream_boundary::{
    StreamBoundary, StreamBoundaryMut, StreamBoundaryRef, StreamSlotRole, NV_STREAM_SLOT_ATTR,
    NV_STREAM_SLOT_ROLE_ATTR, NV_SUSPENSE_ATTR,
};
#[cfg(feature = "view")]
pub use view::{
    stream_slot_modifier, suspense_boundary_modifier, web_html_modifier, RawHtml,
    StreamBoundaryView, StreamSlot, StreamSlotModifier, SuspenseBoundaryModifier, WebHtmlModifier,
    WebHtmlView,
};

use std::sync::Arc;

use nativeview_abi::Key64;
use nativeview_store::{
    sort_dedup_str_pairs, validate_str_pairs_words, write_str_pairs_words, FlatResource, NvTable,
    Res, Str, StrPairsIter, ValidatedWords, WordEnum,
};

/// Trusted HTML fragment node table (`nv.web_html`).
///
/// # Security Contract
///
/// `html` is an explicit trusted-HTML escape hatch emitted verbatim into SSR output and live DOM
/// `innerHTML`. Callers MUST only supply trusted static/author-controlled markup or HTML sanitized
/// with an allow-list HTML sanitizer; never write untrusted user input directly into `WebHtml::html`.
///
/// # Examples
///
/// ```rust
/// use nativeview_store::{ChangeSet, NodeId, NodeStore};
/// use nativeview_web_html::WebHtml;
///
/// let mut store = NodeStore::new();
/// let mut tx = store.tx();
/// let node = tx.create();
/// tx.set_children(NodeId::ROOT, &[node]);
/// tx.edit::<WebHtml>(node).tag("article").html("<p>Static trusted prose</p>");
/// tx.commit_into(&mut ChangeSet::default());
///
/// assert_eq!(store.try_row::<WebHtml>(node).unwrap().tag(), "article");
/// ```
#[derive(NvTable)]
#[nv_table(name = "nv.web_html", storage = "sparse", flags = "publish", priority = 118)]
pub struct WebHtml {
    /// Wrapper HTML tag (empty = `"div"`). Validated against `is_safe_custom_tag` on web.
    #[effect(realize)]
    pub tag: Str,
    /// Trusted inner HTML fragment rendered verbatim into the wrapper on live DOM and SSR.
    #[effect(paint, semantics)]
    pub html: Str,
}

/// Custom `data-*` attribute pairs (HTML5 DOM passthrough).
///
/// # Examples
///
/// ```rust
/// use nativeview_web_html::DataAttrList;
///
/// let list = DataAttrList::from_pairs(vec![
///     ("theme".into(), "dark".into()),
///     ("theme".into(), "light".into()),
/// ]);
/// assert_eq!(list.0.len(), 1);
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DataAttrList(
    /// Sorted, deduplicated `(key, value)` custom attribute pairs.
    pub Arc<[(String, String)]>,
);

impl DataAttrList {
    /// Sorts and deduplicates `(key, value)` pairs into a canonical [`DataAttrList`].
    pub fn from_pairs(pairs: Vec<(String, String)>) -> Self {
        Self(sort_dedup_str_pairs(pairs))
    }
}

const MAX_DATA_ATTRS: usize = 256;
const MAX_DATA_ATTR_STR_BYTES: usize = 64 * 1024;

/// Zero-copy borrowed view over flat [`DataAttrList`] words (`[count, (key_str, val_str)*]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataAttrListView<'a>(&'a [u32]);

impl<'a> DataAttrListView<'a> {
    /// Returns the number of `(key, value)` pairs stored in this view.
    #[inline(always)]
    pub const fn len(self) -> usize {
        if self.0.is_empty() { 0 } else { self.0[0] as usize }
    }

    /// Returns `true` when there are no attribute pairs.
    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Iterates over borrowed `(&str, &str)` attribute pairs with zero heap allocation.
    #[inline]
    pub fn iter(self) -> DataAttrListIter<'a> {
        // SAFETY: `DataAttrListView` is only constructible from `ValidatedWords<DataAttrList>`.
        unsafe { StrPairsIter::new_unchecked(self.0, self.len()) }
    }
}

/// Iterator yielding `(&str, &str)` pairs from a [`DataAttrListView`].
pub type DataAttrListIter<'a> = StrPairsIter<'a>;

impl FlatResource for DataAttrList {
    const KIND: Key64 = Key64::of("nv.res.data_attrs");
    type View<'a> = DataAttrListView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        write_str_pairs_words(out, &self.0, MAX_DATA_ATTRS, MAX_DATA_ATTR_STR_BYTES)
    }

    fn validate(words: &[u32]) -> bool {
        validate_str_pairs_words(words, MAX_DATA_ATTRS, MAX_DATA_ATTR_STR_BYTES)
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> DataAttrListView<'_> {
        DataAttrListView(words.as_slice())
    }
}

/// HTML `<th scope="...">` attribute value; wrap in `Option<HtmlCellScope>` for unset.
///
/// Named `HtmlCellScope` (not `Table*`) so generated `NV_HTML_CELL_SCOPE_*` constants stay
/// outside the `NV_TABLE_*` key namespace; aliased as [`TableCellScope`] in Rust.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, WordEnum)]
pub enum HtmlCellScope {
    /// Header applies to all cells in its column (`"col"`).
    Col = 0,
    /// Header applies to all cells in its row (`"row"`).
    Row = 1,
    /// Header applies to all cells in its column group (`"colgroup"`).
    ColGroup = 2,
    /// Header applies to all cells in its row group (`"rowgroup"`).
    RowGroup = 3,
}

/// Rust alias for [`HtmlCellScope`].
pub type TableCellScope = HtmlCellScope;

impl HtmlCellScope {
    /// Canonical HTML `scope` attribute value.
    #[inline]
    pub const fn as_html_attr(self) -> &'static str {
        match self {
            Self::Col => "col",
            Self::Row => "row",
            Self::ColGroup => "colgroup",
            Self::RowGroup => "rowgroup",
        }
    }
}

/// Sparse HTML `<th>`/`<td>` table-cell attributes (`nv.html.table_cell`).
/// Kept separate from [`HtmlSemantics`] so non-table elements stay compact.
#[derive(NvTable)]
#[nv_table(name = "nv.html.table_cell", storage = "sparse", flags = "publish")]
pub struct HtmlTableCell {
    /// Header association scope for `<th>` cells (`col`, `row`, `colgroup`, `rowgroup`).
    #[effect(semantics)]
    pub scope: Option<HtmlCellScope>,
    /// Column span (`0` or `1` = default/omitted).
    #[effect(layout, semantics)]
    pub colspan: u16,
    /// Row span (`0` or `1` = default/omitted).
    #[effect(layout, semantics)]
    pub rowspan: u16,
    /// Space-separated IDs of associated `<th>` header cells (`headers` attribute).
    #[effect(semantics)]
    pub headers: Str,
    /// Short abbreviated description of a header cell (`abbr` attribute).
    #[effect(semantics)]
    pub abbr: Str,
}

/// Custom `data-*` attribute table (`nv.html.data_attrs`).
#[derive(NvTable)]
#[nv_table(name = "nv.html.data_attrs", storage = "sparse", flags = "publish")]
pub struct HtmlDataAttrs {
    /// Flat resource handle containing sorted `(key, value)` `data-*` attribute pairs.
    #[effect(semantics)]
    pub entries: Res<DataAttrList>,
}

/// Registers every `nativeview-web-html` table in the process-global registry.
///
/// # Examples
///
/// ```rust
/// nativeview_web_html::register_web_html_tables();
/// ```
pub fn register_web_html_tables() {
    let _ = WebHtml::slot();
    let _ = HtmlSemantics::slot();
    let _ = HtmlInvoker::slot();
    let _ = HtmlForm::slot();
    let _ = HtmlFormControl::slot();
    let _ = HtmlTableCell::slot();
    let _ = HtmlDataAttrs::slot();
    let _ = StreamBoundary::slot();
}

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}

    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}

    #[doc = include_str!("../docs/elements-forms-and-streaming.mdx")]
    mod elements_forms_and_streaming {}

    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}

#[cfg(test)]
mod tests;
