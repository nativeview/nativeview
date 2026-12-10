//! Focused keyboard editing handler for [`crate::TextInputSkiaSystem`].

use nativeview_abi::NodeId;
use nativeview_backend_skia::{EditKeyInput, EditKeyOutcome, EditTextExchange, SkiaEditCtx};
use nativeview_engine::editing::{
    clamp_grapheme_boundary, next_grapheme_boundary, prev_grapheme_boundary,
};
use nativeview_text_input::{TextInputEvent, TextInputEventBufExt, TextSelection};

use super::ops::{
    apply_text_change, classify_edit_key, delete_backward, delete_forward, effective_value,
    insert_text_at, move_caret_visual, sanitize_pasted_multiline, sanitize_pasted_single_line,
    FocusedKeyAction,
};
use crate::geometry::{is_multiline_node, is_read_only_node, is_secure_node, resolved_typography};
use crate::TextInputSkiaState;

#[inline]
fn emit_selection(st: &TextInputSkiaState, ctx: &mut SkiaEditCtx<'_>, node: NodeId) {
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
    st: &mut TextInputSkiaState,
    ctx: &mut SkiaEditCtx<'_>,
    node: NodeId,
    key: EditKeyInput<'_>,
    clipboard: &mut dyn EditTextExchange,
) -> EditKeyOutcome {
    let current = effective_value(st, ctx.store, node).unwrap_or_default();
    let caret = st.focus.caret_byte_index;
    let anchor = st.focus.selection_anchor;
    let selection = st.focus.selection_range();
    let selected_slice = selection
        .and_then(|(s, e)| current.get(s..e))
        .map(str::to_owned);
    let composing = st.focus.ime_preedit.is_some();
    let read_only = is_read_only_node(ctx.store, node);
    let is_secure = is_secure_node(ctx.store, node);
    let (font_size, font_weight) = resolved_typography(ctx.store, node);

    match classify_edit_key(key) {
        FocusedKeyAction::Insert(inserted) => {
            if read_only {
                return EditKeyOutcome::Ignored;
            }
            let (next_val, next_caret) = insert_text_at(&current, caret, selection, &inserted);
            apply_text_change(st, ctx, node, next_val, next_caret, composing.then_some(""));
            EditKeyOutcome::Consumed {
                visual_changed: true,
            }
        }
        FocusedKeyAction::Backspace => {
            if read_only {
                return EditKeyOutcome::Ignored;
            }
            if composing {
                st.focus.ime_preedit = None;
                st.focus.ime_preedit_cursor = None;
                st.bump_focus_gen();
                ctx.events.push_composition(
                    ctx.surface_id,
                    node,
                    ctx.timestamp,
                    TextInputEvent::CompositionEnd,
                    "",
                );
                return EditKeyOutcome::Consumed {
                    visual_changed: true,
                };
            }
            let Some((next_val, next_caret)) = delete_backward(&current, caret, selection) else {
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
            let Some((next_val, next_caret)) = delete_forward(&current, caret, selection) else {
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
            let next_caret = match selection {
                Some((s, _)) => s,
                None if is_secure => {
                    prev_grapheme_boundary(&current, clamp_grapheme_boundary(&current, caret))
                }
                None => move_caret_visual(
                    ctx.text_engine,
                    &current,
                    caret,
                    -1,
                    font_size,
                    font_weight,
                ),
            };
            let changed = next_caret != caret || selection.is_some();
            let clamped = clamp_grapheme_boundary(&current, next_caret);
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
            let next_caret = match selection {
                Some((_, e)) => e,
                None if is_secure => {
                    next_grapheme_boundary(&current, clamp_grapheme_boundary(&current, caret))
                }
                None => move_caret_visual(
                    ctx.text_engine,
                    &current,
                    caret,
                    1,
                    font_size,
                    font_weight,
                ),
            };
            let changed = next_caret != caret || selection.is_some();
            let clamped = clamp_grapheme_boundary(&current, next_caret);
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
            let end = current.len();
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
            let next_caret = if is_secure {
                prev_grapheme_boundary(&current, clamp_grapheme_boundary(&current, caret))
            } else {
                move_caret_visual(
                    ctx.text_engine,
                    &current,
                    caret,
                    -1,
                    font_size,
                    font_weight,
                )
            };
            if next_caret == caret {
                return EditKeyOutcome::Ignored;
            }
            st.focus.caret_byte_index = clamp_grapheme_boundary(&current, next_caret);
            st.focus.selection_anchor = clamp_grapheme_boundary(&current, anchor);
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
            let next_caret = if is_secure {
                next_grapheme_boundary(&current, clamp_grapheme_boundary(&current, caret))
            } else {
                move_caret_visual(
                    ctx.text_engine,
                    &current,
                    caret,
                    1,
                    font_size,
                    font_weight,
                )
            };
            if next_caret == caret {
                return EditKeyOutcome::Ignored;
            }
            st.focus.caret_byte_index = clamp_grapheme_boundary(&current, next_caret);
            st.focus.selection_anchor = clamp_grapheme_boundary(&current, anchor);
            st.bump_focus_gen();
            emit_selection(st, ctx, node);
            EditKeyOutcome::Consumed {
                visual_changed: true,
            }
        }
        FocusedKeyAction::SelectHome => {
            if caret == 0 {
                return EditKeyOutcome::Ignored;
            }
            st.focus.caret_byte_index = 0;
            st.focus.selection_anchor = clamp_grapheme_boundary(&current, anchor);
            st.bump_focus_gen();
            emit_selection(st, ctx, node);
            EditKeyOutcome::Consumed {
                visual_changed: true,
            }
        }
        FocusedKeyAction::SelectEnd => {
            let end = current.len();
            if caret == end {
                return EditKeyOutcome::Ignored;
            }
            st.focus.caret_byte_index = end;
            st.focus.selection_anchor = clamp_grapheme_boundary(&current, anchor);
            st.bump_focus_gen();
            emit_selection(st, ctx, node);
            EditKeyOutcome::Consumed {
                visual_changed: true,
            }
        }
        FocusedKeyAction::SelectAll => {
            let end = current.len();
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
            if let Some(selected) = selected_slice {
                clipboard.set_text(&selected);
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
            if !is_secure
                && let Some(selected) = selected_slice
            {
                clipboard.set_text(&selected);
            }
            let Some((next_val, next_caret)) = delete_backward(&current, caret, Some((s, e)))
            else {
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
            let sanitized = if is_multiline_node(ctx.store, node) {
                sanitize_pasted_multiline(&raw_clip)
            } else {
                sanitize_pasted_single_line(&raw_clip)
            };
            if sanitized.is_empty() {
                return EditKeyOutcome::Ignored;
            }
            let (next_val, next_caret) = insert_text_at(&current, caret, selection, &sanitized);
            apply_text_change(st, ctx, node, next_val, next_caret, composing.then_some(""));
            EditKeyOutcome::Consumed {
                visual_changed: true,
            }
        }
        FocusedKeyAction::Submit => {
            st.focus.ime_preedit = None;
            st.focus.ime_preedit_cursor = None;
            if composing {
                st.bump_focus_gen();
                ctx.events.push_composition(
                    ctx.surface_id,
                    node,
                    ctx.timestamp,
                    TextInputEvent::CompositionEnd,
                    "",
                );
            }
            ctx.events
                .push_submit(ctx.surface_id, node, ctx.timestamp, &current);
            EditKeyOutcome::EmitOrFallbackKeydown {
                key: "Enter",
                visual_changed: composing,
            }
        }
        FocusedKeyAction::Escape => {
            if composing {
                st.focus.ime_preedit = None;
                st.focus.ime_preedit_cursor = None;
                st.bump_focus_gen();
                ctx.events.push_composition(
                    ctx.surface_id,
                    node,
                    ctx.timestamp,
                    TextInputEvent::CompositionEnd,
                    "",
                );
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
