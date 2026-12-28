//! Reactive state and AccessKit projection diagnostics for `packages/modules/accessibility/example`.

use nativeview_accessibility::{
    A11yAction, A11yGeometryProvider, AccessKitTreeBridge, AriaSortDirection, TableSemantics,
};
use nativeview_engine::LayoutRect;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaRole};

/// One row of the accessible release-matrix table shown in the showcase.
#[derive(Debug, Clone, Copy)]
pub struct AuditRow {
    pub service: &'static str,
    pub status: &'static str,
    pub latency_ms: u32,
}

/// Static rows sorted interactively by latency to exercise `AriaSortDirection` and live regions.
pub const AUDIT_ROWS: [AuditRow; 3] = [
    AuditRow { service: "Skia Metal", status: "Verified", latency_ms: 4 },
    AuditRow { service: "Web Chrome", status: "Verified", latency_ms: 9 },
    AuditRow { service: "Android ICU", status: "Verified", latency_ms: 2 },
];

/// Reactive UI state for the interactive accessibility workbench.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct A11yShowcaseState {
    pub sort: AriaSortDirection,
    pub details_expanded: bool,
    pub high_priority_live: bool,
    pub action_count: u32,
    pub announcement: String,
    pub probe_summary: String,
}

impl Default for A11yShowcaseState {
    fn default() -> Self {
        Self {
            sort: AriaSortDirection::Ascending,
            details_expanded: false,
            high_priority_live: false,
            action_count: 0,
            announcement: "Ready — toggle sort, disclosure, or run live AccessKit audit".to_owned(),
            probe_summary: "Audit not run yet".to_owned(),
        }
    }
}

impl A11yShowcaseState {
    /// Returns [`AUDIT_ROWS`] ordered according to `self.sort`.
    #[must_use]
    pub fn sorted_rows(&self) -> [AuditRow; 3] {
        let mut rows = AUDIT_ROWS;
        match self.sort {
            AriaSortDirection::Ascending => rows.sort_by_key(|r| r.latency_ms),
            AriaSortDirection::Descending => rows.sort_by_key(|r| std::cmp::Reverse(r.latency_ms)),
            AriaSortDirection::None | AriaSortDirection::Other => {}
        }
        rows
    }
}

/// Result of running a live [`AccessKitTreeBridge`] projection + epoch-guarded action check
/// against a real [`NodeStore`] with `Accessibility` and `TableSemantics` rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct A11yBridgeAudit {
    pub full_node_count: usize,
    pub table_sort_projected: Option<accesskit::SortDirection>,
    pub click_translated_ok: bool,
    pub stale_epoch_rejected: bool,
}

struct UniformGeo;
impl A11yGeometryProvider for UniformGeo {
    fn layout_rect(&self, _id: NodeId) -> Option<LayoutRect> {
        Some(LayoutRect { x: 0.0, y: 0.0, width: 160.0, height: 36.0 })
    }
}

/// Builds a live `NodeStore` reflecting `sort` (`Accessibility` + `TableSemantics`), projects it
/// through [`AccessKitTreeBridge`], validates live `Action::Click` translation, and verifies that
/// advancing [`nativeview_accessibility::StoreEpoch`] rejects stale in-flight AT requests.
#[must_use]
pub fn run_live_accesskit_audit(sort: AriaSortDirection) -> A11yBridgeAudit {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let btn = tx.create();
    let header = tx.create();
    tx.set_children(NodeId::ROOT, &[btn, header]);
    tx.edit::<Accessibility>(btn)
        .role(Some(AriaRole::Button))
        .label("Run Accessibility Audit");
    tx.edit::<Accessibility>(header)
        .role(Some(AriaRole::ColumnHeader))
        .label("Latency (ms)");
    tx.edit::<TableSemantics>(header)
        .row_count(4)
        .col_count(3)
        .row_index(nativeview_accessibility::AriaTableIndex(1))
        .col_index(nativeview_accessibility::AriaTableIndex(3))
        .sort(Some(sort));
    let mut cs = ChangeSet::default();
    tx.commit_into(&mut cs);

    let mut bridge = AccessKitTreeBridge::new();
    bridge.activate();
    let update = bridge.build_full_tree_update(&store, &UniformGeo, "Accessibility Showcase");

    let header_ak_id = bridge.encode_store_node_id(header);
    let table_sort_projected = update
        .nodes
        .iter()
        .find(|(id, _)| *id == header_ak_id)
        .and_then(|(_, node)| node.sort_direction());

    let btn_ak_id = bridge.encode_store_node_id(btn);
    let click_req = accesskit::ActionRequest {
        action: accesskit::Action::Click,
        target_tree: accesskit::TreeId::ROOT,
        target_node: btn_ak_id,
        data: None,
    };
    let click_translated_ok = bridge
        .translate_action(&click_req)
        .is_some_and(|r| r.target == btn && r.action == A11yAction::Click);

    bridge.advance_epoch();
    let stale_epoch_rejected = bridge.translate_action(&click_req).is_none();

    A11yBridgeAudit {
        full_node_count: update.nodes.len(),
        table_sort_projected,
        click_translated_ok,
        stale_epoch_rejected,
    }
}
