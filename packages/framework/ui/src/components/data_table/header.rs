//! Reactive column header and Select-All header cell builders for
//! [`crate::components::data_table::DataTable`].

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_accessibility::{TableSemantics, TableSortDirection};
use nativeview_primitives::data_table::{
    DEFAULT_MAX_COLUMN_WIDTH_PX, DEFAULT_MIN_COLUMN_WIDTH_PX, SelectAllState, SortDirection,
};
use nativeview_reactive::{Callback, StoredValue, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaOrientation, AriaRole, AriaTriState, CursorKind};
use nativeview_view::{AnyView, AriaProps, Node, Show, Text, table_effect};

use crate::components::data_table::handle::{
    DataTableAction, DataTableHandle, is_table_activation_key,
};
use crate::components::interactive::{InteractionProps, with_pressable_states};
use nativeview_primitives::pan::{PanNodeExt, PanPhase};
use crate::theme::use_theme;

const KEYBOARD_RESIZE_STEP_PX: u32 = 12;
const REORDER_DRAG_SLOP_PX: f32 = 8.0;

#[inline]
fn to_table_sort_dir(dir: Option<SortDirection>) -> Option<TableSortDirection> {
    Some(match dir {
        Some(SortDirection::Ascending) => TableSortDirection::Ascending,
        Some(SortDirection::Descending) => TableSortDirection::Descending,
        None => TableSortDirection::None,
    })
}

/// Renders the leading header Select-All checkbox cell (`aria-checked="true"|"false"|"mixed"`),
/// querying the unified displayed-row projection with **zero heap allocations**.
pub fn render_select_all_header_cell(
    table: DataTableHandle,
    base_id: &str,
    on_action: Option<Callback<DataTableAction>>,
) -> AnyView {
    let tid = format!("{base_id}-select-all");
    let toggle_all = move || {
        let _ = table.toggle_select_all();
        if let Some(cb) = on_action {
            let _ = cb.try_call(DataTableAction::RowSelectionChanged {
                selected_count: table.selected_count(),
            });
        }
    };

    AnyView::new(
        Node::new()
            .debug_id(tid.clone())
            .test_id(tid)
            .data_slot("data-table-select-all")
            .aria(
                AriaProps::new()
                    .role(AriaRole::Checkbox)
                    .label("Select all visible rows")
                    .checked(move || {
                        let _ = table.selection_rev_signal().get();
                        let _ = table.rows_rev_signal().get();
                        Some(match table.select_all_state() {
                            SelectAllState::Unchecked => AriaTriState::False,
                            SelectAllState::Indeterminate => AriaTriState::Mixed,
                            SelectAllState::Checked => AriaTriState::True,
                        })
                    }),
            )
            .with(InteractionProps::new().focusable(true).tab_index(0i16))
            .on_press(move |_| toggle_all())
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if is_table_activation_key(cx.event()) {
                    cx.prevent_default();
                    cx.stop_propagation();
                    toggle_all();
                }
            })
            .style(move || {
                let theme = use_theme();
                let focus = theme.border.focus;
                TypedStyle::new()
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .background(theme.surface.subtle)
                    .border_bottom_width(1.0)
                    .border_bottom_color(theme.border.default)
                    .border_right_width(1.0)
                    .border_right_color(theme.border.subtle)
                    .cursor(CursorKind::Pointer)
                    .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(-2.0))
            })
            .child(
                Node::new()
                    .aria(AriaProps::new().role(AriaRole::Presentation))
                    .style(move || {
                        let _ = table.selection_rev_signal().get();
                        let _ = table.rows_rev_signal().get();
                        let theme = use_theme();
                        let filled = !matches!(table.select_all_state(), SelectAllState::Unchecked);
                        TypedStyle::new()
                            .min_width_px(16.0)
                            .min_height_px(16.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::Center)
                            .radius(theme.radius.sm)
                            .background(if filled {
                                theme.status.accent.solid
                            } else {
                                theme.surface.base
                            })
                            .border(
                                1.0,
                                if filled {
                                    crate::components::roles::accent_indicator(&theme)
                                } else {
                                    theme.border.strong
                                },
                            )
                            .font_size(theme.typography.caption.size)
                            .font_weight(700)
                            .color(theme.text.on_accent)
                    })
                    .child(Text(move || {
                        let _ = table.selection_rev_signal().get();
                        let _ = table.rows_rev_signal().get();
                        match table.select_all_state() {
                            SelectAllState::Unchecked => " ",
                            SelectAllState::Indeterminate => "−",
                            SelectAllState::Checked => "✓",
                        }
                    })),
            ),
    )
}

