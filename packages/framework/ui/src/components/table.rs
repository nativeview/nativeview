//! Semantic cross-platform data table components: [`Table`], [`TableHead`], [`TableBody`],
//! [`TableFoot`], [`TableRow`], [`TableHeaderCell`], and [`TableCell`].
//!
//! Emits genuine HTML5 `<table>`/`<caption>`/`<thead>`/`<tbody>`/`<tfoot>`/`<tr>`/`<th>`/`<td>`
//! with `HtmlTableCell` (`scope`, `colspan`, `rowspan`, `headers`, `abbr`) on Web while preserving
//! native CSS table layout (`display: table / table-row / table-cell`, `width: auto`), and pairs
//! every table/row/cell with sparse [`TableSemantics`] + WAI-ARIA roles for full AccessKit and
//! Skia/Taffy layout parity.

use dioxus_core::{provide_context, try_consume_context, use_hook, EventHandler};
use dioxus_core_macro::Props;
use nve_abi::{ColorRgba, FlexAlign};
use nve_dioxus::prelude::*;
use nve_dioxus::{table_attr, TableAttr};
use nve_store::{NodeId, Transaction};
use nve_tables::tables::{Overflow, OverflowWrap, TableSemantics, TableSortDirection, TextAlign};
#[cfg(feature = "web-html")]
use nve_web_html::{HtmlSemantics, HtmlTableCell, SemanticElement, TableCellScope};

use crate::components::html_tables::html_data_attrs;
use crate::components::interactive::{active_bg, hover_bg};
use crate::theme::{composite, use_theme};

/// Horizontal text and content alignment for [`TableHeaderCell`] and [`TableCell`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TableAlign {
    #[default]
    Left,
    Center,
    Right,
}

impl TableAlign {
    #[inline]
    const fn text_align(self) -> TextAlign {
        match self {
            Self::Left => TextAlign::Left,
            Self::Center => TextAlign::Center,
            Self::Right => TextAlign::Right,
        }
    }

    #[inline]
    const fn flex_align(self) -> FlexAlign {
        match self {
            Self::Left => FlexAlign::FlexStart,
            Self::Center => FlexAlign::Center,
            Self::Right => FlexAlign::FlexEnd,
        }
    }
}

