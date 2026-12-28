//! Shared types, table-modifier writers, and style builders for [`super::Table`].

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_accessibility::{TableSemantics, TableSortDirection};
use nativeview_store::{NodeId, Transaction};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Overflow, OverflowWrap, TextAlign};
use nativeview_tables::{CursorKind, StylePatchExt};
#[cfg(feature = "web-html")]
use nativeview_view::table_fn;
use nativeview_view::{ModifierList, Prop, table_effect};
#[cfg(feature = "web-html")]
use nativeview_web_html::{
    DataAttrList, HtmlCellScope, HtmlDataAttrs, HtmlSemantics, HtmlTableCell, SemanticElement,
};

use crate::components::interactive::{active_bg, hover_bg};
use crate::theme::Theme;

/// Horizontal text and content alignment for [`super::TableHeaderCell`] and [`super::TableCell`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TableAlign {
    /// Align cell content to the leading edge (left in left-to-right layouts).
    #[default]
    Left = 0,
    /// Center cell content horizontally.
    Center = 1,
    /// Align cell content to the trailing edge (right in left-to-right layouts; recommended for numeric columns).
    Right = 2,
}

impl TableAlign {
    /// Converts alignment to a text alignment token.
    #[inline]
    pub const fn text_align(self) -> TextAlign {
        [TextAlign::Start, TextAlign::Center, TextAlign::End][self as usize]
    }

    /// Converts alignment to a cross-axis flex alignment token.
    #[inline]
    pub const fn flex_align(self) -> FlexAlign {
        [FlexAlign::FlexStart, FlexAlign::Center, FlexAlign::FlexEnd][self as usize]
    }

    /// Converts alignment to a main-axis flex justification token.
    #[inline]
    pub const fn flex_justify(self) -> FlexJustify {
        [
            FlexJustify::FlexStart,
            FlexJustify::Center,
            FlexJustify::FlexEnd,
        ][self as usize]
    }
}

/// Cross-platform `<th scope="...">` scope for [`super::TableHeaderCell`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TableHeaderScope {
    /// Header applies to all cells in its column (`scope="col"`).
    #[default]
    Col = 0,
    /// Header applies to all cells in its row (`scope="row"`).
    Row = 1,
    /// Header applies to a group of columns (`scope="colgroup"`).
    ColGroup = 2,
    /// Header applies to a group of rows (`scope="rowgroup"`).
    RowGroup = 3,
}

impl TableHeaderScope {
    #[cfg(feature = "web-html")]
    #[inline]
    const fn into_html_scope(self) -> HtmlCellScope {
        [
            HtmlCellScope::Col,
            HtmlCellScope::Row,
            HtmlCellScope::ColGroup,
            HtmlCellScope::RowGroup,
        ][self as usize]
    }
}

/// Semantic HTML5 table tag emitted by [`push_tag_mod`].
#[derive(Clone, Copy)]
pub enum TableTag {
    /// `<table>`
    Table,
    /// `<caption>`
    Caption,
    /// `<thead>`
    Thead,
    /// `<tbody>`
    Tbody,
    /// `<tfoot>`
    Tfoot,
    /// `<tr>`
    Tr,
    /// `<th>`
    Th,
    /// `<td>`
    Td,
    /// `<button>`
    Button,
}

/// Attaches the semantic HTML table element tag modifier to `mods`.
#[inline]
pub fn push_tag_mod(mods: &mut ModifierList, tag: TableTag) {
    #[cfg(feature = "web-html")]
    {
        let el = match tag {
            TableTag::Table => SemanticElement::Table,
            TableTag::Caption => SemanticElement::Caption,
            TableTag::Thead => SemanticElement::Thead,
            TableTag::Tbody => SemanticElement::Tbody,
            TableTag::Tfoot => SemanticElement::Tfoot,
            TableTag::Tr => SemanticElement::Tr,
            TableTag::Th => SemanticElement::Th,
            TableTag::Td => SemanticElement::Td,
            TableTag::Button => SemanticElement::Button,
        };
        mods.push(table_fn(move |tx, node| {
            tx.edit::<HtmlSemantics>(node).element(Some(el));
        }));
    }
    #[cfg(not(feature = "web-html"))]
    {
        let _ = (mods, tag);
    }
}

/// Sparse accessibility table coordinate and span metadata for a table node.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct TableSemanticsSpec {
    /// Total number of rows in the table (`aria-rowcount`).
    pub row_count: u32,
    /// Total number of columns in the table (`aria-colcount`).
    pub col_count: u32,
    /// 1-based row index (`aria-rowindex`).
    pub row_index: u32,
    /// 1-based column index (`aria-colindex`).
    pub col_index: u32,
    /// Number of rows spanned (`aria-rowspan`).
    pub row_span: u16,
    /// Number of columns spanned (`aria-colspan`).
    pub col_span: u16,
    /// Active sort direction (`aria-sort`).
    pub sort: Option<TableSortDirection>,
}

