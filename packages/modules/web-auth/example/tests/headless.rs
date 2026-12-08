//! Headless verification tests for `nativeview-example-web-auth-showcase`.
#![cfg(not(target_arch = "wasm32"))]

use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, SurfaceToken, TimestampUs};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web_runtime::{DirectOpsEntry, WebDirectState};
use nativeview_engine::{AppFrame, RuntimeApp, StoreBackend, Viewport};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;
use nativeview_web_auth::{box_web_auth_host_ops, MemoryAuthMode, MemoryWebAuth};
use nativeview_web_auth_showcase::create_web_auth_surface;

struct WebAuthHarness {
    app: ReactiveRuntimeApp,
    direct: Arc<WebDirectState>,
    memory: Arc<MemoryWebAuth>,
    headless: HeadlessBackend,
    changes_scratch: ChangeSet,
    frame: FrameId,
}

impl WebAuthHarness {
    fn new() -> Self {
        let memory = Arc::new(MemoryWebAuth::new());
        let ops: Vec<Box<dyn DirectOpsEntry>> =
            vec![Box::new(box_web_auth_host_ops(Arc::clone(&memory)))];
        let mut app = ReactiveRuntimeApp::new(create_web_auth_surface());
        let direct = WebDirectState::new(SurfaceToken::new(SurfaceId::ROOT, 1), ops);
        app.bind_direct_host(Some(direct.direct_env()));

        let mut headless = HeadlessBackend::new();
        headless.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 760.0,
                height: 620.0,
                scale_factor: 1.0,
            },
        );

        let mut harness = Self {
            app,
            direct,
            memory,
            headless,
            changes_scratch: ChangeSet::default(),
            frame: FrameId::ZERO,
        };
        harness.commit();
        harness
    }

    fn commit(&mut self) {
        let mut completions = Vec::new();
        let mut events = Vec::new();
        if self.direct.drain_into(&mut completions, &mut events) > 0 {
            for c in completions {
                let _ = self
                    .app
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

    fn text_of(&self, test_id: &str) -> String {
        collect_node_text(self.store(), self.node(test_id))
    }

    fn press(&mut self, test_id: &str) {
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

#[test]
fn headless_web_auth_showcase_flow() {
    let mut h = WebAuthHarness::new();

    h.press("action-check-can-auth");
    assert!(
        h.text_of("badge-can-auth").contains("true"),
        "expected badge-can-auth true, got: {}",
        h.text_of("badge-can-auth")
    );

    h.press("action-sign-in");
    h.commit();
    assert_eq!(h.memory.recorded_requests().len(), 1);
    assert_eq!(h.text_of("badge-session-state"), "Completed");
    assert!(
        h.text_of("web-auth-params-readout").contains("nv-demo-code"),
        "expected parsed code in readout, got: {}",
        h.text_of("web-auth-params-readout")
    );

    // Deferred mode: sign-in stays pending until cancel_session() resolves Cancelled.
    h.memory.set_mode(MemoryAuthMode::Deferred);
    h.press("action-sign-in");
    assert_eq!(h.text_of("badge-session-state"), "In Progress");
    h.press("action-cancel");
    h.commit();
    assert_eq!(h.text_of("badge-session-state"), "Cancelled");

    // Invalid URL preset must be rejected with InvalidArg.
    h.press("preset-url-invalid");
    h.press("action-sign-in");
    h.commit();
    assert!(
        h.text_of("web-auth-status-readout").contains("InvalidArg"),
        "expected InvalidArg error readout, got: {}",
        h.text_of("web-auth-status-readout")
    );
}
