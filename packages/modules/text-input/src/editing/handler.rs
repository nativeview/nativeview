//! [`EditHandler`] for [`TextInputEditController`]: focus and commit sync, IME composition,
//! keys, pointer selection, and accessibility edits.

use std::ops::Range;

use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId, TimestampUs};
use nativeview_engine::editing::{
    clamp_grapheme_boundary, paragraph_bounds_at, word_bounds_at, TextFocusState,
};
use nativeview_engine::{LayoutRect, TextExchange};
use nativeview_layout::{
    A11yEditOp, EditCtx, EditHandler, EditImeEvent, EditKeyInput, EditKeyOutcome, EditOutcome,
    TextMeasurer,
};
use nativeview_store::NodeStore;
use nativeview_abi::a11y_action::char_index_to_byte_offset;

use crate::{TextInput, TextRegion, TextInputEvent, TextInputEventBufExt, TextSelection};

use super::geometry::{
    is_multiline_node, is_read_only_node, is_text_input_node, max_length_of, raw_text_input_value,
    sanitize_scale, snap_caret_rect,
};
use super::ops::{
    apply_text_change, cancel_preedit_and_emit, clamp_to_max_length, cursor_index_at_point_inner,
    effective_value, effective_value_str, insert_text_at,
    sanitize_pasted_multiline, sanitize_pasted_single_line,
};

use super::{cancel_outcome, PendingSelection, TextInputEditController, TextInputEditState};

impl EditHandler for TextInputEditController {
    #[inline]
    fn handles_node(&self, store: &NodeStore, node: NodeId) -> bool {
        is_text_input_node(store, node)
    }

    fn on_focus_changed(&self, store: &NodeStore, prev: Option<NodeId>, next: Option<NodeId>) {
        if prev == next {
            return;
        }
        if next.is_some_and(|id| store.has::<TextRegion>(id)) {
            // A region puts the caret into one of its fields itself.
            return;
        }
        let mut st = self.lock_state();
        let row = next
            .filter(|&id| is_text_input_node(store, id))
            .and_then(|id| store.try_row::<TextInput>(id).map(|r| (id, r)));
        let (anchor, caret, val_gen) = match row {
            Some((id, r)) => {
                let val = r.value();
                let sg = r.selection_gen();
                let apply = sg != 0 && sg != st.applied_selection_gen(id);
                st.record_selection_gen(id, sg);
                if apply {
                    let a = clamp_grapheme_boundary(val, r.selection_start() as usize);
                    let f = clamp_grapheme_boundary(val, r.selection_end() as usize);
                    (a, f, r.value_gen())
                } else {
                    let end = val.len();
                    (end, end, r.value_gen())
                }
            }
            None => (0, 0, 0),
        };
        st.focus = TextFocusState {
            focused_node: next,
            caret_byte_index: nativeview_engine::editing::CaretByteIndex(caret),
            selection_anchor: anchor,
            ime_preedit: None,
            ime_preedit_cursor: None,
            uncontrolled_value: None,
        };
        st.last_value_gen = val_gen;
        st.pending_selection = None;
        st.dragging_node = None;
        st.goal_x = None;
        st.bump_focus_gen();
    }

    fn on_commit_sync(&self, store: &NodeStore, focused: NodeId) {
        let mut st = self.lock_state();
        if st.focus.focused_node == Some(focused) {
            sync_field(&mut st, store, focused);
        }
    }

    fn reset_edit_state(&self) {
        let mut st = self.lock_state();
        let next_gen = st.focus_gen.wrapping_add(1).max(1);
        *st = TextInputEditState {
            focus_gen: next_gen,
            ..TextInputEditState::default()
        };
    }

    fn node_value(&self, store: &NodeStore, node: NodeId) -> Option<String> {
        effective_value(&self.lock_state(), store, node)
    }

    fn selection_bytes(&self, node: NodeId) -> Option<(usize, usize)> {
        let st = self.lock_state();
        (st.focus.focused_node == Some(node))
            .then_some((st.focus.selection_anchor, st.focus.caret_byte_index.raw()))
    }

    fn selected_text(&self, store: &NodeStore, node: NodeId) -> Option<String> {
        let st = self.lock_state();
        if st.focus.focused_node != Some(node) {
            return None;
        }
        let (s, e) = st.focus.selection_range()?;
        let val = effective_value(&st, store, node)?;
        val.get(s..e).map(str::to_owned)
    }

