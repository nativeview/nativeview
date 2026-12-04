//! Semantic cross-platform data table components: [`Table`], [`TableHead`], [`TableBody`],
//! [`TableFoot`], [`TableRow`], [`TableHeaderCell`], and [`TableCell`].
//!
//! Emits genuine HTML5 `<table>`/`<caption>`/`<thead>`/`<tbody>`/`<tfoot>`/`<tr>`/`<th>`/`<td>`
//! with `HtmlTableCell` (`scope`, `colspan`, `rowspan`, `headers`, `abbr`) on Web while preserving
//! native CSS table layout (`display: table / table-row / table-cell`, `width: auto`), and pairs
//! every table/row/cell with sparse [`nativeview_accessibility::TableSemantics`] + WAI-ARIA roles for
//! full AccessKit and Skia/Taffy layout parity.

mod cells;
mod styles;

use dioxus_core::{provide_context, try_consume_context, use_hook, EventHandler};
use dioxus_core_macro::Props;
use dioxus_signals::{ReadableExt, Signal, WritableExt};
use nativeview_abi::ColorRgba;
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::TableAttr;
use nativeview_tables::tables::TextAlign;

use crate::components::interactive::{active_bg, hover_bg};
use crate::theme::{composite, use_theme};

pub use cells::{TableCell, TableHeaderCell};
pub use styles::{TableAlign, TableHeaderScope};

