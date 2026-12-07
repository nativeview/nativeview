//! Native end-to-end verification of `ClipboardShowcaseApp` driving real `ReactiveRuntimeApp` +
//! bound `DirectHostEnv` (`MemoryClipboard`) and `HeadlessBackend`.
#![cfg(not(target_arch = "wasm32"))]

use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, SurfaceToken, TimestampUs};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web_runtime::{DirectOpsEntry, WebDirectState};
use nativeview_clipboard::{
    box_clipboard_host_ops, ClipboardBackend, ClipboardFormat, MemoryClipboard,
    RichClipboardPayload,
};
use nativeview_clipboard_showcase::create_clipboard_surface;
use nativeview_clipboard_showcase::state::{
    format_counter_payload, CLIPBOARD_RICH_PRESETS, CLIPBOARD_TEXT_PRESETS,
};
use nativeview_engine::{AppFrame, RuntimeApp, StoreBackend, Viewport};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;

struct ClipboardHarness {
    app: ReactiveRuntimeApp,
    _direct: Option<Arc<WebDirectState>>,
    clipboard: Arc<MemoryClipboard>,
    headless: HeadlessBackend,
    changes_scratch: ChangeSet,
    frame: FrameId,
}

impl ClipboardHarness {
    fn new(bind_host: bool) -> Self {
        let clipboard = Arc::new(MemoryClipboard::new());
        let mut app = ReactiveRuntimeApp::new(create_clipboard_surface());
        let direct = if bind_host {
            let ops: Vec<Box<dyn DirectOpsEntry>> =
                vec![Box::new(box_clipboard_host_ops(Arc::clone(&clipboard)))];
            let state = WebDirectState::new(SurfaceToken::new(SurfaceId::ROOT, 1), ops);
            app.bind_direct_host(Some(state.direct_env()));
            Some(state)
        } else {
            None
        };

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
            _direct: direct,
            clipboard,
            headless,
            changes_scratch: ChangeSet::default(),
            frame: FrameId::ZERO,
        };
        harness.commit();
        harness
    }

    fn commit(&mut self) {
        if let Some(direct) = self._direct.as_ref() {
            let mut completions = Vec::new();
            let mut events = Vec::new();
            if direct.drain_into(&mut completions, &mut events) > 0 {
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
        let id = self.node(test_id);
        collect_node_text(self.store(), id)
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
fn plain_text_counter_rich_async_probe_and_clear_roundtrip() {
    let mut h = ClipboardHarness::new(true);

    assert_eq!(h.text_of("badge-has-text"), "Empty");
    assert_eq!(h.text_of("badge-formats"), "Formats: None");
    assert_eq!(h.text_of("badge-last-op"), "Ready");

    // 1. All 3 UTF-8 plain-text presets round-trip through DirectClipboardClient.
    for preset in CLIPBOARD_TEXT_PRESETS {
        h.press(preset.test_id);
        assert_eq!(
            h.clipboard.read_text().unwrap().as_deref(),
            Some(preset.text)
        );
        assert_eq!(h.text_of("badge-has-text"), "Has Text");
        assert_eq!(h.text_of("badge-last-op"), "Wrote Text");
        assert_eq!(
            h.text_of("clipboard-plain-readout"),
            format!("Plain: {}", preset.text)
        );
        assert_eq!(h.text_of("fmt-plain"), "Plain: yes");
        assert_eq!(h.text_of("fmt-html"), "HTML: no");
    }

    // 2. Counter payload increments deterministically.
    h.press("action-write-counter");
    assert_eq!(
        h.clipboard.read_text().unwrap().as_deref(),
        Some(format_counter_payload(1).as_str())
    );
    h.press("action-write-counter");
    assert_eq!(
        h.clipboard.read_text().unwrap().as_deref(),
        Some(format_counter_payload(2).as_str())
    );
    assert_eq!(h.text_of("badge-last-op"), "Wrote Counter");

    // 3. Rich multi-format presets populate Plain + HTML (+ RTF for full preset).
    let html_preset = CLIPBOARD_RICH_PRESETS[0];
    h.press(html_preset.test_id);
    assert!(h.clipboard.has_format(ClipboardFormat::PlainText).unwrap());
    assert!(h.clipboard.has_format(ClipboardFormat::Html).unwrap());
    assert!(!h.clipboard.has_format(ClipboardFormat::Rtf).unwrap());
    assert_eq!(h.text_of("badge-last-op"), "Wrote Rich");
    assert_eq!(h.text_of("badge-formats"), "Formats: Plain, HTML");
    assert_eq!(
        h.text_of("clipboard-html-readout"),
        format!("HTML: {}", html_preset.html)
    );
    assert_eq!(h.text_of("fmt-html"), "HTML: yes");
    assert_eq!(h.text_of("fmt-rtf"), "RTF: no");

    let full_preset = CLIPBOARD_RICH_PRESETS[1];
    h.press(full_preset.test_id);
    assert!(h.clipboard.has_format(ClipboardFormat::Rtf).unwrap());
    assert_eq!(h.text_of("badge-formats"), "Formats: Plain, HTML, RTF");
    assert_eq!(h.text_of("fmt-rtf"), "RTF: yes");
    assert_eq!(
        h.text_of("clipboard-rtf-readout"),
        format!("RTF: {}", full_preset.rtf.unwrap())
    );

    // 4. External mutation is observed by Read Text, Read Rich, Read Async, Read Rich Async, and Probe.
    h.clipboard
        .write_rich(RichClipboardPayload {
            plain_text: Some("External Paste".to_owned()),
            html: Some("<b>External</b>".to_owned()),
            rtf: None,
        })
        .unwrap();
    h.press("action-probe-formats");
    assert_eq!(h.text_of("badge-last-op"), "Probed Formats");
    assert_eq!(h.text_of("badge-formats"), "Formats: Plain, HTML");

    h.press("action-read-rich");
    assert_eq!(h.text_of("clipboard-plain-readout"), "Plain: External Paste");
    assert_eq!(h.text_of("clipboard-html-readout"), "HTML: <b>External</b>");

    h.clipboard.write_text("Async External Value").unwrap();
    h.press("action-read-async");
    // Native inline completion updates SharedSignal; commit once more to sync bridge if queued.
    h.commit();
    assert_eq!(h.text_of("badge-last-op"), "Read Async");
    assert_eq!(
        h.text_of("clipboard-plain-readout"),
        "Plain: Async External Value"
    );

    h.clipboard
        .write_rich(RichClipboardPayload {
            plain_text: Some("Async Rich Plain".to_owned()),
            html: Some("<i>Async Rich</i>".to_owned()),
            rtf: None,
        })
        .unwrap();
    h.press("action-read-rich-async");
    h.commit();
    assert_eq!(h.text_of("badge-last-op"), "Read Rich Async");
    assert_eq!(
        h.text_of("clipboard-plain-readout"),
        "Plain: Async Rich Plain"
    );
    assert_eq!(h.text_of("clipboard-html-readout"), "HTML: <i>Async Rich</i>");

    // 5. Clear empties clipboard and resets badges & readouts.
    h.press("action-clear");
    assert!(!h.clipboard.has_text().unwrap());
    assert_eq!(h.clipboard.read_text().unwrap(), None);
    assert_eq!(h.text_of("badge-has-text"), "Empty");
    assert_eq!(h.text_of("badge-formats"), "Formats: None");
    assert_eq!(h.text_of("badge-last-op"), "Cleared");
    assert_eq!(h.text_of("clipboard-plain-readout"), "Plain: (empty)");
    assert_eq!(h.text_of("clipboard-html-readout"), "HTML: (none)");
    assert_eq!(h.text_of("clipboard-status-readout"), "Status: OK");
}

#[test]
fn unbound_host_reports_error_gracefully_without_panicking() {
    let mut h = ClipboardHarness::new(false);
    h.press("preset-hello");
    assert_eq!(
        h.text_of("clipboard-status-readout"),
        "Status: Clipboard Direct-FFI host not bound"
    );
    assert_eq!(h.text_of("badge-has-text"), "Empty");
}
