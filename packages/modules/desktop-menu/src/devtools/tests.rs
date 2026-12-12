use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_engine::devtools::{
    DevToolsPlugin, PluginInspectContext, PluginSurfaceFrame, PluginUiEvent, PluginValue,
};
use nativeview_engine::Viewport;
use nativeview_reactive::{LocalSignal, ScopeId};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{DebugId, TextContent};
use nativeview_view::devtools::PluginSurfaceView;
use nativeview_view::ReactiveSurface;

use super::*;
use crate::{
    DesktopMenuBackend, DesktopMenuEvent, MemoryDesktopMenu, MenuBuilder, MenuEventSource,
    PredefinedMenuRole, TrayIconSpec,
};

fn store_texts(store: &NodeStore) -> Vec<String> {
    store
        .live_nodes()
        .filter_map(|id| store.try_row::<TextContent>(id).map(|t| t.text().to_owned()))
        .collect()
}

fn find_by_test_id(store: &NodeStore, tid: &str) -> Option<nativeview_abi::NodeId> {
    store
        .live_nodes()
        .find(|&id| store.try_row::<DebugId>(id).is_some_and(|d| d.test_id() == tid))
}

fn build_demo_backend() -> Arc<MemoryDesktopMenu> {
    let mem = Arc::new(MemoryDesktopMenu::new());
    let app_tree = MenuBuilder::new()
        .submenu(1, "File", |m| {
            m.action(10, "Save", "CmdOrCtrl+S")
                .action_enabled(11, "Revert", "", false)
                .checkbox(12, "Auto Save", "", true)
                .separator(13)
                .predefined(14, PredefinedMenuRole::Quit)
        })
        .build()
        .expect("valid app menu");
    mem.set_app_menu(app_tree.into_items()).unwrap();

    let tray_tree = MenuBuilder::new()
        .action(20, "Open Dashboard", "")
        .build()
        .expect("valid tray menu");
    mem.set_tray_icon(TrayIconSpec {
        tray_id: 1,
        title: "NV".into(),
        tooltip: "NativeView Status".into(),
        accessible_label: "NativeView".into(),
        icon_frames: vec![],
        is_template: true,
        visible: true,
        menu_on_left_click: false,
        menu_items: tray_tree.into_items(),
    })
    .unwrap();
    mem
}

#[test]
fn headless_list_items_trigger_item_and_clear_log() {
    let mem = build_demo_backend();
    let rec = DesktopMenuDevToolsRecorder::from_memory(Arc::clone(&mem));
    let fired: Arc<Mutex<Vec<DesktopMenuEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let fired_cb = Arc::clone(&fired);
    rec.set_on_trigger(move |ev| {
        fired_cb.lock().unwrap().push(ev);
    });

    let mut plugin = desktop_menu_devtools_plugin(rec.clone());
    let meta = plugin.meta();
    assert_eq!(meta.id, "nv.desktop_menu");
    assert_eq!(meta.title, "Menus & Tray");
    assert_eq!(meta.category, "os");
    assert!(meta.has_ui);
    assert!(!meta.has_node_inspector);

    let store = NodeStore::new();
    let ctx = PluginInspectContext {
        store: &store,
        viewport: Viewport::default(),
        selected_node: None,
        dark_mode: true,
    };

    let listed = plugin.invoke("list_items", &[], &ctx).expect("list_items");
    assert_eq!(listed.get("count"), Some(&PluginValue::Int(7)));

    // Triggering a valid app menu action fires the real callback and logs the event.
    let res = plugin
        .invoke("trigger_item", &[("id".into(), PluginValue::Int(10))], &ctx)
        .expect("trigger Save");
    assert_eq!(res.get("triggered"), Some(&PluginValue::Bool(true)));
    assert_eq!(res.get("label"), Some(&PluginValue::str("Save")));
    assert_eq!(res.get("source"), Some(&PluginValue::str("app_menu")));

    // Triggering a tray menu item resolves to tray_menu source.
    let tray_res = plugin
        .invoke("trigger_item", &[("id".into(), PluginValue::Int(20))], &ctx)
        .expect("trigger tray action");
    assert_eq!(tray_res.get("source"), Some(&PluginValue::str("tray_menu")));

    // Disabled item, separator, and unknown item are cleanly rejected.
    assert!(plugin
        .invoke("trigger_item", &[("id".into(), PluginValue::Int(11))], &ctx)
        .is_err());
    assert!(plugin
        .invoke("trigger_item", &[("id".into(), PluginValue::Int(13))], &ctx)
        .is_err());
    assert!(plugin
        .invoke("trigger_item", &[("id".into(), PluginValue::Int(999))], &ctx)
        .is_err());

    let events = fired.lock().unwrap();
    assert_eq!(
        *events,
        vec![
            DesktopMenuEvent::MenuAction {
                source: MenuEventSource::AppMenuBar,
                surface_id: 0,
                item_id: 10,
            },
            DesktopMenuEvent::MenuAction {
                source: MenuEventSource::TrayMenu,
                surface_id: 1,
                item_id: 20,
            },
        ]
    );
    drop(events);

    let snap = plugin.snapshot(&ctx);
    assert_eq!(
        snap.get("counts").and_then(|c| c.get("log_entries")),
        Some(&PluginValue::Int(2))
    );

    plugin.invoke("clear_log", &[], &ctx).expect("clear_log");
    assert!(rec.log().is_empty());
}