/// Cross-platform `<th scope="...">` scope for [`TableHeaderCell`].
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
    const fn aria_role(self) -> &'static str {
        match self {
            Self::Col | Self::ColGroup => "columnheader",
            Self::Row | Self::RowGroup => "rowheader",
        }
    }

    #[cfg(feature = "web-html")]
    #[inline]
    const fn into_html_scope(self) -> TableCellScope {
        match self {
            Self::Col => TableCellScope::Col,
            Self::Row => TableCellScope::Row,
            Self::ColGroup => TableCellScope::ColGroup,
            Self::RowGroup => TableCellScope::RowGroup,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct TableContext {
    dense: bool,
    striped: bool,
    sticky_header: bool,
}

#[derive(Clone, Copy)]
enum TableTag {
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
fn tag_attr(tag: TableTag) -> Option<TableAttr> {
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
struct TableSemanticsSpec {
    row_count: u32,
    col_count: u32,
    row_index: u32,
    col_index: u32,
    row_span: u16,
    col_span: u16,
    sort: Option<TableSortDirection>,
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
fn table_semantics_attr(spec: TableSemanticsSpec) -> Option<TableAttr> {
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
    scope: Option<TableCellScope>,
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

fn html_table_cell_attr(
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

/// Cell style shared by [`TableHeaderCell`] and [`TableCell`].
///
/// Uses `flex-basis: 0px` + `flex-grow` (NOT `width: 0px`) so Taffy/Skia distributes column widths
/// evenly while Web's `:where(th.nve, td.nve) { display: table-cell; width: auto }` remains
/// untouched (`flex-basis` is ignored on CSS `table-cell`).
fn base_cell_style(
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
        .align_items(align.flex_align())
        .text_align(align.text_align())
        .overflow_wrap(OverflowWrap::BreakWord)
}

#[inline]
const fn sort_glyph(sort: Option<TableSortDirection>) -> &'static str {
    match sort {
        Some(TableSortDirection::Ascending) => "▲",
        Some(TableSortDirection::Descending) => "▼",
        Some(TableSortDirection::Other) => "•",
        Some(TableSortDirection::None) | None => "⇅",
    }
}

/// Root semantic table container (`<table>` on Web, AccessKit `Role::Table` on native) wrapped in
/// a horizontally scrollable rounded border container.
#[component]
pub fn Table(
    #[props(default)] caption: Option<String>,
    #[props(default)] dense: bool,
    #[props(default)] striped: bool,
    #[props(default)] sticky_header: bool,
    #[props(default)] row_count: Option<u32>,
    #[props(default)] col_count: Option<u32>,
    #[props(default)] aria_label: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] nve_table: Option<TableAttr>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] wrapper_test_id: Option<String>,
    children: Element,
) -> Element {
    let theme = use_theme();
    use_hook(|| {
        provide_context(TableContext {
            dense,
            striped,
            sticky_header,
        })
    });

    let table_meta = table_semantics_attr(TableSemanticsSpec {
        row_count: row_count.unwrap_or(0),
        col_count: col_count.unwrap_or(0),
        ..Default::default()
    });
    let combined_table = TableAttr::chain_all([tag_attr(TableTag::Table), table_meta, nve_table]);

    let effective_label = aria_label.or_else(|| caption.clone());
    let wrap_style = TypedStyle::new()
        .width_pct(100.0)
        .min_width_px(0.0)
        .overflow_x(Overflow::Auto)
        .radius(theme.radius.lg)
        .border(1.0, theme.border.default)
        .bg(theme.surface.base);
    let table_style = TypedStyle::new()
        .width_pct(100.0)
        .merge_opt(nve_style.as_ref());
    let cap_pad_y = if dense { theme.spacing.xs } else { theme.spacing.sm };
    let inner_table = if let Some(cap_text) = caption {
        rsx! {
            view {
                test_id: test_id,
                accessibility_role: "table",
                accessibility_label: effective_label,
                nve_table: combined_table,
                nve_style: table_style,
                view {
                    nve_table: tag_attr(TableTag::Caption),
                    nve_style: TypedStyle::new()
                        .padding_xy(theme.spacing.md, cap_pad_y)
                        .bg(theme.surface.subtle)
                        .color(theme.text.secondary)
                        .font_size(theme.typography.label.size)
                        .font_weight(theme.typography.label.weight)
                        .line_height_ratio(theme.typography.label.line_height)
                        .text_align(TextAlign::Left),
                    text { "{cap_text}" }
                }
                {children}
            }
        }
    } else {
        rsx! {
            view {
                test_id: test_id,
                accessibility_role: "table",
                accessibility_label: effective_label,
                nve_table: combined_table,
                nve_style: table_style,
                {children}
            }
        }
    };

    rsx! {
        view {
            test_id: wrapper_test_id,
            nve_style: wrap_style,
            {inner_table}
        }
    }
}

/// Semantic table header section (`<thead>` on Web).
#[component]
pub fn TableHead(
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] nve_table: Option<TableAttr>,
    #[props(default)] test_id: Option<String>,
    children: Element,
) -> Element {
    let theme = use_theme();
    let ctx = try_consume_context::<TableContext>().unwrap_or_default();
    let mut style = TypedStyle::new().bg(theme.surface.subtle);
    if ctx.sticky_header {
        style = style.position_sticky().inset_top_px(0.0).z_index(1);
    }

    rsx! {
        view {
            test_id: test_id,
            nve_table: TableAttr::chain_opt(tag_attr(TableTag::Thead), nve_table),
            nve_style: style.merge_opt(nve_style.as_ref()),
            {children}
        }
    }
}

/// Semantic table body section (`<tbody>` on Web).
#[component]
pub fn TableBody(
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] nve_table: Option<TableAttr>,
    #[props(default)] test_id: Option<String>,
    children: Element,
) -> Element {
    rsx! {
        view {
            test_id: test_id,
            nve_table: TableAttr::chain_opt(tag_attr(TableTag::Tbody), nve_table),
            nve_style: TypedStyle::new().merge_opt(nve_style.as_ref()),
            {children}
        }
    }
}

/// Semantic table footer section (`<tfoot>` on Web).
#[component]
pub fn TableFoot(
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] nve_table: Option<TableAttr>,
    #[props(default)] test_id: Option<String>,
    children: Element,
) -> Element {
    let theme = use_theme();
    let style = TypedStyle::new()
        .bg(theme.surface.subtle)
        .font_weight(600)
        .merge_opt(nve_style.as_ref());

    rsx! {
        view {
            test_id: test_id,
            nve_table: TableAttr::chain_opt(tag_attr(TableTag::Tfoot), nve_table),
            nve_style: style,
            {children}
        }
    }
}

/// Semantic table row (`<tr>` on Web, AccessKit `Role::Row` on native).
#[component]
pub fn TableRow(
    #[props(default)] row_index: Option<u32>,
    #[props(default)] selected: bool,
    #[props(default)] on_press: Option<EventHandler<()>>,
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] nve_table: Option<TableAttr>,
    #[props(default)] test_id: Option<String>,
    children: Element,
) -> Element {
    let theme = use_theme();
    let ctx = try_consume_context::<TableContext>().unwrap_or_default();

    let row_meta = table_semantics_attr(TableSemanticsSpec {
        row_index: row_index.unwrap_or(0),
        ..Default::default()
    });
    let combined_table = TableAttr::chain_all([tag_attr(TableTag::Tr), row_meta, nve_table]);

    // `row_index` is 1-based (header = 1, first body row = 2, second = 3): stripe alternating body rows.
    let is_striped_row = ctx.striped && row_index.is_some_and(|i| i > 1 && i % 2 == 1);
    let base_bg = if selected {
        composite(theme.state.selected, theme.surface.base)
    } else if is_striped_row {
        theme.surface.canvas
    } else {
        ColorRgba::TRANSPARENT
    };

    let mut style = TypedStyle::new()
        .flex_row()
        .border(1.0, theme.border.subtle);
    if base_bg.a > 0 {
        style = style.bg(base_bg);
    }

    let aria_selected = selected.then_some("true");

    if let Some(handler) = on_press {
        let hover = hover_bg(&theme, base_bg);
        let active = active_bg(&theme, base_bg);
        let focus_border = theme.border.focus;
        style = style
            .cursor(CursorKind::Pointer)
            .on_hover_with(|p| p.bg(hover))
            .on_active_with(|p| p.bg(active))
            .on_focus_visible_with(|p| p.border_color(focus_border));
        rsx! {
            view {
                test_id: test_id,
                accessibility_role: "row",
                "aria-selected": aria_selected,
                tab_index: 0,
                onpress: move |_| handler.call(()),
                nve_table: combined_table,
                nve_style: style.merge_opt(nve_style.as_ref()),
                {children}
            }
        }
    } else {
        rsx! {
            view {
                test_id: test_id,
                accessibility_role: "row",
                "aria-selected": aria_selected,
                nve_table: combined_table,
                nve_style: style.merge_opt(nve_style.as_ref()),
                {children}
            }
        }
    }
}

/// Semantic table header cell (`<th scope="...">` on Web, AccessKit `ColumnHeader` / `RowHeader`).
#[component]
pub fn TableHeaderCell(
    #[props(default)] scope: TableHeaderScope,
    #[props(default)] align: TableAlign,
    #[props(default)] sort: Option<TableSortDirection>,
    #[props(default)] on_sort: Option<EventHandler<()>>,
    #[props(default)] col_index: Option<u32>,
    #[props(default)] col_span: Option<u16>,
    #[props(default)] row_span: Option<u16>,
    #[props(default)] abbr: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] nve_table: Option<TableAttr>,
    #[props(default)] test_id: Option<String>,
    children: Element,
) -> Element {
    let theme = use_theme();
    let ctx = try_consume_context::<TableContext>().unwrap_or_default();

    let cell_html = html_table_cell_attr(Some(scope), col_span, row_span, None, abbr);
    let cell_meta = table_semantics_attr(TableSemanticsSpec {
        col_index: col_index.unwrap_or(0),
        row_span: row_span.unwrap_or(0),
        col_span: col_span.unwrap_or(0),
        sort,
        ..Default::default()
    });
    let combined_table =
        TableAttr::chain_all([tag_attr(TableTag::Th), cell_html, cell_meta, nve_table]);

    let (pad_x, pad_y) = if ctx.dense { (10.0, 5.0) } else { (12.0, 9.0) };
    let mut style = base_cell_style(align, col_span, pad_x, pad_y, theme.border.subtle)
        .font_size(theme.typography.ui.size)
        .font_weight(600)
        .line_height_ratio(theme.typography.ui.line_height)
        .color(theme.text.primary);
    if ctx.sticky_header && matches!(scope, TableHeaderScope::Col | TableHeaderScope::ColGroup) {
        style = style.bg(theme.surface.subtle);
    }
    let final_style = style.merge_opt(nve_style.as_ref());

    if let Some(handler) = on_sort {
        let hover = hover_bg(&theme, theme.surface.subtle);
        let active = active_bg(&theme, theme.surface.subtle);
        let focus_border = theme.border.focus;
        let glyph = sort_glyph(sort);
        let glyph_color = match sort {
            Some(TableSortDirection::Ascending | TableSortDirection::Descending) => {
                theme.status.accent.text
            }
            _ => theme.text.tertiary,
        };
        let btn_style = TypedStyle::new()
            .flex_row()
            .align_items(FlexAlign::Center)
            .gap(theme.spacing.xs)
            .padding_xy(4.0, 2.0)
            .radius(theme.radius.sm)
            .border(1.0, ColorRgba::TRANSPARENT)
            .cursor(CursorKind::Pointer)
            .on_hover_with(|p| p.bg(hover))
            .on_active_with(|p| p.bg(active))
            .on_focus_visible_with(|p| p.border_color(focus_border));

        rsx! {
            view {
                test_id: test_id,
                accessibility_role: scope.aria_role(),
                nve_table: combined_table,
                nve_style: final_style,
                pressable {
                    accessibility_role: "button",
                    tab_index: 0,
                    nve_table: tag_attr(TableTag::Button),
                    nve_style: btn_style,
                    onpress: move |_| handler.call(()),
                    {children}
                    text {
                        "aria-hidden": "true",
                        nve_style: TypedStyle::new()
                            .font_size(theme.typography.caption.size)
                            .color(glyph_color),
                        "{glyph}"
                    }
                }
            }
        }
    } else {
        rsx! {
            view {
                test_id: test_id,
                accessibility_role: scope.aria_role(),
                nve_table: combined_table,
                nve_style: final_style,
                {children}
            }
        }
    }
}

/// Semantic table data cell (`<td>` on Web, AccessKit `Role::Cell` on native).
#[component]
pub fn TableCell(
    #[props(default)] align: Option<TableAlign>,
    #[props(default)] col_index: Option<u32>,
    #[props(default)] col_span: Option<u16>,
    #[props(default)] row_span: Option<u16>,
    #[props(default)] headers: Option<String>,
    #[props(default)] numeric: bool,
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] nve_table: Option<TableAttr>,
    #[props(default)] test_id: Option<String>,
    children: Element,
) -> Element {
    let theme = use_theme();
    let ctx = try_consume_context::<TableContext>().unwrap_or_default();

    let cell_html = html_table_cell_attr(None, col_span, row_span, headers, None);
    let cell_meta = table_semantics_attr(TableSemanticsSpec {
        col_index: col_index.unwrap_or(0),
        row_span: row_span.unwrap_or(0),
        col_span: col_span.unwrap_or(0),
        ..Default::default()
    });
    let numeric_attr = if numeric {
        html_data_attrs(vec![("nve-numeric".to_owned(), "true".to_owned())])
    } else {
        None
    };
    let combined_table = TableAttr::chain_all([
        tag_attr(TableTag::Td),
        cell_html,
        cell_meta,
        numeric_attr,
        nve_table,
    ]);

    let resolved_align = align.unwrap_or(if numeric {
        TableAlign::Right
    } else {
        TableAlign::Left
    });
    let (pad_x, pad_y) = if ctx.dense { (10.0, 4.0) } else { (12.0, 8.0) };
    let style = base_cell_style(resolved_align, col_span, pad_x, pad_y, theme.border.subtle)
        .font_size(theme.typography.ui.size)
        .line_height_ratio(theme.typography.ui.line_height)
        .color(theme.text.primary)
        .merge_opt(nve_style.as_ref());

    rsx! {
        view {
            test_id: test_id,
            accessibility_role: "cell",
            nve_table: combined_table,
            nve_style: style,
            {children}
        }
    }
}
