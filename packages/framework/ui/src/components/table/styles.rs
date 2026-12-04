//! Shared types, table-attribute writers, and style builders for [`super::Table`].

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::{table_attr, TableAttr};
use nativeview_store::{NodeId, Transaction};
use nativeview_accessibility::{TableSemantics, TableSortDirection};
use nativeview_tables::tables::{Overflow, OverflowWrap, TextAlign};
#[cfg(feature = "web-html")]
use nativeview_web_html::{DataAttrList, HtmlCellScope, HtmlDataAttrs, HtmlSemantics, HtmlTableCell, SemanticElement};

use crate::components::interactive::{active_bg, hover_bg};
use crate::theme::Theme;

/// Horizontal text and content alignment for [`super::TableHeaderCell`] and [`super::TableCell`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TableAlign {
    #[default]
    Left,
    Center,
    Right,
}

impl TableAlign {
    #[inline]
    pub(super) const fn text_align(self) -> TextAlign {
        match self {
            Self::Left => TextAlign::Left,
            Self::Center => TextAlign::Center,
            Self::Right => TextAlign::Right,
        }
    }

    #[inline]
    pub(super) const fn flex_align(self) -> FlexAlign {
        match self {
            Self::Left => FlexAlign::FlexStart,
            Self::Center => FlexAlign::Center,
            Self::Right => FlexAlign::FlexEnd,
        }
    }

    #[inline]
    pub(super) const fn flex_justify(self) -> FlexJustify {
        match self {
            Self::Left => FlexJustify::FlexStart,
            Self::Center => FlexJustify::Center,
            Self::Right => FlexJustify::FlexEnd,
        }
    }
}

/// Cross-platform `<th scope="...">` scope for [`super::TableHeaderCell`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TableHeaderScope {
    #[default]
    Col,
    Row,
    ColGroup,
    RowGroup,
}

