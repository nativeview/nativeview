//! Leading row-selection checkbox cell for [`crate::components::data_table::DataTable`].

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_interop::traits::{ReducedMotion, use_trait};
use nativeview_primitives::data_table::RowHoverState;
use nativeview_reactive::{Callback, StoredValue};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind};
use nativeview_view::{AnyView, AriaProps, Node, Show, Text};

use crate::components::data_table::handle::{
    DataTableAction, DataTableHandle, is_table_activation_key,
};
use crate::components::interactive::InteractionProps;
use crate::theme::use_theme;

/// Renders the leading row selection cell reactively from `vis_row`. Omits the checkbox completely
/// on non-selectable group rows, latches Web Shift-click on pointer down/up, supports `Shift+Space`,
/// and maintains constant border width on hover (`[INV:ui-state-invariant-border-width]`).
pub fn render_row_select_cell(
    table: DataTableHandle,
    cell_base: &str,
    vis_row: usize,
    on_action: Option<Callback<DataTableAction>>,
) -> AnyView {
    let tid = format!("{cell_base}-sel-{vis_row}");
    let last_pointer_shift = StoredValue::new(false);

    let toggle_row = move |shift: bool| {
        let Some(row) = table.displayed_row(vis_row) else {
            return;
        };
        if row.data_row.is_none() {
            return;
        }
        let count = table.select_row_interaction(row.row_key, shift);
        if let Some(cb) = on_action {
            let _ = cb.try_call(DataTableAction::RowSelectionChanged {
                selected_count: count,
            });
        }
    };

    AnyView::new(Show::new(
        move || {
            let _ = table.rows_rev_signal().get();
            table.is_displayed_row_data(vis_row)
        },
        move || {
            let tid_c = tid.clone();
            Node::new()
                .test_id(tid_c)
                .data_slot("data-table-row-select")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Checkbox)
                        .label(format!("Select row {}", vis_row + 1))
                        .checked(move || {
                            let _ = table.selection_rev_signal().get();
                            let _ = table.rows_rev_signal().get();
                            Some(if table.is_displayed_row_selected(vis_row) {
                                AriaTriState::True
                            } else {
                                AriaTriState::False
                            })
                        }),
                )
                .with(InteractionProps::new().focusable(true).tab_index(0i16))
                .on_pointer(InteractionEvent::PointerDown, move |cx| {
                    last_pointer_shift.set(cx.event().shift());
                })
                .on_pointer(InteractionEvent::PointerUp, move |cx| {
                    last_pointer_shift.set(cx.event().shift());
                })
                .on_press(move |cx| {
                    let shift = cx.event().shift() || last_pointer_shift.get();
                    last_pointer_shift.set(false);
                    toggle_row(shift);
                })
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if is_table_activation_key(cx.event()) {
                        cx.prevent_default();
                        cx.stop_propagation();
                        toggle_row(cx.event().shift());
                    }
                })
                .on_pointer(InteractionEvent::PointerEnter, move |_| {
                    let _ = table.set_hovered_row(Some(vis_row));
                })
                .on_pointer(InteractionEvent::PointerLeave, move |_| {
                    let _ = table.clear_hovered_row(vis_row);
                })
                .style(move || {
                    let _ = table.hover_rev_signal().get();
                    let _ = table.selection_rev_signal().get();
                    let _ = table.rows_rev_signal().get();
                    let theme = use_theme();
                    let focus = theme.border.focus;
                    let hovered = table.hovered_row() == Some(vis_row);
                    let selected = table.is_displayed_row_selected(vis_row);
                    let guide_alpha = table.bottom_guideline_opacity(vis_row);
                    let bg = if selected {
                        theme.status.accent.subtle
                    } else if hovered {
                        theme.surface.subtle
                    } else {
                        theme.surface.base
                    };
                    let border_col = if guide_alpha > 0.5 {
                        theme.border.subtle
                    } else {
                        ColorRgba::TRANSPARENT
                    };
                    let dur = RowHoverState::transition_ms(use_trait::<ReducedMotion>());
                    let s = TypedStyle::new()
                        .width_pct(100.0)
                        .height_pct(100.0)
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .background(bg)
                        .border_bottom_width(1.0)
                        .border_bottom_color(border_col)
                        .cursor(CursorKind::Pointer)
                        .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(-2.0));
                    if dur > 0 {
                        s.transition_colors().duration_ms(dur)
                    } else {
                        s.transition_none()
                    }
                })
                .child(Text(move || {
                    let _ = table.selection_rev_signal().get();
                    let _ = table.rows_rev_signal().get();
                    if table.is_displayed_row_selected(vis_row) {
                        "☑"
                    } else {
                        "☐"
                    }
                }))
        },
    ))
}
