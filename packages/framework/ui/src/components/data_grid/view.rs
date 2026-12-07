//! Declarative dual-axis virtualized [`DataGrid`] view component.

use nativeview_abi::{FlexAlign, InteractionEvent};
use nativeview_accessibility::TableSemantics;
use nativeview_reactive::{untrack, Callback, Memo};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, Overflow, Scroll, ScrollAxes};
use nativeview_tables::transform::Transform2D;
use nativeview_view::{
    component, table_effect, table_fn, AnyView, AriaProps, ForKeyed, ModifierList, Node, OptProp,
    OptTextProp, Prop, ScrollProps, View,
};

use crate::components::interactive::{use_instance_id, InteractionProps};
use crate::theme::use_theme;

use super::handle::DataGridHandle;
use super::header::render_header_cell;
use super::state::DataGridState;
use super::types::{CellCoord, DataGridAction};

/// Callback rendering the content view of a single data cell `(row, col)`.
///
/// The enclosing [`DataGrid`] cell wrapper applies reactive selection fill, focus ring, and
/// `aria-selected` automatically without remounting cell content.
pub type DataGridCellRenderer = Callback<(usize, usize), AnyView>;

/// Spreadsheet-grade dual-axis virtualized [`DataGrid`] rendering O(visible rows × visible cols)
/// nodes even for large datasets, with frozen leading columns, sticky column headers, interactive
/// column resize, sorting, multi-cell selection, and sparse `TableSemantics`.
///
/// Spacer totals are tracked in exact `u64` pixels in [`DataGridState`]; layout positions in `f32`
/// remain exact up to `2^24 = 16,777,216 px`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn DataGrid(
    grid: DataGridHandle,
    #[prop(into)] render_cell: DataGridCellRenderer,
    #[prop(default = 36u32)] header_height: Prop<u32>,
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

    let slice_memo = Memo::new(move || {
        let _ = grid.viewport_rev_signal().get();
        grid.visible_slice()
    });
    let row_range_memo = Memo::new(move || {
        let s = slice_memo.get();
        s.row_start..s.row_end
    });
    let col_range_memo = Memo::new(move || {
        let s = slice_memo.get();
        s.col_start..s.col_end
    });
    let frozen_range_memo = Memo::new(move || {
        let _ = grid.layout_rev_signal().get();
        0..grid.visible_slice().frozen_cols
    });

    let emit = move |act: DataGridAction| {
        if let Some(cb) = on_action {
            cb.call(act);
        }
    };

    let header_base = base_id.clone();
    let make_header = move |col: usize| -> AnyView {
        render_header_cell(grid, &header_base, col, header_height, on_action)
    };

    let header_row = Node::new()
        .aria(AriaProps::new().role(AriaRole::Row))
        .with(table_fn(|tx, node| {
            tx.edit::<TableSemantics>(node).row_index(1);
        }))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Stretch)
                .flex_shrink(0.0)
                .overflow_mode(Overflow::Hidden)
                .background(theme.surface.subtle)
        })
        .child(
            Node::new()
                .aria(AriaProps::new().role(AriaRole::Presentation))
                .style(move || {
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Stretch)
                        .flex_shrink(0.0)
                        .z_index(2)
                })
                .child(ForKeyed::range(frozen_range_memo, make_header.clone())),
        )
        .child(
            Node::new()
                .aria(AriaProps::new().role(AriaRole::Presentation))
                .style(move || {
                    TypedStyle::new()
                        .flex_row()
                        .flex_grow(1.0)
                        .min_width_px(0.0)
                        .overflow_mode(Overflow::Hidden)
                })
                .child(
                    Node::new()
                        .aria(AriaProps::new().role(AriaRole::Presentation))
                        .style(move || {
                            let _ = grid.viewport_rev_signal().get();
                            let sx = grid.with_state(DataGridState::scroll_x) as f32;
                            let mut s = TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Stretch)
                                .flex_shrink(0.0);
                            if sx > 0.0 {
                                s = s.transform(Transform2D::translate(-sx, 0.0));
                            }
                            s
                        })
                        .child(
                            Node::new()
                                .aria(AriaProps::new().role(AriaRole::Presentation))
                                .style(move || {
                                    TypedStyle::new()
                                        .width_px(slice_memo.get().left_spacer_px as f32)
                                        .flex_shrink(0.0)
                                }),
                        )
                        .child(ForKeyed::range(col_range_memo, make_header))
                        .child(
                            Node::new()
                                .aria(AriaProps::new().role(AriaRole::Presentation))
                                .style(move || {
                                    TypedStyle::new()
                                        .width_px(slice_memo.get().right_spacer_px as f32)
                                        .flex_shrink(0.0)
                                }),
                        ),
                ),
        );

    let cell_base = base_id.clone();
    let render_body_row = move |row: usize| -> AnyView {
        let row_id = format!("{cell_base}-row-{row}");
        let row_base = cell_base.clone();
        let make_cell = move |col: usize| -> AnyView {
            let cid = format!("{row_base}-cell-{row}-{col}");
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
                            .row_index((row + 2) as u32)
                            .col_index((col + 1) as u32);
                    }))
                    .style(move || {
                        let _ = grid.layout_rev_signal().get();
                        let theme = use_theme();
                        let (selected, focused) = sel_state.get();
                        let w = grid.col_width(col) as f32;
                        let h = grid.row_height(row) as f32;
                        let bg = if selected {
                            theme.status.accent.subtle
                        } else {
                            theme.surface.base
                        };
                        TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .width_px(w)
                            .height_px(h)
                            .flex_shrink(0.0)
                            .padding_xy(theme.spacing.sm, 0.0)
                            .overflow_mode(Overflow::Hidden)
                            .background(bg)
                            .border_width(1.0)
                            .border_color(if focused {
                                theme.border.focus
                            } else {
                                theme.border.subtle
                            })
                    })
                    .on_press(move |ev_cx| {
                        let extend = ev_cx.event().shift();
                        if let Some(range) = grid.select_cell(CellCoord::new(row, col), extend) {
                            emit(DataGridAction::Selected(range));
                        }
                    })
                    .child(render_cell.call((row, col))),
            )
        };

        AnyView::new(
            Node::new()
                .debug_id(row_id.clone())
                .test_id(row_id)
                .aria(AriaProps::new().role(AriaRole::Row))
                .with(table_fn(move |tx, node| {
                    tx.edit::<TableSemantics>(node).row_index((row + 2) as u32);
                }))
                .style(move || {
                    let _ = grid.layout_rev_signal().get();
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Stretch)
                        .height_px(grid.row_height(row) as f32)
                        .flex_shrink(0.0)
                })
                .child(
                    Node::new()
                        .aria(AriaProps::new().role(AriaRole::Presentation))
                        .style(move || {
                            let _ = grid.viewport_rev_signal().get();
                            let sx = grid.with_state(DataGridState::scroll_x) as f32;
                            let mut s = TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Stretch)
                                .flex_shrink(0.0)
                                .z_index(1);
                            if sx > 0.0 {
                                s = s.transform(Transform2D::translate(sx, 0.0));
                            }
                            s
                        })
                        .child(ForKeyed::range(frozen_range_memo, make_cell.clone())),
                )
                .child(
                    Node::new()
                        .aria(AriaProps::new().role(AriaRole::Presentation))
                        .style(move || {
                            TypedStyle::new()
                                .width_px(slice_memo.get().left_spacer_px as f32)
                                .flex_shrink(0.0)
                        }),
                )
                .child(ForKeyed::range(col_range_memo, make_cell))
                .child(
                    Node::new()
                        .aria(AriaProps::new().role(AriaRole::Presentation))
                        .style(move || {
                            TypedStyle::new()
                                .width_px(slice_memo.get().right_spacer_px as f32)
                                .flex_shrink(0.0)
                        }),
                ),
        )
    };

    let body_id = format!("{base_id}-body");
    let body = Node::new()
        .debug_id(body_id.clone())
        .test_id(body_id)
        .aria(AriaProps::new().role(AriaRole::Presentation))
        .with(ScrollProps::new().axes(ScrollAxes::Both))
        .with(table_effect(
            move || {
                let seq = grid.scroll_seq_signal().get();
                let (sx, sy) = grid.with_state(|s| (s.scroll_x() as f32, s.scroll_y() as f32));
                (seq, sx, sy)
            },
            |tx, node, (seq, sx, sy)| {
                if *seq == 0 {
                    return;
                }
                tx.edit::<Scroll>(node)
                    .requested_scroll_x(Some(*sx))
                    .requested_scroll_y(Some(*sy))
                    .requested_scroll_seq(*seq);
            },
        ))
        .on_scroll(move |ev_cx| {
            let ev = ev_cx.event();
            let _ = grid.set_scroll(f64::from(ev.x()), f64::from(ev.y()));
        })
        .on_layout(move |ev_cx| {
            let ev = ev_cx.event();
            let _ = grid.set_viewport(f64::from(ev.width()), f64::from(ev.height()));
        })
        .style(move || {
            TypedStyle::new()
                .flex_col()
                .flex_grow(1.0)
                .width_pct(100.0)
                .min_width_px(0.0)
                .min_height_px(0.0)
        })
        .child(
            Node::new()
                .aria(AriaProps::new().role(AriaRole::Presentation))
                .style(move || {
                    TypedStyle::new()
                        .height_px(slice_memo.get().top_spacer_px as f32)
                        .flex_shrink(0.0)
                }),
        )
        .child(ForKeyed::range(row_range_memo, render_body_row))
        .child(
            Node::new()
                .aria(AriaProps::new().role(AriaRole::Presentation))
                .style(move || {
                    TypedStyle::new()
                        .height_px(slice_memo.get().bottom_spacer_px as f32)
                        .flex_shrink(0.0)
                }),
        );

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
                    grid.selection()
                        .map(|sel| format!("{active_base}-cell-{}-{}", sel.focus.row, sel.focus.col))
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
                .overflow_mode(Overflow::Hidden)
                .background(theme.surface.base)
                .border_width(1.0)
                .border_color(theme.border.subtle)
                .merge_opt(nv_style.get().as_ref())
        })
        .child(header_row)
        .child(body)
}
