//! Store-backed, zero-allocation declarative keyboard shortcut registry and packed rules.
//!
//! [`PackedShortcutRule`] (`2 × u32`) is the canonical wire & hot-path representation shared by:
//! - [`ShortcutRegistry::resolve`] (UI dispatch in `nativeview-ui`), and
//! - `WebEventState::matches_prevent_default_shortcut` (synchronous Web `preventDefault()`).

mod conflicts;
mod spec;

pub use conflicts::{detect_shortcut_conflicts, ShortcutConflict};
#[cfg(feature = "devtools")]
pub(crate) use conflicts::format_rule_labels;
pub use spec::{
    KeyTrigger, PackedShortcutRule, ShortcutInput, ShortcutInputPolicy, ShortcutSpec,
};

use crate::bindings::MAX_SHORTCUT_BINDINGS;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BindingEntry {
    id: ShortcutId,
    scope: ShortcutScopeId,
    rule: PackedShortcutRule,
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
        true
    }

    /// Sets only a scope's `active` flag (a modal closing between renders). Returns `true` if
    /// changed. Dispatch order is unaffected, so no re-sort.
    pub fn set_scope_active(&mut self, id: ShortcutScopeId, active: bool) -> bool {
        let Some(scope) = self.scopes.iter_mut().find(|s| s.id == id) else {
            return false;
        };
        let changed = scope.active != active;
        scope.active = active;
        changed
    }

    /// Removes a scope and all bindings registered inside it.
    pub fn pop_scope(&mut self, id: ShortcutScopeId) -> bool {
        let Some(idx) = self.scopes.iter().position(|s| s.id == id) else {
            return false;
        };
        self.scopes.remove(idx);
        self.bindings.retain(|b| b.scope != id);
        true
    }

    /// Registers a shortcut binding inside `scope` and returns its typed [`ShortcutId`].
    pub fn register(&mut self, scope: ShortcutScopeId, spec: ShortcutSpec) -> ShortcutId {
        let id = ShortcutId(self.next_binding.0.wrapping_add(1).max(1));
        self.next_binding = id;
        self.bindings.push(BindingEntry {
            id,
            scope,
            rule: spec.pack(),
        });
        id
    }

    /// Updates an existing binding's [`ShortcutSpec`]. Returns `true` if the packed rule changed.
    pub fn update_binding(&mut self, id: ShortcutId, spec: ShortcutSpec) -> bool {
        let rule = spec.pack();
        let Some(entry) = self.bindings.iter_mut().find(|b| b.id == id) else {
            return false;
        };
        if entry.rule == rule {
            return false;
        }
        entry.rule = rule;
        true
    }

    /// Unregisters a shortcut binding. Returns `true` if present.
    pub fn unregister(&mut self, id: ShortcutId) -> bool {
        let Some(idx) = self.bindings.iter().position(|b| b.id == id) else {
            return false;
        };
        self.bindings.remove(idx);
        true
    }

    /// Resolves the highest-priority active shortcut matching `input` with **zero allocations**.
    ///
    /// Inactive scopes (`active == false`, e.g. closed `keep_mounted` dialogs) are skipped
    /// completely — neither their bindings nor their `blocks_lower_scopes` barrier take effect.
    #[inline]
    pub fn resolve(
        &self,
        input: &ShortcutInput<'_>,
        platform: PlatformKeyStyle,
    ) -> Option<ShortcutId> {
        if input.is_ime_composition() {
            return None;
        }
        for scope in &self.scopes {
            if !scope.active {
                continue;
            }
            // Most recently registered binding in the same scope wins on conflict.
            for binding in self.bindings.iter().rev() {
                if binding.scope == scope.id && binding.rule.matches_non_ime(input, platform) {
                    return Some(binding.id);
                }
            }
            if scope.blocks_lower_scopes {
                return None;
            }
        }
        None
    }

    /// Collects all currently reachable active [`PackedShortcutRule`]s (stopping at the first
    /// active blocking scope, capped at [`MAX_SHORTCUT_BINDINGS`]) into `out` without allocating
    /// when `out` already has capacity.
    pub fn collect_active_packed(&self, out: &mut Vec<PackedShortcutRule>) {
        out.clear();
        for scope in &self.scopes {
            if !scope.active {
                continue;
            }
            for binding in self.bindings.iter().rev() {
                if binding.scope == scope.id && binding.rule.is_valid() {
                    if out.len() >= MAX_SHORTCUT_BINDINGS {
                        return;
                    }
                    out.push(binding.rule);
                }
            }
            if scope.blocks_lower_scopes {
                break;
            }
        }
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
            .map(|b| (b.id, b.scope, b.rule))
            .collect()
    }
}
