//! Web IME composition guard, controlled-input echo suppression ([`InputSyncTracker`]), and
//! live `<input>` / `<textarea>` / `<select>` `.value` access.

use std::sync::atomic::{AtomicU32, Ordering};

use nativeview_abi::hash::HashMap;
use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId, TimestampUs};
use nativeview_text_input::{ControlledText, TextInputEvent, TextInputEventBufExt, TextSelection};

use crate::rich::{change, merge};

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

/// Deferred host writes to replay into the live DOM control when a cancelled IME composition ends.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompositionEndReplay {
    /// Deferred controlled value (e.g. a `value_gen` reset) to write back into the DOM control.
    pub value: Option<String>,
    /// Deferred controlled selection to write into the DOM control after any value write.
    pub selection: Option<TextSelection>,
}

/// Tracks the controlled text (`value` / `value_gen` / in-flight echo queue) and selection state
/// per `<input>` / `<textarea>` node so programmatic backend syncs never echo spurious `Change` /
/// `SelectionChange` events, delayed same-generation echoes never clobber newer typing, and
/// explicit `value_gen` bumps unconditionally reset the DOM control.
///
/// Controlled value and `selection_gen` updates arriving during an IME composition are deferred
/// (mutating the DOM under an active preedit corrupts it): a composition that commits text lets
/// the user's edit win and consumes the deferred `selection_gen`, while a cancelled one replays
/// them ([`Self::settle_pending_value`], [`Self::settle_pending_selection`]).
#[derive(Debug, Default)]
pub struct InputSyncTracker {
    controlled: HashMap<NodeId, ControlledText>,
    last_selections: HashMap<NodeId, TextSelection>,
    last_selection_gens: HashMap<NodeId, u32>,
    pending_selections: HashMap<NodeId, (TextSelection, u32)>,
}

impl InputSyncTracker {
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Last `value_gen` observed on `node_id` (`0` when none).
    #[inline]
    pub fn applied_value_gen(&self, node_id: NodeId) -> u32 {
        self.controlled
            .get(&node_id)
            .map_or(0, ControlledText::last_value_gen)
    }

    /// Controlled `(value, value_gen)` deferred while composing on `node_id`.
    #[inline]
    pub fn pending_value(&self, node_id: NodeId) -> Option<(&str, u32)> {
        self.controlled
            .get(&node_id)
            .and_then(ControlledText::pending_publish)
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
        self.controlled
            .entry(node_id)
            .or_default()
            .sync_baseline(value, None);
    }

