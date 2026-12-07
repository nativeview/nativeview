//! Generic focused-control editing extension point ([`SkiaEditHandler`]) implemented by opt-in
//! capability leaves (such as `nativeview-text-input-skia`) and consumed by `SkiaBackend` and desktop
//! hosts without coupling either backend to any capability table.

use nativeview_abi::{EventBatchBuf, EventFlags, NodeId, SurfaceId, TimestampUs};
use nativeview_engine::LayoutRect;
use nativeview_store::NodeStore;

use crate::text::CosmicTextEngine;

/// Platform-neutral IME update routed to the active [`SkiaEditHandler`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditImeEvent<'a> {
    /// Platform IME composition became active.
    Enabled,
    /// In-progress IME preedit composition string and optional byte-offset cursor range.
    Preedit {
        /// Current uncommitted composition text.
        text: &'a str,
        /// Optional `(start_byte, end_byte)` selection range within `text`.
        cursor: Option<(usize, usize)>,
    },
    /// Finalized text committed by the IME.
    Commit(&'a str),
    /// Platform IME composition ended or was disabled.
    Disabled,
}

/// Platform-neutral keyboard input routed to the active [`SkiaEditHandler`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditKeyInput<'a> {
    /// Logical key name (W3C `KeyboardEvent.key`).
    pub key: &'a str,
    /// Physical key code name (W3C `KeyboardEvent.code`).
    pub code: &'a str,
    /// Optional printable character payload produced by the key press.
    pub text: Option<&'a str>,
    /// Modifier and repeat flags for the key press.
    pub flags: EventFlags,
}

/// Plain-text clipboard seam passed into [`SkiaEditHandler::handle_key`].
pub trait EditTextExchange {
    /// Reads plain UTF-8 text from the clipboard, if available.
    fn get_text(&mut self) -> Option<String>;
    /// Writes plain UTF-8 `text` to the clipboard, returning `true` on success.
    fn set_text(&mut self, text: &str) -> bool;
}

/// Accessibility editing command routed to the active [`SkiaEditHandler`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum A11yEditOp<'a> {
    /// Replaces the entire control value with the given string.
    SetValue(&'a str),
    /// Replaces the currently selected range with the given string.
    ReplaceSelectedText(&'a str),
    /// Updates the text selection by Unicode scalar-value indices.
    SetSelectionChars {
        /// Anchor character index (selection start).
        anchor_char: usize,
        /// Focus/caret character index (selection end).
        focus_char: usize,
    },
}

/// Result of an IME or accessibility edit operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EditOutcome {
    /// Whether the handler consumed the input (changed state or emitted events).
    pub handled: bool,
    /// Whether the target node's paint / accessibility representation changed.
    pub visual_changed: bool,
}

/// Result of a keyboard edit operation on a focused editable control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditKeyOutcome {
    /// Control consumed the key (state updated and/or events pushed into `ctx.events`).
    Consumed {
        /// Whether the control's visual or accessibility representation changed.
        visual_changed: bool,
    },
    /// Control pushed a primary action event (e.g. submit) into `ctx.events`; if the app does not
    /// consume those events, the host falls back to forwarding a regular `KeyDown` for `key`.
    EmitOrFallbackKeydown {
        /// Logical key name to emit on fallback `KeyDown`.
        key: &'static str,
        /// Whether the control's visual representation changed.
        visual_changed: bool,
    },
    /// Control did not handle the key itself; host should forward a regular `KeyDown` with
    /// `in_text_input = true`.
    ForwardKeydown,
    /// Ignored (no-op).
    Ignored,
}

/// Borrowed context passed into [`SkiaEditHandler`] mutating callbacks.
pub struct SkiaEditCtx<'a> {
    /// Read-only reference to the active [`NodeStore`].
    pub store: &'a NodeStore,
    /// Text shaping engine used for caret hit-testing and line layout.
    pub text_engine: &'a CosmicTextEngine,
    /// Owning surface identifier for emitted events.
    pub surface_id: SurfaceId,
    /// Monotonic event timestamp in microseconds.
    pub timestamp: TimestampUs,
    /// Sanitized HiDPI scale factor of the surface.
    pub scale_factor: f32,
    /// Output event batch receiving emitted input/change/submit events.
    pub events: &'a mut EventBatchBuf,
}

