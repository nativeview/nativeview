#![cfg(all(feature = "devtools", feature = "builtin-fallback"))]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_engine::devtools::{
    DevToolsPlugin, PluginInspectContext, PluginSurfaceFrame, PluginUiEvent, PluginValue,
};
use nativeview_engine::Viewport;
use nativeview_i18n::{
    i18n_devtools_plugin_with_callback, BuiltinI18nBackend, LocaleId, MessageCatalog, Translator,
};
use nativeview_reactive::{LocalSignal, ScopeId};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{DebugId, TextContent};
use nativeview_view::devtools::PluginSurfaceView;
use nativeview_view::ReactiveSurface;

fn build_translator() -> Rc<RefCell<Translator<BuiltinI18nBackend>>> {
    let en = LocaleId::parse("en-US").expect("en-US");
    let de = LocaleId::parse("de-DE").expect("de-DE");
    let ar = LocaleId::parse("ar-EG").expect("ar-EG");

    let mut catalog = MessageCatalog::new(en.clone());
    catalog
        .insert(en.clone(), "title", "Settings")
        .expect("insert en title");
    catalog
        .insert(en.clone(), "items", "{count, plural, one {# item} other {# items}}")
        .expect("insert en items");
    catalog
        .insert(de, "title", "Einstellungen")
        .expect("insert de title");
    catalog
        .insert(ar, "title", "الإعدادات")
        .expect("insert ar title");

    Rc::new(RefCell::new(Translator::with_backend(
        catalog,
        en,
        BuiltinI18nBackend,
    )))
}

fn inspect_ctx(store: &NodeStore) -> PluginInspectContext<'_> {
    PluginInspectContext {
        store,
        viewport: Viewport::default(),
        selected_node: None,
        dark_mode: true,
    }
}

fn host_has_text(host: &ReactiveSurface, expected: &str) -> bool {
    host.store().live_nodes().any(|id| {
        host.store()
            .try_row::<TextContent>(id)
            .is_some_and(|t| t.text() == expected)
    })
}

fn click_test_id(
    host: &mut ReactiveSurface,
    test_id: &str,
    pending_ev: &Rc<RefCell<Option<PluginUiEvent>>>,
    plugin: &mut dyn DevToolsPlugin,
    pctx: &PluginInspectContext<'_>,
    frame_slot: &Rc<Cell<Option<LocalSignal<Option<PluginSurfaceFrame>>>>>,
    frame_num: u64,
) {
    let target = host
        .store()
        .live_nodes()
        .find(|&id| {
            host.store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == test_id)
        })
        .expect("expected mirrored test_id");
    let mut batch = EventBatchBuf::new();
    batch.push_press(
        SurfaceId::from_raw_or_null(1),
        target,
        TimestampUs(frame_num * 16_666),
        4.0,
        4.0,
    );
    host.dispatch_events(batch.as_validated());

    let forwarded = pending_ev
        .borrow_mut()
        .take()
        .expect("forwarded PluginUiEvent");
    let delta = plugin
        .dispatch_ui_event(&forwarded, pctx)
        .expect("delta frame");
    host.run_in_runtime(|| frame_slot.get().expect("slot").set(Some(delta)));
    host.reconcile(FrameId(frame_num));
}

