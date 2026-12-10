//! Web IME composition guard, controlled-input echo suppression ([`InputSyncTracker`]), and
//! live `<input>` / `<textarea>` / `<select>` `.value` access.

use std::sync::atomic::{AtomicU32, Ordering};

use nativeview_abi::hash::HashMap;
use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId, TimestampUs};
use nativeview_text_input::{TextInputEvent, TextInputEventBufExt, TextSelection};

pub use nativeview_backend_web::IME_PROCESS_KEY_CODE;
#[cfg(target_arch = "wasm32")]
pub use nativeview_backend_web::{read_dom_control_value, write_dom_control_value};

/// Tracks the node with an active CJK/dead-key IME composition so `input` / `keydown` Enter
/// commits do not prematurely trigger search/submit callbacks, and so only that node defers
/// controlled `selection_gen` requests and suppresses selection events (sibling inputs on the
/// same surface keep syncing).
#[derive(Debug, Default)]
pub struct ImeCompositionGuard {
    /// Raw [`NodeId`] of the composing control; [`NodeId::NULL`] when idle.
    composing: AtomicU32,
}

impl ImeCompositionGuard {
    #[inline]
    pub const fn new() -> Self {
        Self {
            composing: AtomicU32::new(NodeId::NULL.raw()),
        }
    }

    /// A composition started on `node` (one composition per surface: the focused control).
    #[inline]
    pub fn on_composition_start(&self, node: NodeId) {
        self.composing.store(node.raw(), Ordering::Relaxed);
    }

    /// Ends the composition on `node`; a stale end from another node leaves the active one alone.
    #[inline]
    pub fn on_composition_end(&self, node: NodeId) {
        let _ = self.composing.compare_exchange(
            node.raw(),
            NodeId::NULL.raw(),
            Ordering::Relaxed,
            Ordering::Relaxed,
        );
    }

    /// Drops any active composition (surface reset).
    #[inline]
    pub fn clear(&self) {
        self.composing.store(NodeId::NULL.raw(), Ordering::Relaxed);
    }

    /// The node with an active composition.
    #[inline]
    pub fn composing_node(&self) -> Option<NodeId> {
        NodeId::from_raw(self.composing.load(Ordering::Relaxed))
    }

    /// Whether any control on the surface is composing (keydown suppression).
    #[inline]
    pub fn is_composing(&self) -> bool {
        self.composing_node().is_some()
    }

    /// Whether `node` is the composing control.
    #[inline]
    pub fn is_composing_node(&self, node: NodeId) -> bool {
        !node.is_null() && self.composing.load(Ordering::Relaxed) == node.raw()
    }

    #[inline]
    pub fn should_suppress_keydown(&self, event_is_composing: bool, key_code: u32) -> bool {
        self.is_composing() || event_is_composing || key_code == IME_PROCESS_KEY_CODE
    }
}

/// Tracks the last value and selection observed per `<input>` / `<textarea>` node so programmatic
/// backend syncs never echo spurious `Change` / `SelectionChange` events and caret positions stay
/// stable.
///
/// A controlled `selection_gen` request arriving during an IME composition is deferred (writing
/// the DOM selection under an active preedit corrupts it): a composition that commits text
/// consumes it, a cancelled one replays it ([`Self::settle_pending_selection`]).
#[derive(Debug, Default)]
pub struct InputSyncTracker {
    last_values: HashMap<NodeId, String>,
    last_selections: HashMap<NodeId, TextSelection>,
    last_selection_gens: HashMap<NodeId, u32>,
    pending_selections: HashMap<NodeId, (TextSelection, u32)>,
}

impl InputSyncTracker {
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Last applied non-zero `selection_gen` on `node_id` (`0` when none).
    #[inline]
    pub fn applied_selection_gen(&self, node_id: NodeId) -> u32 {
        self.last_selection_gens.get(&node_id).copied().unwrap_or(0)
    }

    /// Controlled `(selection, selection_gen)` deferred while composing on `node_id`.
    #[inline]
    pub fn pending_selection(&self, node_id: NodeId) -> Option<(TextSelection, u32)> {
        self.pending_selections.get(&node_id).copied()
    }

