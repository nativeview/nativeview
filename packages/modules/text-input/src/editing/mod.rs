//! Renderer-neutral focused text-input editing state machine ([`TextInputEditController`])
//! implementing [`nativeview_layout::EditHandler`] over [`nativeview_layout::TextMeasurer`].
//!
//! Shared by `nativeview-text-input-skia`, future `nativeview-text-input-tui`, and custom
//! retained backends without duplicating UAX #29 editing, selection, IME composition, clipboard,
//! or accessibility edit logic.

pub mod geometry;
mod key;
pub mod ops;

use std::sync::{Arc, Mutex, MutexGuard};

use nativeview_abi::hash::HashMap;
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
use nativeview_tables::a11y_action::char_index_to_byte_offset;

use crate::{TextInput, TextInputEvent, TextInputEventBufExt, TextSelection};

use geometry::{
    compute_ime_cursor_rect, compute_text_input_inner_rect_for_measurer, is_multiline_node,
    is_read_only_node, is_secure_node, is_text_input_node, max_length_of, raw_text_input_value,
    resolved_typography,
};
use ops::{
    apply_text_change, cancel_preedit_and_emit, clamp_to_max_length, cursor_index_at_point_inner,
    cursor_index_at_x_inner, effective_value, effective_value_str, insert_text_at,
    sanitize_pasted_multiline, sanitize_pasted_single_line,
};

pub use ops::{classify_edit_key, delete_backward, delete_forward, is_printable_text, FocusedKeyAction};

/// Controlled `selection_gen` request that arrived while an IME preedit was active.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PendingSelection {
    pub(crate) node: NodeId,
    pub(crate) anchor: usize,
    pub(crate) caret: usize,
    pub(crate) selection_gen: u32,
}

#[derive(Debug, Default)]
pub(crate) struct TextInputEditState {
    pub(crate) focus: TextFocusState,
    pub(crate) focus_gen: u64,
    pub(crate) last_value_gen: u32,
    pub(crate) last_selection_gens: HashMap<NodeId, u32>,
    pub(crate) pending_selection: Option<PendingSelection>,
    pub(crate) dragging_node: Option<NodeId>,
}

impl TextInputEditState {
    #[inline]
    pub(crate) fn bump_focus_gen(&mut self) {
        self.focus_gen = self.focus_gen.wrapping_add(1).max(1);
    }

    #[inline]
    pub(crate) fn applied_selection_gen(&self, node: NodeId) -> u32 {
        self.last_selection_gens.get(&node).copied().unwrap_or(0)
    }

    #[inline]
    pub(crate) fn record_selection_gen(&mut self, node: NodeId, selection_gen: u32) {
        if selection_gen == 0 {
            self.last_selection_gens.remove(&node);
        } else {
            self.last_selection_gens.insert(node, selection_gen);
        }
    }

    #[inline]
    pub(crate) fn consume_pending_selection(&mut self) {
        if let Some(p) = self.pending_selection.take() {
            self.record_selection_gen(p.node, p.selection_gen);
        }
    }

    pub(crate) fn cancel_preedit(&mut self) -> bool {
        let had = self.focus.ime_preedit.take().is_some();
        self.focus.ime_preedit_cursor = None;
        if let Some(p) = self.pending_selection.take() {
            if self.focus.focused_node == Some(p.node) {
                self.focus.selection_anchor = p.anchor;
                self.focus.caret_byte_index = p.caret;
            }
            self.record_selection_gen(p.node, p.selection_gen);
        }
        self.bump_focus_gen();
        had
    }

    #[inline]
    pub(crate) fn forget_node(&mut self, node: NodeId) {
        self.last_selection_gens.remove(&node);
        if self.pending_selection.is_some_and(|p| p.node == node) {
            self.pending_selection = None;
        }
    }
}

#[inline]
fn cancel_outcome(cancelled: bool) -> EditOutcome {
    EditOutcome {
        handled: cancelled,
        visual_changed: cancelled,
    }
}

/// Shared, thread-safe focused editing controller for [`TextInput`] (`nv.text_input`) controls.
///
/// Cloning shares the same internal editing state (`Arc<Mutex<...>>`).
#[derive(Debug, Clone, Default)]
pub struct TextInputEditController {
    state: Arc<Mutex<TextInputEditState>>,
}

impl TextInputEditController {
    /// Creates a new [`TextInputEditController`] with empty initial focus and IME state.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn lock_state(&self) -> MutexGuard<'_, TextInputEditState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Snapshot of the current [`TextFocusState`] (caret, selection anchor, IME preedit,
    /// uncontrolled value).
    pub fn focus_state(&self) -> TextFocusState {
        self.lock_state().focus.clone()
    }

    /// Borrows the current [`TextFocusState`] under the controller lock without cloning strings.
    pub fn with_focus_state<R>(&self, f: impl FnOnce(&TextFocusState) -> R) -> R {
        let st = self.lock_state();
        f(&st.focus)
    }

    /// Returns a non-zero paint cache invalidation key when `node` is focused, else `0`.
    pub fn focus_paint_key(&self, node: NodeId) -> u64 {
        let st = self.lock_state();
        if st.focus.focused_node == Some(node) {
            st.focus_gen.max(1)
        } else {
            0
        }
    }

    /// Effective text value of `node` (including uncommitted uncontrolled edits while focused).
    pub fn value(&self, store: &NodeStore, node: NodeId) -> Option<String> {
        effective_value(&self.lock_state(), store, node)
    }

    /// Caret byte index corresponding to viewport logical `logical_x` inside `node`.
    pub fn cursor_index_at_x(
        &self,
        store: &NodeStore,
        measurer: &dyn TextMeasurer,
        node: NodeId,
        visual_rect: LayoutRect,
        logical_x: f32,
    ) -> Option<usize> {
        cursor_index_at_x_inner(&self.lock_state(), store, measurer, node, visual_rect, logical_x)
    }

