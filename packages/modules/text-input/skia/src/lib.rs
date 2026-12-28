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

use std::sync::Arc;

use nativeview_backend_skia::{
    CompositorTableSystem, DirectPaintCtx, EditHandler, PluginCanvas,
    SkiaTableRegistry, SkiaTableSystem,
};
use nativeview_engine::editing::TextFocusState;
use nativeview_layout::LeafMeasureHook;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Layout, TextContent, Typography};
use nativeview_text_input::editing::{RichTextMeasure, TextInputEditController, TextRegionEditor};
use nativeview_text_input::{TextInput, TextRegion};

use crate::geometry::{is_multiline_node, is_secure_node, is_text_input_node};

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

impl CompositorTableSystem for TextInputSkiaSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        TextInput::slot()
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

impl SkiaTableSystem for TextInputSkiaSystem {
    fn measure_hook(&self) -> Option<Arc<dyn LeafMeasureHook>> {
        Some(Arc::new(RichTextMeasure))
    }

    fn paint(&self, _store: &NodeStore, _node: NodeId, _target: &PluginCanvas<'_>) -> bool {
        false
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
            || self.controller.field_focus(node),
            ctx,
        );
    }

    fn register_companions(&self, registry: &mut SkiaTableRegistry) {
        registry.register(TextRegionSkiaSystem {
            editor: TextRegionEditor::new(self.controller.clone()),
        });
    }
}

/// Edits the fields of a [`TextRegion`] as one text. [`TextInputSkiaSystem`] brings it along.
#[derive(Debug)]
pub struct TextRegionSkiaSystem {
    editor: TextRegionEditor,
}

impl CompositorTableSystem for TextRegionSkiaSystem {
    fn slot(&self) -> TableSlot {
        TextRegion::slot()
    }

    fn edit_handler(&self) -> Option<&dyn EditHandler> {
        Some(&self.editor)
    }
}

impl SkiaTableSystem for TextRegionSkiaSystem {
    fn paint(&self, _store: &NodeStore, _node: NodeId, _target: &PluginCanvas<'_>) -> bool {
        false
    }
}
