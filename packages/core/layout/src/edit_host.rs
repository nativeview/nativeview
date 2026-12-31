//! Renderer-neutral focused-control editing extension point ([`EditHandler`]) implemented by
//! opt-in capability modules (such as `nativeview-text-input` behind `feature = "editing"`) and
//! consumed by retained backends (`SkiaBackend`, `TuiBackend`) without coupling backends to any
//! capability table.

use nativeview_abi::{EventBatchBuf, EventFlags, NodeId, SurfaceId, TimestampUs};
use nativeview_engine::{LayoutRect, TextExchange};
use nativeview_store::NodeStore;

use crate::TextMeasurer;

/// Platform-neutral IME update routed to the active [`EditHandler`].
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

/// Platform-neutral keyboard input routed to the active [`EditHandler`].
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

/// Accessibility editing command routed to the active [`EditHandler`].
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

/// Borrowed context passed into [`EditHandler`] mutating callbacks.
pub struct EditCtx<'a> {
    /// Read-only reference to the active [`NodeStore`].
    pub store: &'a NodeStore,
    /// Text measurer used for caret movement, hit-testing, and line layout.
    pub text_measurer: &'a dyn TextMeasurer,
    /// Owning surface identifier for emitted events.
    pub surface_id: SurfaceId,
    /// Monotonic event timestamp in microseconds.
    pub timestamp: TimestampUs,
    /// Sanitized HiDPI scale factor of the surface.
    pub scale_factor: f32,
    /// Output event batch receiving emitted input/change/submit events.
    pub events: &'a mut EventBatchBuf,
    /// Where a node is on the screen now, for a control that edits several nodes.
    pub rect_of: &'a dyn Fn(NodeId) -> Option<LayoutRect>,
}

/// Renderer-neutral focused-node editing handler optionally exposed by editable-control plugins.
pub trait EditHandler: Send + Sync + 'static {
    /// Returns `true` when `node` is an editable control owned by this handler.
    fn handles_node(&self, store: &NodeStore, node: NodeId) -> bool;

    /// Returns `true` when the host should clear focus from `node` after a single-line submit if
    /// the submit handler left focus on `node` (e.g. `TextInput::blur_on_submit`).
    fn should_blur_after_submit(&self, _store: &NodeStore, _node: NodeId) -> bool {
        false
    }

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
        text_measurer: &dyn TextMeasurer,
    ) -> Option<LayoutRect>;

    /// Handles a platform IME update for the focused `node`.
    fn handle_ime(
        &self,
        ctx: &mut EditCtx<'_>,
        node: NodeId,
        event: EditImeEvent<'_>,
    ) -> EditOutcome;

    /// Handles a keyboard input event for the focused `node`, which stands at `visual_rect`: moving
    /// by lines depends on where its text wraps.
    fn handle_key(
        &self,
        ctx: &mut EditCtx<'_>,
        node: NodeId,
        visual_rect: LayoutRect,
        key: EditKeyInput<'_>,
        clipboard: &mut dyn TextExchange,
    ) -> EditKeyOutcome;

    /// Handles a primary pointer press on focused `node` (caret placement, multi-click
    /// word/paragraph selection from core `click_count`, and drag-selection initiation). Returns
    /// `true` if caret or selection changed.
    #[allow(clippy::too_many_arguments)]
    fn handle_pointer_down(
        &self,
        ctx: &mut EditCtx<'_>,
        node: NodeId,
        x: f32,
        y: f32,
        visual_rect: LayoutRect,
        click_count: u32,
    ) -> bool;

    /// Handles pointer movement while drag-selecting inside a focused editable control.
    /// Returns `Some(node)` if selection changed on `node`.
    #[allow(clippy::too_many_arguments)]
    fn handle_pointer_move(
        &self,
        ctx: &mut EditCtx<'_>,
        focused: Option<NodeId>,
        x: f32,
        y: f32,
        visual_rect: Option<LayoutRect>,
    ) -> Option<NodeId>;

    /// Ends any active drag selection (pointer up / leave / focus change).
    fn clear_pointer_drag(&self);

    /// Returns `true` while a pointer drag-selection gesture is active.
    fn is_dragging_selection(&self) -> bool;

    /// Handles an accessibility edit command (`SetValue`, `ReplaceSelectedText`,
    /// `SetSelectionChars`) on `node`. Returns `Some(EditOutcome)` if this handler owns `node`.
    fn handle_a11y_edit(
        &self,
        ctx: &mut EditCtx<'_>,
        node: NodeId,
        op: A11yEditOp<'_>,
    ) -> Option<EditOutcome>;

    /// The node that shows the caret while `node` has the focus; another one where a container edits
    /// the nodes in it.
    fn caret_node(&self, node: NodeId) -> Option<NodeId> {
        Some(node)
    }

    /// Hands out every node besides the focused one that looks different since the last call.
    fn take_repaint(&self, _repaint: &mut dyn FnMut(NodeId)) {}

    /// Emits any pending host-computed geometry events (such as live caret/selection bounding-rect
    /// updates or explicit query responses) for `focused` and any pending query targets into `out`.
    #[allow(clippy::too_many_arguments)]
    fn sync_geometry_events(
        &self,
        _store: &NodeStore,
        _focused: Option<NodeId>,
        _rect_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
        _scale_factor: f32,
        _text_measurer: &dyn TextMeasurer,
        _surface_id: SurfaceId,
        _timestamp: TimestampUs,
        _out: &mut EventBatchBuf,
    ) {
    }
}
