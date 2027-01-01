//! Reactive body cell, row selection checkbox cell, real inline text editor (`KeyedRemount`
//! boundary for zero stale cells), roving keyboard focus with real DOM focus transfer, reduced
//! motion transitions, and drag-identity snapshotting for [`crate::components::data_table::DataTable`].

use nativeview_abi::{ColorRgba, FlexAlign, InteractionEvent};
use nativeview_accessibility::{AriaTableIndex, SetSemantics, TableSemantics};
use nativeview_interop::traits::{ReducedMotion, use_trait};
use nativeview_primitives::data_table::{
    CellEditCommitOutcome, CellEditPhase, HierarchyKeyAction, ProjectedRow, RowDragTracker,
    RowHoverState,
};
use nativeview_reactive::{Callback, StoredValue, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind};
use nativeview_view::{AnyView, AriaProps, KeyedRemount, Node, Show, Text, table_effect};
use nativeview_virtual_list::CellPin;

use crate::components::data_table::editor::{can_mount_inline_editor, render_inline_editor};
use crate::components::data_table::handle::{DataTableAction, DataTableHandle};
pub use crate::components::data_table::selection::render_row_select_cell;
use crate::components::interactive::InteractionProps;
use nativeview_primitives::pan::{PanNodeExt, PanPhase};
use crate::theme::use_theme;

/// Context passed to [`crate::components::data_table::DataTable`]'s `render_cell` callback.
#[derive(Debug, Clone)]
pub struct DataTableCellContext {
    /// Zero-based visible/displayed row index.
    pub visible_row: usize,
    /// Underlying data row index (`None` for collapsible group header rows).
    pub data_row: Option<usize>,
    /// Stable row or group key.
    pub row_key: String,
    /// Zero-based column spec index (original declared column index).
    pub col_spec_index: usize,
    /// Stable column identifier.
    pub col_id: String,
    /// Optional hierarchical tree/group metadata when a hierarchy is attached.
    pub projected: Option<ProjectedRow>,
    /// Whether this row is currently selected.
    pub selected: bool,
    /// Whether this row is actively hovered.
    pub hovered: bool,
}

/// Context passed to [`crate::components::data_table::DataTable`]'s optional custom `render_editor`.
#[derive(Debug, Clone)]
pub struct DataTableEditContext {
    /// Stable row key being edited.
    pub row_key: String,
    /// Stable column identifier being edited.
    pub col_id: String,
    /// Current draft value.
    pub draft: String,
    /// Current validation error, if any.
    pub error: Option<String>,
    /// Current edit phase (`Editing`, `Validating`, `Invalid`).
    pub phase: CellEditPhase,
}

/// Callback rendering a single data cell.
pub type DataTableCellRenderer = Callback<DataTableCellContext, AnyView>;
/// Callback rendering an inline cell editor when a cell enters edit mode.
pub type DataTableEditorRenderer = Callback<DataTableEditContext, AnyView>;
/// Callback retrieving the initial editable text for `(row_key, col_id)`.
pub type DataTableEditValueGetter = Callback<(String, String), String>;
/// Synchronous edit validator returning `Ok(())` or `Err(message)` for `(row_key, col_id, value)`.
pub type DataTableEditValidator = Callback<(String, String, String), Result<(), String>>;

