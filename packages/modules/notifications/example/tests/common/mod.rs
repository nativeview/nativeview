//! Headless harness shared by the showcase integration tests: a real `ReactiveRuntimeApp` bound to a
//! Direct-FFI notifications backend, rendered into `HeadlessBackend`.
#![allow(dead_code)]

use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, SurfaceToken, TimestampUs};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web_runtime::{DirectOpsEntry, WebDirectState};
use nativeview_engine::{AppFrame, RuntimeApp, StoreBackend, Viewport};
use nativeview_notifications::{
    MemoryNotifications, NotificationsAsyncBackend, NotificationsBackend,
    box_notifications_host_ops,
};
use nativeview_notifications_showcase::create_notifications_surface;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::TextContent;

pub struct NotificationsHarness {
    app: ReactiveRuntimeApp,
    direct: Option<Arc<WebDirectState>>,
    pub notifications: Arc<MemoryNotifications>,
    headless: HeadlessBackend,
    changes_scratch: ChangeSet,
    frame: FrameId,
}

impl NotificationsHarness {
    pub fn new(bind_host: bool) -> Self {
        let notifications = Arc::new(MemoryNotifications::new());
        let ops = if bind_host {
            Some(vec![
                Box::new(box_notifications_host_ops(Arc::clone(&notifications)))
                    as Box<dyn DirectOpsEntry>,
            ])
        } else {
            None
        };
        Self::with_ops(notifications, ops)
    }

    pub fn with_backend<
        B: NotificationsBackend + NotificationsAsyncBackend + Send + Sync + 'static,
    >(
        backend: Arc<B>,
    ) -> Self {
        let ops: Vec<Box<dyn DirectOpsEntry>> = vec![Box::new(box_notifications_host_ops(backend))];
        Self::with_ops(Arc::new(MemoryNotifications::new()), Some(ops))
    }

    fn with_ops(
        notifications: Arc<MemoryNotifications>,
        ops: Option<Vec<Box<dyn DirectOpsEntry>>>,
    ) -> Self {
        let mut app = ReactiveRuntimeApp::new(create_notifications_surface());
        let direct = ops.map(|entries| {
            let state = WebDirectState::new(SurfaceToken::new(SurfaceId::ROOT, 1), entries);
            app.bind_direct_host(Some(state.direct_env()));
            state
        });

        let mut headless = HeadlessBackend::new();
        headless.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 800.0,
                height: 600.0,
                scale_factor: 1.0,
            },
        );

        let mut harness = Self {
            app,
            direct,
            notifications,
            headless,
            changes_scratch: ChangeSet::default(),
            frame: FrameId::ZERO,
        };
        harness.commit();
        harness
    }

    pub fn commit(&mut self) {
        if let Some(direct) = self.direct.as_ref() {
            let mut completions = Vec::new();
            let mut events = Vec::new();
            if direct.drain_into(&mut completions, &mut events) > 0 {
                for c in completions {
                    let _ =
                        self.app
                            .dispatch_direct_completion(c.local_req_id, c.status, &c.payload);
                }
                for ev in events {
                    let _ = self.app.dispatch_direct_event(
                        ev.service_id,
                        ev.event_id,
                        ev.flags,
                        &ev.payload,
                    );
                }
            }
        }
        self.frame = self.frame.next();
        let has_changes = match self.app.render_frame(self.frame) {
            AppFrame::Direct { changes } => {
                self.changes_scratch.copy_from(changes);
                true
            }
            _ => false,
        };
        if has_changes {
            let store = self.app.surface().store();
            self.headless
                .commit(store, &self.changes_scratch)
                .expect("headless commit succeeded");
        }
    }

    fn store(&self) -> &NodeStore {
        self.app.surface().store()
    }

    fn node(&self, test_id: &str) -> NodeId {
        self.store()
            .find_by_test_id(test_id)
            .expect("target test_id must exist")
    }

    pub fn text_of(&self, test_id: &str) -> String {
        let id = self.node(test_id);
        collect_node_text(self.store(), id)
    }

    pub fn press(&mut self, test_id: &str) {
        let node = self.node(test_id);
        let mut batch = EventBatchBuf::new();
        batch.push_press(
            SurfaceId::ROOT,
            node,
            TimestampUs(self.frame.0 * 16_000),
            10.0,
            10.0,
        );
        self.app.dispatch_events(batch.as_validated());
        self.commit();
    }
}

fn collect_node_text(store: &NodeStore, id: NodeId) -> String {
    let mut out = String::new();
    if let Some(tc) = store.try_row::<TextContent>(id) {
        out.push_str(tc.text());
    }
    for &child in store.children(id) {
        out.push_str(&collect_node_text(store, child));
    }
    out
}
