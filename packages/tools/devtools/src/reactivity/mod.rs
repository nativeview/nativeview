//! Reactive graph model helpers, live value preview hydration (`nv.reactive_values` plugin +
//! bound-node fallback), and selection/filter state for the Reactive Graph Panel.

pub mod detail;
pub mod lanes;
pub mod view;

use std::collections::BTreeMap;

use nativeview_engine::devtools::{
    DevToolsRequest, DevToolsResponse, PluginValue, ReactiveDepRefWire, ReactiveGraphWire,
    TreeSnapshot,
};

use crate::state::DevToolsState;

/// Well-known plugin id for optional host-supplied live reactive value previews.
pub const REACTIVE_VALUES_PLUGIN_ID: &str = "nv.reactive_values";

/// Filter mode for the Reactive Graph Panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReactiveFilter {
    /// Show all Signals, Memos, and Effects.
    #[default]
    All,
    /// Show Signal / LocalSignal / Trigger sources only.
    Signals,
    /// Show Push-Pull Memos only.
    Memos,
    /// Show Effects only.
    Effects,
    /// Show dirty or recently invalidated nodes only.
    Dirty,
}

/// Selected node inside the Reactive Graph Panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReactiveNodeRef {
    /// Signal/Local/Trigger identified by `(kind, index)`.
    Signal(u8, u32),
    /// Memo identified by dense slot index.
    Memo(u32),
    /// Effect identified by dense slot index.
    Effect(u32),
}

/// Optional live value preview metadata attached to a Signal or Memo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactiveValuePreview {
    /// Optional developer-supplied label (e.g. `"count"`, `"doubled"`).
    pub label: Option<String>,
    /// Optional concise Rust type name (e.g. `"i32"`, `"String"`).
    pub type_name: Option<String>,
    /// Concise live value preview string (e.g. `"14"`, `"\"Search...\""`).
    pub value: String,
    /// Optional explicit invalidation count (falls back to `version` when `None`).
    pub invalidations: Option<u64>,
}

/// Map of live value previews keyed by `(kind, index)` (`0=Signal, 1=Local, 2=Trigger, 3=Memo`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReactiveValueMap {
    /// Entries keyed by `(dep_kind, index)`.
    pub by_dep: BTreeMap<(u8, u32), ReactiveValuePreview>,
}

impl ReactiveValueMap {
    /// Looks up a live value preview for `(kind, index)`.
    pub fn get(&self, kind: u8, index: u32) -> Option<&ReactiveValuePreview> {
        self.by_dep.get(&(kind, index))
    }

    /// Parses a [`PluginValue`] returned by `GetPluginSnapshot { plugin_id: "nv.reactive_values" }`.
    pub fn from_plugin_value(value: &PluginValue) -> Self {
        let mut by_dep = BTreeMap::new();
        let Some(PluginValue::List(items)) = value.get("values") else {
            return Self { by_dep };
        };
        for item in items {
            let Some(kind) = item.get("kind").and_then(PluginValue::as_i64) else {
                continue;
            };
            let Some(index) = item.get("index").and_then(PluginValue::as_i64) else {
                continue;
            };
            let Some(val_str) = item.get("value").and_then(PluginValue::as_str) else {
                continue;
            };
            let label = item
                .get("label")
                .and_then(PluginValue::as_str)
                .map(str::to_owned);
            let type_name = item
                .get("type")
                .and_then(PluginValue::as_str)
                .map(str::to_owned);
            let invalidations = item
                .get("invalidations")
                .and_then(PluginValue::as_i64)
                .and_then(|n| u64::try_from(n).ok());
            if let (Ok(k), Ok(idx)) = (u8::try_from(kind), u32::try_from(index)) {
                by_dep.insert(
                    (k, idx),
                    ReactiveValuePreview {
                        label,
                        type_name,
                        value: val_str.to_owned(),
                        invalidations,
                    },
                );
            }
        }
        Self { by_dep }
    }

