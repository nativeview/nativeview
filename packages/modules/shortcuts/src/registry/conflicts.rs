//! Scope-aware duplicate shortcut conflict detection shared by core callers, the Direct-FFI
//! `Shortcuts` service, and the Shortcuts DevTools plugin.

use crate::keys::PlatformKeyStyle;
use crate::registry::{PackedShortcutRule, ShortcutId, ShortcutRegistry, ShortcutScopeId};

/// Duplicate `(modifiers, trigger)` conflict detected across overlapping active scopes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutConflict {
    /// Apple-style chord label (e.g. `"⌘K"`).
    pub apple_label: String,
    /// Standard-style chord label (e.g. `"Ctrl+K"`).
    pub standard_label: String,
    /// Winning binding id (higher dispatch precedence).
    pub winner_binding_id: ShortcutId,
    /// Winning scope id.
    pub winner_scope_id: ShortcutScopeId,
    /// Winning scope priority.
    pub winner_priority: i16,
    /// Shadowed binding id.
    pub shadowed_binding_id: ShortcutId,
    /// Shadowed scope id.
    pub shadowed_scope_id: ShortcutScopeId,
    /// Shadowed scope priority.
    pub shadowed_priority: i16,
    /// True when both bindings belong to the exact same scope.
    pub same_scope: bool,
}

pub(crate) fn format_rule_labels(rule: PackedShortcutRule) -> (String, String) {
    let mut apple = String::new();
    let mut std_lbl = String::new();
    if let Some(spec) = rule.unpack() {
        spec.format_into(PlatformKeyStyle::Apple, &mut apple);
        spec.format_into(PlatformKeyStyle::Standard, &mut std_lbl);
    } else {
        apple.push_str("<invalid>");
        std_lbl.push_str("<invalid>");
    }
    (apple, std_lbl)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct TriggerIdentity {
    mods: u8,
    kind: u8,
    key_id: u16,
    ch: u32,
}

impl TriggerIdentity {
    fn from_rule(rule: PackedShortcutRule) -> Option<Self> {
        let kind = rule.kind()?;
        Some(Self {
            mods: rule.mods().bits(),
            kind: kind.as_u8(),
            key_id: rule.key_id(),
            ch: rule.ch,
        })
    }
}

/// Detects duplicate `(modifiers, trigger)` bindings across overlapping active scopes in `reg`.
///
/// Inactive scopes are ignored. An active scope with `blocks_lower_scopes == true` acts as a
/// modal barrier preventing bindings in lower-priority scopes from overlapping with bindings
/// above/inside the barrier; duplicates within the same active scope are always reported.
pub fn detect_shortcut_conflicts(reg: &ShortcutRegistry) -> Vec<ShortcutConflict> {
    let scopes = reg.raw_scopes();
    let bindings = reg.raw_bindings();

    let mut groups: Vec<Vec<(ShortcutScopeId, i16)>> = Vec::new();
    let mut current_group: Vec<(ShortcutScopeId, i16)> = Vec::new();
    for (id, priority, _order, active, blocks_lower) in &scopes {
        if !active {
            continue;
        }
        current_group.push((*id, *priority));
        if *blocks_lower {
            groups.push(std::mem::take(&mut current_group));
        }
    }
    if !current_group.is_empty() {
        groups.push(current_group);
    }

    let mut conflicts = Vec::new();
    for group in groups {
        let mut seen: Vec<(TriggerIdentity, ShortcutId, ShortcutScopeId, i16, PackedShortcutRule)> =
            Vec::new();
        for (scope_id, priority) in group {
            for &(bid, bscope, rule) in bindings.iter().rev() {
                if bscope != scope_id {
                    continue;
                }
                let Some(ident) = TriggerIdentity::from_rule(rule) else {
                    continue;
                };
                if let Some(&(_, win_id, win_scope, win_prio, _)) =
                    seen.iter().find(|(k, ..)| *k == ident)
                {
                    let (apple_label, standard_label) = format_rule_labels(rule);
                    conflicts.push(ShortcutConflict {
                        apple_label,
                        standard_label,
                        winner_binding_id: win_id,
                        winner_scope_id: win_scope,
                        winner_priority: win_prio,
                        shadowed_binding_id: bid,
                        shadowed_scope_id: scope_id,
                        shadowed_priority: priority,
                        same_scope: win_scope == scope_id,
                    });
                } else {
                    seen.push((ident, bid, scope_id, priority, rule));
                }
            }
        }
    }
    conflicts
}
