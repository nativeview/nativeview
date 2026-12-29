//! [`EditHandler`] for [`TextInputEditController`]: focus and commit sync, IME composition,
//! keys, pointer selection, and accessibility edits.

use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId, TimestampUs};
use nativeview_engine::editing::{clamp_grapheme_boundary, TextFocusState};
use nativeview_engine::{LayoutRect, TextExchange};
use nativeview_layout::{
    A11yEditOp, EditCtx, EditHandler, EditImeEvent, EditKeyInput, EditKeyOutcome, EditOutcome,
    TextMeasurer,
};
use nativeview_store::NodeStore;
use nativeview_abi::a11y_action::char_index_to_byte_offset;

use crate::{TextInput, TextRegion, TextInputEventBufExt, TextSelection};

use super::geometry::{
    is_multiline_node, is_read_only_node, is_text_input_node, max_length_of, sanitize_scale,
    snap_caret_rect,
};
use super::ops::{
    apply_text_change, cancel_preedit_and_emit, clamp_to_max_length, cursor_index_at_point_inner,
    effective_value, effective_value_str, insert_text_at,
    sanitize_pasted_multiline, sanitize_pasted_single_line,
};

pub(crate) use super::sync::{clicked, ime_in_field, sync_field};
use super::{TextInputEditController, TextInputEditState};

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
