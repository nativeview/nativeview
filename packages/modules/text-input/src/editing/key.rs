//! Focused keyboard editing handler for [`super::TextInputEditController`].

use nativeview_abi::NodeId;
use nativeview_engine::editing::{
    clamp_grapheme_boundary, next_grapheme_boundary, prev_grapheme_boundary,
};
use nativeview_engine::TextExchange;
use nativeview_layout::{EditCtx, EditKeyInput, EditKeyOutcome};

use crate::{TextInputEventBufExt, TextSelection};

use super::geometry::{
    is_multiline_node, is_read_only_node, is_secure_node, max_length_of, resolved_typography,
};
use super::ops::{
    apply_text_change, cancel_preedit_and_emit, clamp_to_max_length, classify_edit_key,
    delete_backward, delete_forward, effective_value_str, insert_text_at, move_caret_visual,
    sanitize_pasted_multiline, sanitize_pasted_single_line, FocusedKeyAction,
};
use super::TextInputEditState;

#[inline]
fn emit_selection(st: &TextInputEditState, ctx: &mut EditCtx<'_>, node: NodeId) {
    ctx.events.push_selection_change(
        ctx.surface_id,
        node,
        ctx.timestamp,
        TextSelection::new(
            st.focus.selection_anchor as u32,
            st.focus.caret_byte_index as u32,
        ),
    );
}