    /// Commits a backend-driven control value (`value`, `value_gen`).
    ///
    /// - Adopted SSR controls still awaiting 3-way hydration reconciliation (`deferred`) keep the
    ///   user's pre-hydration DOM value and return `false`.
    /// - Active IME composition (`composing`) defers `(value, value_gen)` until composition ends
    ///   or cancels without advancing `last_value_gen`.
    /// - Freshly retagged `<input>`↔`<textarea>` elements (`retagged`) sync baseline and return
    ///   `true` so the replacement element is populated.
    /// - Otherwise delegates to [`ControlledText`]: same-generation delayed echoes are absorbed,
    ///   and any `value_gen` change unconditionally clears the echo queue and resets the control.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn on_backend_value_commit(
        &mut self,
        node_id: NodeId,
        value: &str,
        value_gen: u32,
        shown: Option<&str>,
        deferred: bool,
        composing: bool,
        retagged: bool,
    ) -> bool {
        if deferred {
            return false;
        }
        let ctrl = self.controlled.entry(node_id).or_default();
        if composing {
            ctrl.defer_app_value(value, value_gen);
            return false;
        }
        if retagged {
            ctrl.sync_baseline(value, Some(value_gen));
            return true;
        }
        match shown {
            Some(live) => ctrl.app_published(value, live, value_gen),
            None => ctrl.app_published_assuming_dispatched(value, value_gen),
        }
    }

    /// Resolves a value publish deferred while composing once the composition ends.
    ///
    /// - `committed`: the user's committed text supersedes the deferred publish (recorded as a
    ///   local edit so `last_value_gen` stays un-advanced until the app responds).
    /// - Cancelled: replays the deferred `(value, value_gen)` against `shown` and returns
    ///   `Some(value)` when the caller must write it into the DOM control.
    #[inline]
    pub fn settle_pending_value(
        &mut self,
        node_id: NodeId,
        shown: &str,
        committed: bool,
    ) -> Option<String> {
        let ctrl = self.controlled.entry(node_id).or_default();
        if committed {
            let _ = ctrl.user_edited(shown);
            return None;
        }
        if ctrl.replay_pending_publish(shown) {
            Some(ctrl.app_value().to_owned())
        } else {
            None
        }
    }

    /// The text the user composed together with what the app published meanwhile. `None` when it
    /// published nothing, or asked for its own text with a new `value_gen`.
    fn merge_pending_value(&self, node_id: NodeId, composed: &str) -> Option<String> {
        let ctrl = self.controlled.get(&node_id)?;
        let (theirs, value_gen) = ctrl.pending_publish()?;
        (value_gen == ctrl.last_value_gen() && theirs != ctrl.dispatched())
            .then(|| merge(ctrl.dispatched(), composed, theirs))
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
        self.controlled
            .get(&node_id)
            .is_none_or(|c| c.dispatched() != value)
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
        let existed = self.controlled.contains_key(&node_id);
        let ctrl = self.controlled.entry(node_id).or_default();
        if !existed && value.is_empty() {
            ctrl.sync_baseline("", None);
            return Some(value);
        }
        ctrl.user_edited(&value).then_some(value)
    }

    #[inline]
    pub fn on_change_event(&mut self, node_id: NodeId, value: String) -> Option<String> {
        self.on_input_event(node_id, value, false)
    }

    #[inline]
    pub fn remove(&mut self, node_id: NodeId) {
        self.controlled.remove(&node_id);
        self.last_selections.remove(&node_id);
        self.last_selection_gens.remove(&node_id);
        self.pending_selections.remove(&node_id);
    }

    #[inline]
    pub fn clear(&mut self) {
        self.controlled.clear();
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

/// Ends a composition on `compositionend`: emits `CompositionEnd` and, when the text is another
/// one than before, one `Change` carrying the post-composition value and selection atomically (so
/// the runtime runs `on_selection_change`, gated by its listener bit, before `on_change`).
///
/// A composition that left the value unchanged was cancelled, or never wrote anything: keyboards
/// on Android begin one as soon as the caret stands in a word. It reports at most that the caret
/// moved, and any controlled value and selection
/// deferred while composing are returned in [`CompositionEndReplay`] for the caller to write into
/// the DOM control. One that committed text consumes the deferred selection request instead, and a
/// deferred value is merged with what the user composed: both stay.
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
) -> CompositionEndReplay {
    guard.on_composition_end(node_id);
    let committed_text = tracker.value_differs(node_id, full_value);
    let merged = committed_text
        .then(|| tracker.merge_pending_value(node_id, full_value))
        .flatten();
    let moved = merged.as_deref().and_then(|text| change(full_value, text, None));
    let live_selection = live_selection.map(|sel| match moved {
        Some(moved) => TextSelection::new(moved.follow(sel.anchor), moved.follow(sel.focus)),
        None => sel,
    });
    let full_value = merged.as_deref().unwrap_or(full_value);
    let replay_value = tracker.settle_pending_value(node_id, full_value, committed_text);
    let replay_selection = tracker.settle_pending_selection(node_id, committed_text);
    out.push_composition(
        surface_id,
        node_id,
        timestamp,
        TextInputEvent::CompositionEnd,
        committed,
    );
    match live_selection {
        Some(sel) if committed_text => {
            tracker.record_selection(node_id, sel);
            out.push_text_change_with_selection(surface_id, node_id, timestamp, full_value, sel);
        }
        None if committed_text => out.push_text_change(surface_id, node_id, timestamp, full_value),
        // The app asked for this value or selection itself.
        _ if replay_value.is_some() || replay_selection.is_some() => {}
        Some(sel) => {
            if let Some(sel) = tracker.on_selection_event(node_id, sel, false) {
                out.push_selection_change(surface_id, node_id, timestamp, sel);
            }
        }
        None => {}
    }
    CompositionEndReplay {
        selection: replay_selection.or(live_selection.filter(|_| merged.is_some())),
        value: replay_value.or(merged),
    }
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