/// Renders one data/group body cell reactively via [`KeyedRemount`] so sort/filter/reorder never
/// leave stale mounted content, with roving `tab_index` + real `autofocus` focus transfer,
/// reduced-motion color transitions, and snapshotted row-drag identity invalidation.
#[allow(clippy::too_many_arguments)]
pub fn render_body_data_cell(
    table: DataTableHandle,
    cell_base: &str,
    vis_row: usize,
    vis_col_idx: usize,
    aria_col_1based: u32,
    pin: CellPin,
    is_rtl: bool,
    render_cell: DataTableCellRenderer,
    render_editor: Option<DataTableEditorRenderer>,
    edit_value: Option<DataTableEditValueGetter>,
    validate_edit: Option<DataTableEditValidator>,
    on_action: Option<Callback<DataTableAction>>,
) -> AnyView {
    let editable = table.is_editable() && can_mount_inline_editor(render_editor);
    let draggable_rows = table.is_draggable_rows();
    let base_cell = cell_base.to_owned();
    let base_ed = cell_base.to_owned();
    let slot_id = format!("{cell_base}-slot-{vis_row}-{vis_col_idx}");
    let drag_tracker = StoredValue::new(RowDragTracker::default());
    let drag_snap: StoredValue<Option<(String, usize, u64)>> = StoredValue::new(None);

    let emit = move |act: DataTableAction| {
        if let Some(cb) = on_action {
            let _ = cb.try_call(act);
        }
    };

    let current_col_id = move || {
        table
            .visible_spec_at(vis_col_idx)
            .and_then(|s| table.column_spec(s))
            .map_or_else(|| format!("col-{vis_col_idx}"), |s| s.id)
    };

    let current_cell_meta = move || {
        let row = table.displayed_row(vis_row)?;
        let spec_idx = table.visible_spec_at(vis_col_idx)?;
        let col_id = table
            .column_spec(spec_idx)
            .map_or_else(|| format!("col-{spec_idx}"), |s| s.id);
        Some((row, spec_idx, col_id))
    };

    let start_inline_edit = move || {
        if !editable {
            return;
        }
        let Some((row, _, col_id)) = current_cell_meta() else {
            return;
        };
        if row.data_row.is_none() {
            return;
        }
        let init_val = edit_value
            .map(|cb| cb.render((row.row_key.clone(), col_id.clone())))
            .unwrap_or_default();
        if table.start_edit(row.row_key.clone(), col_id.clone(), init_val) {
            emit(DataTableAction::EditStarted {
                row_key: row.row_key,
                col_id,
            });
        }
    };

    let run_commit = move |delta: Option<isize>| {
        let outcome = table.commit_edit_sync(delta, |rk, cid, val| {
            if let Some(validator) = validate_edit {
                validator.render((rk.to_owned(), cid.to_owned(), val.to_owned()))
            } else {
                Ok(())
            }
        });
        match outcome {
            CellEditCommitOutcome::Committed {
                row_key,
                col_id,
                value,
                move_col_delta,
            } => {
                emit(DataTableAction::EditCommitted {
                    row_key: row_key.clone(),
                    col_id: col_id.clone(),
                    value,
                });
                if let Some(step) = move_col_delta {
                    if let Some((next_r, next_c)) = table.next_editable_cell_after_commit(
                        &row_key,
                        vis_row,
                        &col_id,
                        vis_col_idx,
                        step,
                    ) {
                        let _ = table.request_focus_cell(next_r, next_c);
                    } else if table.displayed_len() > 0 && table.visible_column_count() > 0 {
                        let _ = table.request_focus_cell(vis_row, vis_col_idx);
                    }
                }
            }
            CellEditCommitOutcome::Invalid {
                row_key,
                col_id,
                error,
            } => {
                emit(DataTableAction::EditValidationFailed {
                    row_key,
                    col_id,
                    error,
                });
            }
            _ => {}
        }
    };

    let expand_tid = format!("{cell_base}-expand-{vis_row}");
    let chevron_view = Show::new(
        move || {
            let _ = table.rows_rev_signal().get();
            vis_col_idx == 0
                && table
                    .displayed_row_projected(vis_row)
                    .is_some_and(|p| p.has_children)
        },
        move || {
            let etid = expand_tid.clone();
            Node::new()
                .test_id(etid)
                .data_slot("data-table-expand-toggle")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Button)
                        .label(move || {
                            let _ = table.rows_rev_signal().get();
                            if table
                                .displayed_row_projected(vis_row)
                                .is_some_and(|p| p.is_expanded)
                            {
                                "Collapse row"
                            } else {
                                "Expand row"
                            }
                        })
                        .expanded(move || {
                            let _ = table.rows_rev_signal().get();
                            let exp = table
                                .displayed_row_projected(vis_row)
                                .is_some_and(|p| p.is_expanded);
                            Some(if exp {
                                AriaTriState::True
                            } else {
                                AriaTriState::False
                            })
                        }),
                )
                .with(InteractionProps::new().focusable(true).tab_index(-1i16))
                .on_press(move |cx| {
                    cx.stop_propagation();
                    if let Some(row) = table.displayed_row(vis_row)
                        && let Some(expanded) = table.toggle_row_expand(&row.row_key)
                    {
                        emit(DataTableAction::RowExpandChanged {
                            row_key: row.row_key,
                            expanded,
                        });
                    }
                })
                .style(move || {
                    let theme = use_theme();
                    let focus = theme.border.focus;
                    TypedStyle::new()
                        .padding_xy(4.0, 2.0)
                        .radius(theme.radius.sm)
                        .font_size(theme.typography.caption.size)
                        .color(theme.text.secondary)
                        .cursor(CursorKind::Pointer)
                        .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(1.0))
                })
                .child(Text(move || {
                    let _ = table.rows_rev_signal().get();
                    if table
                        .displayed_row_projected(vis_row)
                        .is_some_and(|p| p.is_expanded)
                    {
                        "▾"
                    } else {
                        "▸"
                    }
                }))
        },
    );

    let is_editing_here = move || {
        let _ = table.edit_rev_signal().get();
        let _ = table.rows_rev_signal().get();
        let _ = table.columns_rev_signal().get();
        table.is_slot_editing(vis_row, vis_col_idx)
    };

    let cell_body = Show::new(is_editing_here, move || {
        let ed_tid = format!("{base_ed}-editor-{vis_row}-{}", current_col_id());
        render_inline_editor(table, ed_tid, render_editor, run_commit, on_action)
    });

    // Identity-keyed `KeyedRemount` guarantees body cells remount fresh content whenever sort,
    // filter, column reorder, or hierarchy expand/collapse changes the record at `(vis_row, vis_col)`.
    let static_body = KeyedRemount::new(
        move || {
            let _ = table.rows_rev_signal().get();
            let _ = table.columns_rev_signal().get();
            if is_editing_here() {
                return None;
            }
            table.cell_identity(vis_row, vis_col_idx)
        },
        move |key: &Option<_>| {
            if key.is_none() {
                return AnyView::empty();
            }
            match current_cell_meta() {
                Some((row, spec_idx, col_id)) => {
                    let selected = untrack(|| table.is_row_selected(&row.row_key));
                    let hovered = untrack(|| table.hovered_row() == Some(vis_row));
                    render_cell.render(DataTableCellContext {
                        visible_row: vis_row,
                        data_row: row.data_row,
                        row_key: row.row_key,
                        col_spec_index: spec_idx,
                        col_id,
                        projected: row.projected,
                        selected,
                        hovered,
                    })
                }
                None => AnyView::empty(),
            }
        },
    );

    let mut cell_node = Node::new()
        .debug_id(slot_id)
        .test_id(move || {
            let _ = table.columns_rev_signal().get();
            format!("{base_cell}-cell-{vis_row}-{}", current_col_id())
        })
        .data_slot("data-table-cell")
        .aria(
            AriaProps::new()
                .role(AriaRole::GridCell)
                .level(move || {
                    let _ = table.rows_rev_signal().get();
                    if vis_col_idx != 0 {
                        return None;
                    }
                    table
                        .displayed_row_projected(vis_row)
                        .map(|p| p.aria_level())
                })
                .expanded(move || {
                    let _ = table.rows_rev_signal().get();
                    if vis_col_idx != 0 {
                        return None;
                    }
                    table
                        .displayed_row_projected(vis_row)
                        .and_then(|p| p.aria_expanded())
                        .map(|e| {
                            if e {
                                AriaTriState::True
                            } else {
                                AriaTriState::False
                            }
                        })
                }),
        )
        .with(
            InteractionProps::new()
                .focusable(true)
                .tab_index(move || {
                    let _ = table.focus_rev_signal().get();
                    let _ = table.rows_rev_signal().get();
                    let _ = table.columns_rev_signal().get();
                    let max_r = table.displayed_len().saturating_sub(1);
                    let max_c = table.visible_column_count().saturating_sub(1);
                    let (fr, fc) = table.focused_cell().unwrap_or((0, 0));
                    let active = (fr.min(max_r), fc.min(max_c));
                    Some(if active == (vis_row, vis_col_idx) {
                        0i16
                    } else {
                        -1i16
                    })
                })
                .autofocus(move || {
                    let _ = table.focus_rev_signal().get();
                    table.focus_request() == Some((vis_row, vis_col_idx))
                }),
        )
        .with(table_effect(
            move || {
                let _ = table.rows_rev_signal().get();
                (
                    vis_row,
                    aria_col_1based,
                    table.displayed_row_projected(vis_row),
                )
            },
            move |tx, node, &(vr, col1, proj)| {
                tx.edit::<TableSemantics>(node)
                    .row_index(AriaTableIndex((vr + 2) as u32))
                    .col_index(AriaTableIndex(col1));
                if vis_col_idx == 0
                    && let Some(p) = proj
                {
                    tx.edit::<SetSemantics>(node)
                        .pos_in_set(p.pos_in_set)
                        .set_size(p.set_size);
                }
            },
        ))
        .on_focus(move |_| table.on_cell_dom_focused(vis_row, vis_col_idx))
        .on_pointer(InteractionEvent::PointerEnter, move |_| {
            let _ = table.set_hovered_row(Some(vis_row));
        })
        .on_pointer(InteractionEvent::PointerLeave, move |_| {
            let _ = table.clear_hovered_row(vis_row);
        })
        .on_press(move |cx| {
            let _ = table.set_focused_cell(Some((vis_row, vis_col_idx)));
            if editable && cx.event().click_count() >= 2 {
                start_inline_edit();
            }
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            if ev.is_composing() {
                return;
            }
            if editable && matches!(ev.key(), "Enter" | "F2") && !is_editing_here() {
                cx.prevent_default();
                cx.stop_propagation();
                start_inline_edit();
                return;
            }
            if table.has_hierarchy()
                && let Some(act) = table.handle_hierarchy_key(vis_row, ev.key(), is_rtl)
            {
                cx.prevent_default();
                cx.stop_propagation();
                if let Some(row) = table.displayed_row(vis_row) {
                    match act {
                        HierarchyKeyAction::Expanded(_) => {
                            emit(DataTableAction::RowExpandChanged {
                                row_key: row.row_key,
                                expanded: true,
                            })
                        }
                        HierarchyKeyAction::Collapsed(_) => {
                            emit(DataTableAction::RowExpandChanged {
                                row_key: row.row_key,
                                expanded: false,
                            })
                        }
                        HierarchyKeyAction::FocusRow(_) => {}
                    }
                }
                return;
            }
            if table
                .move_focus_key(vis_row, vis_col_idx, ev.key(), is_rtl)
                .is_some()
            {
                cx.prevent_default();
                cx.stop_propagation();
            }
        })
        .style(move || {
            let _ = table.hover_rev_signal().get();
            let _ = table.selection_rev_signal().get();
            let _ = table.rows_rev_signal().get();
            let _ = table.focus_rev_signal().get();
            let theme = use_theme();
            let focus = theme.border.focus;
            let dur = RowHoverState::transition_ms(use_trait::<ReducedMotion>());
            let hovered = table.hovered_row() == Some(vis_row);
            let is_focused = table.focused_cell() == Some((vis_row, vis_col_idx));
            let selected = table.is_displayed_row_selected(vis_row);
            let is_group = !table.is_displayed_row_data(vis_row);
            let depth = table
                .displayed_row_projected(vis_row)
                .map_or(0u16, |p| p.depth);
            let guide_alpha = table.bottom_guideline_opacity(vis_row);
            let is_frozen_col = matches!(pin, CellPin::FrozenCorner | CellPin::FrozenCol);
            let bg = if selected {
                theme.status.accent.subtle
            } else if hovered {
                theme.surface.subtle
            } else if is_group {
                theme.surface.raised
            } else if is_frozen_col {
                theme.surface.subtle
            } else {
                theme.surface.base
            };
            let border_col = if guide_alpha > 0.5 {
                theme.border.subtle
            } else {
                ColorRgba::TRANSPARENT
            };
            let mut s = TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .width_pct(100.0)
                .height_pct(100.0)
                .min_width_px(0.0)
                .gap(theme.spacing.xs)
                .padding_xy(theme.spacing.sm, 0.0)
                .overflow_clip()
                .background(bg)
                .border_bottom_width(1.0)
                .border_bottom_color(border_col)
                .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(-2.0));
            s = if dur > 0 {
                s.transition_colors().duration_ms(dur)
            } else {
                s.transition_none()
            };
            if is_focused {
                s = s.outline(1.0, focus).outline_offset(-1.0);
            }
            if draggable_rows && !is_group {
                s = s.capture_on_primary_down();
            }
            if vis_col_idx == 0 && depth > 0 {
                let indent = f32::from(depth) * 16.0;
                s = if is_rtl {
                    s.padding_right(theme.spacing.sm + indent)
                } else {
                    s.padding_left(theme.spacing.sm + indent)
                };
            }
            s
        })
        .child((chevron_view, cell_body, static_body));

    if draggable_rows {
        cell_node = cell_node.on_pan(move |ev| match ev.phase {
            PanPhase::Start => {
                if let Some(row_data) = table.displayed_row(vis_row)
                    && row_data.data_row.is_some()
                {
                    let rev = untrack(|| table.rows_rev_signal().peek());
                    drag_snap.set(Some((row_data.row_key, vis_row, rev)));
                    drag_tracker.with_mut(|t| t.arm(vis_row, ev.x, ev.y));
                } else {
                    drag_snap.set(None);
                }
            }
            PanPhase::Move => {
                let snap = drag_snap.with(Clone::clone);
                let Some((snap_key, snap_row, snap_rev)) = snap else {
                    return;
                };
                if untrack(|| table.rows_rev_signal().peek()) != snap_rev {
                    drag_snap.set(None);
                    if let Some(row) = drag_tracker.with_mut(RowDragTracker::finish) {
                        let payload = table.build_row_drag_payload(row, snap_key, ev.x, ev.y);
                        emit(DataTableAction::RowDragCancelled(payload));
                    }
                    return;
                }
                if let Some((row, just_started)) = drag_tracker.with_mut(|t| t.update(ev.x, ev.y)) {
                    let payload =
                        table.build_row_drag_payload(row.min(snap_row), snap_key, ev.x, ev.y);
                    emit(if just_started {
                        DataTableAction::RowDragStart(payload)
                    } else {
                        DataTableAction::RowDragMove(payload)
                    });
                }
            }
            PanPhase::End => {
                let snap = drag_snap.with_mut(Option::take);
                let finished = drag_tracker.with_mut(RowDragTracker::finish);
                let (Some((snap_key, _, snap_rev)), Some(row)) = (snap, finished) else {
                    return;
                };
                let payload = table.build_row_drag_payload(row, snap_key, ev.x, ev.y);
                if untrack(|| table.rows_rev_signal().peek()) != snap_rev {
                    emit(DataTableAction::RowDragCancelled(payload));
                } else {
                    emit(DataTableAction::RowDragEnd(payload));
                }
            }
            PanPhase::Cancel => {
                let snap = drag_snap.with_mut(Option::take);
                if let (Some((snap_key, _, _)), Some(row)) =
                    (snap, drag_tracker.with_mut(RowDragTracker::finish))
                {
                    let payload = table.build_row_drag_payload(row, snap_key, ev.x, ev.y);
                    emit(DataTableAction::RowDragCancelled(payload));
                }
            }
        });
    }

    AnyView::new(cell_node)
}
