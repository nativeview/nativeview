//! Live `GestureTable` (`nv.gesture`) store inspection snapshots for the Gestures DevTools plugin.

use nativeview_abi::NodeId;
use nativeview_engine::devtools::PluginValue;
use nativeview_store::{NodeStore, NvTable, TableStorage};
use nativeview_tables::tables::{DebugId, TouchAction};

use crate::compose::{Composition, RelationKind, TreePriority};
use crate::graph::GestureGroupIndex;
use crate::recognizer::Recognizer;
use crate::table::{GestureNodeFlags, GestureTable, derived_touch_action};

/// Inspected summary of one compiled recognizer leaf inside a `GestureTable`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GestureLeafSnapshot {
    /// Leaf slot index (`0..leaf_count`).
    pub slot: usize,
    /// Recognizer kind name (`"Tap"`, `"Pan"`, `"LongPress"`, etc.).
    pub kind: &'static str,
    /// Concise configuration summary.
    pub summary: String,
    /// Tree priority (`"Default"`, `"High"`, `"Simultaneous"`).
    pub priority: &'static str,
    /// Parent group index, or `None` if root.
    pub parent: Option<GestureGroupIndex>,
    /// Non-zero [`crate::GestureHandle`] raw id if assigned.
    pub handle: Option<u32>,
}

/// Inspected summary of one composition group inside a `GestureTable`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GestureGroupSnapshot {
    /// Group index (`0..group_count`).
    pub index: usize,
    /// Composition operator (`"Simultaneous"`, `"Exclusive"`, `"Race"`, `"Sequenced"`).
    pub op: &'static str,
    /// Parent group index, or `None` if root.
    pub parent: Option<GestureGroupIndex>,
    /// Whether this group is the implicit root `Race` joining multiple top-level gestures.
    pub implicit: bool,
}

/// Inspected summary of one cross-node relation inside a `GestureTable`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GestureRelationSnapshot {
    /// Source leaf slot index.
    pub source_leaf: u8,
    /// Relation kind (`"SimultaneousWith"`, `"RequireToFail"`, `"Blocks"`).
    pub kind: &'static str,
    /// Target [`crate::GestureHandle`] raw id.
    pub target_handle: u32,
}

/// Complete inspected snapshot of one live node carrying [`GestureTable`] (`nv.gesture`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GestureNodeSnapshot {
    /// Live scene [`NodeId`].
    pub node_id: NodeId,
    /// Optional `DebugId::test_id` label.
    pub test_id: Option<String>,
    /// Derived CSS `touch-action` string (`"auto"`, `"none"`, `"pan-x"`, `"pan-y"`, `"manipulation"`).
    pub touch_action: &'static str,
    /// Summary flag names set on [`GestureNodeFlags`].
    pub flags: Vec<&'static str>,
    /// Compiled recognizer leaves in slot order.
    pub leaves: Vec<GestureLeafSnapshot>,
    /// Compiled composition groups.
    pub groups: Vec<GestureGroupSnapshot>,
    /// Compiled cross-node relations.
    pub relations: Vec<GestureRelationSnapshot>,
}

impl GestureNodeSnapshot {
    pub(crate) fn to_plugin_value(&self) -> PluginValue {
        let test_id = match &self.test_id {
            Some(t) => PluginValue::str(t.clone()),
            None => PluginValue::Null,
        };
        let leaves = self
            .leaves
            .iter()
            .map(|l| {
                PluginValue::map([
                    ("slot", PluginValue::Int(l.slot as i64)),
                    ("kind", PluginValue::str(l.kind)),
                    ("summary", PluginValue::str(l.summary.clone())),
                    ("priority", PluginValue::str(l.priority)),
                    (
                        "parent",
                        l.parent
                            .map_or(PluginValue::Null, |p| PluginValue::Int(i64::from(p.raw()))),
                    ),
                    (
                        "handle",
                        l.handle
                            .map_or(PluginValue::Null, |h| PluginValue::Int(i64::from(h))),
                    ),
                ])
            })
            .collect();
        let groups = self
            .groups
            .iter()
            .map(|g| {
                PluginValue::map([
                    ("index", PluginValue::Int(g.index as i64)),
                    ("op", PluginValue::str(g.op)),
                    (
                        "parent",
                        g.parent
                            .map_or(PluginValue::Null, |p| PluginValue::Int(i64::from(p.raw()))),
                    ),
                    ("implicit", PluginValue::Bool(g.implicit)),
                ])
            })
            .collect();
        let relations = self
            .relations
            .iter()
            .map(|r| {
                PluginValue::map([
                    ("source_leaf", PluginValue::Int(i64::from(r.source_leaf))),
                    ("kind", PluginValue::str(r.kind)),
                    ("target_handle", PluginValue::Int(i64::from(r.target_handle))),
                ])
            })
            .collect();
        PluginValue::map([
            ("node_id", PluginValue::Int(i64::from(self.node_id.raw()))),
            ("test_id", test_id),
            ("touch_action", PluginValue::str(self.touch_action)),
            (
                "flags",
                PluginValue::list(self.flags.iter().copied().map(PluginValue::str)),
            ),
            ("leaves", PluginValue::List(leaves)),
            ("groups", PluginValue::List(groups)),
            ("relations", PluginValue::List(relations)),
        ])
    }
}

