//! Declarative dual-axis virtualized [`DataGrid`] view component composed directly over
//! [`VirtualGrid2D`] and [`VirtualGrid2DController`].

use std::cell::Cell;

use nativeview_abi::{FlexAlign, InteractionEvent};
use nativeview_accessibility::TableSemantics;
use nativeview_reactive::{Callback, Memo, create_effect, on_cleanup, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState};
use nativeview_view::{
    AnyView, AriaProps, IntoAnyView, ModifierList, Node, OptProp, OptTextProp, Prop, View,
    component, table_effect, table_fn,
};
use nativeview_virtual_list::{
    CellCoord as VCellCoord, CellPin, Grid2DControllerConfig, Px16, RowContent, ScrollEdge,
    VirtualGrid2D, VirtualGrid2DController,
};

use crate::components::interactive::{InteractionProps, use_instance_id};
use crate::theme::use_theme;

use super::handle::DataGridHandle;
use super::header::render_header_cell;
use super::state::DataGridState;
use super::types::{CellCoord, DEFAULT_DATA_GRID_COL_WIDTH, DataGridAction};

/// Callback rendering the content view of a single data cell `(row, col)`.
///
/// The enclosing [`DataGrid`] cell wrapper applies reactive selection fill, focus ring, and
/// `aria-selected` automatically without remounting cell content.
pub type DataGridCellRenderer = Callback<(usize, usize), AnyView>;

