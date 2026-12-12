#![cfg(feature = "devtools")]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_engine::devtools::{
    DevToolsPlugin, PluginInspectContext, PluginSurfaceFrame, PluginUiEvent, PluginValue,
};
use nativeview_engine::Viewport;
use nativeview_reactive::{LocalSignal, ScopeId};
use nativeview_secure_store::{
    secure_store_devtools_plugin, AuditedSecureStore, MemorySecureStore, SecureStoreBackend,
    SECURE_STORE_DEVTOOLS_PLUGIN_ID,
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
            PluginSurfaceView::new("sec-plugin-host", sig, move |ev| {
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
        self.frame_no += 1;
        let sig = self.frame_sig;
        self.host.run_in_runtime(|| {
            sig.set(Some(delta));
        });
        self.host.reconcile(FrameId(self.frame_no));
    }
}

#[test]
fn secure_store_plugin_masks_secrets_in_headless_snapshot_and_handles_actions() {
    let store = AuditedSecureStore::new(MemorySecureStore::new());
    store.set("com.example.auth", "refresh_token", b"tok_super_secret_123").unwrap();
    store.set("com.example.vault", "master_key", &[0xAA, 0xBB, 0xCC, 0xDD]).unwrap();
    let _ = store.get("com.example.auth", "refresh_token").unwrap();
    let _ = store.get("com.example.auth", "missing_key").unwrap();

    let mut plugin = secure_store_devtools_plugin(store.inspector());
    let meta = plugin.meta();
    assert_eq!(meta.id, SECURE_STORE_DEVTOOLS_PLUGIN_ID);
    assert_eq!(meta.title, "SecureStore");
    assert_eq!(meta.category, "state");
    assert!(meta.has_ui);
    let action_names: Vec<&str> = meta.actions.iter().map(|a| a.name.as_str()).collect();
    for required in ["list_keys", "delete", "clear_audit"] {
        assert!(action_names.contains(&required), "missing action `{required}`");
    }

    let inspected = NodeStore::new();
    let pctx = PluginInspectContext {
        store: &inspected,
        viewport: Viewport::default(),
        selected_node: None,
        dark_mode: true,
    };

    // Snapshot MUST mask values by default and NEVER contain plaintext secret!
    let snap = plugin.snapshot(&pctx);
    let debug_dump = format!("{snap:?}");
    assert!(!debug_dump.contains("tok_super_secret_123"), "snapshot leaked secret!");
    assert_eq!(snap.get("masked_by_default").and_then(PluginValue::as_bool), Some(true));
    assert_eq!(snap.get("total_keys").and_then(PluginValue::as_i64), Some(2));
    assert_eq!(snap.get("active_keys").and_then(PluginValue::as_i64), Some(2));
    assert_eq!(snap.get("audit_count").and_then(PluginValue::as_i64), Some(4));

    // list_keys with service filter
    let filtered = plugin
        .invoke(
            "list_keys",
            &[("service".into(), PluginValue::str("com.example.vault"))],
            &pctx,
        )
        .unwrap();
    assert_eq!(filtered.get("count").and_then(PluginValue::as_i64), Some(1));

    // delete action removes credential from backend and appends Delete audit log
    let del = plugin
        .invoke(
            "delete",
            &[
                ("service".into(), PluginValue::str("com.example.auth")),
                ("account".into(), PluginValue::str("refresh_token")),
            ],
            &pctx,
        )
        .unwrap();
    assert_eq!(del.get("deleted").and_then(PluginValue::as_bool), Some(true));
    assert_eq!(store.inner().get("com.example.auth", "refresh_token").unwrap(), None);

    // clear_audit empties audit log
    let cleared = plugin.invoke("clear_audit", &[], &pctx).unwrap();
    assert_eq!(cleared.get("cleared").and_then(PluginValue::as_i64), Some(5));
    let snap_after = plugin.snapshot(&pctx);
    assert_eq!(snap_after.get("audit_count").and_then(PluginValue::as_i64), Some(0));

    // Validation on missing args
    assert!(plugin.invoke("delete", &[], &pctx).is_err());
}

#[test]
fn secure_store_plugin_ui_roundtrip_masked_by_default_reveal_mask_delete_and_clear_audit() {
    let store = AuditedSecureStore::new(MemorySecureStore::new());
    store.set("com.example.auth", "api_key", b"sk_live_secret_xyz").unwrap();
    store.set("com.example.vault", "master", b"vault-key-32bytes").unwrap();

    let mut plugin = secure_store_devtools_plugin(store.clone());
    let mut harness = MirroredPluginHarness::mount(&mut plugin);

    // By default: secrets are MASKED — plaintext MUST NOT appear in mirrored NodeStore!
    assert!(harness.has_text_containing("MASKED"));
    assert!(harness.has_text_containing("••••••••"));
    assert!(!harness.has_text_containing("sk_live_secret_xyz"));
    assert!(!harness.has_text_containing("vault-key-32bytes"));

    // Click per-row Reveal on row 0 (`com.example.auth / api_key`): ONLY row 0 reveals!
    harness.click_test_id(&mut plugin, "nv-dt-sec-reveal-0");
    assert!(harness.has_text_containing("REVEALED"));
    assert!(harness.has_text_containing("sk_live_secret_xyz"));
    assert!(!harness.has_text_containing("vault-key-32bytes"));

    // Click row 0 Mask button again -> secret disappears from mirrored NodeStore!
    harness.click_test_id(&mut plugin, "nv-dt-sec-reveal-0");
    assert!(harness.has_text_containing("MASKED"));
    assert!(!harness.has_text_containing("sk_live_secret_xyz"));

    // Click global Reveal / Mask All toggle -> both secrets visible, then click again -> masked!
    harness.click_test_id(&mut plugin, "nv-dt-sec-toggle-reveal");
    assert!(harness.has_text_containing("sk_live_secret_xyz"));
    assert!(harness.has_text_containing("vault-key-32bytes"));
    harness.click_test_id(&mut plugin, "nv-dt-sec-toggle-reveal");
    assert!(!harness.has_text_containing("sk_live_secret_xyz"));
    assert!(!harness.has_text_containing("vault-key-32bytes"));

    // Click 1-click Delete on row 0 -> removes from backend & logs Delete audit entry.
    harness.click_test_id(&mut plugin, "nv-dt-sec-del-0");
    assert_eq!(store.inner().get("com.example.auth", "api_key").unwrap(), None);
    assert!(harness.has_text_containing("Deleted com.example.auth/api_key"));
    assert!(harness.has_text_containing("Active: 1/2"));

    // Click Clear Audit button -> empties audit log in UI.
    harness.click_test_id(&mut plugin, "nv-dt-sec-clear-audit");
    assert!(harness.has_text_containing("Audit: 0"));
    assert!(harness.has_text_containing("Audit log is empty."));
}

#[test]
fn secure_store_plugin_accepts_existing_arc_memory_secure_store() {
    let mem = Arc::new(MemorySecureStore::new());
    mem.set("svc", "tok", b"abc123").unwrap();
    let mut plugin = secure_store_devtools_plugin(Arc::clone(&mem));
    let inspected = NodeStore::new();
    let pctx = PluginInspectContext {
        store: &inspected,
        viewport: Viewport::default(),
        selected_node: None,
        dark_mode: false,
    };
    let snap = plugin.snapshot(&pctx);
    assert_eq!(snap.get("active_keys").and_then(PluginValue::as_i64), Some(1));
    assert!(!format!("{snap:?}").contains("abc123"));
}