    /// Last selection observed on (or written into) `node_id`, the echo-suppression baseline.
    #[inline]
    pub fn last_selection(&self, node_id: NodeId) -> Option<TextSelection> {
        self.last_selections.get(&node_id).copied()
    }

    #[inline]
    pub fn on_backend_value_sync(&mut self, node_id: NodeId, value: &str) {
        if let Some(prev) = self.last_values.get_mut(&node_id) {
            if prev != value {
                prev.clear();
                prev.push_str(value);
            }
        } else {
            self.last_values.insert(node_id, value.to_owned());
        }
    }

    /// Commits a backend-driven control value. Adopted SSR controls still awaiting 3-way
    /// hydration reconciliation (`deferred`) keep the user's pre-hydration DOM value, so neither
    /// the DOM nor this echo baseline may take `value` yet (else typing the server value back
    /// would be swallowed as an echo). Always returns `true` when `!deferred` so the caller checks
    /// live `el.value() != val` (preserving caret on unchanged DOM values while repopulating
    /// freshly retagged `<input>`↔`<textarea>` elements and fixing diverged DOM values).
    #[inline]
    pub fn on_backend_value_commit(&mut self, node_id: NodeId, value: &str, deferred: bool) -> bool {
        if deferred {
            return false;
        }
        self.on_backend_value_sync(node_id, value);
        true
    }

    /// Commits a backend-driven controlled selection. Returns `true` when the caller must write
    /// `selection` into the DOM control now. `selection_gen == 0` (no request) resets the applied
    /// baseline so a later `0 -> n` request applies again; a new request while `composing` is
    /// deferred until the composition ends.
    #[inline]
    pub fn on_backend_selection_commit(
        &mut self,
        node_id: NodeId,
        selection: TextSelection,
        selection_gen: u32,
        deferred: bool,
        composing: bool,
    ) -> bool {
        if deferred {
            return false;
        }
        if selection_gen == 0 {
            self.last_selection_gens.remove(&node_id);
            self.pending_selections.remove(&node_id);
            return false;
        }
        if selection_gen == self.applied_selection_gen(node_id) {
            self.pending_selections.remove(&node_id);
            return false;
        }
        if composing {
            self.pending_selections.insert(node_id, (selection, selection_gen));
            return false;
        }
        self.pending_selections.remove(&node_id);
        self.last_selection_gens.insert(node_id, selection_gen);
        self.last_selections.insert(node_id, selection);
        true
    }

    /// Resolves the request deferred while composing once the composition ends. `committed`
    /// (the composition changed the value): the request targeted the pre-commit text, so its
    /// `selection_gen` is marked applied without moving the caret the user just typed at.
    /// Cancelled: returns the deferred selection the caller must replay into the DOM control,
    /// recorded as applied and as the echo baseline.
    #[inline]
    pub fn settle_pending_selection(
        &mut self,
        node_id: NodeId,
        committed: bool,
    ) -> Option<TextSelection> {
        let (selection, selection_gen) = self.pending_selections.remove(&node_id)?;
        self.last_selection_gens.insert(node_id, selection_gen);
        if committed {
            return None;
        }
        self.last_selections.insert(node_id, selection);
        Some(selection)
    }

    /// Whether `value` differs from the last value observed on (or written into) `node_id`.
    #[inline]
    pub fn value_differs(&self, node_id: NodeId, value: &str) -> bool {
        self.last_values.get(&node_id).is_none_or(|p| p != value)
    }

    #[inline]
    pub fn on_selection_event(
        &mut self,
        node_id: NodeId,
        selection: TextSelection,
        is_composing: bool,
    ) -> Option<TextSelection> {
        if is_composing {
            return None;
        }
        if self.last_selections.get(&node_id).copied() == Some(selection) {
            return None;
        }
        self.last_selections.insert(node_id, selection);
        Some(selection)
    }

    #[inline]
    pub fn record_selection(&mut self, node_id: NodeId, selection: TextSelection) {
        self.last_selections.insert(node_id, selection);
    }

