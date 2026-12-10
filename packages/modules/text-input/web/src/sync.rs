//! Web IME composition guard, controlled-input echo suppression ([`InputSyncTracker`]), and
//! live `<input>` / `<textarea>` / `<select>` `.value` access.

use std::sync::atomic::{AtomicBool, Ordering};

use nativeview_abi::hash::HashMap;
use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId, TimestampUs};
use nativeview_text_input::{TextInputEvent, TextInputEventBufExt, TextSelection};

pub use nativeview_backend_web::IME_PROCESS_KEY_CODE;
#[cfg(target_arch = "wasm32")]
pub use nativeview_backend_web::{read_dom_control_value, write_dom_control_value};

/// Tracks active CJK/dead-key IME composition state so `input` / `keydown` Enter commits do not
/// prematurely trigger search/submit callbacks.
#[derive(Debug, Default)]
pub struct ImeCompositionGuard {
    composing: AtomicBool,
}

impl ImeCompositionGuard {
    #[inline]
    pub const fn new() -> Self {
        Self {
            composing: AtomicBool::new(false),
        }
    }

    #[inline]
    pub fn on_composition_start(&self) {
        self.composing.store(true, Ordering::Relaxed);
    }

    #[inline]
    pub fn on_composition_end(&self) {
        self.composing.store(false, Ordering::Relaxed);
    }

    #[inline]
    pub fn is_composing(&self) -> bool {
        self.composing.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn should_suppress_input(&self) -> bool {
        self.composing.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn should_suppress_keydown(&self, event_is_composing: bool, key_code: u32) -> bool {
        self.composing.load(Ordering::Relaxed)
            || event_is_composing
            || key_code == IME_PROCESS_KEY_CODE
    }
}

/// Tracks the last value and selection observed per `<input>` / `<textarea>` node so programmatic
/// backend syncs never echo spurious `Change` / `SelectionChange` events and caret positions stay
/// stable.
#[derive(Debug, Default)]
pub struct InputSyncTracker {
    last_values: HashMap<NodeId, String>,
    last_selections: HashMap<NodeId, TextSelection>,
    last_selection_gens: HashMap<NodeId, u32>,
}

impl InputSyncTracker {
    #[inline]
    pub fn new() -> Self {
        Self {
            last_values: HashMap::default(),
            last_selections: HashMap::default(),
            last_selection_gens: HashMap::default(),
        }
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

    #[inline]
    pub fn on_backend_selection_commit(
        &mut self,
        node_id: NodeId,
        selection: TextSelection,
        selection_gen: u32,
        deferred: bool,
    ) -> bool {
        if deferred {
            return false;
        }
        let prev_gen = self.last_selection_gens.get(&node_id).copied().unwrap_or(0);
        if selection_gen == 0 || selection_gen == prev_gen {
            return false;
        }
        self.last_selection_gens.insert(node_id, selection_gen);
        self.last_selections.insert(node_id, selection);
        true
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
    pub fn on_composition_end(&mut self, node_id: NodeId, value: String) -> String {
        self.last_values.insert(node_id, value.clone());
        value
    }

    #[inline]
    pub fn remove(&mut self, node_id: NodeId) {
        self.last_values.remove(&node_id);
        self.last_selections.remove(&node_id);
        self.last_selection_gens.remove(&node_id);
    }

    #[inline]
    pub fn clear(&mut self) {
        self.last_values.clear();
        self.last_selections.clear();
        self.last_selection_gens.clear();
    }
}

pub fn web_composition_start(
    guard: &ImeCompositionGuard,
    surface_id: SurfaceId,
    node_id: NodeId,
    timestamp: TimestampUs,
    out: &mut EventBatchBuf,
) {
    guard.on_composition_start();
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
    if !guard.is_composing() {
        guard.on_composition_start();
    }
    out.push_composition(
        surface_id,
        node_id,
        timestamp,
        TextInputEvent::CompositionUpdate,
        preedit,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn web_composition_end(
    guard: &ImeCompositionGuard,
    tracker: &mut InputSyncTracker,
    surface_id: SurfaceId,
    node_id: NodeId,
    timestamp: TimestampUs,
    committed: &str,
    full_value: String,
    out: &mut EventBatchBuf,
) {
    guard.on_composition_end();
    let synced = tracker.on_composition_end(node_id, full_value);
    out.push_composition(
        surface_id,
        node_id,
        timestamp,
        TextInputEvent::CompositionEnd,
        committed,
    );
    out.push_text_change(surface_id, node_id, timestamp, &synced);
}

pub fn web_composition_cancel_on_blur(
    guard: &ImeCompositionGuard,
    surface_id: SurfaceId,
    node_id: NodeId,
    timestamp: TimestampUs,
    out: &mut EventBatchBuf,
) -> bool {
    if !guard.is_composing() {
        return false;
    }
    guard.on_composition_end();
    out.push_composition(
        surface_id,
        node_id,
        timestamp,
        TextInputEvent::CompositionEnd,
        "",
    );
    true
}