    /// Logical viewport rectangle of the live caret or active IME preedit span.
    pub fn ime_cursor_rect_for(
        &self,
        store: &NodeStore,
        measurer: &dyn TextMeasurer,
        node: NodeId,
        visual_rect: LayoutRect,
        scale_factor: f32,
    ) -> Option<LayoutRect> {
        let st = self.lock_state();
        if st.focus.focused_node != Some(node) {
            return None;
        }
        let committed = effective_value_str(&st, store, node)?;
        let (font_size, font_weight) = resolved_typography(store, node);
        let text_rect = compute_text_input_inner_rect_for_measurer(
            measurer,
            store,
            node,
            visual_rect,
            font_size,
        );
        Some(compute_ime_cursor_rect(
            measurer,
            committed,
            st.focus.caret_byte_index,
            st.focus.ime_preedit.as_deref(),
            font_size,
            font_weight,
            is_secure_node(store, node),
            text_rect,
            scale_factor,
        ))
    }

    /// Programmatically updates caret and selection anchor (clamped to UAX #29 grapheme bounds).
    pub fn set_caret_and_selection(&self, store: &NodeStore, caret: usize, anchor: usize) {
        let mut st = self.lock_state();
        let next = st.focus.focused_node.and_then(|id| {
            let val = effective_value_str(&st, store, id)?;
            Some((
                clamp_grapheme_boundary(val, caret),
                clamp_grapheme_boundary(val, anchor),
            ))
        });
        if let Some((c, a)) = next {
            st.focus.caret_byte_index = c;
            st.focus.selection_anchor = a;
            st.bump_focus_gen();
        }
    }

    /// Programmatically updates the active IME preedit string and cursor range.
    pub fn set_ime_preedit(&self, preedit: Option<String>, cursor: Option<(usize, usize)>) {
        let mut st = self.lock_state();
        match preedit.filter(|s| !s.is_empty()) {
            Some(text) => {
                st.focus.ime_preedit = Some(text);
                st.focus.ime_preedit_cursor = cursor;
                st.bump_focus_gen();
            }
            None => {
                st.cancel_preedit();
            }
        }
    }

    /// Programmatically sets or clears the focused node's uncontrolled value and caret.
    pub fn set_uncontrolled_value(
        &self,
        store: &NodeStore,
        value: Option<String>,
        caret_byte_index: usize,
    ) {
        let mut st = self.lock_state();
        let clamped = match value.as_deref() {
            Some(v) => clamp_grapheme_boundary(v, caret_byte_index),
            None => st.focus.focused_node.map_or(0, |id| {
                clamp_grapheme_boundary(raw_text_input_value(store, id), caret_byte_index)
            }),
        };
        st.focus.uncontrolled_value = value;
        st.focus.caret_byte_index = clamped;
        st.focus.selection_anchor = clamped;
        st.bump_focus_gen();
    }

    /// Resets the stored `selection_gen` baseline of rows whose request went back to `0`.
    pub fn prepare_batch(&self, store: &NodeStore, dirty: &[NodeId]) {
        let mut st = self.lock_state();
        if st.last_selection_gens.is_empty() {
            return;
        }
        for &id in dirty {
            if store
                .try_row::<TextInput>(id)
                .is_some_and(|r| r.selection_gen() == 0)
            {
                st.last_selection_gens.remove(&id);
            }
        }
    }

    /// Forgets per-node selection tracking when `node` detaches or is removed.
    pub fn forget_node(&self, node: NodeId) {
        self.lock_state().forget_node(node);
    }
}

impl EditHandler for TextInputEditController {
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
        text_measurer: &dyn TextMeasurer,
    ) -> Option<LayoutRect> {
        self.ime_cursor_rect_for(store, text_measurer, node, visual_rect, scale_factor)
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
                let committed =
                    clamp_to_max_length(&current, selection, committed, max_length_of(ctx.store, node));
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
        ctx: &mut EditCtx<'_>,
        node: NodeId,
        key: EditKeyInput<'_>,
        clipboard: &mut dyn TextExchange,
    ) -> EditKeyOutcome {
        let mut st = self.lock_state();
        key::handle_key_inner(&mut st, ctx, node, key, clipboard)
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
        let phase = ((click_count.max(1) - 1) % 3) + 1;
        let hit_idx = cursor_index_at_point_inner(
            &st,
            ctx.store,
            ctx.text_measurer,
            node,
            visual_rect,
            x,
            y,
        )
        .unwrap_or(st.focus.caret_byte_index);
        let prev_sel = (st.focus.selection_anchor, st.focus.caret_byte_index);
        let (next_anchor, next_caret, next_dragging) = {
            let val = effective_value_str(&st, ctx.store, node).unwrap_or("");
            match phase {
                2 => {
                    let (w_start, w_end) = word_bounds_at(val, hit_idx);
                    (
                        clamp_grapheme_boundary(val, w_start),
                        clamp_grapheme_boundary(val, w_end),
                        None,
                    )
                }
                3 => {
                    let (p_start, p_end) = paragraph_bounds_at(val, hit_idx);
                    (
                        clamp_grapheme_boundary(val, p_start),
                        clamp_grapheme_boundary(val, p_end),
                        None,
                    )
                }
                _ => {
                    let clamped = clamp_grapheme_boundary(val, hit_idx);
                    (clamped, clamped, Some(node))
                }
            }
        };
        st.focus.selection_anchor = next_anchor;
        st.focus.caret_byte_index = next_caret;
        st.dragging_node = next_dragging;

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
                let caret = st.focus.caret_byte_index.min(current.len());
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
