mod common;

use std::path::Path;
use std::sync::Arc;

use common::unique_test_dir;
use nativeview_storage::{STORAGE_WAL_FILE_EXT, StorageBackend, StorageError};
use nativeview_storage_web::{DriverError, KeyValueDriver, LocalStorageBackend, MemoryKeyValueDriver};
use nativeview_studio_workspace_app::{
    ActiveView, KV_KEY_ACTIVE_VIEW, KV_KEY_GENERATION, KV_KEY_SCHEMA_VERSION, KV_KEY_STATE_BLOB,
    KV_META_NAMESPACE, KvWorkspaceStore, PersistError, STUDIO_BROWSER_STORAGE_NAMESPACE,
    WorkspaceState, WorkspaceStore, namespace_from_path,
};

struct SharedDriver(Arc<MemoryKeyValueDriver>);

impl KeyValueDriver for SharedDriver {
    fn is_available(&self) -> Result<(), DriverError> {
        self.0.is_available()
    }

    fn get_item(&self, key: &str) -> Result<Option<String>, DriverError> {
        self.0.get_item(key)
    }

    fn set_item(&self, key: &str, value: &str) -> Result<(), DriverError> {
        self.0.set_item(key, value)
    }

    fn remove_item(&self, key: &str) -> Result<(), DriverError> {
        self.0.remove_item(key)
    }

    fn keys_with_prefix(&self, prefix: &str) -> Result<Vec<String>, DriverError> {
        self.0.keys_with_prefix(prefix)
    }
}