/// Spreadsheet-grade dual-axis virtualized [`DataGrid`] composed directly over [`VirtualGrid2D`].
///
/// Maps virtual row `0` to the sticky column header row, virtual rows `1..=frozen_rows` to frozen
/// data/summary rows, and remaining virtual rows to the scrollable body — sharing one dual-axis
/// virtualization engine for sticky headers, frozen rows/columns, auto-measured variable row
/// heights, interactive column resize, sorting, multi-cell selection, and sparse `TableSemantics`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn DataGrid(
    grid: DataGridHandle,
    #[prop(into)] render_cell: DataGridCellRenderer,
    #[prop(default = 36u32)] header_height: Prop<u32>,
    /// What a cell shows while a scroll is faster than its content.
    #[prop(default)]
    row_content: RowContent,
    /// Content of a waiting cell with [`RowContent::Placeholder`]. Without it a waiting cell keeps
    /// its old content.
    #[prop(optional, strip_option, into)]
    render_placeholder: Option<DataGridCellRenderer>,
    /// What happens when the browser scrolls past the placed rows.
    #[prop(default)]
    scroll_edge: ScrollEdge,
    #[prop(optional, strip_option, into)] on_action: Option<Callback<DataGridAction>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default = "Data grid")] accessibility_label: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let header_height = header_height.into_copy();
    let nv_style = nv_style.into_copy();
    let a11y_label = untrack(|| accessibility_label.get())
        .map(std::borrow::Cow::into_owned)
        .unwrap_or_else(|| "Data grid".to_owned());
    let tid_str = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);
    let base_id = use_instance_id("nv-data-grid", tid_str.as_deref());

    let init_hdr_h = untrack(|| header_height.get()).max(24);
    let (
        init_rows,
        init_cols,
        init_default_rh,
        init_frozen_rows,
        init_frozen_cols,
        init_overscan,
        init_vp,
        init_scroll,
        auto_measure,
    ) = grid.with_state(|s| {
        (
            s.row_count(),
            s.col_count(),
            s.default_row_height_px(),
            s.frozen_rows(),
            s.frozen_cols(),
            s.overscan(),
            s.viewport_size(),
            (s.scroll_x(), s.scroll_y()),
            s.auto_measure_rows(),
        )
    });

    let ctrl = VirtualGrid2DController::new(Grid2DControllerConfig {
        row_count: 1 + init_rows,
        col_count: init_cols,
        default_row_height: init_default_rh as f32,
        default_col_width: DEFAULT_DATA_GRID_COL_WIDTH as f32,
        frozen_rows: (1 + init_frozen_rows).min(1 + init_rows),
        frozen_cols: init_frozen_cols,
        overscan_rows: init_overscan.0,
        overscan_cols: init_overscan.1,
        row_content: match row_content {
            RowContent::Placeholder if render_placeholder.is_none() => RowContent::Stale,
            content => content,
        },
        scroll_edge,
        ..Grid2DControllerConfig::default()
    });

    // Apply initial header height, per-column widths, and any explicit row heights in one batch.
    ctrl.update_layout(|layout| {
        let _ = layout.set_row_height(0, Px16::from_px_u32(init_hdr_h));
        grid.with_state(|s| {
            for (c, col) in s.columns().iter().enumerate() {
                let _ = layout.set_col_width(c, Px16::from_px_u32(col.width_px));
            }
            if s.has_custom_row_heights() {
                let src = s.layout();
                let def = src.config().default_row_height_px16;
                for r in 0..s.row_count() {
                    let h = src.row_height(r);
                    if h != def {
                        let _ = layout.set_row_height(r + 1, h);
                    }
                }
            }
        });
        true
    });
    if init_vp.0 > 0.0 || init_vp.1 > 0.0 {
        ctrl.set_viewport(init_vp.0 as f32, (init_vp.1 + f64::from(init_hdr_h)) as f32);
    }
    if init_scroll.0 > 0.0 || init_scroll.1 > 0.0 {
        ctrl.set_scroll(init_scroll.0, init_scroll.1);
    }
    grid.attach_view();
    on_cleanup(move || grid.detach_view());

    // Sync programmatic geometry mutations (column/row resize, frozen bands, header height) -> ctrl.
    let synced_layout_rev = Cell::new(untrack(|| grid.layout_rev_signal().peek()));
    let synced_hdr_h = Cell::new(init_hdr_h);
    create_effect(move || {
        let rev = grid.layout_rev_signal().get();
        let hdr_h = header_height.get().max(24);
        if rev == synced_layout_rev.get() && hdr_h == synced_hdr_h.get() {
            return;
        }
        let prev_rev = synced_layout_rev.replace(rev);
        let prev_hdr = synced_hdr_h.replace(hdr_h);
        ctrl.update_layout(|layout| {
            if hdr_h != prev_hdr {
                let _ = layout.set_row_height(0, Px16::from_px_u32(hdr_h));
            }
            if rev != prev_rev {
                grid.with_state(|s| {
                    let target_fr = (1 + s.frozen_rows()).min(1 + s.row_count());
                    layout.set_frozen(target_fr, s.frozen_cols());
                    for (c, col) in s.columns().iter().enumerate() {
                        let w = Px16::from_px_u32(col.width_px);
                        if layout.col_width(c) != w {
                            let _ = layout.set_col_width(c, w);
                        }
                    }
                });
                grid.drain_pending_row_heights(|row, h| {
                    let _ = layout.set_row_height(row + 1, Px16::from_px_u32(h));
                });
            }
            true
        });
        if hdr_h != prev_hdr {
            let vp_w = untrack(|| ctrl.viewport_width().get());
            let vp_h = untrack(|| ctrl.viewport_height().get());
            if vp_w > 0.0 || vp_h > 0.0 {
                let body_h = (f64::from(vp_h) - f64::from(hdr_h)).max(0.0);
                let _ = grid.set_viewport_from_host(f64::from(vp_w), body_h);
            }
        }
    });

    // Sync programmatic viewport changes -> ctrl.
    let synced_vp_rev = Cell::new(untrack(|| grid.viewport_sync_rev_signal().peek()));
    create_effect(move || {
        let rev = grid.viewport_sync_rev_signal().get();
        if rev == synced_vp_rev.get() {
            return;
        }
        synced_vp_rev.set(rev);
        let hdr_h = untrack(|| header_height.get()).max(24);
        let (vw, vh) = grid.with_state(DataGridState::viewport_size);
        ctrl.set_viewport(vw as f32, (vh + f64::from(hdr_h)) as f32);
    });

    // Sync programmatic scroll changes (keyboard nav, scroll_cell_into_view, set_scroll) -> ctrl.
    let synced_scroll_rev = Cell::new(untrack(|| grid.scroll_sync_rev_signal().peek()));
    create_effect(move || {
        let rev = grid.scroll_sync_rev_signal().get();
        if rev == synced_scroll_rev.get() {
            return;
        }
        synced_scroll_rev.set(rev);
        let (sx, sy) = grid.with_state(|s| (s.scroll_x(), s.scroll_y()));
        ctrl.set_scroll(sx, sy);
    });

    let emit = move |act: DataGridAction| {
        if let Some(cb) = on_action {
            cb.call(act);
        }
    };

    let (cell_base, header_base) = (base_id.clone(), base_id.clone());
    let cell = move |(vcoord, pin): (VCellCoord, CellPin)| {
        if vcoord.row == 0 {
            return render_header_cell(grid, &cell_base, vcoord.col, on_action);
        }
        let row = vcoord.row - 1;
        let col = vcoord.col;
        let cid = format!("{cell_base}-cell-{row}-{col}");
        let sel_state = Memo::new(move || {
            let _ = grid.selection_rev_signal().get();
            match grid.selection() {
                Some(range) => (
                    range.contains(row, col),
                    range.focus == CellCoord::new(row, col),
                ),
                None => (false, false),
            }
        });

        AnyView::new(
            Node::new()
                .debug_id(cid.clone())
                .test_id(cid)
                .aria(AriaProps::new().role(AriaRole::GridCell).selected(move || {
                    Some(if sel_state.get().0 {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    })
                }))
                .with(table_fn(move |tx, node| {
                    tx.edit::<TableSemantics>(node)
                        .row_index(nativeview_accessibility::AriaTableIndex((row + 2) as u32))
                        .col_index(nativeview_accessibility::AriaTableIndex((col + 1) as u32));
                }))
                .style(move || {
                    let (selected, focused) = sel_state.get();
                    cell_style(pin, auto_measure, selected, focused)
                })
                .on_press(move |ev_cx| {
                    let extend = ev_cx.event().shift();
                    if let Some(range) = grid.select_cell(CellCoord::new(row, col), extend) {
                        emit(DataGridAction::Selected(range));
                    }
                })
                .child(render_cell.render((row, col))),
        )
    };
    let virtual_body = VirtualGrid2D::builder()
        .controller(ctrl)
        .test_id(format!("{base_id}-body"))
        .keyboard_navigation(false)
        .auto_measure_rows(auto_measure)
        .auto_measure_from_row(1)
        .on_scroll(move |(sx, sy)| {
            let _ = grid.set_scroll_from_host(sx, sy);
        })
        .on_viewport_change(move |(w, h)| {
            let hdr_h = untrack(|| header_height.get()).max(24) as f64;
            let body_h = (f64::from(h) - hdr_h).max(0.0);
            let _ = grid.set_viewport_from_host(f64::from(w), body_h);
        })
        .on_row_measured(move |(vrow, mh)| {
            if vrow >= 1 {
                let row = vrow - 1;
                let _ = grid.sync_measured_row_height(row, mh);
                let snapped = grid.row_height(row) as f32;
                if snapped > mh + 1e-3 {
                    ctrl.set_row_height(vrow, snapped);
                }
            }
        })
        .nv_style(
            TypedStyle::new()
                .flex_grow(1.0)
                .width_pct(100.0)
                .min_width_px(0.0)
                .min_height_px(0.0),
        )
        .render_cell(cell)
        .render_placeholder(move |(vcoord, pin): (VCellCoord, CellPin)| {
            if vcoord.row == 0 {
                return render_header_cell(grid, &header_base, vcoord.col, on_action);
            }
            let at = (vcoord.row - 1, vcoord.col);
            Node::new()
                .style(move || cell_style(pin, auto_measure, false, false))
                .child(render_placeholder.map(|render| render.render(at)))
                .into_any_view()
        })
        .build();

    let active_base = base_id.clone();
    Node::new()
        .debug_id(base_id.clone())
        .test_id(base_id)
        .with(with)
        .aria(
            AriaProps::new()
                .role(AriaRole::Grid)
                .label(a11y_label)
                .multiselectable(true)
                .active_descendant(move || {
                    let _ = grid.selection_rev_signal().get();
                    grid.selection().map(|sel| {
                        format!("{active_base}-cell-{}-{}", sel.focus.row, sel.focus.col)
                    })
                }),
        )
        .with(InteractionProps::new().focusable(true).tab_index(0i16))
        .with(table_effect(
            move || {
                let _ = grid.layout_rev_signal().get();
                grid.dimensions()
            },
            |tx, node, (rows, cols)| {
                tx.edit::<TableSemantics>(node)
                    .row_count((*rows + 1) as u32)
                    .col_count(*cols as u32);
            },
        ))
        .on_key(InteractionEvent::KeyDown, move |ev_cx| {
            let ev = ev_cx.event();
            if ev.is_composing() {
                return;
            }
            let primary_mod = ev.meta() || ev.ctrl();
            if let Some(action) = grid.handle_key(ev.key(), ev.shift(), primary_mod) {
                ev_cx.prevent_default();
                ev_cx.stop_propagation();
                emit(action);
            }
        })
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .width_pct(100.0)
                .height_pct(100.0)
                .overflow_clip()
                .background(theme.surface.base)
                .border_width(1.0)
                .border_color(theme.border.subtle)
                .merge_opt(nv_style.get().as_ref())
        })
        .child(virtual_body)
}

fn cell_style(pin: CellPin, auto_measure: bool, selected: bool, focused: bool) -> TypedStyle {
    let theme = use_theme();
    let is_frozen_row = matches!(pin, CellPin::FrozenCorner | CellPin::FrozenRow);
    let is_frozen_col = matches!(pin, CellPin::FrozenCorner | CellPin::FrozenCol);
    let bg = if selected {
        theme.status.accent.subtle
    } else if is_frozen_row {
        theme.surface.raised
    } else if is_frozen_col {
        theme.surface.subtle
    } else {
        theme.surface.base
    };
    let border_col = if focused {
        theme.border.focus
    } else if is_frozen_row || is_frozen_col {
        theme.border.default
    } else {
        theme.border.subtle
    };
    let mut s = TypedStyle::new()
        .flex_row()
        .align_items(FlexAlign::Center)
        .width_pct(100.0)
        .min_width_px(0.0)
        .padding_xy(theme.spacing.sm, if auto_measure { 6.0 } else { 0.0 })
        .overflow_clip()
        .background(bg)
        .border_width(1.0)
        .border_color(border_col);
    if auto_measure {
        s = s.flex_grow(1.0);
    } else {
        s = s.height_pct(100.0).min_height_px(0.0);
    }
    s
}
