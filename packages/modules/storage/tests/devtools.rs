#![cfg(feature = "devtools")]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_engine::devtools::{
    DevToolsPlugin, PluginInspectContext, PluginSurfaceFrame, PluginUiEvent, PluginValue,
};
use nativeview_engine::Viewport;
use nativeview_reactive::{LocalSignal, ScopeId};
use nativeview_storage::{
    storage_devtools_plugin, KvStore, KvStoreManager, MemoryStorage, StorageBackend,
    StorageDevToolsTarget, STORAGE_DEVTOOLS_PLUGIN_ID,
};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{DebugId, TextContent};
use nativeview_view::devtools::PluginSurfaceView;
use nativeview_view::ReactiveSurface;

struct MirroredPluginHarness {
    inspected: NodeStore,
    host: ReactiveSurface,
    frame_sig: LocalSignal<Option<PluginSurfaceFrame>>,
    pending_ev: Rc<RefCell<Option<PluginUiEvent>>>,
    frame_no: u64,
}

impl MirroredPluginHarness {
    fn mount(plugin: &mut dyn DevToolsPlugin) -> Self {
        let inspected = NodeStore::new();
        let pctx = PluginInspectContext {
            store: &inspected,
            viewport: Viewport::default(),
            selected_node: None,
            dark_mode: true,
        };
        let frame0 = plugin.mount_ui(&pctx).expect("mount_ui must emit Frame 0");
        assert!(frame0.reset);
        assert!(!frame0.nv02_bytes.is_empty());

        let pending_ev: Rc<RefCell<Option<PluginUiEvent>>> = Rc::new(RefCell::new(None));
        let ev_sink = Rc::clone(&pending_ev);
        let frame_slot: Rc<Cell<Option<LocalSignal<Option<PluginSurfaceFrame>>>>> =
            Rc::new(Cell::new(None));
        let frame_slot_init = Rc::clone(&frame_slot);

        let mut host = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
            let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(frame0));
            frame_slot_init.set(Some(sig));
            PluginSurfaceView::new("storage-plugin-host", sig, move |ev| {
                *ev_sink.borrow_mut() = Some(ev);
            })
        });
        host.reconcile(FrameId(1));

        Self {
            inspected,
            host,
            frame_sig: frame_slot.get().expect("frame signal initialized"),
            pending_ev,
            frame_no: 1,
        }
    }

    fn pctx(&self) -> PluginInspectContext<'_> {
        PluginInspectContext {
            store: &self.inspected,
            viewport: Viewport::default(),
            selected_node: None,
            dark_mode: true,
        }
    }

    fn all_texts(&self) -> Vec<String> {
        self.host
            .store()
            .live_nodes()
            .filter_map(|id| {
                self.host
                    .store()
                    .try_row::<TextContent>(id)
                    .map(|t| t.text().to_owned())
            })
            .collect()
    }

    fn has_text_containing(&self, needle: &str) -> bool {
        self.all_texts().iter().any(|t| t.contains(needle))
    }

    fn click_test_id(&mut self, plugin: &mut dyn DevToolsPlugin, test_id: &str) {
        let local_id = self
            .host
            .store()
            .live_nodes()
            .find(|&id| {
                self.host
                    .store()
                    .try_row::<DebugId>(id)
                    .is_some_and(|d| d.test_id() == test_id)
            })
            .expect("mirrored test_id must exist");

        let mut batch = EventBatchBuf::new();
        batch.push_press(
            SurfaceId::from_raw_or_null(1),
            local_id,
            TimestampUs(self.frame_no * 16_666),
            4.0,
            4.0,
        );
        self.host.dispatch_events(batch.as_validated());

        let forwarded = self
            .pending_ev
            .borrow_mut()
            .take()
            .expect("click must emit PluginUiEvent");
        let delta = plugin
            .dispatch_ui_event(&forwarded, &self.pctx())
            .expect("dispatch_ui_event must emit NV02 delta");
        assert!(!delta.reset);
        self.apply_frame(delta);
    }

    fn poll(&mut self, plugin: &mut dyn DevToolsPlugin) {
        let frame = plugin
            .poll_ui(&self.pctx())
            .expect("poll_ui must return frame");
        self.apply_frame(frame);
    }

    fn apply_frame(&mut self, frame: PluginSurfaceFrame) {
        self.frame_no += 1;
        let sig = self.frame_sig;
        self.host.run_in_runtime(|| {
            sig.set(Some(frame));
        });
        self.host.reconcile(FrameId(self.frame_no));
    }
}