/// Renders one column header cell resolving column identity reactively from `vis_col_idx` so
/// column reorder and auto-hiding never leave headers operating on stale columns, snapshots drag
/// identity at `PanPhase::Start`, supports `Shift+Space` multi-sort, and omits focusable resize
/// separators for non-resizable columns.
#[allow(clippy::too_many_arguments)]
pub fn render_column_header_cell(
    table: DataTableHandle,
    base_id: &str,
    vis_col_idx: usize,
    aria_col_index_1based: u32,
    is_rtl: bool,
    on_action: Option<Callback<DataTableAction>>,
) -> AnyView {
    let base_hdr = base_id.to_owned();
    let base_hdr_dbg = base_id.to_owned();
    let base_res = base_id.to_owned();
    let drag_resize_snap: StoredValue<Option<(usize, String, u32)>> = StoredValue::new(None);
    let reorder_dragged = StoredValue::new(false);
    let drag_col_snap: StoredValue<Option<(String, usize, u64)>> = StoredValue::new(None);
    let last_pointer_shift = StoredValue::new(false);

    let emit = move |act: DataTableAction| {
        if let Some(cb) = on_action {
            let _ = cb.try_call(act);
        }
    };

    let current_spec = move || {
        let spec_idx = table.visible_spec_at(vis_col_idx)?;
        let spec = table.column_spec(spec_idx)?;
        Some((spec_idx, spec))
    };

    let resize_section = Show::new(
        move || {
            let _ = table.columns_rev_signal().get();
            table.with_visible_col(vis_col_idx, |c| c.is_some_and(|(_, s)| s.resizable))
        },
        move || {
            let b_res = base_res.clone();
            let b_res_dbg = base_res.clone();
            Node::new()
                .debug_id(move || {
                    let _ = table.columns_rev_signal().get();
                    let cid =
                        current_spec().map_or_else(|| format!("col-{vis_col_idx}"), |(_, s)| s.id);
                    format!("{b_res_dbg}-resize-{cid}")
                })
                .test_id(move || {
                    let _ = table.columns_rev_signal().get();
                    let cid =
                        current_spec().map_or_else(|| format!("col-{vis_col_idx}"), |(_, s)| s.id);
                    format!("{b_res}-resize-{cid}")
                })
                .data_slot("data-table-resize-handle")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Separator)
                        .label(move || {
                            let _ = table.columns_rev_signal().get();
                            match current_spec() {
                                Some((_, s)) if !s.title.is_empty() => {
                                    format!("Resize {} column", s.title)
                                }
                                _ => "Resize column".to_owned(),
                            }
                        })
                        .orientation(AriaOrientation::Vertical)
                        .value_min(move || {
                            let _ = table.columns_rev_signal().get();
                            Some(
                                current_spec().map_or(DEFAULT_MIN_COLUMN_WIDTH_PX, |(_, s)| {
                                    s.min_width_px.max(1)
                                }) as f32,
                            )
                        })
                        .value_max(move || {
                            let _ = table.columns_rev_signal().get();
                            Some(
                                current_spec()
                                    .map_or(DEFAULT_MAX_COLUMN_WIDTH_PX, |(_, s)| s.max_width_px)
                                    as f32,
                            )
                        })
                        .value_now(move || {
                            let _ = table.columns_rev_signal().get();
                            current_spec().map(|(idx, _)| table.col_width(idx) as f32)
                        }),
                )
                .with(InteractionProps::new().focusable(true).tab_index(0i16))
                .style(move || {
                    let theme = use_theme();
                    let focus = theme.border.focus;
                    TypedStyle::new()
                        .width_px(6.0)
                        .height_pct(100.0)
                        .flex_shrink(0.0)
                        .capture_on_primary_down()
                        .cursor(CursorKind::ColResize)
                        .background(theme.border.subtle)
                        .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(-1.0))
                })
                .on_press(move |cx| {
                    cx.stop_propagation();
                    let Some((spec_idx, spec)) = current_spec() else {
                        return;
                    };
                    if spec.resizable
                        && cx.event().click_count() >= 2
                        && table.reset_column_width(spec_idx)
                    {
                        emit(DataTableAction::ColumnResized {
                            col_id: spec.id,
                            width_px: table.col_width(spec_idx),
                            reset: true,
                        });
                    }
                })
                .on_pan(move |ev| match ev.phase {
                    PanPhase::Start => {
                        let snap = table.with_visible_col(vis_col_idx, |c| {
                            c.filter(|(_, s)| s.resizable)
                                .map(|(idx, s)| (idx, s.id.clone(), table.col_width(idx)))
                        });
                        drag_resize_snap.set(snap);
                    }
                    PanPhase::Move => {
                        let snap = drag_resize_snap.with(Clone::clone);
                        let Some((spec_idx, col_id, start_w)) = snap else {
                            return;
                        };
                        if table.resize_column_by_delta(spec_idx, start_w, ev.total_dx, is_rtl) {
                            emit(DataTableAction::ColumnResized {
                                col_id,
                                width_px: table.col_width(spec_idx),
                                reset: false,
                            });
                        }
                    }
                    PanPhase::Cancel => {
                        if let Some((spec_idx, col_id, start_w)) =
                            drag_resize_snap.with_mut(Option::take)
                            && table.resize_column(spec_idx, start_w)
                        {
                            emit(DataTableAction::ColumnResized {
                                col_id,
                                width_px: table.col_width(spec_idx),
                                reset: false,
                            });
                        }
                    }
                    PanPhase::End => {
                        drag_resize_snap.set(None);
                    }
                })
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    let ev = cx.event();
                    if ev.is_composing() || ev.ctrl() || ev.meta() || ev.alt() {
                        return;
                    }
                    let Some((spec_idx, spec)) = current_spec() else {
                        return;
                    };
                    if !spec.resizable {
                        return;
                    }
                    if matches!(ev.key(), "0" | "Backspace") {
                        cx.prevent_default();
                        cx.stop_propagation();
                        if table.reset_column_width(spec_idx) {
                            emit(DataTableAction::ColumnResized {
                                col_id: spec.id,
                                width_px: table.col_width(spec_idx),
                                reset: true,
                            });
                        }
                        return;
                    }
                    let cur = table.col_width(spec_idx);
                    let shrink_key = if is_rtl { "ArrowRight" } else { "ArrowLeft" };
                    let grow_key = if is_rtl { "ArrowLeft" } else { "ArrowRight" };
                    let target = if ev.key() == shrink_key {
                        Some(cur.saturating_sub(KEYBOARD_RESIZE_STEP_PX))
                    } else if ev.key() == grow_key {
                        Some(cur.saturating_add(KEYBOARD_RESIZE_STEP_PX))
                    } else if ev.key() == "Home" {
                        Some(spec.min_width_px.max(1))
                    } else if ev.key() == "End" {
                        Some(spec.max_width_px)
                    } else {
                        None
                    };
                    if let Some(next_w) = target {
                        cx.prevent_default();
                        cx.stop_propagation();
                        if table.resize_column(spec_idx, next_w) {
                            emit(DataTableAction::ColumnResized {
                                col_id: spec.id,
                                width_px: table.col_width(spec_idx),
                                reset: false,
                            });
                        }
                    }
                })
        },
    );

    let cell = Node::new()
        .debug_id(move || {
            let _ = table.columns_rev_signal().get();
            let cid = current_spec().map_or_else(|| format!("col-{vis_col_idx}"), |(_, s)| s.id);
            format!("{base_hdr_dbg}-hdr-{cid}")
        })
        .test_id(move || {
            let _ = table.columns_rev_signal().get();
            let cid = current_spec().map_or_else(|| format!("col-{vis_col_idx}"), |(_, s)| s.id);
            format!("{base_hdr}-hdr-{cid}")
        })
        .data_slot("data-table-header-cell")
        .aria(AriaProps::new().role(AriaRole::ColumnHeader))
        .with(table_effect(
            move || {
                let _ = table.sort_rev_signal().get();
                let _ = table.columns_rev_signal().get();
                let dir = table.with_visible_col(vis_col_idx, |c| {
                    c.and_then(|(_, s)| table.sort_direction_for(&s.id))
                });
                to_table_sort_dir(dir)
            },
            move |tx, node, sort_dir| {
                tx.edit::<TableSemantics>(node)
                    .row_index(nativeview_accessibility::AriaTableIndex(1))
                    .col_index(nativeview_accessibility::AriaTableIndex(aria_col_index_1based))
                    .sort(*sort_dir);
            },
        ))
        .with(InteractionProps::new().focusable(true).tab_index(0i16))
        .on_pointer(InteractionEvent::PointerDown, move |cx| {
            last_pointer_shift.set(cx.event().shift());
        })
        .on_pointer(InteractionEvent::PointerUp, move |cx| {
            last_pointer_shift.set(cx.event().shift());
        })
        .on_press(move |cx| {
            if reorder_dragged.get() {
                reorder_dragged.set(false);
                return;
            }
            let multi = cx.event().shift() || last_pointer_shift.get();
            last_pointer_shift.set(false);
            if table.toggle_sort_visible(vis_col_idx, multi)
                && let Some(cb) = on_action
            {
                let _ = cb.try_call(DataTableAction::Sorted(table.sort_keys()));
            }
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            if ev.is_composing() || ev.ctrl() || ev.meta() {
                return;
            }
            if ev.alt() {
                let reord = table.with_visible_col(vis_col_idx, |c| {
                    c.filter(|(_, s)| s.reorderable).map(|(_, s)| s.id.clone())
                });
                if let Some(col_id) = reord
                    && let Some(act) = table.handle_reorder_key(vis_col_idx, ev.key(), true, is_rtl)
                {
                    cx.prevent_default();
                    cx.stop_propagation();
                    emit(DataTableAction::ColumnReordered {
                        from_visible_idx: act.from_visible_idx,
                        to_visible_idx: act.to_visible_idx,
                        col_id,
                    });
                }
                return;
            }
            if !ev.repeat() && table.handle_header_sort_key(vis_col_idx, ev.key(), ev.shift()) {
                cx.prevent_default();
                cx.stop_propagation();
                if let Some(cb) = on_action {
                    let _ = cb.try_call(DataTableAction::Sorted(table.sort_keys()));
                }
            }
        })
        .on_pan(move |ev| match ev.phase {
            PanPhase::Start => {
                reorder_dragged.set(false);
                if let Some((_, spec)) = current_spec()
                    && spec.reorderable
                {
                    let rev = untrack(|| table.columns_rev_signal().peek());
                    drag_col_snap.set(Some((spec.id, vis_col_idx, rev)));
                } else {
                    drag_col_snap.set(None);
                }
            }
            PanPhase::Move => {
                let valid = drag_col_snap.with(|snap| {
                    snap.as_ref().is_some_and(|(_, _, rev)| {
                        untrack(|| table.columns_rev_signal().peek()) == *rev
                    })
                });
                if !valid {
                    drag_col_snap.set(None);
                    reorder_dragged.set(false);
                    return;
                }
                if ev.max_abs_dx >= REORDER_DRAG_SLOP_PX {
                    reorder_dragged.set(true);
                }
            }
            PanPhase::End => {
                let snap = drag_col_snap.with_mut(Option::take);
                let Some((col_id, start_slot, start_rev)) = snap else {
                    reorder_dragged.set(false);
                    return;
                };
                if untrack(|| table.columns_rev_signal().peek()) != start_rev {
                    reorder_dragged.set(false);
                    return;
                }
                if ev.max_abs_dx >= REORDER_DRAG_SLOP_PX
                    && let Some(target) =
                        table.target_visible_slot_for_drag(start_slot, ev.total_dx, is_rtl)
                    && target != start_slot
                    && table.move_visible_column(start_slot, target)
                {
                    emit(DataTableAction::ColumnReordered {
                        from_visible_idx: start_slot,
                        to_visible_idx: target,
                        col_id,
                    });
                }
            }
            PanPhase::Cancel => {
                drag_col_snap.set(None);
                reorder_dragged.set(false);
            }
        })
        .style(move || {
            let _ = table.columns_rev_signal().get();
            let theme = use_theme();
            let (sortable, reorderable) = table.with_visible_col(vis_col_idx, |c| {
                c.map_or((false, false), |(_, s)| (s.sortable, s.reorderable))
            });
            let mut base = TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .width_pct(100.0)
                .height_pct(100.0)
                .padding_left(theme.spacing.sm)
                .gap(4.0)
                .overflow_clip()
                .background(theme.surface.subtle)
                .border_bottom_width(1.0)
                .border_bottom_color(theme.border.default)
                .border_right_width(1.0)
                .border_right_color(theme.border.subtle);
            if reorderable {
                base = base.capture_on_primary_down();
            }
            if sortable {
                with_pressable_states(
                    base.cursor(CursorKind::Pointer),
                    &theme,
                    theme.surface.subtle,
                    false,
                )
            } else {
                let focus = theme.border.focus;
                base.on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(-2.0))
            }
        })
        .child(
            Node::new()
                .aria(AriaProps::new().role(AriaRole::Presentation))
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .min_width_px(0.0)
                        .overflow_clip()
                        .font_size(theme.typography.label.size)
                        .font_weight(600)
                        .color(theme.text.primary)
                })
                .child(Text(move || {
                    let _ = table.sort_rev_signal().get();
                    let _ = table.columns_rev_signal().get();
                    let Some((_, spec)) = current_spec() else {
                        return String::new();
                    };
                    match table.sort_direction_for(&spec.id) {
                        Some(dir) => {
                            if table.show_sort_priority_badges()
                                && let Some(prio) = table.sort_priority_for(&spec.id)
                            {
                                format!("{} {} {prio}", spec.title, dir.glyph())
                            } else {
                                format!("{} {}", spec.title, dir.glyph())
                            }
                        }
                        None => spec.title,
                    }
                })),
        )
        .child(resize_section);

    AnyView::new(cell)
}
