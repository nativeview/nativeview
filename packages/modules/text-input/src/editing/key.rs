//! Focused keyboard editing handler for [`super::TextInputEditController`].

use nativeview_abi::NodeId;
use nativeview_engine::editing::{
    clamp_grapheme_boundary, next_grapheme_boundary, next_word_end, prev_grapheme_boundary,
    prev_word_start,
};
use nativeview_engine::{LayoutRect, TextExchange};
use nativeview_layout::{EditCtx, EditKeyInput, EditKeyOutcome};

use crate::{TextInputEventBufExt, TextSelection};

use super::field::FieldText;
use super::geometry::{
    is_multiline_node, is_read_only_node, is_secure_node, max_length_of, resolved_typography,
    single_line_text_style,
};
use super::ops::{
    apply_text_change, cancel_preedit_and_emit, clamp_to_max_length, classify_edit_key,
    delete_backward, delete_forward, effective_value_str, insert_text_at,
    sanitize_pasted_multiline, sanitize_pasted_single_line, CaretStep, DeleteStep,
    FocusedKeyAction,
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
            st.focus.caret_byte_index.raw() as u32,
        ),
    );
}

fn field_text<'a>(
    st: &'a TextInputEditState,
    ctx: &EditCtx<'a>,
    node: NodeId,
    visual_rect: LayoutRect,
) -> FieldText<'a> {
    let value = effective_value_str(st, ctx.store, node).unwrap_or("");
    FieldText::new(ctx.store, ctx.text_measurer, node, visual_rect, value, Some(&st.focus))
}

/// Where the caret stands after a step in its field, and the x to keep to. `None` when the field has
/// no line above or below.
pub(crate) fn caret_after(
    st: &TextInputEditState,
    ctx: &EditCtx<'_>,
    node: NodeId,
    visual_rect: LayoutRect,
    step: CaretStep,
    extend: bool,
    goal_x: Option<f32>,
) -> (Option<usize>, Option<f32>) {
    let caret = st.focus.caret_byte_index.raw();
    let selection = st.focus.selection_range();
    let is_secure = is_secure_node(ctx.store, node);
    let (font_size, font_weight) = resolved_typography(ctx.store, node);
    let current = effective_value_str(st, ctx.store, node).unwrap_or("");
    let field = field_text(st, ctx, node, visual_rect);
    let mut next_goal = None;
    let next = match (step, selection) {
        // Without Shift, an arrow first leaves the selection at its edge.
        (CaretStep::Left, Some((start, _))) if !extend => start,
        (CaretStep::Right, Some((_, end))) if !extend => end,
        (CaretStep::Left, _) if is_secure => prev_grapheme_boundary(current, caret),
        (CaretStep::Right, _) if is_secure => next_grapheme_boundary(current, caret),
        (CaretStep::Left | CaretStep::Right, _) => {
            let style = single_line_text_style(font_size, font_weight);
            let delta = if step == CaretStep::Left { -1 } else { 1 };
            ctx.text_measurer.move_caret_visual(current, &style, caret, delta)
        }
        (CaretStep::WordLeft | CaretStep::WordRight, _) => {
            let back = (step == CaretStep::WordLeft) != field.reads_from_right(caret);
            match (back, is_secure) {
                (true, true) => 0,
                (true, false) => prev_word_start(current, caret),
                (false, true) => current.len(),
                (false, false) => next_word_end(current, caret),
            }
        }
        (CaretStep::LineStart, _) => field.line_bounds(caret).0,
        (CaretStep::LineEnd, _) => field.line_bounds(caret).1,
        (CaretStep::Up | CaretStep::Down, _) => {
            let down = step == CaretStep::Down;
            let from = match selection {
                Some((start, end)) if !extend => if down { end } else { start },
                _ => caret,
            };
            let x = goal_x.unwrap_or_else(|| field.caret(from).x);
            next_goal = Some(x);
                                return (field.next_line(from, down, x), next_goal)
        }
        (CaretStep::TextStart, _) => 0,
        (CaretStep::TextEnd, _) => current.len(),
    };
    (Some(clamp_grapheme_boundary(current, next)), next_goal)
}