#[test]
fn surface_roundtrip_one_click_trigger_and_clear_log() {
    let mem = build_demo_backend();
    let rec = DesktopMenuDevToolsRecorder::from_memory(Arc::clone(&mem));
    let fired: Arc<Mutex<Vec<DesktopMenuEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let fired_cb = Arc::clone(&fired);
    rec.set_on_trigger(move |ev| {
        fired_cb.lock().unwrap().push(ev);
    });

    let mut plugin = desktop_menu_devtools_plugin(rec.clone());
    let inspected = NodeStore::new();
    let pctx = PluginInspectContext {
        store: &inspected,
        viewport: Viewport::default(),
        selected_node: None,
        dark_mode: true,
    };

    let frame0 = plugin.mount_ui(&pctx).expect("mount_ui");
    let pending_ev: Rc<RefCell<Option<PluginUiEvent>>> = Rc::new(RefCell::new(None));
    let ev_sink = Rc::clone(&pending_ev);
    let frame_slot: Rc<Cell<Option<LocalSignal<Option<PluginSurfaceFrame>>>>> =
        Rc::new(Cell::new(None));
    let frame_slot_init = Rc::clone(&frame_slot);

    let mut host = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
        let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(frame0));
        frame_slot_init.set(Some(sig));
        PluginSurfaceView::new("menu-plugin-host", sig, move |ev| {
            *ev_sink.borrow_mut() = Some(ev);
        })
    });
    host.reconcile(FrameId(1));

    let texts = store_texts(host.store());
    assert!(texts.iter().any(|t| t == "Save (#10)"), "texts: {texts:?}");
    assert!(texts.iter().any(|t| t == "CmdOrCtrl+S"), "accelerator must show: {texts:?}");
    assert!(texts.iter().any(|t| t == "CHECKED"), "checked state must show: {texts:?}");
    assert!(texts.iter().any(|t| t == "DISABLED"), "disabled state must show: {texts:?}");

    // Disabled item #11 must not have a Trigger button.
    assert!(find_by_test_id(host.store(), "menu-trigger-11").is_none());

    // Click 1-click Trigger button for Save (#10).
    let trigger_btn = find_by_test_id(host.store(), "menu-trigger-10").expect("trigger #10");
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::from_raw_or_null(1), trigger_btn, TimestampUs(10), 4.0, 4.0);
    host.dispatch_events(batch.as_validated());

    let ev = pending_ev.borrow_mut().take().expect("forwarded trigger click");
    let delta = plugin.dispatch_ui_event(&ev, &pctx).expect("trigger delta");
    host.run_in_runtime(|| frame_slot.get().unwrap().set(Some(delta)));
    host.reconcile(FrameId(2));

    assert_eq!(fired.lock().unwrap().len(), 1);
    let after_trigger = store_texts(host.store());
    assert!(
        after_trigger.iter().any(|t| t == "#1 Save (id=10)"),
        "activation log must update live: {after_trigger:?}"
    );

    // Click Clear Log button.
    let clear_btn = find_by_test_id(host.store(), "menu-clear-log").expect("clear btn");
    let mut batch2 = EventBatchBuf::new();
    batch2.push_press(SurfaceId::from_raw_or_null(1), clear_btn, TimestampUs(20), 4.0, 4.0);
    host.dispatch_events(batch2.as_validated());

    let ev2 = pending_ev.borrow_mut().take().expect("forwarded clear click");
    let delta2 = plugin.dispatch_ui_event(&ev2, &pctx).expect("clear delta");
    host.run_in_runtime(|| frame_slot.get().unwrap().set(Some(delta2)));
    host.reconcile(FrameId(3));

    assert!(rec.log().is_empty());
    let after_clear = store_texts(host.store());
    assert!(
        after_clear
            .iter()
            .any(|t| t == "No menu or tray activations recorded."),
        "empty log state expected: {after_clear:?}"
    );
}
