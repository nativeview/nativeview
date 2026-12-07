//! Native end-to-end verification of `StorageShowcaseApp` driving real `ReactiveRuntimeApp`,
//! bound `DirectHostEnv` (`WebDirectState`), shared `MemoryStorage` / on-disk `NativeStorage`
//! WAL, and `HeadlessBackend`, asserting save, binary counter encoding, reload across fresh app
//! mount, remove, >256-key clear loop, corrupt WAL surfacing, batch atomicity, and disk WAL
//! compaction.
#![cfg(not(target_arch = "wasm32"))]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, SurfaceToken, TimestampUs};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web_runtime::WebDirectState;
use nativeview_engine::{AppFrame, RuntimeApp, StoreBackend, Viewport};
use nativeview_storage::{
    MemoryStorage, NativeStorage, StorageBackend, StorageError, StorageWriteOp,
    STORAGE_WAL_FILE_EXT,
};
use nativeview_storage_showcase::create_storage_surface;
use nativeview_storage_showcase::state::{
    clear_storage_namespace, decode_counter_bytes, StorageBackendHandle, DRAFT_NOTE_CYCLE,
    KEY_COUNTER_BYTES, KEY_DRAFT_NOTE, KEY_THEME_PREF, STORAGE_NAMESPACE, THEME_PREF_CYCLE,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "nv-storage-headless-{tag}-{}-{seq}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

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

    // 2. Mount #2 (fresh ReactiveRuntimeApp): automatically hydrates persisted keys.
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

        h.press("inspect-draft-note");
        assert_eq!(
            h.text_of("storage-inspected-value"),
            "Value: External Reload Note"
        );
        h.press("action-delete-selected");
        assert_eq!(h.text_of("badge-key-count"), "Keys: 2");
        assert_eq!(h.text_of("storage-draft-readout"), "draft_note: (absent)");
        assert_eq!(h.text_of("storage-inspected-value"), "Value: (absent)");

        h.press("action-compact");
        assert_eq!(h.text_of("badge-last-op"), "Compacted");
        assert!(h.text_of("storage-status-readout").contains("compacted 2 keys"));

        h.press("action-clear-all");
        assert_eq!(h.text_of("badge-key-count"), "Keys: 0");
        assert_eq!(h.text_of("badge-counter"), "Counter: 0");
        assert_eq!(h.text_of("badge-last-op"), "Cleared");
        assert_eq!(h.text_of("storage-keys-list"), "Stored Keys: (none)");

        h.press("action-batch-seed");
        assert_eq!(h.text_of("badge-key-count"), "Keys: 3");
        assert_eq!(h.text_of("badge-counter"), "Counter: 1");
        assert_eq!(h.text_of("badge-last-op"), "Batch Seeded");
    }
}

#[test]
fn clear_storage_namespace_loops_past_256_key_scan_cap() {
    let mem = MemoryStorage::new();
    for i in 0..300u32 {
        let key = format!("bulk_key_{i:04}");
        mem.put(STORAGE_NAMESPACE, key.as_bytes(), b"v").unwrap();
    }
    let deleted = clear_storage_namespace(&mem).expect("clear all 300 keys");
    assert_eq!(deleted, 300);
    assert!(
        mem.scan_prefix(STORAGE_NAMESPACE, b"", 256)
            .unwrap()
            .is_empty(),
        "namespace must have 0 keys left after looped clear"
    );
}

#[test]
fn corrupt_wal_surfaces_error_in_ui_without_panicking() {
    let dir = TempDirGuard::new("corrupt-wal");
    let wal_path = dir
        .0
        .join(format!("{STORAGE_NAMESPACE}.{STORAGE_WAL_FILE_EXT}"));
    std::fs::write(&wal_path, b"BAD_MAGIC_HEADER_CORRUPT").expect("write corrupt WAL");

    let native: Arc<dyn StorageBackend> = Arc::new(NativeStorage::with_root_dir(&dir.0));
    let h = StorageHarness::mount(native);
    assert_eq!(h.text_of("badge-key-count"), "Keys: 0");
    let status = h.text_of("storage-status-readout");
    assert!(
        status.contains("corrupt storage WAL log"),
        "expected corrupt WAL status readout, got: {status}"
    );
}

#[test]
fn batch_atomicity_and_real_disk_wal_compaction_shrinks_log_and_preserves_keys() {
    let dir = TempDirGuard::new("disk-compact");
    let native = Arc::new(NativeStorage::with_root_dir(&dir.0));

    // 1. Atomic batch failure: invalid empty key rejects entire batch without applying earlier Put.
    native
        .put(STORAGE_NAMESPACE, KEY_THEME_PREF.as_bytes(), b"initial")
        .unwrap();
    let bad_batch = [
        StorageWriteOp::Put {
            key: KEY_THEME_PREF.as_bytes().to_vec(),
            value: b"should-not-commit".to_vec(),
        },
        StorageWriteOp::Put {
            key: Vec::new(),
            value: b"invalid-empty-key".to_vec(),
        },
    ];
    assert!(matches!(
        native.commit_batch(STORAGE_NAMESPACE, &bad_batch),
        Err(StorageError::InvalidArg(_))
    ));
    assert_eq!(
        native
            .get(STORAGE_NAMESPACE, KEY_THEME_PREF.as_bytes())
            .unwrap()
            .as_deref(),
        Some(b"initial".as_slice()),
        "failed commit_batch must leave prior keys completely untouched"
    );

    // 2. Append redundant overwrites on disk so WAL grows, then compact via UI button.
    let mut h = StorageHarness::mount(Arc::clone(&native) as Arc<dyn StorageBackend>);
    for _ in 0..12 {
        h.press("action-save-theme");
        h.press("action-inc-counter");
    }
    let wal_path = dir
        .0
        .join(format!("{STORAGE_NAMESPACE}.{STORAGE_WAL_FILE_EXT}"));
    let size_before = std::fs::metadata(&wal_path).expect("wal before").len();

    h.press("action-compact");
    assert_eq!(h.text_of("badge-last-op"), "Compacted");
    let size_after = std::fs::metadata(&wal_path).expect("wal after").len();
    assert!(
        size_after < size_before,
        "disk WAL compaction must shrink file ({size_after} < {size_before})"
    );
    drop(h);

    // 3. Reopen fresh NativeStorage from compacted WAL file and confirm all live keys survived.
    let reopened = NativeStorage::with_root_dir(&dir.0);
    assert_eq!(
        reopened
            .get(STORAGE_NAMESPACE, KEY_COUNTER_BYTES.as_bytes())
            .unwrap()
            .as_deref()
            .and_then(decode_counter_bytes),
        Some(12)
    );
}
