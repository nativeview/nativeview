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
    Enabled,
    Preedit {
        text: &'a str,
        cursor: Option<(usize, usize)>,
    },
    Commit(&'a str),
    Disabled,
}

/// Platform-neutral keyboard input routed to the active [`SkiaEditHandler`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditKeyInput<'a> {
    pub key: &'a str,
    pub code: &'a str,
    pub text: Option<&'a str>,
    pub flags: EventFlags,
}

/// Plain-text clipboard seam passed into [`SkiaEditHandler::handle_key`].
pub trait EditTextExchange {
    fn get_text(&mut self) -> Option<String>;
    fn set_text(&mut self, text: &str) -> bool;
}

/// Accessibility editing command routed to the active [`SkiaEditHandler`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum A11yEditOp<'a> {
    SetValue(&'a str),
    ReplaceSelectedText(&'a str),
    SetSelectionChars { anchor_char: usize, focus_char: usize },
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
    Consumed { visual_changed: bool },
    /// Control pushed a primary action event (e.g. submit) into `ctx.events`; if the app does not
    /// consume those events, the host falls back to forwarding a regular `KeyDown` for `key`.
    EmitOrFallbackKeydown { key: &'static str, visual_changed: bool },
    /// Control did not handle the key itself; host should forward a regular `KeyDown` with
    /// `in_text_input = true`.
    ForwardKeydown,
    /// Ignored (no-op).
    Ignored,
}

/// Borrowed context passed into [`SkiaEditHandler`] mutating callbacks.
pub struct SkiaEditCtx<'a> {
    pub store: &'a NodeStore,
    pub text_engine: &'a CosmicTextEngine,
    pub surface_id: SurfaceId,
    pub timestamp: TimestampUs,
    pub scale_factor: f32,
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
    /// word/paragraph selection, and drag-selection initiation). Returns `true` if caret or
    /// selection changed.
    fn handle_pointer_down(
        &self,
        store: &NodeStore,
        text_engine: &CosmicTextEngine,
        node: NodeId,
        x: f32,
        y: f32,
        visual_rect: LayoutRect,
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

    /// Resets multi-click tracking (on key / IME / focus change).
    fn reset_multi_click(&self);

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
