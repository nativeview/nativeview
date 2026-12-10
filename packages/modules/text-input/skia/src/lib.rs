//! Skia [`SkiaTableSystem`] + [`SkiaEditHandler`] leaf adapter for `nv.text_input`
//! ([`TextInputSkiaSystem`]).
//!
//! ![nativeview-text-input Editing, IME, and Password Masking](https://nativeview.org/assets/docs/module-text-input.svg)
//!
//! Registering [`TextInputSkiaSystem::new`] onto a [`SkiaBackend`](nativeview_backend_skia::SkiaBackend)
//! wires both direct-paint rendering (focus ring, selection highlights, placeholder, password
//! bullet masking, multiline text, IME preedit underline, device-pixel-snapped caret) and
//! interactive UAX #29 editing, BiDi caret navigation, clipboard copy/cut/paste, pointer
//! multi-click/drag selection, IME composition, and AccessKit editing.
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_text_input_skia::edit::{delete_backward, insert_text_at};
//! use nativeview_text_input_skia::TextInputSkiaSystem;
//!
//! let system = TextInputSkiaSystem::new();
//! assert!(system.focus_state().focused_node.is_none());
//!
//! let (text, caret) = insert_text_at("hello", 5, None, " world");
//! assert_eq!((text.as_str(), caret), ("hello world", 11));
//!
//! let (trimmed, caret) = delete_backward(&text, caret, None).expect("non-empty");
//! assert_eq!((trimmed.as_str(), caret), ("hello worl", 10));
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Default | Description |
//! | :--- | :---: | :--- |
//! | `skia-metal` | No | Forwards Metal GPU support to `nativeview-backend-skia` (Apple targets) |
//! | `skia-vulkan` | No | Forwards Vulkan GPU support to `nativeview-backend-skia` |
//! | `skia-d3d` | No | Forwards Direct3D 12 GPU support to `nativeview-backend-skia` (Windows targets) |
//!
//! ## Key Modules & Types
//!
//! - [`TextInputSkiaSystem`] — `SkiaTableSystem` + `SkiaEditHandler` plugin with shared focus/IME state.
//! - [`edit`] — Pure UAX #29 grapheme editing, paste sanitization, and W3C key classification.
//! - [`geometry`] — Inner-rect inset math, BiDi hit-testing, horizontal scrolling, selection rects, and caret snapping.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod edit;
pub mod geometry;
mod paint;
mod spans_paint;

use std::sync::{Arc, Mutex, MutexGuard};

use nativeview_abi::hash::HashMap;
use nativeview_backend_skia::{
    CosmicTextEngine, DirectPaintCtx, PluginCanvas, SkiaEditHandler, SkiaPaintPhase,
    SkiaTableSystem,
};
use nativeview_engine::editing::{clamp_grapheme_boundary, TextFocusState};
use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Layout, TextContent, Typography};
use nativeview_text_input::TextInput;

use crate::edit::effective_value;
use crate::geometry::{
    compute_ime_cursor_rect, compute_text_input_inner_rect, compute_text_input_scroll_x,
    cursor_byte_index_at_local_x, is_multiline_node, is_secure_node, is_text_input_node,
    raw_text_input_value, resolved_typography, selection_rects_for_range,
};

/// Controlled `selection_gen` request that arrived while an IME preedit was active. Applying it
/// under the preedit would corrupt the composition, so it is held until the composition ends:
/// a commit (text inserted) consumes it, a cancel replays it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PendingSelection {
    pub(crate) node: NodeId,
    /// Grapheme-clamped anchor byte (the value cannot change while the preedit stays active).
    pub(crate) anchor: usize,
    /// Grapheme-clamped caret byte.
    pub(crate) caret: usize,
    pub(crate) selection_gen: u32,
}

#[derive(Debug, Default)]
pub(crate) struct TextInputSkiaState {
    pub(crate) focus: TextFocusState,
    pub(crate) focus_gen: u64,
    pub(crate) last_value_gen: u32,
    /// Last applied non-zero `selection_gen` per node, kept across blur/refocus so an already
    /// applied request is never replayed over later user caret movement.
    pub(crate) last_selection_gens: HashMap<NodeId, u32>,
    pub(crate) pending_selection: Option<PendingSelection>,
    pub(crate) dragging_node: Option<NodeId>,
}