/// Generic focused-node editing handler optionally exposed by a [`crate::SkiaTableSystem`].
pub trait SkiaEditHandler: Send + Sync + 'static {
    /// Returns `true` when `node` is an editable control owned by this handler.
    fn handles_node(&self, store: &NodeStore, node: NodeId) -> bool;

    /// Synchronizes internal focus state when focus moves from `prev` to `next`.
    fn on_focus_changed(&self, store: &NodeStore, prev: Option<NodeId>, next: Option<NodeId>);

    /// Reconciles internal state after a store commit while `focused` remains focused.
    fn on_commit_sync(&self, store: &NodeStore, focused: NodeId);

    /// Resets all editing state (called when the owning backend resets).
    fn reset_edit_state(&self);

    /// Current effective text value of `node` (including uncommitted uncontrolled edits).
    fn node_value(&self, store: &NodeStore, node: NodeId) -> Option<String>;

    /// Active `(anchor_byte, caret_byte)` selection on `node`, if focused.
    fn selection_bytes(&self, node: NodeId) -> Option<(usize, usize)>;

    /// Currently selected text slice on `node`, if any.
    fn selected_text(&self, store: &NodeStore, node: NodeId) -> Option<String>;

    /// Returns `true` when an IME preedit composition is active.
    fn is_composing(&self) -> bool;

    /// Cancels any active IME composition on `node`, pushing a composition-end event into `out`.
    /// Returns `true` if a composition was active and cancelled.
    fn cancel_composition(
        &self,
        node: NodeId,
        surface_id: SurfaceId,
        timestamp: TimestampUs,
        out: &mut EventBatchBuf,
    ) -> bool;

    /// Logical viewport rectangle of the live caret or active IME preedit span on `node`.
    fn ime_cursor_rect(
        &self,
        store: &NodeStore,
        node: NodeId,
        visual_rect: LayoutRect,
        scale_factor: f32,
        text_engine: &CosmicTextEngine,
    ) -> Option<LayoutRect>;

    /// Handles a platform IME update for the focused `node`.
    fn handle_ime(
        &self,
        ctx: &mut SkiaEditCtx<'_>,
        node: NodeId,
        event: EditImeEvent<'_>,
    ) -> EditOutcome;

    /// Handles a keyboard input event for the focused `node`.
    fn handle_key(
        &self,
        ctx: &mut SkiaEditCtx<'_>,
        node: NodeId,
        key: EditKeyInput<'_>,
        clipboard: &mut dyn EditTextExchange,
    ) -> EditKeyOutcome;

    /// Handles a primary pointer press on focused `node` (caret placement, multi-click
    /// word/paragraph selection from core `click_count`, and drag-selection initiation). Returns
    /// `true` if caret or selection changed.
    #[allow(clippy::too_many_arguments)]
    fn handle_pointer_down(
        &self,
        store: &NodeStore,
        text_engine: &CosmicTextEngine,
        node: NodeId,
        x: f32,
        y: f32,
        visual_rect: LayoutRect,
        click_count: u32,
    ) -> bool;

    /// Handles pointer movement while drag-selecting inside a focused editable control.
    /// Returns `Some(node)` if selection changed on `node`.
    fn handle_pointer_move(
        &self,
        store: &NodeStore,
        text_engine: &CosmicTextEngine,
        focused: Option<NodeId>,
        x: f32,
        visual_rect_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
    ) -> Option<NodeId>;

    /// Ends any active drag selection (pointer up / leave / focus change).
    fn clear_pointer_drag(&self);

    /// Returns `true` while a pointer drag-selection gesture is active.
    fn is_dragging_selection(&self) -> bool;

    /// Handles an accessibility edit command (`SetValue`, `ReplaceSelectedText`,
    /// `SetSelectionChars`) on `node`. Returns `Some(EditOutcome)` if this handler owns `node`.
    fn handle_a11y_edit(
        &self,
        ctx: &mut SkiaEditCtx<'_>,
        node: NodeId,
        op: A11yEditOp<'_>,
    ) -> Option<EditOutcome>;
}