use styles::{
    table_semantics_attr, table_wrapper_style, tag_attr, TableSemanticsSpec,
    TableTag,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct TableContext {
    pub dense: bool,
    pub striped: bool,
    pub sticky_header: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum TableSectionKind {
    Head,
    #[default]
    Body,
    Foot,
}

pub(super) fn use_table_context() -> TableContext {
    try_consume_context::<Signal<TableContext>>().map_or_default(|sig| *sig.read())
}

/// Root semantic table container (`<table>` on Web, AccessKit `Role::Table` on native) wrapped in
/// a rounded border container (horizontally scrollable unless `sticky_header` is enabled).
#[component]
pub fn Table(
    #[props(default)] caption: Option<String>,
    #[props(default)] dense: bool,
    #[props(default)] striped: bool,
    #[props(default)] sticky_header: bool,
    #[props(default)] row_count: Option<u32>,
    #[props(default)] col_count: Option<u32>,
    #[props(default)] aria_label: Option<String>,
    #[props(default)] nv_style: Option<TypedStyle>,
    #[props(default)] nv_table: Option<TableAttr>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] wrapper_test_id: Option<String>,
    children: Element,
) -> Element {
    let theme = use_theme();
    let next_ctx = TableContext {
        dense,
        striped,
        sticky_header,
    };
    let mut ctx = use_hook(|| provide_context(Signal::new(next_ctx)));
    if *ctx.peek() != next_ctx {
        ctx.set(next_ctx);
    }

    let table_meta = table_semantics_attr(TableSemanticsSpec {
        row_count: row_count.unwrap_or(0),
        col_count: col_count.unwrap_or(0),
        ..Default::default()
    });
    let combined_table = TableAttr::chain_all([tag_attr(TableTag::Table), table_meta, nv_table]);

    // On Web with `web-html`, native `<caption>` names the `<table>` directly; avoid duplicating it
    // into `aria-label`. Without `web-html`, fall back to `caption` as `accessibility_label`.
    #[cfg(feature = "web-html")]
    let effective_label = aria_label;
    #[cfg(not(feature = "web-html"))]
    let effective_label = aria_label.or_else(|| caption.clone());

    let wrap_style = table_wrapper_style(&theme, sticky_header);
    let table_style = TypedStyle::new()
        .width_pct(100.0)
        .merge_opt(nv_style.as_ref());
    let cap_pad_y = if dense { theme.spacing.xs } else { theme.spacing.sm };
    let table_children = if let Some(cap_text) = caption {
        rsx! {
            view {
                nv_table: tag_attr(TableTag::Caption),
                nv_style: TypedStyle::new()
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
    } else {
        children
    };

    rsx! {
        view {
            test_id: wrapper_test_id,
            nv_style: wrap_style,
            view {
                test_id: test_id,
                accessibility_role: "table",
                accessibility_label: effective_label,
                nv_table: combined_table,
                nv_style: table_style,
                {table_children}
            }
        }
    }
}

/// Semantic table header section (`<thead>` on Web).
#[component]
pub fn TableHead(
    #[props(default)] nv_style: Option<TypedStyle>,
    #[props(default)] nv_table: Option<TableAttr>,
    #[props(default)] test_id: Option<String>,
    children: Element,
) -> Element {
    let theme = use_theme();
    let ctx = use_table_context();
    use_hook(|| provide_context(TableSectionKind::Head));
    let mut style = TypedStyle::new().bg(theme.surface.subtle);
    if ctx.sticky_header {
        style = style.position_sticky().inset_top_px(0.0).z_index(1);
    }

    rsx! {
        view {
            test_id: test_id,
            nv_table: TableAttr::chain_opt(tag_attr(TableTag::Thead), nv_table),
            nv_style: style.merge_opt(nv_style.as_ref()),
            {children}
        }
    }
}

/// Semantic table body section (`<tbody>` on Web).
#[component]
pub fn TableBody(
    #[props(default)] nv_style: Option<TypedStyle>,
    #[props(default)] nv_table: Option<TableAttr>,
    #[props(default)] test_id: Option<String>,
    children: Element,
) -> Element {
    use_hook(|| provide_context(TableSectionKind::Body));
    rsx! {
        view {
            test_id: test_id,
            nv_table: TableAttr::chain_opt(tag_attr(TableTag::Tbody), nv_table),
            nv_style: TypedStyle::new().merge_opt(nv_style.as_ref()),
            {children}
        }
    }
}

/// Semantic table footer section (`<tfoot>` on Web).
#[component]
pub fn TableFoot(
    #[props(default)] nv_style: Option<TypedStyle>,
    #[props(default)] nv_table: Option<TableAttr>,
    #[props(default)] test_id: Option<String>,
    children: Element,
) -> Element {
    let theme = use_theme();
    use_hook(|| provide_context(TableSectionKind::Foot));
    let style = TypedStyle::new()
        .bg(theme.surface.subtle)
        .font_weight(600)
        .merge_opt(nv_style.as_ref());

    rsx! {
        view {
            test_id: test_id,
            nv_table: TableAttr::chain_opt(tag_attr(TableTag::Tfoot), nv_table),
            nv_style: style,
            {children}
        }
    }
}

/// Semantic table row (`<tr>` on Web, AccessKit `Role::Row` on native).
#[component]
pub fn TableRow(
    #[props(default)] row_index: Option<u32>,
    #[props(default)] even: Option<bool>,
    #[props(default)] selected: bool,
    #[props(default)] on_press: Option<EventHandler<()>>,
    #[props(default)] nv_style: Option<TypedStyle>,
    #[props(default)] nv_table: Option<TableAttr>,
    #[props(default)] test_id: Option<String>,
    children: Element,
) -> Element {
    let theme = use_theme();
    let ctx = use_table_context();
    let section = try_consume_context::<TableSectionKind>().unwrap_or_default();

    let row_meta = table_semantics_attr(TableSemanticsSpec {
        row_index: row_index.unwrap_or(0),
        ..Default::default()
    });
    let combined_table = TableAttr::chain_all([tag_attr(TableTag::Tr), row_meta, nv_table]);

    // Only `TableBody` rows are striped (never `TableHead` or `TableFoot`). Callers may pass
    // `even` explicitly (e.g. headerless tables); otherwise 1-based `row_index` stripes alternating
    // body rows (header = 1, body = 2, 3, ... -> odd > 1).
    let is_striped_row = ctx.striped
        && section == TableSectionKind::Body
        && even.unwrap_or_else(|| row_index.is_some_and(|i| i > 1 && i % 2 == 1));
    let base_bg = if selected {
        composite(theme.state.selected, theme.surface.base)
    } else if is_striped_row {
        theme.surface.canvas
    } else {
        ColorRgba::TRANSPARENT
    };

    // Reserve a 1px transparent border on every row (matching interactive focus-visible ring
    // geometry without drawing double borders around cells on Skia/Taffy).
    let mut style = TypedStyle::new()
        .flex_row()
        .border(1.0, ColorRgba::TRANSPARENT)
        .margin_top(-1.0);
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
                onkeydown: move |ev: KeyEvent| {
                    if crate::components::inputs::actions::is_activation_key(&ev) {
                        ev.stop_propagation();
                        handler.call(());
                    }
                },
                nv_table: combined_table,
                nv_style: style.merge_opt(nv_style.as_ref()),
                {children}
            }
        }
    } else {
        rsx! {
            view {
                test_id: test_id,
                accessibility_role: "row",
                "aria-selected": aria_selected,
                nv_table: combined_table,
                nv_style: style.merge_opt(nv_style.as_ref()),
                {children}
            }
        }
    }
}