#[test]
fn storage_plugin_headless_snapshot_and_actions_cover_crud_prefix_compact_clear() {
    let mgr = Arc::new(Mutex::new(KvStoreManager::in_memory()));
    {
        let mut g = mgr.lock().unwrap();
        let settings = g.get_or_open("settings").unwrap();
        settings.put(b"theme", b"dark").unwrap();
        settings.put(b"ui.scale", b"1.25").unwrap();
        settings.put(&[0x00, 0xFF, 0x42], &[0xDE, 0xAD, 0xBE, 0xEF]).unwrap();
        let cache = g.get_or_open("cache").unwrap();
        cache.put(b"user:1", b"alice").unwrap();
    }

    let mut plugin = storage_devtools_plugin(Arc::clone(&mgr));
    let meta = plugin.meta();
    assert_eq!(meta.id, STORAGE_DEVTOOLS_PLUGIN_ID);
    assert_eq!(meta.title, "Storage");
    assert_eq!(meta.category, "state");
    assert!(meta.has_ui);
    let action_names: Vec<&str> = meta.actions.iter().map(|a| a.name.as_str()).collect();
    for required in ["get", "put", "delete", "clear", "list_keys", "compact"] {
        assert!(action_names.contains(&required), "missing action `{required}`");
    }

    let inspected = NodeStore::new();
    let pctx = PluginInspectContext {
        store: &inspected,
        viewport: Viewport::default(),
        selected_node: None,
        dark_mode: true,
    };

    let snap = plugin.snapshot(&pctx);
    assert_eq!(snap.get("total_namespaces").and_then(PluginValue::as_i64), Some(2));
    assert_eq!(snap.get("total_keys").and_then(PluginValue::as_i64), Some(4));
    assert!(snap.get("wal_bytes").and_then(PluginValue::as_i64).unwrap() > 0);

    // Binary key + value formatted as hex preview.
    let entries = match snap.get("entries") {
        Some(PluginValue::List(list)) => list,
        other => {
            assert!(matches!(other, Some(PluginValue::List(_))), "entries must be a list");
            unreachable!()
        }
    };
    assert!(entries.iter().any(|e| {
        e.get("key").and_then(PluginValue::as_str) == Some("0x00ff42")
            && e.get("value_preview").and_then(PluginValue::as_str) == Some("0xdeadbeef")
            && e.get("key_utf8").and_then(PluginValue::as_bool) == Some(false)
    }));

    // Headless put -> get -> list_keys(prefix) -> delete -> compact -> clear.
    let put_res = plugin
        .invoke(
            "put",
            &[
                ("namespace".into(), PluginValue::str("settings")),
                ("key".into(), PluginValue::str("ui.font")),
                ("value".into(), PluginValue::str("Inter")),
            ],
            &pctx,
        )
        .unwrap();
    assert_eq!(put_res.get("ok").and_then(PluginValue::as_bool), Some(true));

    let get_res = plugin
        .invoke(
            "get",
            &[
                ("namespace".into(), PluginValue::str("settings")),
                ("key".into(), PluginValue::str("ui.font")),
            ],
            &pctx,
        )
        .unwrap();
    assert_eq!(get_res.get("found").and_then(PluginValue::as_bool), Some(true));
    assert_eq!(
        get_res.get("value_utf8").and_then(PluginValue::as_str),
        Some("Inter")
    );

    let list_res = plugin
        .invoke(
            "list_keys",
            &[
                ("namespace".into(), PluginValue::str("settings")),
                ("prefix".into(), PluginValue::str("ui.")),
            ],
            &pctx,
        )
        .unwrap();
    assert_eq!(list_res.get("count").and_then(PluginValue::as_i64), Some(2));

    let del_res = plugin
        .invoke(
            "delete",
            &[
                ("namespace".into(), PluginValue::str("settings")),
                ("key".into(), PluginValue::str("ui.font")),
            ],
            &pctx,
        )
        .unwrap();
    assert_eq!(del_res.get("deleted").and_then(PluginValue::as_bool), Some(true));

    let compact_res = plugin
        .invoke(
            "compact",
            &[("namespace".into(), PluginValue::str("settings"))],
            &pctx,
        )
        .unwrap();
    let before = compact_res.get("bytes_before").and_then(PluginValue::as_i64).unwrap();
    let after = compact_res.get("bytes_after").and_then(PluginValue::as_i64).unwrap();
    assert!(after <= before, "compaction must not grow WAL ({before} -> {after})");

    let clear_res = plugin
        .invoke(
            "clear",
            &[("namespace".into(), PluginValue::str("cache"))],
            &pctx,
        )
        .unwrap();
    assert_eq!(clear_res.get("cleared_keys").and_then(PluginValue::as_i64), Some(1));
    assert!(mgr.lock().unwrap().get_or_open("cache").unwrap().get(b"user:1").unwrap().is_none());

    // Error handling: missing required key parameter.
    assert!(plugin.invoke("get", &[], &pctx).is_err());
    assert!(plugin.invoke("nonexistent", &[], &pctx).is_err());
}

