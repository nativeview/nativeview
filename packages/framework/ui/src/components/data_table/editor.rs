//! Real inline cell editor view (`NativeTextInput` with `autofocus`, `on_change`, `on_blur`,
//! `on_submit`, `Escape` cancel, `Tab`/`Shift+Tab` commit + advance, and validation error alert).

use std::rc::Rc;

#[cfg(not(feature = "text-input"))]
use nativeview_abi::InteractionEvent;
use nativeview_primitives::data_table::{CellEditKeyAction, CellEditPhase};
use nativeview_reactive::Callback;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::AriaRole;
use nativeview_view::{AnyView, AriaProps, EventListener, Node, Show, Text};

use crate::components::data_table::cells::{DataTableEditContext, DataTableEditorRenderer};
use crate::components::data_table::handle::{DataTableAction, DataTableHandle};
#[cfg(feature = "text-input")]
use crate::components::inputs::text::NativeTextInput;
#[cfg(not(feature = "text-input"))]
use crate::components::interactive::InteractionProps;
use crate::theme::use_theme;

/// Returns `true` when inline editing can mount an interactive editor (either the `text-input`
/// feature is enabled for the built-in `NativeTextInput` or the caller provided `render_editor`).
#[inline]
pub(crate) fn can_mount_inline_editor(render_editor: Option<DataTableEditorRenderer>) -> bool {
    cfg!(feature = "text-input") || render_editor.is_some()
}

/// Renders the inline editor branch for an active cell edit session keyed by stable
/// `(row_key, col_id)`.
#[allow(clippy::too_many_arguments)]
pub fn render_inline_editor(
    table: DataTableHandle,
    editor_tid: String,
    render_editor: Option<DataTableEditorRenderer>,
    run_commit: impl Fn(Option<isize>) + Copy + 'static,
    on_action: Option<Callback<DataTableAction>>,
) -> impl nativeview_view::View {
    let active = table.active_edit();
    let row_key_ed = active
        .as_ref()
        .map_or_else(String::new, |a| a.row_key.clone());
    let col_id_ed = active
        .as_ref()
        .map_or_else(String::new, |a| a.col_id.clone());
    let draft_str = active
        .as_ref()
        .map_or_else(String::new, |a| a.draft.clone());
    let err_str = active.as_ref().and_then(|a| a.error.clone());
    let phase = active.as_ref().map_or(CellEditPhase::Idle, |a| a.phase);

    let emit = move |act: DataTableAction| {
        if let Some(cb) = on_action {
            let _ = cb.try_call(act);
        }
    };

    let editor_inner = if let Some(ed_cb) = render_editor {
        ed_cb.render(DataTableEditContext {
            row_key: row_key_ed,
            col_id: col_id_ed,
            draft: draft_str,
            error: err_str,
            phase,
        })
    } else {
        let rk_cancel = row_key_ed.clone();
        let cid_cancel = col_id_ed.clone();
        let key_handler: EventListener = Rc::new(move |cx| {
            let ev = cx.event();
            let act =
                table.with_state(|s| s.edit.handle_key(ev.key(), ev.shift(), ev.is_composing()));
            match act {
                CellEditKeyAction::Cancel => {
                    cx.prevent_default();
                    cx.stop_propagation();
                    if table.cancel_edit().is_some() {
                        emit(DataTableAction::EditCancelled {
                            row_key: rk_cancel.clone(),
                            col_id: cid_cancel.clone(),
                        });
                    }
                }
                CellEditKeyAction::Commit { move_col_delta } => {
                    cx.prevent_default();
                    cx.stop_propagation();
                    run_commit(move_col_delta);
                }
                _ => {}
            }
        });

        #[cfg(feature = "text-input")]
        {
            AnyView::new(
                NativeTextInput::builder()
                    .test_id(editor_tid)
                    .value(move || {
                        let _ = table.edit_rev_signal().get();
                        table.active_edit().map_or_else(String::new, |a| a.draft)
                    })
                    .autofocus(true)
                    .accessibility_label(format!("Edit {col_id_ed}"))
                    .aria_invalid(move || {
                        let _ = table.edit_rev_signal().get();
                        table.edit_phase() == CellEditPhase::Invalid
                    })
                    .on_change(move |next: String| {
                        let _ = table.update_edit_draft(next);
                    })
                    .on_submit(move |_: String| run_commit(None))
                    .on_blur(move |()| {
                        if table.edit_phase() == CellEditPhase::Editing {
                            run_commit(None);
                        }
                    })
                    .on_key_down(key_handler)
                    .nv_style(move || {
                        let _ = table.edit_rev_signal().get();
                        let theme = use_theme();
                        let invalid = table.edit_phase() == CellEditPhase::Invalid;
                        Some(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .min_width_px(0.0)
                                .padding_xy(theme.spacing.xs, 2.0)
                                .radius(theme.radius.sm)
                                .background(theme.surface.base)
                                .border(
                                    1.0,
                                    if invalid {
                                        theme.status.danger.border
                                    } else {
                                        theme.border.focus
                                    },
                                )
                                .font_size(theme.typography.ui.size)
                                .color(theme.text.primary),
                        )
                    })
                    .build(),
            )
        }
        #[cfg(not(feature = "text-input"))]
        {
            AnyView::new(
                Node::new()
                    .test_id(editor_tid)
                    .aria(
                        AriaProps::new()
                            .role(AriaRole::TextBox)
                            .label(format!("Edit {col_id_ed}"))
                            .invalid(err_str.is_some()),
                    )
                    .with(
                        InteractionProps::new()
                            .focusable(true)
                            .tab_index(0i16)
                            .autofocus(true),
                    )
                    .on_key(InteractionEvent::KeyDown, move |cx| key_handler(cx))
                    .child(Text(move || {
                        let _ = table.edit_rev_signal().get();
                        table.active_edit().map_or_else(String::new, |a| a.draft)
                    })),
            )
        }
    };

    Node::new()
        .data_slot("data-table-cell-editor")
        .style(|| TypedStyle::new().width_pct(100.0).flex_col().gap(2.0))
        .child(editor_inner)
        .child(Show::new(
            move || {
                let _ = table.edit_rev_signal().get();
                table.edit_error().is_some()
            },
            move || {
                Node::new()
                    .data_slot("data-table-edit-error")
                    .aria(AriaProps::new().role(AriaRole::Alert))
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.caption.size)
                            .color(theme.status.danger.text)
                    })
                    .child(Text(move || {
                        let _ = table.edit_rev_signal().get();
                        table.edit_error().unwrap_or_default()
                    }))
            },
        ))
}