#[test]
fn i18n_devtools_plugin_snapshot_and_headless_actions() {
    let tr = build_translator();
    let change_count = Rc::new(Cell::new(0usize));
    let cc = Rc::clone(&change_count);
    let mut plugin = i18n_devtools_plugin_with_callback(Rc::clone(&tr), move |_| {
        cc.set(cc.get() + 1);
    });

    let meta = plugin.meta();
    assert_eq!(meta.id, "nv.i18n");
    assert_eq!(meta.title, "i18n");
    assert_eq!(meta.category, "localization");
    assert!(meta.has_ui);
    assert_eq!(meta.actions.len(), 4);

    let store = NodeStore::new();
    let pctx = inspect_ctx(&store);

    // Initial snapshot.
    let snap = plugin.snapshot(&pctx);
    assert_eq!(snap.get("locale").and_then(PluginValue::as_str), Some("en-US"));
    assert_eq!(snap.get("direction").and_then(PluginValue::as_str), Some("ltr"));
    assert_eq!(snap.get("is_rtl").and_then(PluginValue::as_bool), Some(false));
    assert_eq!(snap.get("pseudo_localize").and_then(PluginValue::as_bool), Some(false));
    let previews = snap.get("previews").expect("previews");
    assert!(!previews.get("date_short").and_then(PluginValue::as_str).expect("date").is_empty());
    assert!(!previews.get("number").and_then(PluginValue::as_str).expect("num").is_empty());
    assert!(!previews.get("currency_eur").and_then(PluginValue::as_str).expect("eur").is_empty());

    // 1. set_locale -> ar-EG (RTL)
    let res = plugin
        .invoke("set_locale", &[("tag".into(), PluginValue::str("ar-EG"))], &pctx)
        .expect("set_locale");
    assert_eq!(res.get("locale").and_then(PluginValue::as_str), Some("ar-EG"));
    assert_eq!(res.get("direction").and_then(PluginValue::as_str), Some("rtl"));
    assert!(tr.borrow().is_rtl());

    // 2. set_pseudo -> true
    plugin
        .invoke("set_pseudo", &[("enabled".into(), PluginValue::Bool(true))], &pctx)
        .expect("set_pseudo");
    assert!(tr.borrow().is_pseudo_localize());
    assert_eq!(change_count.get(), 2);

    // 3. lookup_key (found simple key, found template requiring args, missing key)
    let hit = plugin
        .invoke("lookup_key", &[("key".into(), PluginValue::str("title"))], &pctx)
        .expect("lookup title");
    assert_eq!(hit.get("found").and_then(PluginValue::as_bool), Some(true));
    assert_eq!(hit.get("resolved_locale").and_then(PluginValue::as_str), Some("ar-EG"));
    assert_eq!(hit.get("template").and_then(PluginValue::as_str), Some("الإعدادات"));

    let needs_arg = plugin
        .invoke("lookup_key", &[("key".into(), PluginValue::str("items"))], &pctx)
        .expect("lookup items");
    assert_eq!(needs_arg.get("found").and_then(PluginValue::as_bool), Some(true));
    assert_eq!(needs_arg.get("resolved_locale").and_then(PluginValue::as_str), Some("en-US"));
    assert!(needs_arg.get("format_error").and_then(PluginValue::as_str).is_some());

    let miss = plugin
        .invoke("lookup_key", &[("key".into(), PluginValue::str("nonexistent.key"))], &pctx)
        .expect("lookup missing");
    assert_eq!(miss.get("found").and_then(PluginValue::as_bool), Some(false));
    assert_eq!(tr.borrow().missing_diagnostics().len(), 1);

    // 4. clear_missing_keys
    let cleared = plugin
        .invoke("clear_missing_keys", &[], &pctx)
        .expect("clear_missing_keys");
    assert_eq!(cleared.get("cleared").and_then(PluginValue::as_i64), Some(1));
    assert!(tr.borrow().missing_diagnostics().is_empty());

    // Invalid inputs rejected cleanly.
    assert!(plugin.invoke("set_locale", &[("tag".into(), PluginValue::str("!!!"))], &pctx).is_err());
    assert!(plugin.invoke("unknown", &[], &pctx).is_err());
}

#[test]
fn i18n_devtools_plugin_interactive_nv02_surface_roundtrip() {
    let tr = build_translator();
    // Seed a missing key before mounting so Missing-Key Diagnostics list renders it immediately.
    let _ = tr.borrow().t("missing.banner");
    assert_eq!(tr.borrow().missing_diagnostics().len(), 1);

    let mut plugin = i18n_devtools_plugin_with_callback(Rc::clone(&tr), |_| {});
    let inspected = NodeStore::new();
    let pctx = inspect_ctx(&inspected);
    let frame0 = plugin.mount_ui(&pctx).expect("mount_ui");
    assert!(frame0.reset);

    let pending_ev: Rc<RefCell<Option<PluginUiEvent>>> = Rc::new(RefCell::new(None));
    let ev_sink = Rc::clone(&pending_ev);
    let frame_slot: Rc<Cell<Option<LocalSignal<Option<PluginSurfaceFrame>>>>> =
        Rc::new(Cell::new(None));
    let slot_init = Rc::clone(&frame_slot);

    let mut host = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
        let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(frame0));
        slot_init.set(Some(sig));
        PluginSurfaceView::new("i18n-plugin-host", sig, move |ev| {
            *ev_sink.borrow_mut() = Some(ev);
        })
    });
    host.reconcile(FrameId(1));

    assert!(host_has_text(&host, "Locale & Direction"));
    assert!(host_has_text(&host, "LTR"));
    assert!(host_has_text(&host, "OFF"));
    assert!(host_has_text(&host, "1 missing"));

    // Toggle pseudo-localization via mirrored chip click!
    click_test_id(&mut host, "i18n-pseudo-toggle", &pending_ev, &mut plugin, &pctx, &frame_slot, 2);
    assert!(tr.borrow().is_pseudo_localize());
    assert!(host_has_text(&host, "QA ON"));

    // Clear missing keys via mirrored button click!
    click_test_id(&mut host, "i18n-clear-missing", &pending_ev, &mut plugin, &pctx, &frame_slot, 3);
    assert!(tr.borrow().missing_diagnostics().is_empty());
    assert!(host_has_text(&host, "0 missing"));
    assert!(host_has_text(&host, "No missing translation keys recorded."));

    // Click de-DE locale chip via mirrored NodeStore and verify active locale switches!
    click_test_id(&mut host, "i18n-locale-de-de", &pending_ev, &mut plugin, &pctx, &frame_slot, 4);
    assert_eq!(tr.borrow().locale().canonical_tag(), "de-DE");
    assert!(host_has_text(&host, "de-DE"));

    // Switch locale externally via invoke and verify poll_ui updates RTL badge!
    plugin
        .invoke("set_locale", &[("tag".into(), PluginValue::str("ar-EG"))], &pctx)
        .expect("set_locale ar-EG");
    let polled = plugin.poll_ui(&pctx).expect("poll_ui");
    host.run_in_runtime(|| frame_slot.get().expect("slot").set(Some(polled)));
    host.reconcile(FrameId(5));
    assert!(host_has_text(&host, "RTL"));
    assert!(host_has_text(&host, "ar-EG"));
}