    fn is_composing(&self) -> bool {
        self.lock_state().focus.ime_preedit.is_some()
    }

    fn cancel_composition(
        &self,
        node: NodeId,
        surface_id: SurfaceId,
        timestamp: TimestampUs,
        out: &mut EventBatchBuf,
    ) -> bool {
        let mut st = self.lock_state();
        st.focus.focused_node == Some(node)
            && cancel_preedit_and_emit(&mut st, out, surface_id, node, timestamp)
    }

    fn ime_cursor_rect(
        &self,
        store: &NodeStore,
        node: NodeId,
        visual_rect: LayoutRect,
        scale_factor: f32,
        text_measurer: &dyn TextMeasurer,
    ) -> Option<LayoutRect> {
        let caret = self.with_focus_state(|focus| {
            (focus.focused_node == Some(node))
                .then_some((focus.caret_byte_index.raw(), focus.ime_preedit.is_some()))
        });
        let (caret, composing) = caret?;
        self.with_field_text(store, text_measurer, node, visual_rect, |field| {
            let rect = field.ime_rect(caret);
            if composing { rect } else { snap_caret_rect(rect, field.rect(), sanitize_scale(scale_factor)) }
        })
    }

    fn handle_ime(
        &self,
        ctx: &mut EditCtx<'_>,
        node: NodeId,
        event: EditImeEvent<'_>,
    ) -> EditOutcome {
        if !is_text_input_node(ctx.store, node) {
            return EditOutcome::default();
        }
        ime_in_field(&mut self.lock_state(), ctx, node, event)
    }

    fn handle_key(
        &self,
        ctx: &mut EditCtx<'_>,
        node: NodeId,
        visual_rect: LayoutRect,
        key: EditKeyInput<'_>,
        clipboard: &mut dyn TextExchange,
    ) -> EditKeyOutcome {
        let mut st = self.lock_state();
        super::key::handle_key_inner(&mut st, ctx, node, visual_rect, key, clipboard)
    }