impl TextInputSkiaState {
    #[inline]
    pub(crate) fn bump_focus_gen(&mut self) {
        self.focus_gen = self.focus_gen.wrapping_add(1).max(1);
    }

    #[inline]
    pub(crate) fn applied_selection_gen(&self, node: NodeId) -> u32 {
        self.last_selection_gens.get(&node).copied().unwrap_or(0)
    }

    /// Records `selection_gen` as applied on `node`; `0` (no request) resets the baseline so a
    /// later `0 -> n` transition applies again.
    #[inline]
    pub(crate) fn record_selection_gen(&mut self, node: NodeId, selection_gen: u32) {
        if selection_gen == 0 {
            self.last_selection_gens.remove(&node);
        } else {
            self.last_selection_gens.insert(node, selection_gen);
        }
    }

    /// Composition committed text: the deferred request targeted the pre-commit text, so mark it
    /// applied without moving the caret the user just typed at.
    #[inline]
    pub(crate) fn consume_pending_selection(&mut self) {
        if let Some(p) = self.pending_selection.take() {
            self.record_selection_gen(p.node, p.selection_gen);
        }
    }

    /// Ends the active preedit without inserting text and replays any deferred controlled
    /// selection. Returns `true` when a preedit was active.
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

/// Direct-paint [`SkiaTableSystem`] + [`SkiaEditHandler`] plugin for [`TextInput`]
/// (`nv.text_input`).
///
/// Cloning shares the same internal editing state (`Arc<Mutex<...>>`), so callers and tests can
/// retain a handle to inspect caret/selection/IME state while registering the system onto a
/// `SkiaBackend`.
#[derive(Debug, Clone, Default)]
pub struct TextInputSkiaSystem {
    state: Arc<Mutex<TextInputSkiaState>>,
}

impl TextInputSkiaSystem {
    /// Creates a new [`TextInputSkiaSystem`] with empty initial focus and IME state.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn lock_state(&self) -> MutexGuard<'_, TextInputSkiaState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Snapshot of the current [`TextFocusState`] (caret, selection anchor, IME preedit,
    /// uncontrolled value).
    pub fn focus_state(&self) -> TextFocusState {
        self.lock_state().focus.clone()
    }

    /// Returns `true` if `node` is a live, non-hidden [`TextInput`] node.
    #[inline]
    pub fn is_text_input(&self, store: &NodeStore, node: NodeId) -> bool {
        is_text_input_node(store, node)
    }

    /// Returns `true` if `node` is a live password / masked text input.
    #[inline]
    pub fn is_secure(&self, store: &NodeStore, node: NodeId) -> bool {
        store.is_live(node) && is_secure_node(store, node)
    }

    /// Returns `true` if `node` is a live multiline text input.
    #[inline]
    pub fn is_multiline(&self, store: &NodeStore, node: NodeId) -> bool {
        store.is_live(node) && is_multiline_node(store, node)
    }

    /// Effective text value of `node` (including uncommitted uncontrolled edits while focused).
    pub fn value(&self, store: &NodeStore, node: NodeId) -> Option<String> {
        effective_value(&self.lock_state(), store, node)
    }

    /// Caret byte index corresponding to viewport logical `logical_x` inside `node`.
    pub fn cursor_index_at_x(
        &self,
        store: &NodeStore,
        text_engine: &CosmicTextEngine,
        node: NodeId,
        visual_rect: LayoutRect,
        logical_x: f32,
    ) -> Option<usize> {
        let st = self.lock_state();
        let committed = effective_value(&st, store, node)?;
        let (font_size, font_weight) = resolved_typography(store, node);
        let text_rect = compute_text_input_inner_rect(store, node, visual_rect, font_size);
        let is_secure = is_secure_node(store, node);
        let scroll_x = if st.focus.focused_node == Some(node) {
            compute_text_input_scroll_x(
                text_engine,
                &committed,
                st.focus.caret_byte_index,
                font_size,
                font_weight,
                is_secure,
                text_rect.width,
            )
        } else {
            0.0
        };
        let local_x = logical_x - text_rect.x + scroll_x;
        Some(cursor_byte_index_at_local_x(
            text_engine,
            &committed,
            font_size,
            font_weight,
            is_secure,
            local_x,
        ))
    }

