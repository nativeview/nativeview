//! [`SkiaEditHandler`] implementation for [`crate::TextInputSkiaSystem`].

mod key;
mod ops;

use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId, TimestampUs};
use nativeview_text_input::{TextInput, TextInputEvent, TextInputEventBufExt, TextSelection};
use nativeview_backend_skia::{
    A11yEditOp, CosmicTextEngine, EditImeEvent, EditKeyInput, EditKeyOutcome, EditTextExchange,
    EditOutcome, SkiaEditCtx, SkiaEditHandler,
};
use nativeview_engine::editing::{
    clamp_grapheme_boundary, paragraph_bounds_at, word_bounds_at, TextFocusState,
};
use nativeview_engine::LayoutRect;
use nativeview_store::NodeStore;
use nativeview_tables::a11y_action::char_index_to_byte_offset;

use crate::geometry::{
    is_multiline_node, is_read_only_node, is_text_input_node, max_length_of, raw_text_input_value,
};
use crate::{PendingSelection, TextInputSkiaState, TextInputSkiaSystem};

pub use ops::{
    clamp_to_max_length, classify_edit_key, delete_backward, delete_forward, insert_text_at, is_printable_text,
    sanitize_pasted_multiline, sanitize_pasted_single_line, FocusedKeyAction,
};
pub(crate) use ops::{
    apply_text_change, cancel_preedit_and_emit, cursor_index_at_x_inner, effective_value,
};

#[inline]
fn cancel_outcome(cancelled: bool) -> EditOutcome {
    EditOutcome {
        handled: cancelled,
        visual_changed: cancelled,
    }
}

impl SkiaEditHandler for TextInputSkiaSystem {
    #[inline]
    fn handles_node(&self, store: &NodeStore, node: NodeId) -> bool {
        is_text_input_node(store, node)
    }

    fn on_focus_changed(&self, store: &NodeStore, prev: Option<NodeId>, next: Option<NodeId>) {
        if prev == next {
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
            caret_byte_index: caret,
            selection_anchor: anchor,
            ime_preedit: None,
            ime_preedit_cursor: None,
            uncontrolled_value: None,
        };
        st.last_value_gen = val_gen;
        st.pending_selection = None;
        st.dragging_node = None;
        st.bump_focus_gen();
    }

