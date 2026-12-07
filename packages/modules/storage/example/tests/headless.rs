//! Native end-to-end verification of `StorageShowcaseApp` driving real `ReactiveRuntimeApp`,
//! bound `DirectHostEnv` (`WebDirectState`), shared `MemoryStorage`, and `HeadlessBackend`,
//! asserting save, binary counter encoding, reload across fresh app mount, remove, compact, and
//! clear.
#![cfg(not(target_arch = "wasm32"))]

use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, SurfaceToken, TimestampUs};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web_runtime::WebDirectState;
use nativeview_engine::{AppFrame, RuntimeApp, StoreBackend, Viewport};
use nativeview_storage::{MemoryStorage, StorageBackend};
use nativeview_storage_showcase::create_storage_surface;
use nativeview_storage_showcase::state::{
    decode_counter_bytes, StorageBackendHandle, DRAFT_NOTE_CYCLE, KEY_COUNTER_BYTES,
    KEY_DRAFT_NOTE, KEY_THEME_PREF, STORAGE_NAMESPACE, THEME_PREF_CYCLE,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;

struct StorageHarness {
    app: ReactiveRuntimeApp,
    _direct: Arc<WebDirectState>,
    headless: HeadlessBackend,
    changes_scratch: ChangeSet,
    frame: FrameId,
}

impl StorageHarness {
    fn mount(storage: Arc<dyn StorageBackend>) -> Self {
        let direct = WebDirectState::new(SurfaceToken::new(SurfaceId::ROOT, 1), Vec::new());
        let mut app = ReactiveRuntimeApp::new(create_storage_surface())
            .with_context(StorageBackendHandle::new(storage));
        app.bind_direct_host(Some(direct.direct_env()));

        let mut headless = HeadlessBackend::new();
        headless.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 800.0,
                height: 600.0,
                scale_factor: 1.0,
            },
        );

        let mut h = Self {
            app,
            _direct: direct,
            headless,
            changes_scratch: ChangeSet::default(),
            frame: FrameId::ZERO,
        };
        h.commit();
        h
    }

    fn commit(&mut self) {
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
        gather_subtree_text(self.store(), id)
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

fn gather_subtree_text(store: &NodeStore, id: NodeId) -> String {
    let mut out = String::new();
    if let Some(tc) = store.try_row::<TextContent>(id) {
        out.push_str(tc.text());
    }
    for &child in store.children(id) {
        out.push_str(&gather_subtree_text(store, child));
    }
    out
}

#[test]
fn save_binary_counter_persists_across_fresh_app_mount_delete_compact_and_clear() {
    let shared_mem = Arc::new(MemoryStorage::new());
    let shared_backend: Arc<dyn StorageBackend> = Arc::clone(&shared_mem) as Arc<dyn StorageBackend>;

    // 1. Mount #1: empty store, write theme_pref, draft_note, and binary counter_bytes.
    {
        let mut h = StorageHarness::mount(Arc::clone(&shared_backend));
        assert_eq!(h.text_of("badge-key-count"), "Keys: 0");
        assert_eq!(h.text_of("badge-counter"), "Counter: 0");
        assert_eq!(h.text_of("storage-keys-list"), "Stored Keys: (none)");

        h.press("action-save-theme");
        assert_eq!(
            h.text_of("storage-theme-readout"),
            format!("theme_pref: {}", THEME_PREF_CYCLE[0])
        );
        assert_eq!(h.text_of("badge-key-count"), "Keys: 1");

        // Pressing again cycles to second theme_pref preset.
        h.press("action-save-theme");
        assert_eq!(
            h.text_of("storage-theme-readout"),
            format!("theme_pref: {}", THEME_PREF_CYCLE[1])
        );

        h.press("action-save-draft");
        assert_eq!(
            h.text_of("storage-draft-readout"),
            format!("draft_note: {}", DRAFT_NOTE_CYCLE[0])
        );

        // Increment binary 4-byte LE counter twice -> 2 [02 00 00 00].
        h.press("action-inc-counter");
        h.press("action-inc-counter");
        assert_eq!(h.text_of("badge-key-count"), "Keys: 3");
        assert_eq!(h.text_of("badge-counter"), "Counter: 2");
        assert_eq!(
            h.text_of("storage-counter-readout"),
            "counter_bytes: 2 [02 00 00 00]"
        );
        assert_eq!(
            h.text_of("storage-keys-list"),
            "Stored Keys: counter_bytes, draft_note, theme_pref"
        );
    }

    // Verify raw backend state directly.
    assert_eq!(
        shared_mem
            .get(STORAGE_NAMESPACE, KEY_THEME_PREF.as_bytes())
            .unwrap()
            .as_deref(),
        Some(THEME_PREF_CYCLE[1].as_bytes())
    );
    assert_eq!(
        shared_mem
            .get(STORAGE_NAMESPACE, KEY_DRAFT_NOTE.as_bytes())
            .unwrap()
            .as_deref(),
        Some(DRAFT_NOTE_CYCLE[0].as_bytes())
    );
    assert_eq!(
        shared_mem
            .get(STORAGE_NAMESPACE, KEY_COUNTER_BYTES.as_bytes())
            .unwrap()
            .as_deref()
            .and_then(decode_counter_bytes),
        Some(2)
    );

    // 2. Mount #2 (fresh ReactiveRuntimeApp): automatically hydrates persisted keys!
    {
        let mut h = StorageHarness::mount(Arc::clone(&shared_backend));
        assert_eq!(h.text_of("badge-key-count"), "Keys: 3");
        assert_eq!(h.text_of("badge-counter"), "Counter: 2");
        assert_eq!(
            h.text_of("storage-theme-readout"),
            format!("theme_pref: {}", THEME_PREF_CYCLE[1])
        );
        assert_eq!(
            h.text_of("storage-draft-readout"),
            format!("draft_note: {}", DRAFT_NOTE_CYCLE[0])
        );
        assert_eq!(
            h.text_of("storage-counter-readout"),
            "counter_bytes: 2 [02 00 00 00]"
        );

        // External write is picked up on Reload.
        shared_mem
            .put(
                STORAGE_NAMESPACE,
                KEY_DRAFT_NOTE.as_bytes(),
                b"External Reload Note",
            )
            .unwrap();
        h.press("action-reload");
        assert_eq!(h.text_of("badge-last-op"), "Reloaded");
        assert_eq!(
            h.text_of("storage-draft-readout"),
            "draft_note: External Reload Note"
        );

        // Select draft_note and delete it.
        h.press("inspect-draft-note");
        assert_eq!(
            h.text_of("storage-inspected-value"),
            "Value: External Reload Note"
        );
        h.press("action-delete-selected");
        assert_eq!(h.text_of("badge-key-count"), "Keys: 2");
        assert_eq!(h.text_of("storage-draft-readout"), "draft_note: (absent)");
        assert_eq!(h.text_of("storage-inspected-value"), "Value: (absent)");

        // Compact WAL succeeds and preserves remaining 2 keys.
        h.press("action-compact");
        assert_eq!(h.text_of("badge-last-op"), "Compacted");
        assert!(h.text_of("storage-status-readout").contains("compacted 2 keys"));

        // Clear removes all remaining keys.
        h.press("action-clear-all");
        assert_eq!(h.text_of("badge-key-count"), "Keys: 0");
        assert_eq!(h.text_of("badge-counter"), "Counter: 0");
        assert_eq!(h.text_of("badge-last-op"), "Cleared");
        assert_eq!(h.text_of("storage-keys-list"), "Stored Keys: (none)");

        // Atomic batch seed repopulates all 3 keys in one commit_batch.
        h.press("action-batch-seed");
        assert_eq!(h.text_of("badge-key-count"), "Keys: 3");
        assert_eq!(h.text_of("badge-counter"), "Counter: 1");
        assert_eq!(h.text_of("badge-last-op"), "Batch Seeded");
    }
}