impl TableHeaderScope {
    #[inline]
    pub(super) const fn aria_role(self) -> &'static str {
        match self {
            Self::Col | Self::ColGroup => "columnheader",
            Self::Row | Self::RowGroup => "rowheader",
        }
    }

    #[cfg(feature = "web-html")]
    #[inline]
    const fn into_html_scope(self) -> HtmlCellScope {
        match self {
            Self::Col => HtmlCellScope::Col,
            Self::Row => HtmlCellScope::Row,
            Self::ColGroup => HtmlCellScope::ColGroup,
            Self::RowGroup => HtmlCellScope::RowGroup,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum TableTag {
    Table,
    Caption,
    Thead,
    Tbody,
    Tfoot,
    Tr,
    Th,
    Td,
    Button,
}

#[cfg(feature = "web-html")]
fn write_html_element(tx: &mut Transaction<'_>, node: NodeId, el: &SemanticElement) {
    tx.edit::<HtmlSemantics>(node).element(Some(*el));
}

#[inline]
pub(super) fn tag_attr(tag: TableTag) -> Option<TableAttr> {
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
        Some(table_attr::<HtmlSemantics, _>(el, write_html_element))
    }
    #[cfg(not(feature = "web-html"))]
    {
        let _ = tag;
        None
    }
}

#[derive(PartialEq, Eq, Default)]
pub(super) struct TableSemanticsSpec {
    pub row_count: u32,
    pub col_count: u32,
    pub row_index: u32,
    pub col_index: u32,
    pub row_span: u16,
    pub col_span: u16,
    pub sort: Option<TableSortDirection>,
}

fn write_table_semantics(tx: &mut Transaction<'_>, node: NodeId, v: &TableSemanticsSpec) {
    tx.edit::<TableSemantics>(node)
        .row_count(v.row_count)
        .col_count(v.col_count)
        .row_index(v.row_index)
        .col_index(v.col_index)
        .row_span(v.row_span)
        .col_span(v.col_span)
        .sort(v.sort);
}

#[inline]
pub(super) fn table_semantics_attr(spec: TableSemanticsSpec) -> Option<TableAttr> {
    let any = spec.row_count > 0
        || spec.col_count > 0
        || spec.row_index > 0
        || spec.col_index > 0
        || spec.row_span > 1
        || spec.col_span > 1
        || spec.sort.is_some();
    any.then(|| table_attr::<TableSemantics, _>(spec, write_table_semantics))
}

#[cfg(feature = "web-html")]
#[derive(PartialEq, Eq)]
struct HtmlTableCellSpec {
    scope: Option<HtmlCellScope>,
    colspan: u16,
    rowspan: u16,
    headers: String,
    abbr: String,
}

#[cfg(feature = "web-html")]
fn write_html_table_cell(tx: &mut Transaction<'_>, node: NodeId, v: &HtmlTableCellSpec) {
    tx.edit::<HtmlTableCell>(node)
        .scope(v.scope)
        .colspan(v.colspan)
        .rowspan(v.rowspan)
        .headers(&v.headers)
        .abbr(&v.abbr);
}

pub(super) fn html_table_cell_attr(
    scope: Option<TableHeaderScope>,
    col_span: Option<u16>,
    row_span: Option<u16>,
    headers: Option<String>,
    abbr: Option<String>,
) -> Option<TableAttr> {
    #[cfg(feature = "web-html")]
    {
        let cs = col_span.unwrap_or(0);
        let rs = row_span.unwrap_or(0);
        let hdr = headers.unwrap_or_default();
        let ab = abbr.unwrap_or_default();
        if scope.is_none() && cs <= 1 && rs <= 1 && hdr.is_empty() && ab.is_empty() {
            return None;
        }
        Some(table_attr::<HtmlTableCell, _>(
            HtmlTableCellSpec {
                scope: scope.map(TableHeaderScope::into_html_scope),
                colspan: cs,
                rowspan: rs,
                headers: hdr,
                abbr: ab,
            },
            write_html_table_cell,
        ))
    }
    #[cfg(not(feature = "web-html"))]
    {
        let _ = (scope, col_span, row_span, headers, abbr);
        None
    }
}

#[cfg(feature = "web-html")]
fn write_numeric_data_attr(tx: &mut Transaction<'_>, node: NodeId, _: &()) {
    static NUMERIC_ATTRS: std::sync::LazyLock<DataAttrList> = std::sync::LazyLock::new(|| {
        DataAttrList::from_pairs(vec![("nv-numeric".to_owned(), "true".to_owned())])
    });
    tx.edit::<HtmlDataAttrs>(node)
        .entries(Some(NUMERIC_ATTRS.clone()));
}

/// Zero-per-render-allocation `data-nv-numeric="true"` table attribute for numeric cells.
#[inline]
pub(super) fn numeric_data_attr() -> Option<TableAttr> {
    #[cfg(feature = "web-html")]
    {
        Some(table_attr::<HtmlDataAttrs, _>((), write_numeric_data_attr))
    }
    #[cfg(not(feature = "web-html"))]
    {
        None
    }
}

/// Outer rounded wrapper style for [`super::Table`].
///
/// Omits `overflow-x: auto` when `sticky_header` is enabled so `position: sticky` on `<thead>`
/// and `<th>` sticks against the enclosing scrollport instead of trapping inside an unconstrained
/// scroll container.
pub(super) fn table_wrapper_style(theme: &Theme, sticky_header: bool) -> TypedStyle {
    let mut style = TypedStyle::new()
        .width_pct(100.0)
        .min_width_px(0.0)
        .radius(theme.radius.lg)
        .border(1.0, theme.border.default)
        .bg(theme.surface.base);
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
pub(super) fn base_cell_style(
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
pub(super) fn sort_button_style(theme: &Theme, align: TableAlign) -> TypedStyle {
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
        .on_focus_visible_with(|p| p.border_color(focus_border))
}

#[inline]
pub(super) const fn sort_glyph(sort: Option<TableSortDirection>) -> &'static str {
    match sort {
        Some(TableSortDirection::Ascending) => "▲",
        Some(TableSortDirection::Descending) => "▼",
        Some(TableSortDirection::Other) => "•",
        Some(TableSortDirection::None) | None => "⇅",
    }
}

#[inline]
pub(super) fn is_row_activation_key(ev: &KeyEvent) -> bool {
    let data = ev.data();
    !data.is_composing
        && !data.meta
        && !data.ctrl
        && !data.alt
        && matches!(data.key.as_str(), "Enter" | " " | "Space")
}
