//! Commit sync, pointer click selection, and IME dispatch helpers for [`TextInputEditState`].

use std::ops::Range;

use nativeview_abi::NodeId;
use nativeview_engine::editing::{clamp_grapheme_boundary, paragraph_bounds_at, word_bounds_at};
use nativeview_layout::{EditCtx, EditImeEvent, EditOutcome};
use nativeview_store::NodeStore;

use crate::{TextInput, TextInputEvent, TextInputEventBufExt};

use super::geometry::{
    is_read_only_node, is_text_input_node, max_length_of, raw_text_input_value,
};
use super::ops::{
    apply_text_change, cancel_preedit_and_emit, clamp_to_max_length, effective_value,
    insert_text_at,
};
use super::{PendingSelection, TextInputEditState, cancel_outcome};

/// What a click selects: a caret, a word, or a paragraph. A single one may go on as a drag.
pub(crate) fn clicked(value: &str, at: usize, click_count: u32) -> (Range<usize>, bool) {
    let clamp = |offset| clamp_grapheme_boundary(value, offset);
    let (start, end) = match (click_count.max(1) - 1) % 3 {
        1 => word_bounds_at(value, at),
        2 => paragraph_bounds_at(value, at),
        _ => return (clamp(at)..clamp(at), true),
    };
    (clamp(start)..clamp(end), false)
}

/// Follows a commit in the field with the caret.
pub(crate) fn sync_field(st: &mut TextInputEditState, store: &NodeStore, focused: NodeId) {
    if is_text_input_node(store, focused) {
        let row = store.try_row::<TextInput>(focused);
        let cur_value_gen = row.map_or(0, |t| t.value_gen());
        let cur_sel_gen = row.map_or(0, |t| t.selection_gen());
        let req_sel_start = row.map_or(0, |t| t.selection_start() as usize);
        let req_sel_end = row.map_or(0, |t| t.selection_end() as usize);
        let value_gen_changed = cur_value_gen != st.last_value_gen;
        st.last_value_gen = cur_value_gen;
        let composing = st.focus.ime_preedit.is_some() && !value_gen_changed;
        let apply_sel = cur_sel_gen != 0 && cur_sel_gen != st.applied_selection_gen(focused);
        if !(apply_sel && composing) {
            st.record_selection_gen(focused, cur_sel_gen);
        }
        let cleared = if value_gen_changed || !raw_text_input_value(store, focused).is_empty() {
            st.focus.uncontrolled_value.take().is_some()
        } else {
            false
        };
        let (next_caret, next_anchor, pending) = {
            let current = st
                .focus
                .uncontrolled_value
                .as_deref()
                .unwrap_or_else(|| raw_text_input_value(store, focused));
            if apply_sel && composing {
                let pending = PendingSelection {
                    node: focused,
                    anchor: clamp_grapheme_boundary(current, req_sel_start),
                    caret: clamp_grapheme_boundary(current, req_sel_end),
                    selection_gen: cur_sel_gen,
                };
                (
                    clamp_grapheme_boundary(current, st.focus.caret_byte_index.raw()),
                    clamp_grapheme_boundary(current, st.focus.selection_anchor),
                    Some(pending),
                )
            } else if apply_sel {
                (
                    clamp_grapheme_boundary(current, req_sel_end),
                    clamp_grapheme_boundary(current, req_sel_start),
                    None,
                )
            } else if value_gen_changed {
                let end = current.len();
                (end, end, None)
            } else {
                (
                    clamp_grapheme_boundary(current, st.focus.caret_byte_index.raw()),
                    clamp_grapheme_boundary(current, st.focus.selection_anchor),
                    None,
                )
            }
        };
        st.pending_selection = pending;
        if value_gen_changed
            || (apply_sel && !composing)
            || cleared
            || st.focus.caret_byte_index.raw() != next_caret
            || st.focus.selection_anchor != next_anchor
        {
            st.focus.caret_byte_index = nativeview_engine::editing::CaretByteIndex(next_caret);
            st.focus.selection_anchor = next_anchor;
            st.goal_x = None;
            if value_gen_changed {
                st.focus.ime_preedit = None;
                st.focus.ime_preedit_cursor = None;
            }
            st.bump_focus_gen();
        }
    } else {
        st.last_value_gen = 0;
        st.forget_node(focused);
        st.focus.caret_byte_index = nativeview_engine::editing::CaretByteIndex::ZERO;
        st.focus.selection_anchor = 0;
        st.focus.ime_preedit = None;
        st.focus.ime_preedit_cursor = None;
        st.focus.uncontrolled_value = None;
        st.bump_focus_gen();
    }
}

/// An event of an input method for the field with the caret.
pub(crate) fn ime_in_field(
    st: &mut TextInputEditState,
    ctx: &mut EditCtx<'_>,
    node: NodeId,
    event: EditImeEvent<'_>,
) -> EditOutcome {
    let read_only = is_read_only_node(ctx.store, node);
    match event {
        EditImeEvent::Enabled => EditOutcome::default(),
        EditImeEvent::Preedit { text, cursor } => {
            if read_only {
                return EditOutcome::default();
            }
            let was_composing = st.focus.ime_preedit.is_some();
            if text.is_empty() {
                cancel_outcome(cancel_preedit_and_emit(
                    st,
                    ctx.events,
                    ctx.surface_id,
                    node,
                    ctx.timestamp,
                ))
            } else {
                st.focus.ime_preedit = Some(text.to_owned());
                st.focus.ime_preedit_cursor = cursor;
                st.finish_edit(ctx, node, None);
                let kind = if was_composing {
                    TextInputEvent::CompositionUpdate
                } else {
                    TextInputEvent::CompositionStart
                };
                ctx.events
                    .push_composition(ctx.surface_id, node, ctx.timestamp, kind, text);
                EditOutcome {
                    handled: true,
                    visual_changed: true,
                }
            }
        }
        EditImeEvent::Commit(committed) => {
            if read_only {
                return EditOutcome::default();
            }
            let had_preedit = st.focus.ime_preedit.is_some();
            let current = effective_value(st, ctx.store, node).unwrap_or_default();
            let caret = st.focus.caret_byte_index.raw();
            let selection = st.focus.selection_range();
            let committed =
                clamp_to_max_length(&current, selection, committed, max_length_of(ctx.store, node));
            if committed.is_empty() {
                return cancel_outcome(cancel_preedit_and_emit(
                    st,
                    ctx.events,
                    ctx.surface_id,
                    node,
                    ctx.timestamp,
                ));
            }
            let (next_val, next_caret) = insert_text_at(&current, caret, selection, committed);
            apply_text_change(
                st,
                ctx,
                node,
                next_val,
                next_caret,
                had_preedit.then_some(committed),
            );
            EditOutcome {
                handled: true,
                visual_changed: true,
            }
        }
        EditImeEvent::Disabled => cancel_outcome(cancel_preedit_and_emit(
            st,
            ctx.events,
            ctx.surface_id,
            node,
            ctx.timestamp,
        )),
    }
}