    fn on_commit_sync(&self, store: &NodeStore, focused: NodeId) {
        let mut st = self.lock_state();
        if st.focus.focused_node != Some(focused) {
            return;
        }
        if is_text_input_node(store, focused) {
            let row = store.try_row::<TextInput>(focused);
            let cur_value_gen = row.map_or(0, |t| t.value_gen());
            let cur_sel_gen = row.map_or(0, |t| t.selection_gen());
            let req_sel_start = row.map_or(0, |t| t.selection_start() as usize);
            let req_sel_end = row.map_or(0, |t| t.selection_end() as usize);
            let value_gen_changed = cur_value_gen != st.last_value_gen;
            st.last_value_gen = cur_value_gen;
            // A value_gen change drops the preedit below, so only an otherwise-surviving
            // composition defers the selection request.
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
                        clamp_grapheme_boundary(current, st.focus.caret_byte_index),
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
                        clamp_grapheme_boundary(current, st.focus.caret_byte_index),
                        clamp_grapheme_boundary(current, st.focus.selection_anchor),
                        None,
                    )
                }
            };
            // Only the current, not-yet-applied request survives; a withdrawn (`0`) or
            // already-applied gen makes an earlier deferred request obsolete.
            st.pending_selection = pending;
            if value_gen_changed
                || (apply_sel && !composing)
                || cleared
                || st.focus.caret_byte_index != next_caret
                || st.focus.selection_anchor != next_anchor
            {
                st.focus.caret_byte_index = next_caret;
                st.focus.selection_anchor = next_anchor;
                if value_gen_changed {
                    st.focus.ime_preedit = None;
                    st.focus.ime_preedit_cursor = None;
                }
                st.bump_focus_gen();
            }
        } else {
            st.last_value_gen = 0;
            st.forget_node(focused);
            st.focus.caret_byte_index = 0;
            st.focus.selection_anchor = 0;
            st.focus.ime_preedit = None;
            st.focus.ime_preedit_cursor = None;
            st.focus.uncontrolled_value = None;
            st.bump_focus_gen();
        }
    }

    fn reset_edit_state(&self) {
        let mut st = self.lock_state();
        let next_gen = st.focus_gen.wrapping_add(1).max(1);
        *st = TextInputSkiaState {
            focus_gen: next_gen,
            ..TextInputSkiaState::default()
        };
    }

    fn node_value(&self, store: &NodeStore, node: NodeId) -> Option<String> {
        effective_value(&self.lock_state(), store, node)
    }

    fn selection_bytes(&self, node: NodeId) -> Option<(usize, usize)> {
        let st = self.lock_state();
        (st.focus.focused_node == Some(node))
            .then_some((st.focus.selection_anchor, st.focus.caret_byte_index))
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
        text_engine: &CosmicTextEngine,
    ) -> Option<LayoutRect> {
        Self::ime_cursor_rect(self, store, text_engine, node, visual_rect, scale_factor)
    }

    fn handle_ime(
        &self,
        ctx: &mut SkiaEditCtx<'_>,
        node: NodeId,
        event: EditImeEvent<'_>,
    ) -> EditOutcome {
        if !is_text_input_node(ctx.store, node) {
            return EditOutcome::default();
        }
        let read_only = is_read_only_node(ctx.store, node);
        let mut st = self.lock_state();
        match event {
            EditImeEvent::Enabled => EditOutcome::default(),
            EditImeEvent::Preedit { text, cursor } => {
                if read_only {
                    return EditOutcome::default();
                }
                let was_composing = st.focus.ime_preedit.is_some();
                if text.is_empty() {
                    cancel_outcome(cancel_preedit_and_emit(
                        &mut st,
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
                let current = effective_value(&st, ctx.store, node).unwrap_or_default();
                let caret = st.focus.caret_byte_index;
                let selection = st.focus.selection_range();
                let committed = clamp_to_max_length(&current, selection, committed, max_length_of(ctx.store, node));
                if committed.is_empty() {
                    return cancel_outcome(cancel_preedit_and_emit(
                        &mut st,
                        ctx.events,
                        ctx.surface_id,
                        node,
                        ctx.timestamp,
                    ));
                }
                let (next_val, next_caret) = insert_text_at(&current, caret, selection, committed);
                apply_text_change(
                    &mut st,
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
                &mut st,
                ctx.events,
                ctx.surface_id,
                node,
                ctx.timestamp,
            )),
        }
    }

    fn handle_key(
        &self,
        ctx: &mut SkiaEditCtx<'_>,
        node: NodeId,
        key: EditKeyInput<'_>,
        clipboard: &mut dyn EditTextExchange,
    ) -> EditKeyOutcome {
        let mut st = self.lock_state();
        key::handle_key_inner(&mut st, ctx, node, key, clipboard)
    }

    fn handle_pointer_down(
        &self,
        ctx: &mut SkiaEditCtx<'_>,
        node: NodeId,
        x: f32,
        _y: f32,
        visual_rect: LayoutRect,
        click_count: u32,
    ) -> bool {
        let mut st = self.lock_state();
        if st.focus.focused_node != Some(node) || !is_text_input_node(ctx.store, node) {
            st.dragging_node = None;
            return false;
        }
        let phase = ((click_count.max(1) - 1) % 3) + 1;
        let hit_idx = cursor_index_at_x_inner(&st, ctx.store, ctx.text_engine, node, visual_rect, x)
            .unwrap_or(st.focus.caret_byte_index);
        let prev_sel = (st.focus.selection_anchor, st.focus.caret_byte_index);
        let val = effective_value(&st, ctx.store, node).unwrap_or_default();

        match phase {
            2 => {
                let (w_start, w_end) = word_bounds_at(&val, hit_idx);
                st.focus.caret_byte_index = clamp_grapheme_boundary(&val, w_end);
                st.focus.selection_anchor = clamp_grapheme_boundary(&val, w_start);
                st.dragging_node = None;
            }
            3 => {
                let (p_start, p_end) = paragraph_bounds_at(&val, hit_idx);
                st.focus.caret_byte_index = clamp_grapheme_boundary(&val, p_end);
                st.focus.selection_anchor = clamp_grapheme_boundary(&val, p_start);
                st.dragging_node = None;
            }
            _ => {
                let clamped = clamp_grapheme_boundary(&val, hit_idx);
                st.focus.caret_byte_index = clamped;
                st.focus.selection_anchor = clamped;
                st.dragging_node = Some(node);
            }
        }

        let changed = (st.focus.selection_anchor, st.focus.caret_byte_index) != prev_sel;
        if changed {
            st.bump_focus_gen();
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
        changed
    }

    fn handle_pointer_move(
        &self,
        ctx: &mut SkiaEditCtx<'_>,
        focused: Option<NodeId>,
        x: f32,
        visual_rect: Option<LayoutRect>,
    ) -> Option<NodeId> {
        let mut st = self.lock_state();
        let node = st.dragging_node?;
        if focused != Some(node) || !is_text_input_node(ctx.store, node) {
            st.dragging_node = None;
            return None;
        }
        let visual_rect = visual_rect?;
        let next_caret = cursor_index_at_x_inner(&st, ctx.store, ctx.text_engine, node, visual_rect, x)?;
        let val = effective_value(&st, ctx.store, node)?;
        let clamped = clamp_grapheme_boundary(&val, next_caret);
        if clamped == st.focus.caret_byte_index {
            return None;
        }
        st.focus.caret_byte_index = clamped;
        st.bump_focus_gen();
        ctx.events.push_selection_change(
            ctx.surface_id,
            node,
            ctx.timestamp,
            TextSelection::new(
                st.focus.selection_anchor as u32,
                st.focus.caret_byte_index as u32,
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
        ctx: &mut SkiaEditCtx<'_>,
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
                let value = clamp_to_max_length("", None, &sanitized, max_length_of(ctx.store, node)).to_owned();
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
                let caret = st.focus.caret_byte_index.min(current.len());
                let selection = st.focus.selection_range();
                let sanitized = if is_multiline_node(ctx.store, node) {
                    sanitize_pasted_multiline(raw_val)
                } else {
                    sanitize_pasted_single_line(raw_val)
                };
                let inserted = clamp_to_max_length(&current, selection, &sanitized, max_length_of(ctx.store, node));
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
                if (anchor, caret) == (st.focus.selection_anchor, st.focus.caret_byte_index) {
                    return Some(EditOutcome {
                        handled: true,
                        visual_changed: false,
                    });
                }
                st.focus.caret_byte_index = caret;
                st.focus.selection_anchor = anchor;
                st.bump_focus_gen();
                ctx.events.push_selection_change(
                    ctx.surface_id,
                    node,
                    ctx.timestamp,
                    TextSelection::new(
                        st.focus.selection_anchor as u32,
                        st.focus.caret_byte_index as u32,
                    ),
                );
                Some(EditOutcome {
                    handled: true,
                    visual_changed: true,
                })
            }
        }
    }
}
