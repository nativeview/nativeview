//! Store-backed, zero-allocation declarative keyboard shortcut registry and packed rules.
//!
//! [`PackedShortcutRule`] (`2 × u32`) is the canonical wire & hot-path representation shared by:
//! - [`ShortcutRegistry::resolve`] (UI dispatch in `nativeview-ui`), and
//! - `WebEventState::matches_prevent_default_shortcut` (synchronous Web `preventDefault()`).

mod chord;
mod conflicts;
mod dispatch;
mod spec;

use std::borrow::Cow;

use nativeview_abi::NodeId;

pub use chord::{
    ActiveShortcutInfo, PackedChord, ShortcutRegistration, ShortcutResolution, ShortcutSequence,
    DEFAULT_CHORD_TIMEOUT_MS, MAX_CHORD_STEPS,
};
pub use conflicts::{detect_shortcut_conflicts, ShortcutConflict};
#[cfg(feature = "devtools")]
pub(crate) use conflicts::format_rule_labels;
pub use spec::{
    KeyTrigger, PackedShortcutRule, ShortcutControlPolicy, ShortcutInput, ShortcutInputPolicy,
    ShortcutSpec,
};

use chord::{ChordCandidate, ChordState};

use crate::keys::PlatformKeyStyle;

/// Typed handle identifying a mounted shortcut scope (`#[repr(transparent)]`).
#[repr(transparent)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ShortcutScopeId(
    /// Raw non-zero scope handle identifier.
    pub u32,
);