impl TableSemanticsSpec {
    /// Returns `true` when any table coordinate, span, or sort field is non-default.
    #[inline]
    pub fn is_active(&self) -> bool {
        self.row_count > 0
            || self.col_count > 0
            || self.row_index > 0
            || self.col_index > 0
            || self.row_span > 1
            || self.col_span > 1
            || self.sort.is_some()
    }
}

fn write_table_semantics(tx: &mut Transaction<'_>, node: NodeId, v: &TableSemanticsSpec) {
    if !v.is_active() {
        if tx.store().has::<TableSemantics>(node) {
            tx.detach::<TableSemantics>(node);
        }
        return;
    }
    tx.edit::<TableSemantics>(node)
        .row_count(v.row_count)
        .col_count(v.col_count)
        .row_index(nativeview_accessibility::AriaTableIndex(v.row_index))
        .col_index(nativeview_accessibility::AriaTableIndex(v.col_index))
        .row_span(v.row_span)
        .col_span(v.col_span)
        .sort(v.sort);
}

/// Attaches a reactive `TableSemantics` writer modifier to `mods`.
#[inline]
pub fn push_table_semantics_mod(mods: &mut ModifierList, spec: Prop<TableSemanticsSpec>) {
    if let Prop::Static(ref v) = spec
        && !v.is_active()
    {
        return;
    }
    mods.push(table_effect(spec, write_table_semantics));
}

/// HTML5 `<th>`/`<td>` attribute specification (`scope`, `colspan`, `rowspan`, `headers`, `abbr`).
#[cfg(feature = "web-html")]
#[derive(Clone, PartialEq, Eq, Default)]
pub struct HtmlTableCellSpec {
    /// HTML cell header scope (`col`, `row`, `colgroup`, `rowgroup`).
    pub scope: Option<HtmlCellScope>,
    /// HTML `colspan` attribute value.
    pub colspan: u16,
    /// HTML `rowspan` attribute value.
    pub rowspan: u16,
    /// Space-separated header IDs for the HTML `headers` attribute.
    pub headers: String,
    /// Abbreviated header label for the HTML `abbr` attribute.
    pub abbr: String,
}

#[cfg(feature = "web-html")]
impl HtmlTableCellSpec {
    /// Constructs an [`HtmlTableCellSpec`] from optional semantic cell props.
    #[inline]
    pub fn new(
        scope: Option<TableHeaderScope>,
        col_span: Option<u16>,
        row_span: Option<u16>,
        headers: Option<String>,
        abbr: Option<String>,
    ) -> Self {
        Self {
            scope: scope.map(TableHeaderScope::into_html_scope),
            colspan: col_span.unwrap_or(0),
            rowspan: row_span.unwrap_or(0),
            headers: headers.unwrap_or_default(),
            abbr: abbr.unwrap_or_default(),
        }
    }

    #[inline]
    fn is_active(&self) -> bool {
        self.scope.is_some()
            || self.colspan > 1
            || self.rowspan > 1
            || !self.headers.is_empty()
            || !self.abbr.is_empty()
    }
}

#[cfg(feature = "web-html")]
fn write_html_table_cell(tx: &mut Transaction<'_>, node: NodeId, v: &HtmlTableCellSpec) {
    if !v.is_active() {
        if tx.store().has::<HtmlTableCell>(node) {
            tx.detach::<HtmlTableCell>(node);
        }
        return;
    }
    tx.edit::<HtmlTableCell>(node)
        .scope(v.scope)
        .colspan(v.colspan)
        .rowspan(v.rowspan)
        .headers(&v.headers)
        .abbr(&v.abbr);
}

/// Attaches a reactive `HtmlTableCell` writer modifier to `mods`.
#[cfg(feature = "web-html")]
pub fn push_html_table_cell_mod(mods: &mut ModifierList, spec: Prop<HtmlTableCellSpec>) {
    if let Prop::Static(ref v) = spec
        && !v.is_active()
    {
        return;
    }
    mods.push(table_effect(spec, write_html_table_cell));
}