    #[inline]
    pub fn on_input_event(
        &mut self,
        node_id: NodeId,
        value: String,
        is_composing: bool,
    ) -> Option<String> {
        if is_composing {
            return None;
        }
        if self.last_values.get(&node_id).is_some_and(|p| p == &value) {
            return None;
        }
        self.last_values.insert(node_id, value.clone());
        Some(value)
    }

    #[inline]
    pub fn on_change_event(&mut self, node_id: NodeId, value: String) -> Option<String> {
        if self.last_values.get(&node_id).is_some_and(|p| p == &value) {
            return None;
        }
        self.last_values.insert(node_id, value.clone());
        Some(value)
    }

    #[inline]
    pub fn remove(&mut self, node_id: NodeId) {
        self.last_values.remove(&node_id);
        self.last_selections.remove(&node_id);
        self.last_selection_gens.remove(&node_id);
        self.pending_selections.remove(&node_id);
    }

    #[inline]
    pub fn clear(&mut self) {
        self.last_values.clear();
        self.last_selections.clear();
        self.last_selection_gens.clear();
        self.pending_selections.clear();
    }
}

pub fn web_composition_start(
    guard: &ImeCompositionGuard,
    surface_id: SurfaceId,
    node_id: NodeId,
    timestamp: TimestampUs,
    out: &mut EventBatchBuf,
) {
    guard.on_composition_start(node_id);
    out.push_composition(
        surface_id,
        node_id,
        timestamp,
        TextInputEvent::CompositionStart,
        "",
    );
}

pub fn web_composition_update(
    guard: &ImeCompositionGuard,
    surface_id: SurfaceId,
    node_id: NodeId,
    timestamp: TimestampUs,
    preedit: &str,
    out: &mut EventBatchBuf,
) {
    if !guard.is_composing_node(node_id) {
        guard.on_composition_start(node_id);
    }
    out.push_composition(
        surface_id,
        node_id,
        timestamp,
        TextInputEvent::CompositionUpdate,
        preedit,
    );
}

/// Ends a composition on `compositionend`: emits `CompositionEnd` then one `Change` carrying the
/// post-composition value and selection atomically (so the runtime runs `on_selection_change`,
/// gated by its listener bit, before `on_change`).
///
/// A composition that left the value unchanged was cancelled: the controlled selection deferred
/// while composing is returned for the caller to replay into the DOM control (and becomes the
/// `Change` selection). One that committed text consumes the deferred request instead.
#[allow(clippy::too_many_arguments)]
pub fn web_composition_end(
    guard: &ImeCompositionGuard,
    tracker: &mut InputSyncTracker,
    surface_id: SurfaceId,
    node_id: NodeId,
    timestamp: TimestampUs,
    committed: &str,
    full_value: &str,
    live_selection: Option<TextSelection>,
    out: &mut EventBatchBuf,
) -> Option<TextSelection> {
    guard.on_composition_end(node_id);
    let committed_text = tracker.value_differs(node_id, full_value);
    tracker.on_backend_value_sync(node_id, full_value);
    let replay = tracker.settle_pending_selection(node_id, committed_text);
    out.push_composition(
        surface_id,
        node_id,
        timestamp,
        TextInputEvent::CompositionEnd,
        committed,
    );
    match replay.or(live_selection) {
        Some(sel) => {
            tracker.record_selection(node_id, sel);
            out.push_text_change_with_selection(surface_id, node_id, timestamp, full_value, sel);
        }
        None => out.push_text_change(surface_id, node_id, timestamp, full_value),
    }
    replay
}

/// Cancels an active composition on `focusout`, emitting an empty `CompositionEnd`. Returns `true`
/// when a composition was active; the caller then settles the deferred controlled selection via
/// [`InputSyncTracker::settle_pending_selection`].
pub fn web_composition_cancel_on_blur(
    guard: &ImeCompositionGuard,
    surface_id: SurfaceId,
    node_id: NodeId,
    timestamp: TimestampUs,
    out: &mut EventBatchBuf,
) -> bool {
    if !guard.is_composing_node(node_id) {
        return false;
    }
    guard.on_composition_end(node_id);
    out.push_composition(
        surface_id,
        node_id,
        timestamp,
        TextInputEvent::CompositionEnd,
        "",
    );
    true
}