    /// Encodes a [`ReactiveValueMap`] into the canonical `nv.reactive_values` [`PluginValue`].
    pub fn to_plugin_value(&self) -> PluginValue {
        let items: Vec<PluginValue> = self
            .by_dep
            .iter()
            .map(|(&(kind, index), p)| {
                let mut entries = vec![
                    ("kind".to_owned(), PluginValue::Int(i64::from(kind))),
                    ("index".to_owned(), PluginValue::Int(i64::from(index))),
                    ("value".to_owned(), PluginValue::Str(p.value.clone())),
                ];
                if let Some(ref lbl) = p.label {
                    entries.push(("label".to_owned(), PluginValue::Str(lbl.clone())));
                }
                if let Some(ref ty) = p.type_name {
                    entries.push(("type".to_owned(), PluginValue::Str(ty.clone())));
                }
                if let Some(inv) = p.invalidations {
                    entries.push(("invalidations".to_owned(), PluginValue::Int(inv as i64)));
                }
                PluginValue::Map(entries)
            })
            .collect();
        PluginValue::map([("values", PluginValue::List(items))])
    }
}

/// Counts total subscriber edges across signals and memos in `graph`.
pub fn total_edge_count(graph: &ReactiveGraphWire) -> usize {
    let sig_edges: usize = graph.signals.iter().map(|s| s.subscribers.len()).sum();
    let memo_edges: usize = graph.memos.iter().map(|m| m.subscribers.len()).sum();
    sig_edges + memo_edges
}

/// Human-readable memo state label matching `nativeview_reactive::MemoState`.
pub const fn memo_state_label(state: u8) -> &'static str {
    match state {
        0 => "Clean",
        1 => "Check",
        2 => "Dirty",
        3 => "Evaluating",
        _ => "Unknown",
    }
}

/// Human-readable signal kind label.
pub const fn signal_kind_label(kind: u8) -> &'static str {
    match kind {
        0 => "Signal",
        1 => "LocalSignal",
        2 => "Trigger",
        _ => "Dep",
    }
}

/// Derives a concise bound-node preview for an effect from the latest [`TreeSnapshot`].
pub fn bound_node_preview(tree: Option<&TreeSnapshot>, node_id: u32) -> Option<String> {
    let n = tree?.nodes.iter().find(|n| n.node_id.raw() == node_id)?;
    if let Some(ref txt) = n.text_preview {
        return Some(format!("<{}> {:?}", n.primary_table, txt));
    }
    if let Some(ref tid) = n.test_id {
        return Some(format!("<{}> #{tid}", n.primary_table));
    }
    Some(format!("<{}>", n.primary_table))
}

/// Counts how many recorded flushes were triggered by `dep`.
pub fn flush_trigger_count(graph: &ReactiveGraphWire, dep: ReactiveDepRefWire) -> usize {
    graph
        .flushes
        .iter()
        .filter(|f| f.triggered_by.contains(&dep))
        .count()
}

impl DevToolsState {
    /// Fetches optional live reactive value previews from the `nv.reactive_values` plugin,
    /// clearing stale previews when the target host does not expose the plugin.
    pub fn refresh_reactive_values(&self) {
        match self.request(&DevToolsRequest::GetPluginSnapshot {
            plugin_id: REACTIVE_VALUES_PLUGIN_ID.to_owned(),
        }) {
            DevToolsResponse::PluginData { value, .. } => {
                self.reactive_values
                    .set(ReactiveValueMap::from_plugin_value(&value));
            }
            _ => {
                self.reactive_values.set(ReactiveValueMap::default());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reactive_value_map_roundtrips_through_plugin_value() {
        let mut map = ReactiveValueMap::default();
        map.by_dep.insert(
            (0, 2),
            ReactiveValuePreview {
                label: Some("count".to_owned()),
                type_name: Some("i32".to_owned()),
                value: "42".to_owned(),
                invalidations: Some(7),
            },
        );
        let wire = map.to_plugin_value();
        let decoded = ReactiveValueMap::from_plugin_value(&wire);
        assert_eq!(decoded, map);
    }
}