/// Zero-per-render-allocation `data-nv-numeric="true"` table modifier for numeric cells.
#[inline]
pub fn push_numeric_data_mod(mods: &mut ModifierList, numeric: Prop<bool>) {
    #[cfg(feature = "web-html")]
    {
        if matches!(numeric, Prop::Static(false)) {
            return;
        }
        mods.push(table_effect(numeric, |tx, node, &is_num| {
            static NUMERIC_ATTRS: std::sync::LazyLock<DataAttrList> =
                std::sync::LazyLock::new(|| {
                    DataAttrList::from_pairs(vec![("nv-numeric".to_owned(), "true".to_owned())])
                });
            let existing: Vec<(String, String)> = tx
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

            if is_num {
                let has_other = existing.iter().any(|(k, _)| k != "nv-numeric");
                if !has_other {
                    tx.edit::<HtmlDataAttrs>(node).entries(Some(&NUMERIC_ATTRS));
                } else {
                    let mut pairs: Vec<(String, String)> = existing
                        .into_iter()
                        .filter(|(k, _)| k != "nv-numeric")
                        .collect();
                    pairs.push(("nv-numeric".to_owned(), "true".to_owned()));
                    let list = DataAttrList::from_pairs(pairs);
                    tx.edit::<HtmlDataAttrs>(node).entries(Some(&list));
                }
            } else if tx.store().has::<HtmlDataAttrs>(node) {
                let had_numeric = existing.iter().any(|(k, _)| k == "nv-numeric");
                let remaining: Vec<(String, String)> = existing
                    .into_iter()
                    .filter(|(k, _)| k != "nv-numeric")
                    .collect();
                if remaining.is_empty() {
                    tx.detach::<HtmlDataAttrs>(node);
                } else if had_numeric {
                    let list = DataAttrList::from_pairs(remaining);
                    tx.edit::<HtmlDataAttrs>(node).entries(Some(&list));
                }
            }
        }));
    }
    #[cfg(not(feature = "web-html"))]
    {
        let _ = (mods, numeric);
    }
}

/// Outer rounded wrapper style for [`super::Table`].
///
/// Keeps the rounded border, background fill, and corner clipping unmasked while horizontal
/// scrolling (and any fading scroll edge) lives on the inner `table-scroll` viewport. Uses
/// `overflow: visible` when `sticky_header` is enabled so `position: sticky` on `<thead>` and
/// `<th>` sticks against the enclosing scrollport.
pub fn table_wrapper_style(theme: &Theme, sticky_header: bool) -> TypedStyle {
    let mut style = TypedStyle::new()
        .width_pct(100.0)
        .min_width_px(0.0)
        .radius(theme.radius.lg)
        .border(1.0, theme.border.default)
        .bg(theme.surface.base);
    if !sticky_header {
        style = style.overflow(Overflow::Hidden);
    }
    style
}

/// Inner horizontal scrolling viewport style for [`super::Table`].
pub fn table_scroll_style(sticky_header: bool) -> TypedStyle {
    let mut style = TypedStyle::new().width_pct(100.0).min_width_px(0.0);
    if !sticky_header {
        style = style.overflow_x(Overflow::Auto);
    }
    style
}

/// Cell style shared by [`super::TableHeaderCell`] and [`super::TableCell`].
///
/// Uses `flex-basis: 0px` + `flex-grow` (NOT `width: 0px`) so Taffy/Skia distributes column widths
/// evenly while Web's `:where(th.nv, td.nv) { display: table-cell; width: auto }` remains
/// untouched. Negative top/left 1px margins overlap adjacent borders on Skia/Taffy into crisp
/// single-edge dividers and are ignored by CSS 2.1 on Web `display: table-cell`.
pub fn base_cell_style(
    align: TableAlign,
    col_span: Option<u16>,
    pad_x: f32,
    pad_y: f32,
    border_color: ColorRgba,
) -> TypedStyle {
    let span = f32::from(col_span.unwrap_or(1).max(1));
    TypedStyle::new()
        .flex_grow(span)
        .flex_shrink(1.0)
        .flex_basis_px(0.0)
        .min_width_px(0.0)
        .padding_xy(pad_x, pad_y)
        .border(1.0, border_color)
        .margin_top(-1.0)
        .margin_left(-1.0)
        .align_items(align.flex_align())
        .text_align(align.text_align())
        .overflow_wrap(OverflowWrap::BreakWord)
}

/// Full-width sort trigger button style inside sortable [`super::TableHeaderCell`].
pub fn sort_button_style(theme: &Theme, align: TableAlign) -> TypedStyle {
    let hover = hover_bg(theme, theme.surface.subtle);
    let active = active_bg(theme, theme.surface.subtle);
    let focus_border = theme.border.focus;
    TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .align_items(FlexAlign::Center)
        .justify_content(align.flex_justify())
        .gap(theme.spacing.xs)
        .padding_xy(4.0, 2.0)
        .radius(theme.radius.sm)
        .border(1.0, ColorRgba::TRANSPARENT)
        .cursor(CursorKind::Pointer)
        .on_hover_with(|p| p.bg(hover))
        .on_active_with(|p| p.bg(active))
        .on_focus_visible_with(|p| p.outline(2.0, focus_border).outline_offset(2.0))
}

/// Returns the visual sort indicator glyph for a column's [`TableSortDirection`].
#[inline]
pub const fn sort_glyph(sort: Option<TableSortDirection>) -> &'static str {
    match sort {
        Some(TableSortDirection::Ascending) => "▲",
        Some(TableSortDirection::Descending) => "▼",
        Some(TableSortDirection::Other) => "•",
        Some(TableSortDirection::None) | None => "⇅",
    }
}