/// Typed handle identifying a registered shortcut binding (`#[repr(transparent)]`).
#[repr(transparent)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ShortcutId(
    /// Raw non-zero shortcut binding handle identifier.
    pub u32,
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ScopeEntry {
    id: ShortcutScopeId,
    priority: i16,
    order: u32,
    active: bool,
    blocks_lower_scopes: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct BindingEntry {
    id: ShortcutId,
    scope: ShortcutScopeId,
    primary: PackedChord,
    alternatives: Vec<PackedChord>,
    group: Cow<'static, str>,
    label: Cow<'static, str>,
    capture: bool,
    within: Option<NodeId>,
}

impl BindingEntry {
    #[inline]
    fn first_rule(&self) -> PackedShortcutRule {
        self.primary.first()
    }

    #[inline]
    fn chord_at(&self, alt_index: u32) -> Option<PackedChord> {
        if alt_index == 0 {
            Some(self.primary)
        } else {
            self.alternatives.get((alt_index - 1) as usize).copied()
        }
    }

    #[inline]
    fn matches_single(
        &self,
        input: &ShortcutInput<'_>,
        platform: PlatformKeyStyle,
    ) -> Option<PackedShortcutRule> {
        if self.primary.is_single() && self.primary.first().matches_non_ime(input, platform) {
            return Some(self.primary.first());
        }
        self.alternatives
            .iter()
            .find(|alt| alt.is_single() && alt.first().matches_non_ime(input, platform))
            .map(|alt| alt.first())
    }
}

/// Deterministic, priority-scoped keyboard shortcut registry with zero-allocation resolution.
///
/// # Examples
///
/// ```rust
/// use nativeview_shortcuts::{
///     ModFlags, NamedShortcutKey, PlatformKeyStyle, ShortcutInput, ShortcutRegistry, ShortcutSpec,
/// };
///
/// let mut reg = ShortcutRegistry::new();
/// let modal = reg.push_scope(10, true, true);
/// let esc = reg.register(modal, ShortcutSpec::named(ModFlags::EMPTY, NamedShortcutKey::Escape));
///
/// let input = ShortcutInput { key: "Escape", ..ShortcutInput::default() };
/// assert_eq!(reg.resolve(&input, PlatformKeyStyle::Standard), Some(esc));
/// ```
#[derive(Debug, Default, Clone)]
pub struct ShortcutRegistry {
    next_scope: ShortcutScopeId,
    next_binding: ShortcutId,
    next_order: u32,
    /// Kept sorted in dispatch order: `(priority DESC, order DESC)`.
    scopes: Vec<ScopeEntry>,
    bindings: Vec<BindingEntry>,
    chord_state: ChordState,
    chord_scratch: Vec<ChordCandidate>,
}

impl ShortcutRegistry {
    /// Creates an empty [`ShortcutRegistry`].
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Pushes a new scope and returns its typed [`ShortcutScopeId`].
    pub fn push_scope(
        &mut self,
        priority: i16,
        active: bool,
        blocks_lower_scopes: bool,
    ) -> ShortcutScopeId {
        let id = ShortcutScopeId(self.next_scope.0.wrapping_add(1).max(1));
        self.next_scope = id;
        self.next_order = self.next_order.wrapping_add(1);
        let entry = ScopeEntry {
            id,
            priority,
            order: self.next_order,
            active,
            blocks_lower_scopes,
        };
        let pos = self
            .scopes
            .partition_point(|s| (s.priority, s.order) > (entry.priority, entry.order));
        self.scopes.insert(pos, entry);
        if active && blocks_lower_scopes {
            self.chord_state.clear();
        }
        id
    }

    /// Updates a scope's `(priority, active, blocks_lower_scopes)`. Returns `true` if changed.
    pub fn update_scope(
        &mut self,
        id: ShortcutScopeId,
        priority: i16,
        active: bool,
        blocks_lower_scopes: bool,
    ) -> bool {
        let Some(idx) = self.scopes.iter().position(|s| s.id == id) else {
            return false;
        };
        let cur = self.scopes[idx];
        if cur.priority == priority
            && cur.active == active
            && cur.blocks_lower_scopes == blocks_lower_scopes
        {
            return false;
        }
        let mut updated = cur;
        updated.priority = priority;
        updated.active = active;
        updated.blocks_lower_scopes = blocks_lower_scopes;
        if cur.priority == priority {
            self.scopes[idx] = updated;
        } else {
            self.scopes.remove(idx);
            let pos = self
                .scopes
                .partition_point(|s| (s.priority, s.order) > (updated.priority, updated.order));
            self.scopes.insert(pos, updated);
        }
        if !active || (active && blocks_lower_scopes) || cur.priority != priority {
            self.chord_state.clear();
        }
        true
    }

    /// Sets only a scope's `active` flag (a modal closing between renders). Returns `true` if
    /// changed. Dispatch order is unaffected, so no re-sort.
    pub fn set_scope_active(&mut self, id: ShortcutScopeId, active: bool) -> bool {
        let Some(scope) = self.scopes.iter_mut().find(|s| s.id == id) else {
            return false;
        };
        let changed = scope.active != active;
        let blocks = scope.blocks_lower_scopes;
        scope.active = active;
        if changed && (!active || blocks) {
            self.chord_state.clear();
        }
        changed
    }

    /// Removes a scope and all bindings registered inside it.
    pub fn pop_scope(&mut self, id: ShortcutScopeId) -> bool {
        let Some(idx) = self.scopes.iter().position(|s| s.id == id) else {
            return false;
        };
        self.scopes.remove(idx);
        self.bindings.retain(|b| b.scope != id);
        self.chord_state.clear();
        true
    }

    /// Registers a single-key shortcut binding inside `scope` and returns its typed [`ShortcutId`].
    pub fn register(&mut self, scope: ShortcutScopeId, spec: ShortcutSpec) -> ShortcutId {
        self.register_with(scope, ShortcutRegistration::new(spec))
    }

    /// Registers a full [`ShortcutRegistration`] (chords, alternatives, `group`/`label`, `capture`,
    /// `within`) inside `scope` and returns its typed [`ShortcutId`].
    pub fn register_with(
        &mut self,
        scope: ShortcutScopeId,
        reg: ShortcutRegistration,
    ) -> ShortcutId {
        let id = ShortcutId(self.next_binding.0.wrapping_add(1).max(1));
        self.next_binding = id;
        self.bindings.push(BindingEntry {
            id,
            scope,
            primary: reg.primary.pack(),
            alternatives: reg.alternatives.iter().map(ShortcutSequence::pack).collect(),
            group: reg.group,
            label: reg.label,
            capture: reg.capture,
            within: reg.within,
        });
        id
    }

    /// Updates an existing binding's [`ShortcutSpec`]. Returns `true` if the packed rule changed.
    pub fn update_binding(&mut self, id: ShortcutId, spec: ShortcutSpec) -> bool {
        let primary = ShortcutSequence::single(spec).pack();
        let Some(entry) = self.bindings.iter_mut().find(|b| b.id == id) else {
            return false;
        };
        if entry.primary == primary {
            return false;
        }
        entry.primary = primary;
        self.chord_state.clear();
        true
    }

    /// Updates an existing binding's full [`ShortcutRegistration`]. Returns `true` if changed.
    pub fn update_registration(&mut self, id: ShortcutId, reg: ShortcutRegistration) -> bool {
        let primary = reg.primary.pack();
        let alternatives: Vec<PackedChord> =
            reg.alternatives.iter().map(ShortcutSequence::pack).collect();
        let Some(entry) = self.bindings.iter_mut().find(|b| b.id == id) else {
            return false;
        };
        if entry.primary == primary
            && entry.alternatives == alternatives
            && entry.group == reg.group
            && entry.label == reg.label
            && entry.capture == reg.capture
            && entry.within == reg.within
        {
            return false;
        }
        entry.primary = primary;
        entry.alternatives = alternatives;
        entry.group = reg.group;
        entry.label = reg.label;
        entry.capture = reg.capture;
        entry.within = reg.within;
        self.chord_state.clear();
        true
    }

    /// Unregisters a shortcut binding. Returns `true` if present.
    pub fn unregister(&mut self, id: ShortcutId) -> bool {
        let Some(idx) = self.bindings.iter().position(|b| b.id == id) else {
            return false;
        };
        self.bindings.remove(idx);
        self.chord_state.clear();
        true
    }

    /// Clears any in-progress multi-key chord prefix (call on window/surface blur or focus reset).
    #[inline]
    pub fn reset_chord(&mut self) {
        self.chord_state.clear();
    }

    /// Returns `true` while awaiting the next keystroke of a multi-key chord.
    #[inline]
    pub fn has_pending_chord(&self) -> bool {
        self.chord_state.is_pending()
    }

    /// Returns `true` when no shortcut bindings are registered in any scope.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }

    /// Returns `true` when `id` refers to a currently registered scope.
    #[inline]
    pub fn has_scope(&self, id: ShortcutScopeId) -> bool {
        self.scopes.iter().any(|s| s.id == id)
    }

    /// Removes all registered scopes and bindings while keeping allocated capacity.
    pub fn clear(&mut self) {
        self.scopes.clear();
        self.bindings.clear();
        self.chord_state.clear();
    }

    pub(crate) fn raw_scopes(&self) -> Vec<(ShortcutScopeId, i16, u32, bool, bool)> {
        self.scopes
            .iter()
            .map(|s| (s.id, s.priority, s.order, s.active, s.blocks_lower_scopes))
            .collect()
    }

    pub(crate) fn raw_bindings(&self) -> Vec<(ShortcutId, ShortcutScopeId, PackedShortcutRule)> {
        self.bindings
            .iter()
            .map(|b| (b.id, b.scope, b.first_rule()))
            .collect()
    }
}
