//! Skia [`SkiaTableSystem`] + [`EditHandler`] leaf adapter for `nv.text_input`
//! ([`TextInputSkiaSystem`]).
//!
//! ![nativeview-text-input Editing, IME, and Password Masking](https://nativeview.org/assets/docs/module-text-input.svg)
//!
//! Registering [`TextInputSkiaSystem::new`] onto a [`SkiaBackend`](nativeview_backend_skia::SkiaBackend)
//! wires both direct-paint rendering (focus ring, selection highlights, placeholder, password
//! bullet masking, multiline text, IME preedit underline, device-pixel-snapped caret) and
//! interactive UAX #29 editing via [`nativeview_text_input::editing::TextInputEditController`].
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

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod edit;
pub mod geometry;
mod paint;
mod spans_paint;

use nativeview_backend_skia::{
    CosmicTextEngine, DirectPaintCtx, EditHandler, PluginCanvas, SkiaPaintPhase, SkiaTableSystem,
};
use nativeview_engine::editing::TextFocusState;
use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Layout, TextContent, Typography};
use nativeview_text_input::editing::TextInputEditController;
use nativeview_text_input::TextInput;

use crate::geometry::{
    compute_text_input_inner_rect, compute_text_input_scroll_x, is_multiline_node, is_secure_node,
    is_text_input_node, resolved_typography, selection_rects_for_range,
};

/// Direct-paint [`SkiaTableSystem`] + [`EditHandler`] plugin for [`TextInput`] (`nv.text_input`).
///
/// Cloning shares the same internal editing controller (`Arc<Mutex<...>>`), so callers and tests
/// can retain a handle to inspect caret/selection/IME state while registering the system onto a
/// `SkiaBackend`.
#[derive(Debug, Clone, Default)]
pub struct TextInputSkiaSystem {
    controller: TextInputEditController,
}

impl TextInputSkiaSystem {
    /// Creates a new [`TextInputSkiaSystem`] with empty initial focus and IME state.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the shared renderer-neutral [`TextInputEditController`].
    #[inline]
    pub fn controller(&self) -> &TextInputEditController {
        &self.controller
    }

    /// Snapshot of the current [`TextFocusState`] (caret, selection anchor, IME preedit,
    /// uncontrolled value).
    pub fn focus_state(&self) -> TextFocusState {
        self.controller.focus_state()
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
        self.controller.value(store, node)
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
        self.controller
            .cursor_index_at_x(store, text_engine, node, visual_rect, logical_x)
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
        let focus = self.controller.focus_state();
        let Some(committed) = self.controller.value(store, node) else {
            return Vec::new();
        };
        let (font_size, font_weight) = resolved_typography(store, node);
        let text_rect = compute_text_input_inner_rect(store, node, visual_rect, font_size);
        let is_secure = is_secure_node(store, node);
        let scroll_x = compute_text_input_scroll_x(
            text_engine,
            &committed,
            focus.caret_byte_index,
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
        self.controller
            .ime_cursor_rect_for(store, text_engine, node, visual_rect, scale_factor)
    }

    /// Programmatically updates caret and selection anchor (clamped to UAX #29 grapheme bounds).
    pub fn set_caret_and_selection(&self, store: &NodeStore, caret: usize, anchor: usize) {
        self.controller.set_caret_and_selection(store, caret, anchor);
    }

    /// Programmatically updates the active IME preedit string and cursor range.
    pub fn set_ime_preedit(&self, preedit: Option<String>, cursor: Option<(usize, usize)>) {
        self.controller.set_ime_preedit(preedit, cursor);
    }

    /// Programmatically sets or clears the focused node's uncontrolled value and caret.
    pub fn set_uncontrolled_value(
        &self,
        store: &NodeStore,
        value: Option<String>,
        caret_byte_index: usize,
    ) {
        self.controller
            .set_uncontrolled_value(store, value, caret_byte_index);
    }
}

impl SkiaTableSystem for TextInputSkiaSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        TextInput::slot()
    }

    fn paint(&self, _store: &NodeStore, _node: NodeId, _target: &PluginCanvas<'_>) -> bool {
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
        let focus_key = self.controller.focus_paint_key(node);
        paint::draw_text_input_cached(
            store,
            node,
            focus_key,
            || self.controller.focus_state(),
            ctx,
        );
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
    fn edit_handler(&self) -> Option<&dyn EditHandler> {
        Some(&self.controller)
    }

    fn prepare_batch(&self, store: &NodeStore, dirty: &[NodeId], _detached: &[NodeId]) {
        self.controller.prepare_batch(store, dirty);
    }

    #[inline]
    fn may_handle_remove_node(&self) -> bool {
        true
    }

    fn remove_node(&self, node: NodeId) {
        self.controller.forget_node(node);
    }

    fn reset(&self) {
        self.controller.reset_edit_state();
    }
}
