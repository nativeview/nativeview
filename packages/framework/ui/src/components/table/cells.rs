//! Semantic table header and data cell components ([`TableHeaderCell`], [`TableCell`]).

use dioxus_core::EventHandler;
use dioxus_core_macro::Props;
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::TableAttr;
use nativeview_accessibility::TableSortDirection;

use crate::components::actions::ButtonPressable;
use crate::components::html_tables::html_invoker_table;
use crate::theme::use_theme;

use super::styles::{
    base_cell_style, html_table_cell_attr, numeric_data_attr, sort_button_style, sort_glyph,
    table_semantics_attr, tag_attr, TableAlign, TableHeaderScope, TableSemanticsSpec, TableTag,
};
use super::use_table_context;

/// Semantic table header cell (`<th scope="...">` on Web, AccessKit `ColumnHeader` / `RowHeader`).
#[component]
pub fn TableHeaderCell(
    #[props(default)] scope: TableHeaderScope,
    #[props(default)] align: TableAlign,
    #[props(default)] sort: Option<TableSortDirection>,
    #[props(default)] on_sort: Option<EventHandler<()>>,
    #[props(default)] row_index: Option<u32>,
    #[props(default)] col_index: Option<u32>,
    #[props(default)] col_span: Option<u16>,
    #[props(default)] row_span: Option<u16>,
    #[props(default)] headers: Option<String>,
    #[props(default)] abbr: Option<String>,
    #[props(default)] nv_style: Option<TypedStyle>,
    #[props(default)] nv_table: Option<TableAttr>,
    #[props(default)] test_id: Option<String>,
    children: Element,
) -> Element {
    let theme = use_theme();
    let ctx = use_table_context();

    let cell_html = html_table_cell_attr(Some(scope), col_span, row_span, headers, abbr);
    let cell_meta = table_semantics_attr(TableSemanticsSpec {
        row_index: row_index.unwrap_or(0),
        col_index: col_index.unwrap_or(0),
        row_span: row_span.unwrap_or(0),
        col_span: col_span.unwrap_or(0),
        sort,
        ..Default::default()
    });
    let combined_table =
        TableAttr::chain_all([tag_attr(TableTag::Th), cell_html, cell_meta, nv_table]);

    let (pad_x, pad_y) = if ctx.dense { (10.0, 5.0) } else { (12.0, 9.0) };
    let mut style = base_cell_style(align, col_span, pad_x, pad_y, theme.border.subtle)
        .font_size(theme.typography.ui.size)
        .font_weight(600)
        .line_height_ratio(theme.typography.ui.line_height)
        .color(theme.text.primary);
    if ctx.sticky_header && matches!(scope, TableHeaderScope::Col | TableHeaderScope::ColGroup) {
        style = style
            .bg(theme.surface.subtle)
            .position_sticky()
            .inset_top_px(0.0)
            .z_index(1);
    }
    let final_style = style.merge_opt(nv_style.as_ref());

    if let Some(handler) = on_sort {
        let glyph = sort_glyph(sort);
        let glyph_color = match sort {
            Some(TableSortDirection::Ascending | TableSortDirection::Descending) => {
                theme.status.accent.text
            }
            _ => theme.text.tertiary,
        };
        let btn_style = sort_button_style(&theme, align);
        let btn_table = TableAttr::chain_opt(
            tag_attr(TableTag::Button),
            html_invoker_table(Some("button".to_owned()), None, None, None, None, None, None),
        );

        rsx! {
            view {
                test_id: test_id,
                accessibility_role: scope.aria_role(),
                nv_table: combined_table,
                nv_style: final_style,
                ButtonPressable {
                    tab_index: 0,
                    nv_table: btn_table,
                    nv_style: btn_style,
                    on_press: Some(handler),
                    {children}
                    text {
                        "aria-hidden": "true",
                        nv_style: TypedStyle::new()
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
                nv_table: combined_table,
                nv_style: final_style,
                {children}
            }
        }
    }
}

/// Semantic table data cell (`<td>` on Web, AccessKit `Role::Cell` on native).
#[component]
pub fn TableCell(
    #[props(default)] align: Option<TableAlign>,
    #[props(default)] row_index: Option<u32>,
    #[props(default)] col_index: Option<u32>,
    #[props(default)] col_span: Option<u16>,
    #[props(default)] row_span: Option<u16>,
    #[props(default)] headers: Option<String>,
    #[props(default)] numeric: bool,
    #[props(default)] nv_style: Option<TypedStyle>,
    #[props(default)] nv_table: Option<TableAttr>,
    #[props(default)] test_id: Option<String>,
    children: Element,
) -> Element {
    let theme = use_theme();
    let ctx = use_table_context();

    let cell_html = html_table_cell_attr(None, col_span, row_span, headers, None);
    let cell_meta = table_semantics_attr(TableSemanticsSpec {
        row_index: row_index.unwrap_or(0),
        col_index: col_index.unwrap_or(0),
        row_span: row_span.unwrap_or(0),
        col_span: col_span.unwrap_or(0),
        ..Default::default()
    });
    let numeric_attr = numeric.then(numeric_data_attr).flatten();
    let combined_table = TableAttr::chain_all([
        tag_attr(TableTag::Td),
        cell_html,
        cell_meta,
        numeric_attr,
        nv_table,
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
        .merge_opt(nv_style.as_ref());

    rsx! {
        view {
            test_id: test_id,
            accessibility_role: "cell",
            nv_table: combined_table,
            nv_style: style,
            {children}
        }
    }
}