    fn handle_pointer_down(
        &self,
        ctx: &mut EditCtx<'_>,
        node: NodeId,
        x: f32,
        y: f32,
        visual_rect: LayoutRect,
        click_count: u32,
    ) -> bool {
        let mut st = self.lock_state();
        if st.focus.focused_node != Some(node) || !is_text_input_node(ctx.store, node) {
            st.dragging_node = None;
            return false;
        }
        st.goal_x = None;
        let hit_idx = cursor_index_at_point_inner(
            &st,
            ctx.store,
            ctx.text_measurer,
            node,
            visual_rect,
            x,
            y,
        )
        .unwrap_or(st.focus.caret_byte_index.raw());
        let prev_sel = (st.focus.selection_anchor, st.focus.caret_byte_index.raw());
        let (range, drags) = clicked(
            effective_value_str(&st, ctx.store, node).unwrap_or(""),
            hit_idx,
            click_count,
        );
        st.focus.selection_anchor = range.start;
        st.focus.caret_byte_index = nativeview_engine::editing::CaretByteIndex(range.end);
        st.dragging_node = drags.then_some(node);

        let changed = (st.focus.selection_anchor, st.focus.caret_byte_index.raw()) != prev_sel;
        if changed {
            st.bump_focus_gen();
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
        changed
    }

    fn handle_pointer_move(
        &self,
        ctx: &mut EditCtx<'_>,
        focused: Option<NodeId>,
        x: f32,
        y: f32,
        visual_rect: Option<LayoutRect>,
    ) -> Option<NodeId> {
        let mut st = self.lock_state();
        let node = st.dragging_node?;
        if focused != Some(node) || !is_text_input_node(ctx.store, node) {
            st.dragging_node = None;
            return None;
        }
        let visual_rect = visual_rect?;
        let next_caret = cursor_index_at_point_inner(
            &st,
            ctx.store,
            ctx.text_measurer,
            node,
            visual_rect,
            x,
            y,
        )?;
        let clamped = {
            let val = effective_value_str(&st, ctx.store, node)?;
            clamp_grapheme_boundary(val, next_caret)
        };
        if clamped == st.focus.caret_byte_index.raw() {
            return None;
        }
        st.focus.caret_byte_index = nativeview_engine::editing::CaretByteIndex(clamped);
        st.bump_focus_gen();
        ctx.events.push_selection_change(
            ctx.surface_id,
            node,
            ctx.timestamp,
            TextSelection::new(
                st.focus.selection_anchor as u32,
                st.focus.caret_byte_index.raw() as u32,
            ),
        );
        Some(node)
    }

    fn clear_pointer_drag(&self) {
        self.lock_state().dragging_node = None;
    }

    fn is_dragging_selection(&self) -> bool {
        self.lock_state().dragging_node.is_some()
    }

    fn handle_a11y_edit(
        &self,
        ctx: &mut EditCtx<'_>,
        node: NodeId,
        op: A11yEditOp<'_>,
    ) -> Option<EditOutcome> {
        if !is_text_input_node(ctx.store, node) {
            return None;
        }
        let mut st = self.lock_state();
        match op {
            A11yEditOp::SetValue(raw_val) => {
                if is_read_only_node(ctx.store, node) {
                    return Some(EditOutcome::default());
                }
                let sanitized = if is_multiline_node(ctx.store, node) {
                    sanitize_pasted_multiline(raw_val)
                } else {
                    sanitize_pasted_single_line(raw_val)
                };
                let value =
                    clamp_to_max_length("", None, &sanitized, max_length_of(ctx.store, node))
                        .to_owned();
                let end = value.len();
                apply_text_change(&mut st, ctx, node, value, end, None);
                Some(EditOutcome {
                    handled: true,
                    visual_changed: true,
                })
            }
            A11yEditOp::ReplaceSelectedText(raw_val) => {
                if is_read_only_node(ctx.store, node) {
                    return Some(EditOutcome::default());
                }
                let current = effective_value(&st, ctx.store, node).unwrap_or_default();
                let caret = st.focus.caret_byte_index.raw().min(current.len());
                let selection = st.focus.selection_range();
                let sanitized = if is_multiline_node(ctx.store, node) {
                    sanitize_pasted_multiline(raw_val)
                } else {
                    sanitize_pasted_single_line(raw_val)
                };
                let inserted =
                    clamp_to_max_length(&current, selection, &sanitized, max_length_of(ctx.store, node));
                let (next_val, next_caret) = insert_text_at(&current, caret, selection, inserted);
                apply_text_change(&mut st, ctx, node, next_val, next_caret, None);
                Some(EditOutcome {
                    handled: true,
                    visual_changed: true,
                })
            }
            A11yEditOp::SetSelectionChars {
                anchor_char,
                focus_char,
            } => {
                let current = effective_value(&st, ctx.store, node).unwrap_or_default();
                let anchor = clamp_grapheme_boundary(
                    &current,
                    char_index_to_byte_offset(&current, anchor_char),
                );
                let caret = clamp_grapheme_boundary(
                    &current,
                    char_index_to_byte_offset(&current, focus_char),
                );
                if (anchor, caret) == (st.focus.selection_anchor, st.focus.caret_byte_index.raw()) {
                    return Some(EditOutcome {
                        handled: true,
                        visual_changed: false,
                    });
                }
                st.focus.caret_byte_index = nativeview_engine::editing::CaretByteIndex(caret);
                st.focus.selection_anchor = anchor;
                st.bump_focus_gen();
                ctx.events.push_selection_change(
                    ctx.surface_id,
                    node,
                    ctx.timestamp,
                    TextSelection::new(
                        st.focus.selection_anchor as u32,
                        st.focus.caret_byte_index.raw() as u32,
                    ),
                );
                Some(EditOutcome {
                    handled: true,
                    visual_changed: true,
                })
            }
        }
    }

    fn sync_geometry_events(
        &self,
        store: &NodeStore,
        focused: Option<NodeId>,
        rect_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
        scale_factor: f32,
        text_measurer: &dyn TextMeasurer,
        surface_id: SurfaceId,
        timestamp: TimestampUs,
        out: &mut EventBatchBuf,
    ) {
        self.sync_geometry_events_inner(
            store,
            focused,
            rect_of,
            scale_factor,
            text_measurer,
            surface_id,
            timestamp,
            out,
        );
    }
}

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
                st.bump_focus_gen();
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