pub(crate) fn handle_key_inner(
    st: &mut TextInputEditState,
    ctx: &mut EditCtx<'_>,
    node: NodeId,
    visual_rect: LayoutRect,
    key: EditKeyInput<'_>,
    clipboard: &mut dyn TextExchange,
) -> EditKeyOutcome {
    // Moving up and down keeps to the place where it began; any other key ends that.
    let goal_x = st.goal_x.take();
    let caret = st.focus.caret_byte_index.raw();
    let anchor = st.focus.selection_anchor;
    let selection = st.focus.selection_range();
    let composing = st.focus.ime_preedit.is_some();
    let read_only = is_read_only_node(ctx.store, node);
    let is_secure = is_secure_node(ctx.store, node);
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
        FocusedKeyAction::Delete(step) => {
            if read_only {
                return EditKeyOutcome::Ignored;
            }
            if step.backward()
                && cancel_preedit_and_emit(st, ctx.events, ctx.surface_id, node, ctx.timestamp)
            {
                return EditKeyOutcome::Consumed {
                    visual_changed: true,
                };
            }
            let change = {
                let current = effective_value_str(st, ctx.store, node).unwrap_or("");
                // Words of a password are not shown, so none are deleted one by one either.
                let range = selection.or_else(|| match step {
                    DeleteStep::Backward | DeleteStep::Forward => None,
                    DeleteStep::WordBackward if is_secure => Some((0, caret)),
                    DeleteStep::WordBackward => Some((prev_word_start(current, caret), caret)),
                    DeleteStep::WordForward if is_secure => Some((caret, current.len())),
                    DeleteStep::WordForward => Some((caret, next_word_end(current, caret))),
                    DeleteStep::LineBackward => {
                        let start = field_text(st, ctx, node, visual_rect).line_bounds(caret).0;
                        // At the start of a line, the break before it goes.
                        (start < caret).then_some((start, caret))
                    }
                });
                if step.backward() {
                    delete_backward(current, caret, range)
                } else {
                    delete_forward(current, caret, range)
                }
            };
            let Some((next_val, next_caret)) = change else {
                return EditKeyOutcome::Ignored;
            };
            apply_text_change(st, ctx, node, next_val, next_caret, None);
            EditKeyOutcome::Consumed {
                visual_changed: true,
            }
        }
        FocusedKeyAction::Move { step, extend } => {
            if composing {
                return EditKeyOutcome::Ignored;
            }
            let (next, next_goal) = caret_after(st, ctx, node, visual_rect, step, extend, goal_x);
            let (next_caret, next_anchor) = {
                let current = effective_value_str(st, ctx.store, node).unwrap_or("");
                // Past the first or last line, the caret goes to the end of the text.
                let next = next.unwrap_or(if step == CaretStep::Up { 0 } else { current.len() });
                let anchor = clamp_grapheme_boundary(current, anchor);
                (next, if extend { anchor } else { next })
            };
            if (next_anchor, next_caret) == (anchor, caret) {
                return EditKeyOutcome::Ignored;
            }
            st.focus.caret_byte_index = nativeview_engine::editing::CaretByteIndex(next_caret);
            st.focus.selection_anchor = next_anchor;
            st.goal_x = next_goal;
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
            st.focus.caret_byte_index = nativeview_engine::editing::CaretByteIndex(end);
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
            let max_len = max_length_of(ctx.store, node);
            let mut change = None;
            clipboard.with_text(&mut |opt| {
                let Some(raw_clip) = opt else {
                    return;
                };
                let sanitized = if multiline {
                    sanitize_pasted_multiline(raw_clip)
                } else {
                    sanitize_pasted_single_line(raw_clip)
                };
                let current = effective_value_str(st, ctx.store, node).unwrap_or("");
                let clamped = clamp_to_max_length(current, selection, &sanitized, max_len);
                if !clamped.is_empty() {
                    change = Some(insert_text_at(current, caret, selection, clamped));
                }
            });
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