pub(crate) fn handle_key_inner(
    st: &mut TextInputEditState,
    ctx: &mut EditCtx<'_>,
    node: NodeId,
    key: EditKeyInput<'_>,
    clipboard: &mut dyn TextExchange,
) -> EditKeyOutcome {
    let caret = st.focus.caret_byte_index;
    let anchor = st.focus.selection_anchor;
    let selection = st.focus.selection_range();
    let composing = st.focus.ime_preedit.is_some();
    let read_only = is_read_only_node(ctx.store, node);
    let is_secure = is_secure_node(ctx.store, node);
    let (font_size, font_weight) = resolved_typography(ctx.store, node);
    let multiline = is_multiline_node(ctx.store, node);

    match classify_edit_key(key, multiline) {
        FocusedKeyAction::Insert(inserted) => {
            let max_len = max_length_of(ctx.store, node);
            let change = {
                let current = effective_value_str(st, ctx.store, node).unwrap_or("");
                let inserted = clamp_to_max_length(current, selection, &inserted, max_len);
                if read_only || inserted.is_empty() {
                    None
                } else {
                    Some(insert_text_at(current, caret, selection, inserted))
                }
            };
            let Some((next_val, next_caret)) = change else {
                return EditKeyOutcome::Ignored;
            };
            apply_text_change(st, ctx, node, next_val, next_caret, composing.then_some(""));
            EditKeyOutcome::Consumed {
                visual_changed: true,
            }
        }
        FocusedKeyAction::Backspace => {
            if read_only {
                return EditKeyOutcome::Ignored;
            }
            if cancel_preedit_and_emit(st, ctx.events, ctx.surface_id, node, ctx.timestamp) {
                return EditKeyOutcome::Consumed {
                    visual_changed: true,
                };
            }
            let change = {
                let current = effective_value_str(st, ctx.store, node).unwrap_or("");
                delete_backward(current, caret, selection)
            };
            let Some((next_val, next_caret)) = change else {
                return EditKeyOutcome::Ignored;
            };
            apply_text_change(st, ctx, node, next_val, next_caret, None);
            EditKeyOutcome::Consumed {
                visual_changed: true,
            }
        }
        FocusedKeyAction::Delete => {
            if read_only {
                return EditKeyOutcome::Ignored;
            }
            let change = {
                let current = effective_value_str(st, ctx.store, node).unwrap_or("");
                delete_forward(current, caret, selection)
            };
            let Some((next_val, next_caret)) = change else {
                return EditKeyOutcome::Ignored;
            };
            apply_text_change(st, ctx, node, next_val, next_caret, None);
            EditKeyOutcome::Consumed {
                visual_changed: true,
            }
        }
        FocusedKeyAction::MoveLeft => {
            if composing {
                return EditKeyOutcome::Ignored;
            }
            let (changed, clamped) = {
                let current = effective_value_str(st, ctx.store, node).unwrap_or("");
                let next_caret = match selection {
                    Some((s, _)) => s,
                    None if is_secure => {
                        prev_grapheme_boundary(current, clamp_grapheme_boundary(current, caret))
                    }
                    None => move_caret_visual(
                        ctx.text_measurer,
                        current,
                        caret,
                        -1,
                        font_size,
                        font_weight,
                    ),
                };
                (
                    next_caret != caret || selection.is_some(),
                    clamp_grapheme_boundary(current, next_caret),
                )
            };
            st.focus.caret_byte_index = clamped;
            st.focus.selection_anchor = clamped;
            if changed {
                st.bump_focus_gen();
                emit_selection(st, ctx, node);
                EditKeyOutcome::Consumed {
                    visual_changed: true,
                }
            } else {
                EditKeyOutcome::Ignored
            }
        }
        FocusedKeyAction::MoveRight => {
            if composing {
                return EditKeyOutcome::Ignored;
            }
            let (changed, clamped) = {
                let current = effective_value_str(st, ctx.store, node).unwrap_or("");
                let next_caret = match selection {
                    Some((_, e)) => e,
                    None if is_secure => {
                        next_grapheme_boundary(current, clamp_grapheme_boundary(current, caret))
                    }
                    None => move_caret_visual(
                        ctx.text_measurer,
                        current,
                        caret,
                        1,
                        font_size,
                        font_weight,
                    ),
                };
                (
                    next_caret != caret || selection.is_some(),
                    clamp_grapheme_boundary(current, next_caret),
                )
            };
            st.focus.caret_byte_index = clamped;
            st.focus.selection_anchor = clamped;
            if changed {
                st.bump_focus_gen();
                emit_selection(st, ctx, node);
                EditKeyOutcome::Consumed {
                    visual_changed: true,
                }
            } else {
                EditKeyOutcome::Ignored
            }
        }
        FocusedKeyAction::MoveHome => {
            if composing {
                return EditKeyOutcome::Ignored;
            }
            let changed = caret != 0 || selection.is_some();
            st.focus.caret_byte_index = 0;
            st.focus.selection_anchor = 0;
            if changed {
                st.bump_focus_gen();
                emit_selection(st, ctx, node);
                EditKeyOutcome::Consumed {
                    visual_changed: true,
                }
            } else {
                EditKeyOutcome::Ignored
            }
        }
        FocusedKeyAction::MoveEnd => {
            if composing {
                return EditKeyOutcome::Ignored;
            }
            let end = effective_value_str(st, ctx.store, node).map_or(0, str::len);
            let changed = caret != end || selection.is_some();
            st.focus.caret_byte_index = end;
            st.focus.selection_anchor = end;
            if changed {
                st.bump_focus_gen();
                emit_selection(st, ctx, node);
                EditKeyOutcome::Consumed {
                    visual_changed: true,
                }
            } else {
                EditKeyOutcome::Ignored
            }
        }
        FocusedKeyAction::SelectLeft => {
            if composing {
                return EditKeyOutcome::Ignored;
            }
            let next = {
                let current = effective_value_str(st, ctx.store, node).unwrap_or("");
                let next_caret = if is_secure {
                    prev_grapheme_boundary(current, clamp_grapheme_boundary(current, caret))
                } else {
                    move_caret_visual(
                        ctx.text_measurer,
                        current,
                        caret,
                        -1,
                        font_size,
                        font_weight,
                    )
                };
                (next_caret != caret).then(|| {
                    (
                        clamp_grapheme_boundary(current, next_caret),
                        clamp_grapheme_boundary(current, anchor),
                    )
                })
            };
            let Some((next_caret, next_anchor)) = next else {
                return EditKeyOutcome::Ignored;
            };
            st.focus.caret_byte_index = next_caret;
            st.focus.selection_anchor = next_anchor;
            st.bump_focus_gen();
            emit_selection(st, ctx, node);
            EditKeyOutcome::Consumed {
                visual_changed: true,
            }
        }
        FocusedKeyAction::SelectRight => {
            if composing {
                return EditKeyOutcome::Ignored;
            }
            let next = {
                let current = effective_value_str(st, ctx.store, node).unwrap_or("");
                let next_caret = if is_secure {
                    next_grapheme_boundary(current, clamp_grapheme_boundary(current, caret))
                } else {
                    move_caret_visual(
                        ctx.text_measurer,
                        current,
                        caret,
                        1,
                        font_size,
                        font_weight,
                    )
                };
                (next_caret != caret).then(|| {
                    (
                        clamp_grapheme_boundary(current, next_caret),
                        clamp_grapheme_boundary(current, anchor),
                    )
                })
            };
            let Some((next_caret, next_anchor)) = next else {
                return EditKeyOutcome::Ignored;
            };
            st.focus.caret_byte_index = next_caret;
            st.focus.selection_anchor = next_anchor;
            st.bump_focus_gen();
            emit_selection(st, ctx, node);
            EditKeyOutcome::Consumed {
                visual_changed: true,
            }
        }
        FocusedKeyAction::SelectHome => {
            if composing || caret == 0 {
                return EditKeyOutcome::Ignored;
            }
            let clamped_anchor = {
                let current = effective_value_str(st, ctx.store, node).unwrap_or("");
                clamp_grapheme_boundary(current, anchor)
            };
            st.focus.caret_byte_index = 0;
            st.focus.selection_anchor = clamped_anchor;
            st.bump_focus_gen();
            emit_selection(st, ctx, node);
            EditKeyOutcome::Consumed {
                visual_changed: true,
            }
        }
        FocusedKeyAction::SelectEnd => {
            let (end, clamped_anchor) = {
                let current = effective_value_str(st, ctx.store, node).unwrap_or("");
                (current.len(), clamp_grapheme_boundary(current, anchor))
            };
            if composing || caret == end {
                return EditKeyOutcome::Ignored;
            }
            st.focus.caret_byte_index = end;
            st.focus.selection_anchor = clamped_anchor;
            st.bump_focus_gen();
            emit_selection(st, ctx, node);
            EditKeyOutcome::Consumed {
                visual_changed: true,
            }
        }
        FocusedKeyAction::SelectAll => {
            if composing {
                return EditKeyOutcome::Ignored;
            }
            let end = effective_value_str(st, ctx.store, node).map_or(0, str::len);
            if (anchor, caret) == (0, end) {
                return EditKeyOutcome::Consumed {
                    visual_changed: false,
                };
            }
            st.focus.caret_byte_index = end;
            st.focus.selection_anchor = 0;
            st.bump_focus_gen();
            emit_selection(st, ctx, node);
            EditKeyOutcome::Consumed {
                visual_changed: true,
            }
        }
        FocusedKeyAction::Copy => {
            if is_secure {
                return EditKeyOutcome::Ignored;
            }
            let current = effective_value_str(st, ctx.store, node).unwrap_or("");
            if let Some((s, e)) = selection
                && let Some(selected) = current.get(s..e)
            {
                clipboard.set_text(selected);
                return EditKeyOutcome::Consumed {
                    visual_changed: false,
                };
            }
            EditKeyOutcome::Ignored
        }
        FocusedKeyAction::Cut => {
            if read_only {
                return EditKeyOutcome::Ignored;
            }
            let Some((s, e)) = selection else {
                return EditKeyOutcome::Ignored;
            };
            let change = {
                let current = effective_value_str(st, ctx.store, node).unwrap_or("");
                if !is_secure
                    && let Some(selected) = current.get(s..e)
                {
                    clipboard.set_text(selected);
                }
                delete_backward(current, caret, Some((s, e)))
            };
            let Some((next_val, next_caret)) = change else {
                return EditKeyOutcome::Ignored;
            };
            apply_text_change(st, ctx, node, next_val, next_caret, None);
            EditKeyOutcome::Consumed {
                visual_changed: true,
            }
        }
        FocusedKeyAction::Paste => {
            if read_only {
                return EditKeyOutcome::Ignored;
            }
            let Some(raw_clip) = clipboard.get_text() else {
                return EditKeyOutcome::Ignored;
            };
            let sanitized = if multiline {
                sanitize_pasted_multiline(&raw_clip)
            } else {
                sanitize_pasted_single_line(&raw_clip)
            };
            let max_len = max_length_of(ctx.store, node);
            let change = {
                let current = effective_value_str(st, ctx.store, node).unwrap_or("");
                let clamped = clamp_to_max_length(current, selection, &sanitized, max_len);
                (!clamped.is_empty()).then(|| insert_text_at(current, caret, selection, clamped))
            };
            let Some((next_val, next_caret)) = change else {
                return EditKeyOutcome::Ignored;
            };
            apply_text_change(st, ctx, node, next_val, next_caret, composing.then_some(""));
            EditKeyOutcome::Consumed {
                visual_changed: true,
            }
        }
        FocusedKeyAction::Submit => {
            cancel_preedit_and_emit(st, ctx.events, ctx.surface_id, node, ctx.timestamp);
            let current = effective_value_str(st, ctx.store, node).unwrap_or("");
            ctx.events
                .push_submit(ctx.surface_id, node, ctx.timestamp, current);
            EditKeyOutcome::EmitOrFallbackKeydown {
                key: "Enter",
                visual_changed: composing,
            }
        }
        FocusedKeyAction::Escape => {
            if cancel_preedit_and_emit(st, ctx.events, ctx.surface_id, node, ctx.timestamp) {
                return EditKeyOutcome::Consumed {
                    visual_changed: true,
                };
            }
            EditKeyOutcome::ForwardKeydown
        }
        FocusedKeyAction::ForwardKeydown => EditKeyOutcome::ForwardKeydown,
        FocusedKeyAction::None => EditKeyOutcome::Ignored,
    }
}
