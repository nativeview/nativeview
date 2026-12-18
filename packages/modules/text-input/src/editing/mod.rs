//! Renderer-neutral focused text-input editing state machine ([`TextInputEditController`])
//! implementing [`nativeview_layout::EditHandler`] over [`nativeview_layout::TextMeasurer`].
//!
//! Shared by `nativeview-text-input-skia`, future `nativeview-text-input-tui`, and custom
//! retained backends without duplicating UAX #29 editing, selection, IME composition, clipboard,
//! or accessibility edit logic.

pub mod geometry;
mod handler;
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
