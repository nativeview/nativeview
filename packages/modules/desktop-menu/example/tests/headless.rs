//! Native headless verification of `DesktopMenuShowcaseApp` driving real `ReactiveRuntimeApp` +
//! `DirectDesktopMenuClient` over `DesktopMenuDesktopBridge` (`MemoryDesktopMenu`) and
//! `HeadlessBackend`.
#![cfg(not(target_arch = "wasm32"))]

use std::sync::{Arc, Mutex};

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_desktop_menu::{BarEdge, MemoryDesktopMenu, TrayAnchorRect};
use nativeview_desktop_menu_showcase::create_desktop_menu_surface;
use nativeview_desktop_menu_showcase::desktop::{global_direct_host_env, DesktopMenuDesktopBridge};
use nativeview_desktop_menu_showcase::state::{
    ITEM_FILE_AUTOSAVE, ITEM_FILE_SAVE, SHOWCASE_TRAY_ID, SHOWCASE_WINDOW_SURFACE_ID,
};
use nativeview_engine::{AppFrame, RuntimeApp, StoreBackend, Viewport};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;

static HEADLESS_GLOBAL_OPS_LOCK: Mutex<()> = Mutex::new(());

struct DesktopMenuHarness {
    app: ReactiveRuntimeApp,
    _bridge: Option<DesktopMenuDesktopBridge>,
    memory: Arc<MemoryDesktopMenu>,
    headless: HeadlessBackend,
    changes_scratch: ChangeSet,
    frame: FrameId,
}

impl DesktopMenuHarness {
    fn new(bind_host: bool) -> Self {
        let memory = Arc::new(MemoryDesktopMenu::new());
        let mut app = ReactiveRuntimeApp::new(create_desktop_menu_surface());
        let bridge = if bind_host {
            let b = DesktopMenuDesktopBridge::try_with_backend(Arc::clone(&memory))
                .expect("DesktopMenuDesktopBridge must register global Direct-FFI ops cleanly");
            app.bind_direct_host(Some(global_direct_host_env()));
            Some(b)
        } else {
            None
        };

        let mut headless = HeadlessBackend::new();
        headless.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 800.0,
                height: 640.0,
                scale_factor: 1.0,
            },
        );

        let mut harness = Self {
            app,
            _bridge: bridge,
            memory,
            headless,
            changes_scratch: ChangeSet::default(),
            frame: FrameId::ZERO,
        };
        harness.commit();
        harness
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
        subtree_text(self.store(), id)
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

fn subtree_text(store: &NodeStore, id: NodeId) -> String {
    let mut out = String::new();
    if let Some(tc) = store.try_row::<TextContent>(id) {
        out.push_str(tc.text());
    }
    for &child in store.children(id) {
        out.push_str(&subtree_text(store, child));
    }
    out
}

