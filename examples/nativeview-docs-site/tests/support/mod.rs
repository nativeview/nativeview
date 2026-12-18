//! Shared interactive harness: mounts the docs app on `WebBackend`, dispatches real press, text,
//! and chart events, and commits a frame after each.

#![allow(
    dead_code,
    reason = "each integration test binary uses a different subset"
)]

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_accessibility::{TableSemantics, TableSortDirection};
use nativeview_backend_web::WebBackend;
use nativeview_canvas::{Canvas, DrawList};
use nativeview_charts::{Chart, ChartEventBufExt, ChartSelection, ChartSpec, chart_selection_of};
use nativeview_docs::DocsViewport;
use nativeview_docs_site::{create_nv_docs_surface, register_web_systems};
use nativeview_interop::traits::PlatformOs;
use nativeview_interop::traits::reactive::provide_root_host_traits;
use nativeview_tables::tables::{DebugId, Display, Layout};
use nativeview_test_support::text::{TextScope, subtree_text};

pub struct InteractiveHarness {
    pub surface: nativeview_view::ReactiveSurface,
    pub backend: WebBackend,
    pub frame_id: u64,
}

impl InteractiveHarness {
    pub fn mount(route: &str) -> Self {
        let mut backend = WebBackend::new();
        register_web_systems(backend.table_registry_mut());
        let mut surface = create_nv_docs_surface(route, "", DocsViewport::desktop_default());
        {
            let _enter = surface.runtime().enter();
            nativeview_reactive::provide_context_in_scope(
                nativeview_reactive::ScopeId::ROOT,
                nativeview_view::MountBudget::EAGER,
            );
            provide_root_host_traits(PlatformOs::Web, &backend.host_environment_batch());
        }
        surface
            .commit_to(FrameId(1), &mut backend)
            .expect("initial commit_to");
        Self {
            surface,
            backend,
            frame_id: 1,
        }
    }

    pub fn find(&self, test_id: &str) -> NodeId {
        let found = self.maybe_find(test_id);
        assert!(found.is_some(), "node with testID='{test_id}' not found");
        found.expect("checked above")
    }

    pub fn maybe_find(&self, test_id: &str) -> Option<NodeId> {
        let store = self.surface.store();
        let mut stack = vec![NodeId::ROOT];
        while let Some(id) = stack.pop() {
            if let Some(dbg) = store.try_row::<DebugId>(id)
                && dbg.test_id() == test_id
            {
                return Some(id);
            }
            // Skip descending into Display::None subtrees (e.g. inactive KeepAliveSwitch routes);
            // matching nodes whose own Display is None (like filtered directory rows) are still
            // found above before pruning their descendants.
            if store
                .try_row::<Layout>(id)
                .is_some_and(|l| l.display() == Display::None)
            {
                continue;
            }
            for &child in store.children(id).iter().rev() {
                stack.push(child);
            }
        }
        None
    }

    pub fn collect_text(&self, root: NodeId) -> String {
        subtree_text(self.surface.store(), root, TextScope::All)
    }

    pub fn text_of(&self, test_id: &str) -> String {
        self.collect_text(self.find(test_id))
    }

    pub fn draw_op_count(&self, id: NodeId) -> usize {
        let store = self.surface.store();
        store
            .try_row::<Canvas>(id)
            .and_then(|c| store.resource::<DrawList>(c.draw_list()))
            .map_or(0, |dl| dl.len())
    }

    pub fn press_node(&mut self, node_id: NodeId) {
        let mut batch = EventBatchBuf::new();
        batch.push_press(
            SurfaceId::ROOT,
            node_id,
            TimestampUs(self.frame_id * 1000),
            10.0,
            10.0,
        );
        self.dispatch_and_commit(batch, &format!("press on node {node_id:?}"));
    }

    /// A host-raised custom event `name` on `test_id` (e.g. an overlay's light-dismiss `close`).
    pub fn custom_event(&mut self, test_id: &str, name: &str) {
        let mut batch = EventBatchBuf::new();
        batch.push_custom(SurfaceId::ROOT, self.find(test_id), TimestampUs(self.frame_id * 1000), name, &[]);
        self.dispatch_and_commit(batch, &format!("custom '{name}' on '{test_id}'"));
    }

    fn dispatch_and_commit(&mut self, batch: EventBatchBuf, what: &str) {
        assert!(self.surface.dispatch_events(batch.as_validated()), "{what} should be handled");
        self.frame_id += 1;
        self.surface
            .commit_to(FrameId(self.frame_id), &mut self.backend)
            .expect("commit_to");
    }

    pub fn press(&mut self, test_id: &str) {
        let node_id = self.find(test_id);
        self.press_node(node_id);
    }

    pub fn chart_spec(&self, test_id: &str) -> ChartSpec {
        let id = self.find(test_id);
        let store = self.surface.store();
        let row = store
            .try_row::<Chart>(id)
            .expect("Chart table row on ChartView");
        store
            .resource::<ChartSpec>(row.spec())
            .expect("ChartSpec resource")
            .to_owned()
    }

    pub fn chart_selected(&self, test_id: &str) -> Option<ChartSelection> {
        let id = self.find(test_id);
        let row = self
            .surface
            .store()
            .try_row::<Chart>(id)
            .expect("Chart table row on ChartView");
        chart_selection_of(row)
    }

    pub fn select_chart(&mut self, test_id: &str, selection: ChartSelection) {
        let node_id = self.find(test_id);
        let mut batch = EventBatchBuf::new();
        batch.push_chart_select(
            SurfaceId::ROOT,
            node_id,
            TimestampUs(self.frame_id * 1000),
            selection,
        );
        assert!(
            self.surface.dispatch_events(batch.as_validated()),
            "chart select on {test_id} should be handled"
        );
        self.frame_id += 1;
        self.surface
            .commit_to(FrameId(self.frame_id), &mut self.backend)
            .expect("commit_to");
    }

    pub fn table_sort_of(&self, test_id: &str) -> Option<TableSortDirection> {
        let id = self.find(test_id);
        self.surface
            .store()
            .try_row::<TableSemantics>(id)
            .and_then(|r| r.sort())
    }

    pub fn table_body_row_texts(&self, table_test_id: &str) -> Vec<String> {
        let table_id = self.find(table_test_id);
        let store = self.surface.store();
        let mut rows = Vec::new();
        // Table children: [TableHead, TableBody] (optional Caption before)
        if let Some(&tbody) = store.children(table_id).last() {
            for &row_id in store.children(tbody) {
                rows.push(self.collect_text(row_id));
            }
        }
        rows
    }

    pub fn type_text(&mut self, test_id: &str, value: &str) {
        let node_id = self.find(test_id);
        use nativeview_text_input::TextInputEventBufExt;
        let mut batch = EventBatchBuf::new();
        batch.push_text_change(
            SurfaceId::ROOT,
            node_id,
            TimestampUs(self.frame_id * 1000),
            value,
        );
        assert!(
            self.surface.dispatch_events(batch.as_validated()),
            "text change on '{test_id}' should be handled"
        );
        self.frame_id += 1;
        self.surface
            .commit_to(FrameId(self.frame_id), &mut self.backend)
            .expect("commit_to");
    }
}
