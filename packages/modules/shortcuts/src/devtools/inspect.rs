//! Live `ShortcutRegistry` inspection, conflict detection, and `Shortcuts` (`nv.shortcuts`)
//! store table inspection for the Shortcuts DevTools plugin.

use nativeview_abi::NodeId;
use nativeview_engine::devtools::PluginValue;
use nativeview_store::{NodeStore, NvTable, TableStorage};
use nativeview_tables::tables::DebugId;

use crate::bindings::ShortcutBindings;
use crate::registry::{
    detect_shortcut_conflicts as core_detect_shortcut_conflicts,
    ShortcutConflict as CoreShortcutConflict, ShortcutId, ShortcutRegistry, ShortcutScopeId,
};
use crate::Shortcuts;

pub(crate) use crate::registry::format_rule_labels;
pub use crate::registry::{detect_shortcut_conflicts, ShortcutConflict};

/// Inspected summary of one registered scope in a [`ShortcutRegistry`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutScopeInfo {
    /// Scope handle raw id.
    pub id: u32,
    /// Priority (higher wins).
    pub priority: i16,
    /// Registration order tiebreaker.
    pub order: u32,
    /// Whether the scope currently participates in resolution.
    pub active: bool,
    /// Whether this scope acts as a modal barrier blocking lower-priority scopes.
    pub blocks_lower_scopes: bool,
    /// Number of bindings registered in this scope.
    pub binding_count: usize,
}

impl ShortcutScopeInfo {
    pub(crate) fn to_plugin_value(&self) -> PluginValue {
        PluginValue::map([
            ("id", PluginValue::Int(i64::from(self.id))),
            ("priority", PluginValue::Int(i64::from(self.priority))),
            ("order", PluginValue::Int(i64::from(self.order))),
            ("active", PluginValue::Bool(self.active)),
            (
                "blocks_lower_scopes",
                PluginValue::Bool(self.blocks_lower_scopes),
            ),
            ("binding_count", PluginValue::Int(self.binding_count as i64)),
        ])
    }
}

/// Inspected summary of one shortcut binding formatted in both Apple and Standard notation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutBindingInfo {
    /// Binding handle raw id (`0` for unpacked store-only rules).
    pub id: u32,
    /// Owning scope handle (`ShortcutScopeId(0)` for store-only rules).
    pub scope_id: ShortcutScopeId,
    /// Owning scope priority.
    pub scope_priority: i16,
    /// Whether the owning scope is active.
    pub scope_active: bool,
    /// Apple-style hint (e.g. `"⌘K"`).
    pub apple_label: String,
    /// Standard-style hint (e.g. `"Ctrl+K"`).
    pub standard_label: String,
    /// Whether the shortcut fires while focus is inside a text input.
    pub allow_in_input: bool,
    /// Whether hosts call `preventDefault()` when matched.
    pub prevent_default: bool,
    /// Whether auto-repeat events re-fire this binding.
    pub allow_repeat: bool,
    /// Whether this binding participates in a detected conflict.
    pub has_conflict: bool,
}

impl ShortcutBindingInfo {
    pub(crate) fn to_plugin_value(&self) -> PluginValue {
        PluginValue::map([
            ("id", PluginValue::Int(i64::from(self.id))),
            ("scope_id", PluginValue::Int(i64::from(self.scope_id.0))),
            ("scope_priority", PluginValue::Int(i64::from(self.scope_priority))),
            ("scope_active", PluginValue::Bool(self.scope_active)),
            ("apple_label", PluginValue::str(self.apple_label.clone())),
            ("standard_label", PluginValue::str(self.standard_label.clone())),
            ("allow_in_input", PluginValue::Bool(self.allow_in_input)),
            ("prevent_default", PluginValue::Bool(self.prevent_default)),
            ("allow_repeat", PluginValue::Bool(self.allow_repeat)),
            ("has_conflict", PluginValue::Bool(self.has_conflict)),
        ])
    }
}

impl CoreShortcutConflict {
    pub(crate) fn to_plugin_value(&self) -> PluginValue {
        PluginValue::map([
            ("apple_label", PluginValue::str(self.apple_label.clone())),
            ("standard_label", PluginValue::str(self.standard_label.clone())),
            ("winner_binding_id", PluginValue::Int(i64::from(self.winner_binding_id.0))),
            ("winner_scope_id", PluginValue::Int(i64::from(self.winner_scope_id.0))),
            ("winner_priority", PluginValue::Int(i64::from(self.winner_priority))),
            ("shadowed_binding_id", PluginValue::Int(i64::from(self.shadowed_binding_id.0))),
            ("shadowed_scope_id", PluginValue::Int(i64::from(self.shadowed_scope_id.0))),
            ("shadowed_priority", PluginValue::Int(i64::from(self.shadowed_priority))),
            ("same_scope", PluginValue::Bool(self.same_scope)),
        ])
    }
}

