//! Virtualized responsive stacked card renderer for [`crate::components::data_table::DataTable`]
//! reading reactively via [`KeyedRemount`] from the unified display projection (`filter -> sort ->
//! hierarchy`) with Web Shift-click + `Shift+Space` selection, expand/collapse toggles, and inline
//! editing parity.

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_primitives::data_table::CellEditCommitOutcome;
use nativeview_reactive::{Callback, StoredValue};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind};
use nativeview_view::{AnyView, AriaProps, KeyedRemount, Node, Show, Text};

use crate::components::data_table::cells::{
    DataTableCellContext, DataTableCellRenderer, DataTableEditValidator, DataTableEditValueGetter,
    DataTableEditorRenderer,
};
use crate::components::data_table::editor::{can_mount_inline_editor, render_inline_editor};
use crate::components::data_table::handle::{
    DataTableAction, DataTableHandle, is_table_activation_key,
};
use crate::components::interactive::InteractionProps;
use crate::theme::use_theme;

/// Context passed to [`crate::components::data_table::DataTable`]'s optional `render_card` when
/// rendered below the responsive card breakpoint.
#[derive(Debug, Clone)]
pub struct DataTableCardContext {
    /// Zero-based visible/displayed row index.
    pub visible_row: usize,
    /// Underlying data row index (`None` for group headers).
    pub data_row: Option<usize>,
    /// Stable row key.
    pub row_key: String,
    /// Ordered visible column spec indices.
    pub visible_columns: Vec<usize>,
    /// Whether this row is currently selected.
    pub selected: bool,
}

/// Callback rendering a responsive card for one row below the responsive breakpoint.
pub type DataTableCardRenderer = Callback<DataTableCardContext, AnyView>;

