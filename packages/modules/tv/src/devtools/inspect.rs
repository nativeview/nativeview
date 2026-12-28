//! Live focusable, roving focus-guide, and modal focus-trap store inspection for `nv.tv`.

use nativeview_abi::NodeId;
use nativeview_engine::devtools::PluginValue;
use nativeview_store::{NodeStore, NvTable, TableStorage};
use nativeview_tables::tables::{
    Accessibility, DebugId, Interaction, Overlay, OverlayFlags, OverlayLayer,
};

/// Typed explicit tab order index (`#[repr(transparent)]` over `i16`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct TvTabIndex(pub i16);

impl TvTabIndex {
    /// Returns the underlying `i16` tab index.
    #[must_use]
    #[inline(always)]
    pub const fn raw(self) -> i16 {
        self.0
    }

    /// Returns the underlying `i16` tab index.
    #[must_use]
    #[inline(always)]
    pub const fn get(self) -> i16 {
        self.0
    }
}

impl From<i16> for TvTabIndex {
    #[inline(always)]
    fn from(value: i16) -> Self {
        Self(value)
    }
}

impl core::fmt::Display for TvTabIndex {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Inspected focusable or focus-guide node read directly from `NodeStore`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TvFocusableNodeInfo {
    /// Typed [`NodeId`] of the focusable or focus-guide node.
    pub node_id: NodeId,
    /// Optional `DebugId::test_id`.
    pub test_id: Option<String>,
    /// Optional ARIA role name from [`Accessibility`].
    pub role: Option<String>,
    /// Whether this node can receive keyboard/D-Pad focus.
    pub focusable: bool,
    /// Explicit tab index if configured.
    pub tab_index: Option<TvTabIndex>,
    /// Whether `autofocus` is set.
    pub autofocus: bool,
    /// Whether the node is disabled.
    pub disabled: bool,
    /// Whether this node acts as a roving focus guide/group container.
    pub roving_focus_group: bool,
    /// Whether this node captures editable text keys.
    pub captures_text_keys: bool,
}

impl TvFocusableNodeInfo {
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
                "role",
                match &self.role {
                    Some(r) => PluginValue::str(r.clone()),
                    None => PluginValue::Null,
                },
            ),
            ("focusable", PluginValue::Bool(self.focusable)),
            (
                "tab_index",
                self.tab_index
                    .map_or(PluginValue::Null, |ti| PluginValue::Int(i64::from(ti.0))),
            ),
            ("autofocus", PluginValue::Bool(self.autofocus)),
            ("disabled", PluginValue::Bool(self.disabled)),
            (
                "roving_focus_group",
                PluginValue::Bool(self.roving_focus_group),
            ),
            (
                "captures_text_keys",
                PluginValue::Bool(self.captures_text_keys),
            ),
        ])
    }
}

/// Summary of focusable nodes, roving focus guides, and open modal focus traps in a `NodeStore`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TvStoreFocusSummary {
    /// Connected focusable and focus-guide nodes sorted by `node_id`.
    pub nodes: Vec<TvFocusableNodeInfo>,
    /// Number of eligible focusable nodes (`focusable && !disabled`).
    pub focusable_count: usize,
    /// Number of roving focus-guide containers (`roving_focus_group == true`).
    pub focus_guide_count: usize,
    /// Open modal overlay node ids (`OverlayLayer::Modal` with `OverlayFlags::OPEN`).
    pub modal_trap_nodes: Vec<u32>,
}

/// Inspects live focusable, roving focus-guide, and modal focus-trap nodes from `store`.
pub fn inspect_tv_focus_nodes(store: &NodeStore) -> TvStoreFocusSummary {
    let mut summary = TvStoreFocusSummary::default();

    if let Some(TableStorage {
        owners, row_count, ..
    }) = store.table_storage(Interaction::slot())
    {
        for &nid in owners.iter().take(row_count) {
            if nid.is_null() || !store.is_connected(nid) {
                continue;
            }
            let Some(row) = store.try_row::<Interaction>(nid) else {
                continue;
            };
            let is_focusable =
                row.focusable() || row.tab_index().is_some() || row.captures_text_keys();
            let is_guide = row.roving_focus_group();
            if !is_focusable && !is_guide {
                continue;
            }
            let test_id = store
                .try_row::<DebugId>(nid)
                .map(|d| d.test_id())
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let role = store
                .try_row::<Accessibility>(nid)
                .and_then(|a| a.role())
                .map(|r| format!("{r:?}"));
            let disabled = row.disabled();
            if is_focusable && !disabled {
                summary.focusable_count += 1;
            }
            if is_guide {
                summary.focus_guide_count += 1;
            }
            summary.nodes.push(TvFocusableNodeInfo {
                node_id: nid,
                test_id,
                role,
                focusable: is_focusable,
                tab_index: row.tab_index().map(TvTabIndex),
                autofocus: row.autofocus(),
                disabled,
                roving_focus_group: is_guide,
                captures_text_keys: row.captures_text_keys(),
            });
        }
    }
    summary.nodes.sort_by_key(|n| n.node_id.raw());

    if let Some(TableStorage {
        owners, row_count, ..
    }) = store.table_storage(Overlay::slot())
    {
        for &nid in owners.iter().take(row_count) {
            if nid.is_null() || !store.is_connected(nid) {
                continue;
            }
            if let Some(ov) = store.try_row::<Overlay>(nid)
                && ov.layer() == OverlayLayer::Modal
                && ov.options().contains(OverlayFlags::OPEN)
            {
                summary.modal_trap_nodes.push(nid.raw());
            }
        }
    }
    summary.modal_trap_nodes.sort_unstable();
    summary
}