#[test]
fn storage_plugin_ui_roundtrip_filter_delete_compact_and_clear_via_mirrored_clicks() {
    let mgr = Arc::new(Mutex::new(KvStoreManager::in_memory()));
    {
        let mut g = mgr.lock().unwrap();
        let prefs = g.get_or_open("prefs").unwrap();
        prefs.put(b"alpha", b"one").unwrap();
        prefs.put(b"beta", b"two").unwrap();
        let cache = g.get_or_open("cache").unwrap();
        cache.put(b"item", b"cached-value").unwrap();
    }

    let mut plugin = storage_devtools_plugin(Arc::clone(&mgr));
    let mut harness = MirroredPluginHarness::mount(&mut plugin);

    assert!(harness.has_text_containing("Namespaces: 2"));
    assert!(harness.has_text_containing("Keys: 3"));
    assert!(harness.has_text_containing("WAL:"));
    assert!(harness.has_text_containing("alpha"));
    assert!(harness.has_text_containing("cached-value"));

    // Filter to `prefs` namespace via chip click -> `cached-value` disappears, `alpha`/`beta` remain.
    harness.click_test_id(&mut plugin, "nv-dt-storage-ns-prefs");
    assert!(harness.has_text_containing("Entries — prefs (2)"));
    assert!(harness.has_text_containing("alpha"));
    assert!(!harness.has_text_containing("cached-value"));

    // Click 1-click Delete on row 0 (`alpha`) -> mutates underlying KvStore!
    harness.click_test_id(&mut plugin, "nv-dt-storage-del-0");
    assert!(mgr.lock().unwrap().get_or_open("prefs").unwrap().get(b"alpha").unwrap().is_none());
    assert!(harness.has_text_containing("Keys: 2"));
    assert!(harness.has_text_containing("Deleted `alpha`"));

    // Click Compact button -> compacts `prefs` WAL and displays status.
    harness.click_test_id(&mut plugin, "nv-dt-storage-compact");
    assert!(harness.has_text_containing("Compacted 1 ns"));

    // Click Clear Namespace button -> deletes remaining key `beta` in `prefs` while keeping `cache` intact!
    harness.click_test_id(&mut plugin, "nv-dt-storage-clear");
    assert!(mgr.lock().unwrap().get_or_open("prefs").unwrap().get(b"beta").unwrap().is_none());
    assert_eq!(
        mgr.lock().unwrap().get_or_open("cache").unwrap().get(b"item").unwrap().as_deref(),
        Some(b"cached-value".as_slice())
    );
    assert!(harness.has_text_containing("Cleared 1 keys in `prefs`"));

    // External mutation + poll_ui updates UI cleanly.
    mgr.lock().unwrap().get_or_open("prefs").unwrap().put(b"gamma", b"fresh").unwrap();
    harness.poll(&mut plugin);
    assert!(harness.has_text_containing("gamma"));
    assert!(harness.has_text_containing("fresh"));
}

#[test]
fn storage_plugin_works_with_single_kvstore_and_generic_storage_backend() {
    // 1. Single KvStore target
    let store = Arc::new(Mutex::new(KvStore::in_memory()));
    store.lock().unwrap().put(b"k", b"v").unwrap();
    let mut p1 = storage_devtools_plugin(Arc::clone(&store));
    let inspected = NodeStore::new();
    let pctx = PluginInspectContext {
        store: &inspected,
        viewport: Viewport::default(),
        selected_node: None,
        dark_mode: false,
    };
    let snap1 = p1.snapshot(&pctx);
    assert_eq!(snap1.get("total_keys").and_then(PluginValue::as_i64), Some(1));

    // 2. Generic StorageBackend target (MemoryStorage)
    let mem = Arc::new(MemoryStorage::new());
    mem.put("app", b"hello", b"world").unwrap();
    let mut p2 = storage_devtools_plugin(StorageDevToolsTarget::backend(Arc::clone(&mem), ["app"]));
    let snap2 = p2.snapshot(&pctx);
    assert_eq!(snap2.get("total_keys").and_then(PluginValue::as_i64), Some(1));
    assert_eq!(snap2.get("wal_bytes"), Some(&PluginValue::Null));

    // Headless put into a new namespace auto-tracks that namespace.
    p2.invoke(
        "put",
        &[
            ("namespace".into(), PluginValue::str("extra")),
            ("key".into(), PluginValue::str("flag")),
            ("value".into(), PluginValue::str("true")),
        ],
        &pctx,
    )
    .unwrap();
    let snap2_after = p2.snapshot(&pctx);
    assert_eq!(snap2_after.get("total_namespaces").and_then(PluginValue::as_i64), Some(2));
    assert_eq!(snap2_after.get("total_keys").and_then(PluginValue::as_i64), Some(2));
}