/// Renders one reactive stacked card for `vis_row` keyed via [`KeyedRemount`] so same-length
/// sorts/filters and column changes never display stale card content, with selection, hierarchy
/// expansion, and inline cell editing parity.
#[allow(clippy::too_many_arguments)]
pub fn render_responsive_card(
    table: DataTableHandle,
    card_base: &str,
    vis_row: usize,
    render_cell: DataTableCellRenderer,
    render_card: Option<DataTableCardRenderer>,
    render_editor: Option<DataTableEditorRenderer>,
    edit_value: Option<DataTableEditValueGetter>,
    validate_edit: Option<DataTableEditValidator>,
    on_action: Option<Callback<DataTableAction>>,
) -> AnyView {
    let base = card_base.to_owned();
    let editable = table.is_editable() && can_mount_inline_editor(render_editor);
    let last_pointer_shift = StoredValue::new(false);

    let emit = move |act: DataTableAction| {
        if let Some(cb) = on_action {
            let _ = cb.try_call(act);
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
                    let cur_col = table.with_visible_spec_indices(|vis| {
                        vis.iter()
                            .position(|&si| table.column_spec(si).is_some_and(|s| s.id == col_id))
                    });
                    let fallback_col = cur_col.unwrap_or(0);
                    if let Some((next_r, next_c)) = table.next_editable_cell_after_commit(
                        &row_key,
                        vis_row,
                        &col_id,
                        fallback_col,
                        step,
                    ) && let Some(next_row) = table.displayed_row(next_r)
                        && let Some(next_cid) =
                            table.with_visible_col(next_c, |c| c.map(|(_, s)| s.id.clone()))
                    {
                        let init_val = edit_value
                            .map(|cb| cb.render((next_row.row_key.clone(), next_cid.clone())))
                            .unwrap_or_default();
                        if table.start_edit(next_row.row_key.clone(), next_cid.clone(), init_val) {
                            emit(DataTableAction::EditStarted {
                                row_key: next_row.row_key,
                                col_id: next_cid,
                            });
                        }
                    }
                }
            }
            CellEditCommitOutcome::Invalid {
                row_key,
                col_id,
                error,
            } => emit(DataTableAction::EditValidationFailed {
                row_key,
                col_id,
                error,
            }),
            _ => {}
        }
    };

    AnyView::new(KeyedRemount::new(
        move || {
            let _ = table.rows_rev_signal().get();
            let col_rev = table.columns_rev_signal().get();
            table.row_identity(vis_row).map(|id| (id, col_rev))
        },
        move |key: &Option<_>| {
            if key.is_none() {
                return AnyView::empty();
            }
            let Some(row) = table.displayed_row(vis_row) else {
                return AnyView::empty();
            };
            let vis_cols = table.visible_spec_indices();
            let selected = table.is_row_selected(&row.row_key);
            let is_group = row.data_row.is_none();

            if let Some(card_cb) = render_card {
                return card_cb.render(DataTableCardContext {
                    visible_row: vis_row,
                    data_row: row.data_row,
                    row_key: row.row_key,
                    visible_columns: vis_cols,
                    selected,
                });
            }

            let rk_card = row.row_key.clone();
            let mut header_bar = Node::new().style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(theme.spacing.xs)
            });

            if let Some(proj) = row.projected
                && proj.has_children
            {
                let rk_exp = row.row_key.clone();
                header_bar = header_bar.child(
                    Node::new()
                        .data_slot("data-table-card-expand")
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Button)
                                .label(if proj.is_expanded {
                                    "Collapse group"
                                } else {
                                    "Expand group"
                                })
                                .expanded(Some(if proj.is_expanded {
                                    AriaTriState::True
                                } else {
                                    AriaTriState::False
                                })),
                        )
                        .with(InteractionProps::new().focusable(true).tab_index(0i16))
                        .on_press(move |_| {
                            if let Some(expanded) = table.toggle_row_expand(&rk_exp) {
                                emit(DataTableAction::RowExpandChanged {
                                    row_key: rk_exp.clone(),
                                    expanded,
                                });
                            }
                        })
                        .style(move || {
                            let theme = use_theme();
                            let focus = theme.border.focus;
                            TypedStyle::new()
                                .padding_xy(theme.spacing.xs, 2.0)
                                .radius(theme.radius.sm)
                                .font_size(theme.typography.caption.size)
                                .color(theme.text.secondary)
                                .cursor(CursorKind::Pointer)
                                .on_focus_visible_with(|p| {
                                    p.outline(2.0, focus).outline_offset(1.0)
                                })
                        })
                        .child(Text(if proj.is_expanded {
                            "▾ Collapse"
                        } else {
                            "▸ Expand"
                        })),
                );
            }

            if table.is_selectable() && !is_group {
                let rk_sel = row.row_key.clone();
                let rk_sel_k = row.row_key.clone();
                let rk_chk = row.row_key.clone();
                let rk_txt = row.row_key.clone();
                header_bar = header_bar.child(
                    Node::new()
                        .data_slot("data-table-card-select")
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Checkbox)
                                .label(format!("Select row {}", vis_row + 1))
                                .checked(move || {
                                    let _ = table.selection_rev_signal().get();
                                    Some(if table.is_row_selected(&rk_chk) {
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
                            let count = table.select_row_interaction(rk_sel.clone(), shift);
                            emit(DataTableAction::RowSelectionChanged {
                                selected_count: count,
                            });
                        })
                        .on_key(InteractionEvent::KeyDown, move |cx| {
                            if is_table_activation_key(cx.event()) {
                                cx.prevent_default();
                                cx.stop_propagation();
                                let count = table
                                    .select_row_interaction(rk_sel_k.clone(), cx.event().shift());
                                emit(DataTableAction::RowSelectionChanged {
                                    selected_count: count,
                                });
                            }
                        })
                        .style(move || {
                            let theme = use_theme();
                            let focus = theme.border.focus;
                            TypedStyle::new()
                                .padding_xy(theme.spacing.xs, 2.0)
                                .radius(theme.radius.sm)
                                .font_size(theme.typography.caption.size)
                                .color(theme.text.primary)
                                .cursor(CursorKind::Pointer)
                                .on_focus_visible_with(|p| {
                                    p.outline(2.0, focus).outline_offset(1.0)
                                })
                        })
                        .child(Text(move || {
                            let _ = table.selection_rev_signal().get();
                            if table.is_row_selected(&rk_txt) {
                                "☑ Selected"
                            } else {
                                "☐ Select"
                            }
                        })),
                );
            }

            let mut card = Node::new()
                .data_slot("data-table-card")
                .style(move || {
                    let _ = table.selection_rev_signal().get();
                    let theme = use_theme();
                    let sel = table.is_row_selected(&rk_card);
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_col()
                        .gap(theme.spacing.xs)
                        .padding(theme.spacing.sm)
                        .radius(theme.radius.md)
                        .background(if sel {
                            theme.status.accent.subtle
                        } else {
                            theme.surface.raised
                        })
                        .border(1.0, theme.border.default)
                })
                .child(header_bar);

            for spec_idx in vis_cols {
                let col_spec = table.column_spec(spec_idx);
                let col_title = col_spec
                    .as_ref()
                    .map_or_else(String::new, |s| s.title.clone());
                let col_id = col_spec
                    .as_ref()
                    .map_or_else(|| format!("col-{spec_idx}"), |s| s.id.clone());

                let rk_ed_chk = row.row_key.clone();
                let cid_ed_chk = col_id.clone();
                let rk_start = row.row_key.clone();
                let cid_start = col_id.clone();
                let ed_tid = format!("{base}-card-editor-{vis_row}-{col_id}");

                let field_ctx = DataTableCellContext {
                    visible_row: vis_row,
                    data_row: row.data_row,
                    row_key: row.row_key.clone(),
                    col_spec_index: spec_idx,
                    col_id: col_id.clone(),
                    projected: row.projected,
                    selected,
                    hovered: false,
                };

                let value_slot: AnyView = if editable && !is_group {
                    let rk_ed2 = rk_ed_chk.clone();
                    let cid_ed2 = cid_ed_chk.clone();
                    let ed_tid_c = ed_tid.clone();
                    AnyView::new((
                        Show::new(
                            move || {
                                let _ = table.edit_rev_signal().get();
                                table.is_editing_cell(&rk_ed_chk, &cid_ed_chk)
                            },
                            move || {
                                render_inline_editor(
                                    table,
                                    ed_tid_c.clone(),
                                    render_editor,
                                    run_commit,
                                    on_action,
                                )
                            },
                        ),
                        Show::new(
                            move || {
                                let _ = table.edit_rev_signal().get();
                                !table.is_editing_cell(&rk_ed2, &cid_ed2)
                            },
                            move || {
                                let rk_s = rk_start.clone();
                                let cid_s = cid_start.clone();
                                let rk_k = rk_start.clone();
                                let cid_k = cid_start.clone();
                                let begin_card_edit = move |rk: String, cid: String| {
                                    let init_val = edit_value
                                        .map(|cb| cb.render((rk.clone(), cid.clone())))
                                        .unwrap_or_default();
                                    if table.start_edit(rk.clone(), cid.clone(), init_val) {
                                        emit(DataTableAction::EditStarted {
                                            row_key: rk,
                                            col_id: cid,
                                        });
                                    }
                                };
                                Node::new()
                                    .with(InteractionProps::new().focusable(true).tab_index(0i16))
                                    .style(move || {
                                        let theme = use_theme();
                                        let focus = theme.border.focus;
                                        TypedStyle::new()
                                            .radius(theme.radius.sm)
                                            .cursor(CursorKind::Pointer)
                                            .on_focus_visible_with(|p| {
                                                p.outline(2.0, focus).outline_offset(1.0)
                                            })
                                    })
                                    .on_press(move |cx| {
                                        if cx.event().click_count() >= 2 {
                                            begin_card_edit(rk_s.clone(), cid_s.clone());
                                        }
                                    })
                                    .on_key(InteractionEvent::KeyDown, move |cx| {
                                        let ev = cx.event();
                                        if !ev.is_composing()
                                            && !ev.repeat()
                                            && matches!(ev.key(), "Enter" | "F2")
                                        {
                                            cx.prevent_default();
                                            cx.stop_propagation();
                                            begin_card_edit(rk_k.clone(), cid_k.clone());
                                        }
                                    })
                                    .child(render_cell.render(field_ctx.clone()))
                            },
                        ),
                    ))
                } else {
                    render_cell.render(field_ctx)
                };

                card = card.child(
                    Node::new()
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .justify_content(FlexJustify::SpaceBetween)
                                .align_items(FlexAlign::Center)
                                .gap(theme.spacing.sm)
                        })
                        .child(
                            Node::new()
                                .style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.caption.size)
                                        .font_weight(600)
                                        .color(theme.text.secondary)
                                })
                                .child(Text(col_title)),
                        )
                        .child(value_slot),
                );
            }
            AnyView::new(card)
        },
    ))
}