#[test]
fn studio_dogfoods_native_storage_wal_and_browser_kv_workspace_store() {
    // 1. Native WorkspaceStore dogfoods `nativeview-storage` WAL (`studio_meta.nvwal`) on disk.
    let dir = unique_test_dir("storage-wal-meta");
    let wal_path = dir.join(format!("{KV_META_NAMESPACE}.{STORAGE_WAL_FILE_EXT}"));
    {
        let mut store = WorkspaceStore::open(&dir).expect("open native store");
        let mut state = store.initial_state().clone();
        state.select_view(ActiveView::Docs);
        let out = store.save(&state).expect("save state + WAL meta");
        assert!(wal_path.exists(), "expected {wal_path:?} WAL file on disk");
        assert_eq!(
            store.meta_get(KV_KEY_ACTIVE_VIEW).unwrap().as_deref(),
            Some(b"Workspace Docs".as_slice())
        );
        assert_eq!(
            store.meta_get(KV_KEY_GENERATION).unwrap().as_deref(),
            Some(out.generation.to_le_bytes().as_slice())
        );
        store.meta_put(b"meta/custom_tag", b"wave-3.3").unwrap();
        let meta_entries = store.meta_scan_prefix(b"meta/", 16).unwrap();
        assert!(meta_entries.len() >= 5);
    }
    // Cold reopen restores custom & standard WAL metadata.
    {
        let mut reopened = WorkspaceStore::open(&dir).expect("reopen native store");
        assert_eq!(
            reopened.meta_get(b"meta/custom_tag").unwrap().as_deref(),
            Some(b"wave-3.3".as_slice())
        );
        reopened.reset().expect("reset native store");
        assert_eq!(reopened.meta_get(KV_KEY_ACTIVE_VIEW).unwrap(), None);
    }
    let _ = std::fs::remove_dir_all(&dir);

    // 2. Shared KvWorkspaceStore over LocalStorageBackend<MemoryKeyValueDriver> (exact wasm32 path).
    let shared_driver = Arc::new(MemoryKeyValueDriver::new());
    assert_eq!(
        namespace_from_path(Path::new("/tmp/studio-demo")),
        "studio-demo"
    );

    let ns = STUDIO_BROWSER_STORAGE_NAMESPACE;
    let mut saved_state = WorkspaceState::default();
    saved_state.select_view(ActiveView::Metrics);
    assert!(saved_state.create_custom_task("Persist in browser localStorage"));

    {
        let backend = LocalStorageBackend::with_driver(SharedDriver(Arc::clone(&shared_driver)));
        let mut kv_store = KvWorkspaceStore::open_with_backend(backend, ns, ns).unwrap();
        assert!(kv_store.is_enabled());
        assert!(!kv_store.recovery_stats().loaded_from_disk);
        let outcome = kv_store.save(&saved_state).unwrap();
        assert_eq!(outcome.generation, 1);
        assert!(outcome.byte_len.0 > 24);
    }
    // Cold reload from browser localStorage restores exact state + generation.
    {
        let backend = LocalStorageBackend::with_driver(SharedDriver(Arc::clone(&shared_driver)));
        let mut kv_store = KvWorkspaceStore::open_with_backend(backend, ns, ns).unwrap();
        assert!(kv_store.recovery_stats().loaded_from_disk);
        assert_eq!(kv_store.generation(), 1);
        assert_eq!(kv_store.initial_state(), &saved_state);
        assert_eq!(kv_store.load_state().unwrap(), saved_state);

        // Quota exceeded mid-save rolls back cleanly without corrupting persisted generation 1.
        shared_driver.set_quota_bytes(Some(128));
        let mut bigger = saved_state.clone();
        bigger.select_view(ActiveView::Docs);
        let err = kv_store.save(&bigger).unwrap_err();
        assert!(matches!(
            err,
            PersistError::Storage(StorageError::QuotaExceeded(_))
        ));
        shared_driver.set_quota_bytes(None);
        assert_eq!(kv_store.generation(), 1);
        assert_eq!(kv_store.load_state().unwrap(), saved_state);

        // Future schema rejection without clobbering.
        kv_store
            .backend()
            .put(ns, KV_KEY_SCHEMA_VERSION, &99u32.to_le_bytes())
            .unwrap();
    }
    {
        let backend = LocalStorageBackend::with_driver(SharedDriver(Arc::clone(&shared_driver)));
        let err = KvWorkspaceStore::open_with_backend(backend, ns, ns)
            .err()
            .expect("v99 mismatch");
        assert!(matches!(
            err,
            PersistError::Persistence(nativeview_engine::PersistenceError::SchemaMismatch {
                actual: 99,
                ..
            })
        ));
    }
    // Older schema (v2 < v4) rotates to `workspace/state.v2` and stays active.
    {
        let backend = LocalStorageBackend::with_driver(SharedDriver(Arc::clone(&shared_driver)));
        backend
            .put(ns, KV_KEY_SCHEMA_VERSION, &2u32.to_le_bytes())
            .unwrap();
        backend.put(ns, KV_KEY_STATE_BLOB, b"legacy-v2").unwrap();
        let kv_store = KvWorkspaceStore::open_with_backend(backend, ns, ns).unwrap();
        assert_eq!(kv_store.recovery_stats().rotated_from_older_schema, Some(2));
        assert_eq!(
            kv_store.meta_get(b"workspace/state.v2").unwrap().as_deref(),
            Some(b"legacy-v2".as_slice())
        );
    }
    // Corrupt state blob recovery quarantines corrupt bytes and resets cleanly.
    {
        let backend = LocalStorageBackend::with_driver(SharedDriver(Arc::clone(&shared_driver)));
        backend
            .put(ns, KV_KEY_SCHEMA_VERSION, &4u32.to_le_bytes())
            .unwrap();
        backend.put(ns, KV_KEY_STATE_BLOB, b"CORRUPT").unwrap();
        let kv_store = KvWorkspaceStore::open_with_backend(backend, ns, ns).unwrap();
        assert!(kv_store.recovery_stats().recovered_from_corrupt);
        assert_eq!(kv_store.initial_state(), &WorkspaceState::default());
        assert_eq!(
            kv_store
                .meta_get(b"workspace/state.corrupt")
                .unwrap()
                .as_deref(),
            Some(b"CORRUPT".as_slice())
        );
    }
    // Unavailable browser localStorage surfaces typed StorageError::Unavailable.
    shared_driver.set_unavailable(Some("SecurityError".into()));
    {
        let backend = LocalStorageBackend::with_driver(SharedDriver(Arc::clone(&shared_driver)));
        let err = KvWorkspaceStore::open_with_backend(backend, ns, ns)
            .err()
            .expect("unavailable");
        assert!(matches!(
            err,
            PersistError::Storage(StorageError::Unavailable(_))
        ));
    }
}
