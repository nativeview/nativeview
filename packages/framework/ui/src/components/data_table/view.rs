//! Production [`DataTable`] view component composing over [`VirtualGrid2D`], [`VirtualList`],
//! [`TableSemantics`], [`nativeview_primitives::data_table`], and public
//! `crate::components::data_table::*` modules (`[INV:ui-components-public-imports]` clean).

use std::cell::Cell;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_accessibility::TableSemantics;
use nativeview_primitives::data_table::{
    DEFAULT_COLUMN_WIDTH_PX, SELECT_COLUMN_WIDTH_PX, TableLayoutMode,
};
use nativeview_reactive::{Callback, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::AriaRole;
use nativeview_view::{
    AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text,
    View, component, table_effect,
};
use nativeview_virtual_list::{
    CellCoord as VCellCoord, CellPin, Grid2DControllerConfig, InlineDirection, Px16, ScrollAlign,
    VirtualGrid2D, VirtualGrid2DController, VirtualList,
};

use crate::components::data_table::cards::{DataTableCardRenderer, render_responsive_card};
use crate::components::data_table::cells::{
    DataTableCellRenderer, DataTableEditValidator, DataTableEditValueGetter,
    DataTableEditorRenderer, render_body_data_cell, render_row_select_cell,
};
use crate::components::data_table::chrome::{
    DataTableBulkActionBar, DataTableColumnControls, DataTableFacetBar,
};
use crate::components::data_table::handle::{DataTableAction, DataTableHandle};
use crate::components::data_table::header::{
    render_column_header_cell, render_select_all_header_cell,
};
use crate::components::data_table::scrollbar::DataTableTopScrollbar;
use crate::parts::{use_instance_id, use_is_rtl};
use crate::theme::use_theme;

/// Production data table component supporting multi-column sorting, drag/keyboard column reorder,
/// visibility toggles + container-width priority auto-hiding, double-click resize reset,
/// collapsible row groups & nested tree sub-rows, incremental faceted filters, non-contiguous +
/// Shift-range + indeterminate select-all row selection + sticky bulk-action bar, inline cell edit
/// lifecycle, row drag-out hooks, sticky viewport-width empty/footer slots, 1:1 synced top
/// horizontal scrollbar, virtualized responsive table ↔ card switching, and hover guidelines that
/// fade under the active hovered row.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn DataTable(
    /// Reactive table controller from [`crate::use_data_table`].
    table: DataTableHandle,
    /// Total flat row count (synced into `table`'s unified display projection).
    #[prop(default = 0usize)]
    row_count: Prop<usize>,
    /// Renders the content of each body cell.
    #[prop(into)]
    render_cell: DataTableCellRenderer,
    /// Optional custom renderer for responsive card mode (defaults to stacked key-value cards).
    #[prop(optional, strip_option, into)]
    render_card: Option<DataTableCardRenderer>,
    /// Optional custom inline editor renderer (defaults to real [`crate::NativeTextInput`]).
    #[prop(optional, strip_option, into)]
    render_editor: Option<DataTableEditorRenderer>,
    /// Retrieves initial text value when entering inline cell edit on `(row_key, col_id)`.
    #[prop(optional, strip_option, into)]
    edit_value: Option<DataTableEditValueGetter>,
    /// Optional synchronous validator run on inline edit commit (`Enter`/`Tab`/blur).
    #[prop(optional, strip_option, into)]
    validate_edit: Option<DataTableEditValidator>,
    /// Optional sticky viewport-width empty state view rendered when visible row count is `0`.
    #[prop(optional, strip_option, into)]
    render_empty: Option<Callback<(), AnyView>>,
    /// Optional sticky viewport-width footer view pinned below the scrollable body.
    #[prop(optional, strip_option, into)]
    render_footer: Option<Callback<(), AnyView>>,
    /// Optional reusable factory rendering bulk-action buttons inside [`DataTableBulkActionBar`].
    #[prop(optional, strip_option)]
    bulk_actions: Option<ChildrenFn>,
    /// Automatically drop lower-priority columns as container width shrinks (default `true`).
    #[prop(default = true)]
    auto_hide_columns: Prop<bool>,
    /// Show the 1:1 synced top horizontal scrollbar when columns overflow horizontally (default `true`).
    #[prop(default = true)]
    show_top_scrollbar: Prop<bool>,
    /// Show the built-in column visibility toolbar (default `false`).
    #[prop(default = false)]
    show_column_controls: Prop<bool>,
    /// Show the built-in live faceted filter bar when facets are attached (default `false`).
    #[prop(default = false)]
    show_facet_bar: Prop<bool>,
    /// Column header height in logical pixels (default `38`).
    #[prop(default = 38u32)]
    header_height: Prop<u32>,
    /// Default body row height in logical pixels (default `36`).
    #[prop(default = 36u32)]
    row_height: Prop<u32>,
    /// Optional explicit inline direction (`Ltr` / `Rtl`; inherits ambient locale when omitted).
    #[prop(default)]
    direction: OptProp<LayoutDirection>,
    /// Invoked on every high-level user action (sort, reorder, resize, select, edit, drag, mode).
    #[prop(optional, strip_option, into)]
    on_action: Option<Callback<DataTableAction>>,
    /// Optional `test_id`.
    #[prop(default)]
    test_id: OptTextProp,
    /// Accessible name for the table grid.
    #[prop(default = "Data table")]
    accessibility_label: OptTextProp,
    /// Optional inline style overrides on the outer container.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra node modifiers.
    #[prop(default)]
    with: ModifierList,
) -> impl View {
    let row_count = row_count.into_copy();
    let auto_hide_columns = auto_hide_columns.into_copy();
    let show_top_scrollbar = show_top_scrollbar.into_copy();
    let show_column_controls = show_column_controls.into_copy();
    let show_facet_bar = show_facet_bar.into_copy();
    let header_height = header_height.into_copy();
    let row_height = row_height.into_copy();
    let direction = direction.into_copy();
    let nv_style = nv_style.into_copy();

    let a11y_label = untrack(|| accessibility_label.get())
        .map(std::borrow::Cow::into_owned)
        .unwrap_or_else(|| "Data table".to_owned());
    let tid_str = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);
    let base_id = use_instance_id("nv-data-table", tid_str.as_deref());
    let selectable = table.is_selectable();
    let leading_offset = usize::from(selectable);

    // Seed flat row_count synchronously before initial layout measurement.
    untrack(|| {
        let rc = row_count.get();
        if rc > 0 || (!table.has_hierarchy() && !table.has_facets()) {
            table.set_row_count(rc);
        }
    });

    let init_is_rtl = untrack(|| use_is_rtl(direction.get()));
    let init_rows = table.displayed_len();
    let init_total_cols = leading_offset + table.visible_column_count();
    let init_rh = untrack(|| row_height.get()).max(28);

    let ctrl = VirtualGrid2DController::new(Grid2DControllerConfig {
        row_count: 1 + init_rows,
        col_count: init_total_cols,
        default_row_height: init_rh as f32,
        default_col_width: DEFAULT_COLUMN_WIDTH_PX as f32,
        frozen_rows: 1,
        frozen_cols: leading_offset + table.visible_pinned_count(),
        overscan_rows: 3,
        overscan_cols: 1,
        direction: if init_is_rtl {
            InlineDirection::Rtl
        } else {
            InlineDirection::Ltr
        },
        ..Grid2DControllerConfig::default()
    });

    let sync_grid_geometry = move || {
        let rows = table.displayed_len();
        let hdr_h = header_height.get().max(28);
        let vis_count = table.visible_column_count();
        let total_cols = leading_offset + vis_count;
        let pinned_cols = (leading_offset + table.visible_pinned_count()).min(total_cols);
        ctrl.set_dimensions(1 + rows, total_cols);
        ctrl.update_layout(|layout| {
            let _ = layout.set_row_height(0, Px16::from_px_u32(hdr_h));
            layout.set_frozen(1, pinned_cols);
            if selectable {
                let _ = layout.set_col_width(0, Px16::from_px_u32(SELECT_COLUMN_WIDTH_PX));
            }
            table.with_visible_spec_indices(|vis_cols| {
                for (vis_idx, &spec_idx) in vis_cols.iter().enumerate() {
                    let w = table.col_width(spec_idx).max(1);
                    let _ = layout.set_col_width(leading_offset + vis_idx, Px16::from_px_u32(w));
                }
            });
            true
        });
    };

    untrack(sync_grid_geometry);

    create_effect(move || {
        let rc = row_count.get();
        if !table.has_hierarchy() && !table.has_facets() {
            table.set_row_count(rc);
        }
    });

    create_effect(move || {
        let _ = table.columns_rev_signal().get();
        let _ = table.rows_rev_signal().get();
        let _ = header_height.get();
        sync_grid_geometry();
    });

    let synced_scroll_rev = Cell::new(untrack(|| table.scroll_sync_rev_signal().peek()));
    create_effect(move || {
        let rev = table.scroll_sync_rev_signal().get();
        if rev == synced_scroll_rev.get() {
            return;
        }
        synced_scroll_rev.set(rev);
        ctrl.set_scroll(table.scroll_x(), table.scroll_y());
        let clamped_x = untrack(|| ctrl.scroll_x().get());
        let clamped_y = untrack(|| ctrl.scroll_y().get());
        table.set_scroll_from_body(clamped_x, clamped_y);
    });

    let synced_vp_rev = Cell::new(untrack(|| table.viewport_sync_rev_signal().peek()));
    create_effect(move || {
        let rev = table.viewport_sync_rev_signal().get();
        if rev == synced_vp_rev.get() {
            return;
        }
        synced_vp_rev.set(rev);
        let (vw, vh) = table.viewport_size();
        if vw > 0.0 && vh > 0.0 {
            ctrl.set_viewport(vw as f32, vh as f32);
        }
    });

    let synced_focus_rev = Cell::new(untrack(|| table.focus_rev_signal().peek()));
    create_effect(move || {
        let rev = table.focus_rev_signal().get();
        if rev == synced_focus_rev.get() {
            return;
        }
        synced_focus_rev.set(rev);
        if let Some((vr, vc)) = table.focus_request() {
            ctrl.scroll_to_cell(
                vr + 1,
                leading_offset + vc,
                ScrollAlign::Nearest,
                ScrollAlign::Nearest,
            );
            let clamped_x = untrack(|| ctrl.scroll_x().get());
            let clamped_y = untrack(|| ctrl.scroll_y().get());
            table.set_scroll_from_body(clamped_x, clamped_y);
        }
    });

    let emit = move |act: DataTableAction| {
        if let Some(cb) = on_action {
            let _ = cb.try_call(act);
        }
    };

    // Reusable Table body factory (survives Table -> Cards -> Table round-trips cleanly!).
    let body_id = format!("{base_id}-body");
    let cell_base = base_id.clone();
    let table_body_section = Show::new(
        move || {
            let _ = table.layout_mode_rev_signal().get();
            let _ = table.rows_rev_signal().get();
            table.layout_mode() == TableLayoutMode::Table && table.displayed_len() > 0
        },
        move || {
            let cb_id = cell_base.clone();
            let render_grid_cell = move |(vcoord, pin): (VCellCoord, CellPin)| {
                let is_rtl = untrack(|| use_is_rtl(direction.get()));
                if vcoord.row == 0 {
                    if selectable && vcoord.col == 0 {
                        return render_select_all_header_cell(table, &cb_id, on_action);
                    }
                    let vis_col_idx = vcoord.col.saturating_sub(leading_offset);
                    return render_column_header_cell(
                        table,
                        &cb_id,
                        vis_col_idx,
                        (vcoord.col + 1) as u32,
                        is_rtl,
                        on_action,
                    );
                }

                let vis_row = vcoord.row - 1;
                if selectable && vcoord.col == 0 {
                    return render_row_select_cell(table, &cb_id, vis_row, on_action);
                }

                let vis_col_idx = vcoord.col.saturating_sub(leading_offset);
                render_body_data_cell(
                    table,
                    &cb_id,
                    vis_row,
                    vis_col_idx,
                    (vcoord.col + 1) as u32,
                    pin,
                    is_rtl,
                    render_cell,
                    render_editor,
                    edit_value,
                    validate_edit,
                    on_action,
                )
            };

            VirtualGrid2D::builder()
                .controller(ctrl)
                .test_id(body_id.clone())
                .keyboard_navigation(false)
                .on_scroll(move |(sx, sy)| table.set_scroll_from_body(sx, sy))
                .on_viewport_change(move |(w, h)| {
                    let prev_mode = table.layout_mode();
                    let (mode_changed, _) =
                        table.on_container_resize(w, h, auto_hide_columns.get());
                    if mode_changed && table.layout_mode() != prev_mode {
                        emit(DataTableAction::LayoutModeChanged(table.layout_mode()));
                    }
                })
                .nv_style(
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .min_height_px(0.0),
                )
                .render_cell(render_grid_cell)
                .build()
        },
    );

    // Virtualized responsive card view keyed by stable row identity (handles 100k rows cleanly).
    let card_list_id = format!("{base_id}-cards");
    let card_base_id = base_id.clone();
    let cards_view = Show::new(
        move || {
            let _ = table.layout_mode_rev_signal().get();
            let _ = table.rows_rev_signal().get();
            table.layout_mode() == TableLayoutMode::Cards && table.displayed_len() > 0
        },
        move || {
            let cb_id = card_base_id.clone();
            VirtualList::builder()
                .test_id(card_list_id.clone())
                .item_count(move || {
                    let _ = table.rows_rev_signal().get();
                    Some(table.displayed_len())
                })
                .get_key(move |vis_row: usize| table.displayed_item_key(vis_row))
                .item_size_estimate(112.0)
                .gap(8.0)
                .padding_start(8.0)
                .padding_end(8.0)
                .nv_style(
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .min_height_px(0.0),
                )
                .render_item(move |vis_row: usize| {
                    render_responsive_card(
                        table,
                        &cb_id,
                        vis_row,
                        render_cell,
                        render_card,
                        render_editor,
                        edit_value,
                        validate_edit,
                        on_action,
                    )
                })
                .build()
        },
    );

    let empty_id = format!("{base_id}-empty");
    let empty_section = Show::new(
        move || {
            let _ = table.rows_rev_signal().get();
            table.displayed_len() == 0
        },
        move || {
            let content = render_empty.map_or_else(
                || AnyView::new(Text("No matching rows")),
                |cb| cb.render(()),
            );
            Node::new()
                .test_id(empty_id.clone())
                .data_slot("data-table-empty")
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .position_sticky()
                        .inset_left_px(0.0)
                        .width_pct(100.0)
                        .flex_grow(1.0)
                        .min_height_px(theme.scaled_control_px(120.0))
                        .flex_col()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .padding(theme.spacing.lg)
                        .font_size(theme.typography.ui.size)
                        .color(theme.text.secondary)
                })
                .child(content)
        },
    );

    let footer_id = format!("{base_id}-footer");
    let footer_section = render_footer.map(|cb| {
        Node::new()
            .test_id(footer_id)
            .data_slot("data-table-footer")
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .position_sticky()
                    .inset_left_px(0.0)
                    .inset_bottom_px(0.0)
                    .width_pct(100.0)
                    .min_height_px(theme.scaled_control_px(36.0))
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .padding_xy(theme.spacing.md, theme.spacing.xs)
                    .background(theme.surface.subtle)
                    .border_top_width(1.0)
                    .border_top_color(theme.border.subtle)
            })
            .child(cb.render(()))
    });

    let bulk_bar = bulk_actions.map(|actions| {
        let mut builder = DataTableBulkActionBar::builder()
            .table(table)
            .test_id(format!("{base_id}-bulk-bar"))
            .children(actions);
        if let Some(cb) = on_action {
            builder = builder.on_action(cb);
        }
        builder.build()
    });

    let top_sb_id = format!("{base_id}-top-scrollbar");
    let top_scrollbar_view = Show::new(
        move || {
            let _ = table.layout_mode_rev_signal().get();
            let _ = table.rows_rev_signal().get();
            show_top_scrollbar.get()
                && table.layout_mode() == TableLayoutMode::Table
                && table.displayed_len() > 0
        },
        move || {
            DataTableTopScrollbar::builder()
                .table(table)
                .direction(direction)
                .test_id(top_sb_id.clone())
                .build()
        },
    );

    let col_ctrl_id = format!("{base_id}-col-controls");
    let col_controls_view = Show::new(
        move || show_column_controls.get(),
        move || {
            let mut b = DataTableColumnControls::builder()
                .table(table)
                .test_id(col_ctrl_id.clone());
            if let Some(cb) = on_action {
                b = b.on_action(cb);
            }
            b.build()
        },
    );

    let facet_bar_id = format!("{base_id}-facets");
    let facet_bar_view = Show::new(
        move || show_facet_bar.get(),
        move || {
            let mut b = DataTableFacetBar::builder()
                .table(table)
                .test_id(facet_bar_id.clone());
            if let Some(cb) = on_action {
                b = b.on_action(cb);
            }
            b.build()
        },
    );

    let active_base = base_id.clone();
    Node::new()
        .debug_id(base_id.clone())
        .test_id(base_id)
        .data_slot("data-table")
        .with(with)
        .aria(
            AriaProps::new()
                .role(AriaRole::Grid)
                .label(a11y_label)
                .multiselectable(selectable)
                .active_descendant(move || {
                    let _ = table.focus_rev_signal().get();
                    table
                        .focused_cell()
                        .map(|(r, c)| format!("{active_base}-slot-{r}-{c}"))
                }),
        )
        .with(table_effect(
            move || {
                let _ = table.columns_rev_signal().get();
                let _ = table.rows_rev_signal().get();
                (
                    table.displayed_len() + 1,
                    leading_offset + table.visible_column_count(),
                )
            },
            |tx, node, &(rows, cols)| {
                tx.edit::<TableSemantics>(node)
                    .row_count(rows as u32)
                    .col_count(cols as u32);
            },
        ))
        .on_resize(move |cx| {
            let ev = cx.event();
            let prev = table.layout_mode();
            let (mode_changed, _) =
                table.on_container_resize(ev.width(), ev.height(), auto_hide_columns.get());
            if mode_changed && table.layout_mode() != prev {
                emit(DataTableAction::LayoutModeChanged(table.layout_mode()));
            }
        })
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .width_pct(100.0)
                .height_pct(100.0)
                .min_width_px(0.0)
                .min_height_px(0.0)
                .overflow_clip()
                .radius(theme.radius.md)
                .background(theme.surface.base)
                .border(1.0, theme.border.default)
                .merge_opt(nv_style.get().as_ref())
        })
        .child((
            facet_bar_view,
            col_controls_view,
            top_scrollbar_view,
            table_body_section,
            cards_view,
            empty_section,
            bulk_bar,
            footer_section,
        ))
}