fn format_recognizer(r: &Recognizer) -> (&'static str, String) {
    match r {
        Recognizer::Tap(c) => (
            "Tap",
            format!(
                "count={} max_ms={} dist={}dp",
                c.count, c.max_duration_ms, c.max_distance_dp
            ),
        ),
        Recognizer::LongPress(c) => (
            "LongPress",
            format!("min_ms={} dist={}dp", c.min_duration_ms, c.max_distance_dp),
        ),
        Recognizer::Pan(c) => {
            let mut extra = String::new();
            if c.active_offset_x.is_some() {
                extra.push_str(" x");
            }
            if c.active_offset_y.is_some() {
                extra.push_str(" y");
            }
            if c.manual_activation {
                extra.push_str(" manual");
            }
            ("Pan", format!("min={}dp{extra}", c.min_distance_dp))
        }
        Recognizer::Swipe(c) => (
            "Swipe",
            format!("dirs=0x{:x} min_v={}", c.directions.bits(), c.min_velocity_dp_s),
        ),
        Recognizer::Pinch(c) => (
            "Pinch",
            format!("span={}dp trackpad={}", c.min_span_dp, c.allow_trackpad),
        ),
        Recognizer::Rotate(c) => (
            "Rotate",
            format!("span={}dp trackpad={}", c.min_span_dp, c.allow_trackpad),
        ),
        Recognizer::Manual(_) => ("Manual", "app-driven".into()),
        Recognizer::Custom(c) => ("Custom", format!("kind=0x{:08x}", c.kind_id.0)),
    }
}

fn priority_str(p: TreePriority) -> &'static str {
    match p {
        TreePriority::Default => "Default",
        TreePriority::High => "High",
        TreePriority::Simultaneous => "Simultaneous",
    }
}

fn composition_str(c: Composition) -> &'static str {
    match c {
        Composition::Simultaneous => "Simultaneous",
        Composition::Exclusive => "Exclusive",
        Composition::Race => "Race",
        Composition::Sequenced => "Sequenced",
    }
}

fn relation_str(r: RelationKind) -> &'static str {
    match r {
        RelationKind::SimultaneousWith => "SimultaneousWith",
        RelationKind::RequireToFail => "RequireToFail",
        RelationKind::Blocks => "Blocks",
    }
}

fn touch_action_str(ta: TouchAction) -> &'static str {
    ta.css().unwrap_or("auto")
}

fn summarize_flags(flags: GestureNodeFlags) -> Vec<&'static str> {
    let mut out = Vec::new();
    let specs: [(GestureNodeFlags, &'static str); 13] = [
        (GestureNodeFlags::HAS_TAP, "tap"),
        (GestureNodeFlags::HAS_MULTI_TAP, "multi-tap"),
        (GestureNodeFlags::HAS_LONG_PRESS, "long-press"),
        (GestureNodeFlags::HAS_PAN_X, "pan-x"),
        (GestureNodeFlags::HAS_PAN_Y, "pan-y"),
        (GestureNodeFlags::HAS_SWIPE_X, "swipe-x"),
        (GestureNodeFlags::HAS_SWIPE_Y, "swipe-y"),
        (GestureNodeFlags::HAS_PINCH, "pinch"),
        (GestureNodeFlags::HAS_ROTATE, "rotate"),
        (GestureNodeFlags::HAS_MANUAL, "manual"),
        (GestureNodeFlags::HIGH_PRIORITY, "high-priority"),
        (GestureNodeFlags::SIMULTANEOUS_TREE, "simultaneous"),
        (GestureNodeFlags::AUTO_TOUCH_ACTION, "auto-touch-action"),
    ];
    for (bit, label) in specs {
        if flags.contains(bit) {
            out.push(label);
        }
    }
    out
}

/// Inspects a single node's [`GestureTable`] (`nv.gesture`) row in `store`, returning `None` if
/// the node carries no gesture graph.
pub fn inspect_gesture_node(store: &NodeStore, id: NodeId) -> Option<GestureNodeSnapshot> {
    let row = store.try_row::<GestureTable>(id)?;
    let flags = row.flags();
    let touch_action = touch_action_str(derived_touch_action(flags));
    let test_id = store
        .try_row::<DebugId>(id)
        .map(|d| d.test_id())
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    let mut leaves = Vec::new();
    let mut groups = Vec::new();
    let mut relations = Vec::new();

    if let Some(graph) = store.resource::<crate::GestureGraphRes>(row.graph()) {
        for i in 0..graph.group_count() {
            if let Some(g) = graph.group(i) {
                groups.push(GestureGroupSnapshot {
                    index: i,
                    op: composition_str(g.op),
                    parent: (!g.parent.is_none()).then_some(g.parent),
                    implicit: g.implicit,
                });
            }
        }
        for (slot, l) in graph.leaves().enumerate() {
            let (kind, summary) = format_recognizer(&l.recognizer);
            leaves.push(GestureLeafSnapshot {
                slot,
                kind,
                summary,
                priority: priority_str(l.priority),
                parent: (!l.parent.is_none()).then_some(l.parent),
                handle: (!l.handle.is_none()).then_some(l.handle.raw()),
            });
        }
        for r in graph.relations() {
            relations.push(GestureRelationSnapshot {
                source_leaf: r.source,
                kind: relation_str(r.kind),
                target_handle: r.target.raw(),
            });
        }
    }

    Some(GestureNodeSnapshot {
        node_id: id,
        test_id,
        touch_action,
        flags: summarize_flags(flags),
        leaves,
        groups,
        relations,
    })
}

/// Inspects every connected node carrying [`GestureTable`] (`nv.gesture`) in `store`.
pub fn inspect_gesture_nodes(store: &NodeStore) -> Vec<GestureNodeSnapshot> {
    let mut out = Vec::new();
    let Some(TableStorage {
        owners, row_count, ..
    }) = store.table_storage(GestureTable::slot())
    else {
        return out;
    };
    for &nid in owners.iter().take(row_count) {
        if nid.is_null() || !store.is_connected(nid) {
            continue;
        }
        if let Some(snap) = inspect_gesture_node(store, nid) {
            out.push(snap);
        }
    }
    out.sort_by_key(|n| n.node_id.raw());
    out
}