#[test]
fn full_menu_patch_context_tray_anchor_and_accelerator_roundtrip() {
    let _guard = HEADLESS_GLOBAL_OPS_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut h = DesktopMenuHarness::new(true);

    // 1. Capabilities auto-probed on direct host bind.
    assert!(h.text_of("menu-caps-readout").contains("app_bar=yes"));
    assert!(h.text_of("menu-caps-readout").contains("tray=yes"));
    assert_eq!(h.text_of("badge-app-menu"), "Menu Items: 0");
    assert_eq!(h.text_of("badge-tray-status"), "Tray: Absent");

    // 2. Install app menu and window menu via MenuBuilder / MenuTree.
    h.press("action-set-app-menu");
    let app_items = h.memory.app_menu();
    assert_eq!(app_items.len(), 14);
    assert_eq!(h.text_of("badge-app-menu"), "Menu Items: 14");
    assert_eq!(h.text_of("badge-last-op"), "App Menu Set");

    h.press("action-set-window-menu");
    let win_items = h
        .memory
        .window_menu(SHOWCASE_WINDOW_SURFACE_ID)
        .expect("window menu installed");
    assert_eq!(win_items.len(), 3);
    assert!(h.text_of("menu-tree-readout").contains("window=3 items"));

    // 3. O(1) live item patches (checkbox + enabled).
    h.press("action-toggle-autosave");
    let autosave = h
        .memory
        .app_menu()
        .into_iter()
        .find(|item| item.id == ITEM_FILE_AUTOSAVE)
        .expect("autosave item");
    assert!(!autosave.checked);
    assert_eq!(autosave.label, "Auto-Save (Off)");
    assert!(h.text_of("menu-tree-readout").contains("autosave=false"));

    h.press("action-toggle-save-enabled");
    let save_item = h
        .memory
        .app_menu()
        .into_iter()
        .find(|item| item.id == ITEM_FILE_SAVE)
        .expect("save item");
    assert!(!save_item.enabled);
    assert!(h.text_of("menu-tree-readout").contains("save_enabled=false"));

    // 4. Context menu request.
    h.press("action-show-context");
    h.press("action-show-context");
    let ctx_reqs = h.memory.context_requests();
    assert_eq!(ctx_reqs.len(), 2);
    assert_eq!(ctx_reqs[0].request_id, 1);
    assert_eq!(ctx_reqs[1].request_id, 2);
    assert_eq!(ctx_reqs[1].items.len(), 4);
    assert_eq!(h.text_of("menu-context-readout"), "Context Popups Sent: 2");

    // 5. System tray lifecycle + custom anchor rect + removal.
    h.press("action-set-tray");
    let tray = h
        .memory
        .tray_icon(SHOWCASE_TRAY_ID)
        .expect("tray icon created");
    assert_eq!(tray.title, "NV Ready");
    assert_eq!(tray.icon_frames.len(), 1);
    assert_eq!(tray.icon_frames[0].rgba.len(), 64);
    assert_eq!(h.text_of("badge-tray-status"), "Tray: Active");
    assert!(h.text_of("menu-anchor-readout").contains("edge=Top"));

    h.memory.set_tray_anchor_rect(
        SHOWCASE_TRAY_ID,
        TrayAnchorRect {
            x: 1240.0,
            y: 4.0,
            width: 28.0,
            height: 24.0,
            scale_factor: 2.0,
            display_id: 2,
            bar_edge: BarEdge::Top,
            is_exact: true,
            reserved0: 0,
            reserved1: 0,
        },
    );
    h.press("action-query-anchor");
    assert_eq!(
        h.text_of("menu-anchor-readout"),
        "Anchor: (1240, 4) 28x24 @2.0x edge=Top exact=yes"
    );

    h.press("action-update-tray");
    assert_eq!(
        h.memory.tray_icon(SHOWCASE_TRAY_ID).unwrap().title,
        "NV Syncing"
    );
    h.press("action-update-tray");
    assert_eq!(
        h.memory.tray_icon(SHOWCASE_TRAY_ID).unwrap().title,
        "NV 3 Alerts"
    );
    // Third patch hides tray -> anchor rect becomes None & badge flips to Hidden.
    h.press("action-update-tray");
    assert!(!h.memory.tray_icon(SHOWCASE_TRAY_ID).unwrap().visible);
    assert_eq!(h.text_of("badge-tray-status"), "Tray: Hidden");
    assert_eq!(h.text_of("menu-anchor-readout"), "Anchor: (none)");

    h.press("action-remove-tray");
    assert_eq!(h.memory.tray_count(), 0);
    assert_eq!(h.text_of("badge-tray-status"), "Tray: Absent");

    // 6. Portable Accelerator parser, platform formatter, and key-event matcher.
    h.press("accel-palette");
    assert_eq!(
        h.text_of("menu-accel-readout"),
        "Accelerator: CmdOrCtrl+Shift+P -> ⇧⌘P [macOS] match=true reject_wrong_mod=true"
    );
    h.press("accel-platform-cycle");
    assert_eq!(
        h.text_of("menu-accel-readout"),
        "Accelerator: CmdOrCtrl+Shift+P -> Ctrl+Shift+P [Windows] match=true reject_wrong_mod=true"
    );
    h.press("accel-zoom-in");
    assert_eq!(
        h.text_of("menu-accel-readout"),
        "Accelerator: CmdOrCtrl++ -> Ctrl++ [Windows] match=true reject_wrong_mod=true"
    );
}

#[test]
fn unbound_host_reports_error_gracefully_without_panicking() {
    let _guard = HEADLESS_GLOBAL_OPS_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut h = DesktopMenuHarness::new(false);
    h.press("action-set-app-menu");
    assert_eq!(
        h.text_of("menu-status-readout"),
        "Status: DesktopMenu Direct-FFI host not bound"
    );
    assert_eq!(h.text_of("badge-app-menu"), "Menu Items: 0");
}

#[test]
fn patching_absent_menu_item_or_tray_surfaces_not_found_status() {
    let _guard = HEADLESS_GLOBAL_OPS_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut h = DesktopMenuHarness::new(true);

    // Patching Auto-Save before any app menu is installed returns NvModStatus::NotFound.
    h.press("action-toggle-autosave");
    assert_eq!(h.text_of("badge-last-op"), "Patch Auto-Save");
    assert_eq!(h.text_of("menu-status-readout"), "Status: NotFound");

    // Patching tray status before installing a tray icon returns NvModStatus::NotFound.
    h.press("action-update-tray");
    assert_eq!(h.text_of("badge-last-op"), "Update Tray Icon");
    assert_eq!(h.text_of("menu-status-readout"), "Status: NotFound");

    // Removing an uninstalled tray icon also surfaces NvModStatus::NotFound cleanly.
    h.press("action-remove-tray");
    assert_eq!(h.text_of("badge-last-op"), "Remove Tray");
    assert_eq!(h.text_of("menu-status-readout"), "Status: NotFound");

    // Cycling platform uses human-readable platform name in status readout.
    h.press("accel-platform-cycle");
    assert_eq!(
        h.text_of("menu-status-readout"),
        "Status: formatted accelerator for Windows"
    );
}