/// Inspected live store node carrying a [`Shortcuts`] (`nv.shortcuts`) table row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutStoreNodeInfo {
    /// Live scene [`NodeId`].
    pub node_id: NodeId,
    /// Optional `DebugId::test_id`.
    pub test_id: Option<String>,
    /// Unpacked rules published on this node.
    pub rules: Vec<ShortcutBindingInfo>,
}

impl ShortcutStoreNodeInfo {
    pub(crate) fn to_plugin_value(&self) -> PluginValue {
        PluginValue::map([
            ("node_id", PluginValue::Int(i64::from(self.node_id.raw()))),
            (
                "test_id",
                match &self.test_id {
                    Some(t) => PluginValue::str(t.clone()),
                    None => PluginValue::Null,
                },
            ),
            (
                "rules",
                PluginValue::list(self.rules.iter().map(ShortcutBindingInfo::to_plugin_value)),
            ),
        ])
    }
}

pub(crate) fn snapshot_registry(
    reg: &ShortcutRegistry,
) -> (Vec<ShortcutScopeInfo>, Vec<ShortcutBindingInfo>, Vec<ShortcutConflict>) {
    let raw_scopes = reg.raw_scopes();
    let raw_bindings = reg.raw_bindings();
    let conflicts = core_detect_shortcut_conflicts(reg);

    let is_conflicting = |bid: ShortcutId| {
        conflicts
            .iter()
            .any(|c| c.winner_binding_id == bid || c.shadowed_binding_id == bid)
    };

    let scopes: Vec<ShortcutScopeInfo> = raw_scopes
        .iter()
        .map(|&(id, priority, order, active, blocks_lower_scopes)| {
            let binding_count = raw_bindings.iter().filter(|b| b.1 == id).count();
            ShortcutScopeInfo {
                id: id.0,
                priority,
                order,
                active,
                blocks_lower_scopes,
                binding_count,
            }
        })
        .collect();

    let mut bindings = Vec::with_capacity(raw_bindings.len());
    for &(scope_id, priority, _order, active, _blocks) in &raw_scopes {
        for &(bid, bscope, rule) in raw_bindings.iter().rev() {
            if bscope != scope_id {
                continue;
            }
            let (apple_label, standard_label) = format_rule_labels(rule);
            bindings.push(ShortcutBindingInfo {
                id: bid.0,
                scope_id,
                scope_priority: priority,
                scope_active: active,
                apple_label,
                standard_label,
                allow_in_input: rule.allow_in_input(),
                prevent_default: rule.prevent_default(),
                allow_repeat: rule.allow_repeat(),
                has_conflict: is_conflicting(bid),
            });
        }
    }

    (scopes, bindings, conflicts)
}

/// Inspects every connected node carrying [`Shortcuts`] (`nv.shortcuts`) in `store`.
pub fn inspect_shortcuts_store(store: &NodeStore) -> Vec<ShortcutStoreNodeInfo> {
    let mut out = Vec::new();
    let Some(TableStorage {
        owners, row_count, ..
    }) = store.table_storage(Shortcuts::slot())
    else {
        return out;
    };
    for &nid in owners.iter().take(row_count) {
        if nid.is_null() || !store.is_connected(nid) {
            continue;
        }
        let Some(row) = store.try_row::<Shortcuts>(nid) else {
            continue;
        };
        let test_id = store
            .try_row::<DebugId>(nid)
            .map(|d| d.test_id())
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let mut rules = Vec::new();
        if let Some(view) = store.resource::<ShortcutBindings>(row.bindings()) {
            for rule in view.iter() {
                let (apple_label, standard_label) = format_rule_labels(rule);
                rules.push(ShortcutBindingInfo {
                    id: 0,
                    scope_id: ShortcutScopeId(0),
                    scope_priority: 0,
                    scope_active: true,
                    apple_label,
                    standard_label,
                    allow_in_input: rule.allow_in_input(),
                    prevent_default: rule.prevent_default(),
                    allow_repeat: rule.allow_repeat(),
                    has_conflict: false,
                });
            }
        }
        out.push(ShortcutStoreNodeInfo {
            node_id: nid,
            test_id,
            rules,
        });
    }
    out.sort_by_key(|n| n.node_id.raw());
    out
}