    /// BiDi-aware selection highlight rectangles for UTF-8 byte range `start..end` inside `node`.
    pub fn selection_rects_for_range(
        &self,
        store: &NodeStore,
        text_engine: &CosmicTextEngine,
        node: NodeId,
        visual_rect: LayoutRect,
        start: usize,
        end: usize,
    ) -> Vec<LayoutRect> {
        let st = self.lock_state();
        let Some(committed) = effective_value(&st, store, node) else {
            return Vec::new();
        };
        let (font_size, font_weight) = resolved_typography(store, node);
        let text_rect = compute_text_input_inner_rect(store, node, visual_rect, font_size);
        let is_secure = is_secure_node(store, node);
        let scroll_x = compute_text_input_scroll_x(
            text_engine,
            &committed,
            st.focus.caret_byte_index,
            font_size,
            font_weight,
            is_secure,
            text_rect.width,
        );
        selection_rects_for_range(
            text_engine,
            &committed,
            start,
            end,
            font_size,
            font_weight,
            is_secure,
            text_rect,
            scroll_x,
        )
    }

    /// Logical viewport rectangle of the live caret or active IME preedit span.
    pub fn ime_cursor_rect(
        &self,
        store: &NodeStore,
        text_engine: &CosmicTextEngine,
        node: NodeId,
        visual_rect: LayoutRect,
        scale_factor: f32,
    ) -> Option<LayoutRect> {
        let st = self.lock_state();
        if st.focus.focused_node != Some(node) {
            return None;
        }
        let committed = effective_value(&st, store, node)?;
        let (font_size, font_weight) = resolved_typography(store, node);
        let text_rect = compute_text_input_inner_rect(store, node, visual_rect, font_size);
        Some(compute_ime_cursor_rect(
            text_engine,
            &committed,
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
        if let Some(id) = st.focus.focused_node
            && let Some(val) = effective_value(&st, store, id)
        {
            st.focus.caret_byte_index = clamp_grapheme_boundary(&val, caret);
            st.focus.selection_anchor = clamp_grapheme_boundary(&val, anchor);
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
}

impl SkiaTableSystem for TextInputSkiaSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        TextInput::slot()
    }

    fn paint(&self, _store: &NodeStore, _node: NodeId, _target: &PluginCanvas<'_>) -> bool {
        // Painted directly via `draw_direct`.
        false
    }

    #[inline]
    fn paint_phase(&self) -> SkiaPaintPhase {
        SkiaPaintPhase::Foreground
    }

    #[inline]
    fn paints_directly(&self) -> bool {
        true
    }

    fn draw_direct(&self, store: &NodeStore, node: NodeId, ctx: &mut DirectPaintCtx<'_>) {
        let focus_key = {
            let st = self.lock_state();
            if st.focus.focused_node == Some(node) {
                st.focus_gen.max(1)
            } else {
                0
            }
        };
        paint::draw_text_input_cached(store, node, focus_key, || self.lock_state().focus.clone(), ctx);
    }

    #[inline]
    fn suppresses_text_content(&self) -> bool {
        true
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Layout::slot().bit() | Typography::slot().bit() | TextContent::slot().bit())
    }

    #[inline]
    fn edit_handler(&self) -> Option<&dyn SkiaEditHandler> {
        Some(self)
    }

    /// Resets the stored `selection_gen` baseline of rows whose request went back to `0`, so a
    /// `n -> 0 -> n` sequence on an unfocused node applies again on its next focus.
    fn prepare_batch(&self, store: &NodeStore, dirty: &[NodeId], _detached: &[NodeId]) {
        let mut st = self.lock_state();
        if st.last_selection_gens.is_empty() {
            return;
        }
        for &id in dirty {
            if store.try_row::<TextInput>(id).is_some_and(|r| r.selection_gen() == 0) {
                st.last_selection_gens.remove(&id);
            }
        }
    }

    #[inline]
    fn may_handle_remove_node(&self) -> bool {
        true
    }

    fn remove_node(&self, node: NodeId) {
        self.lock_state().forget_node(node);
    }

    fn reset(&self) {
        <Self as SkiaEditHandler>::reset_edit_state(self);
    }
}
