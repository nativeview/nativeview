//! Column header cell and interactive keyboard/pointer resize separator for [`super::DataGrid`].

use nativeview_abi::{FlexAlign, InteractionEvent};
use nativeview_accessibility::TableSemantics;
use nativeview_reactive::{Callback, CopyProp, StoredValue};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaOrientation, AriaRole, CursorKind, Overflow};
use nativeview_view::{table_effect, AnyView, AriaProps, Node, Text};

use crate::components::interactive::{with_pressable_states, InteractionProps};
use crate::components::pan::{PanNodeExt, PanPhase};
use crate::theme::use_theme;

use super::handle::DataGridHandle;
use super::types::{
    DataGridAction, DEFAULT_DATA_GRID_COL_WIDTH, MAX_DATA_GRID_COL_WIDTH, MIN_DATA_GRID_COL_WIDTH,
};

const KEYBOARD_RESIZE_STEP_PX: u32 = 10;

pub(super) fn render_header_cell(
    grid: DataGridHandle,
    header_base: &str,
    col: usize,
    header_height: CopyProp<u32>,
    on_action: Option<Callback<DataGridAction>>,
) -> AnyView {
    let hdr_id = format!("{header_base}-hdr-{col}");
    let resize_id = format!("{header_base}-resize-{col}");
    let drag_start_w = StoredValue::new(DEFAULT_DATA_GRID_COL_WIDTH);

    let meta = grid.column_meta(col);
    let title = meta.as_ref().map(|c| c.title.clone()).unwrap_or_default();
    let sortable = meta.as_ref().is_some_and(|c| c.sortable);
    let resizable = meta.as_ref().is_some_and(|c| c.resizable);
    let min_w = meta
        .as_ref()
        .map_or(MIN_DATA_GRID_COL_WIDTH, |c| c.min_width_px.max(1));
    let max_w = meta
        .as_ref()
        .map_or(MAX_DATA_GRID_COL_WIDTH, |c| c.max_width_px.max(min_w));

    let emit = move |act: DataGridAction| {
        if let Some(cb) = on_action {
            cb.call(act);
        }
    };

    let mut cell = Node::new()
        .debug_id(hdr_id.clone())
        .test_id(hdr_id)
        .aria(AriaProps::new().role(AriaRole::ColumnHeader))
        .with(table_effect(
            move || {
                let _ = grid.sort_rev_signal().get();
                grid.sort().filter(|s| s.col == col).map(|s| s.direction)
            },
            move |tx, node, sort_dir| {
                tx.edit::<TableSemantics>(node)
                    .row_index(1)
                    .col_index((col + 1) as u32)
                    .sort(*sort_dir);
            },
        ))
        .style(move || {
            let _ = grid.layout_rev_signal().get();
            let theme = use_theme();
            let w = grid.col_width(col) as f32;
            let h = header_height.get().max(24) as f32;
            let base = TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .width_px(w)
                .height_px(h)
                .flex_shrink(0.0)
                .padding_xy(theme.spacing.sm, 0.0)
                .overflow_mode(Overflow::Hidden)
                .background(theme.surface.subtle)
                .border_width(1.0)
                .border_color(theme.border.subtle);
            if sortable {
                with_pressable_states(
                    base.cursor(CursorKind::Pointer),
                    &theme,
                    theme.surface.subtle,
                    false,
                )
            } else {
                base
            }
        });

    if sortable {
        cell = cell
            .with(InteractionProps::new().focusable(true).tab_index(0i16))
            .on_press(move |_| {
                let prev = grid.sort();
                let next = grid.toggle_sort(col);
                if next != prev {
                    emit(DataGridAction::Sorted(next));
                }
            })
            .on_key(InteractionEvent::KeyDown, move |ev_cx| {
                let ev = ev_cx.event();
                if ev.is_composing() || ev.ctrl() || ev.meta() || ev.alt() {
                    return;
                }
                if matches!(ev.key(), "Enter" | " " | "Space") {
                    ev_cx.prevent_default();
                    ev_cx.stop_propagation();
                    let prev = grid.sort();
                    let next = grid.toggle_sort(col);
                    if next != prev {
                        emit(DataGridAction::Sorted(next));
                    }
                }
            });
    }

    let resize_label = if title.is_empty() {
        "Resize column".to_owned()
    } else {
        format!("Resize {title} column")
    };

    cell = cell.child(
        Node::new()
            .aria(AriaProps::new().role(AriaRole::Presentation))
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .flex_grow(1.0)
                    .font_size(theme.typography.label.size)
                    .color(theme.text.primary)
            })
            .child(Text(title)),
    );

    if resizable {
        let apply_resize = move |target_w: u32| {
            if grid.resize_column(col, target_w) {
                emit(DataGridAction::ColumnResized {
                    col,
                    width_px: grid.col_width(col),
                });
            }
        };
        let handle = Node::new()
            .debug_id(resize_id.clone())
            .test_id(resize_id)
            .aria(
                AriaProps::new()
                    .role(AriaRole::Separator)
                    .label(resize_label)
                    .orientation(AriaOrientation::Vertical)
                    .value_min(Some(min_w as f32))
                    .value_max(Some(max_w as f32))
                    .value_now(move || {
                        let _ = grid.layout_rev_signal().get();
                        Some(grid.col_width(col) as f32)
                    }),
            )
            .with(InteractionProps::new().focusable(true).tab_index(0i16))
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .width_px(6.0)
                    .height_pct(100.0)
                    .flex_shrink(0.0)
                    .capture_on_primary_down()
                    .cursor(CursorKind::ColResize)
                    .background(theme.border.subtle)
            })
            .on_press(|ev_cx| {
                ev_cx.stop_propagation();
            })
            .on_pan(move |ev| match ev.phase {
                PanPhase::Start => drag_start_w.set(grid.col_width(col)),
                PanPhase::Move => {
                    if !ev.total_dx.is_finite() {
                        return;
                    }
                    let next_w = (drag_start_w.get() as f32 + ev.total_dx)
                        .round()
                        .clamp(1.0, u32::MAX as f32) as u32;
                    apply_resize(next_w);
                }
                PanPhase::Cancel => apply_resize(drag_start_w.get()),
                PanPhase::End => {}
            })
            .on_key(InteractionEvent::KeyDown, move |ev_cx| {
                let ev = ev_cx.event();
                if ev.is_composing() || ev.ctrl() || ev.meta() || ev.alt() {
                    return;
                }
                let cur = grid.col_width(col);
                let target = match ev.key() {
                    "ArrowLeft" => Some(cur.saturating_sub(KEYBOARD_RESIZE_STEP_PX)),
                    "ArrowRight" => Some(cur.saturating_add(KEYBOARD_RESIZE_STEP_PX)),
                    "Home" => Some(min_w),
                    "End" => Some(max_w),
                    _ => None,
                };
                if let Some(next_w) = target {
                    ev_cx.prevent_default();
                    ev_cx.stop_propagation();
                    apply_resize(next_w);
                }
            });
        cell = cell.child(handle);
    }
    AnyView::new(cell)
}
