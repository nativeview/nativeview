#![cfg(feature = "devtools")]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_engine::devtools::{
    DevToolsPlugin, PluginInspectContext, PluginSurfaceFrame, PluginUiEvent, PluginValue,
};
use nativeview_engine::Viewport;
use nativeview_host_services::TypedEventBus;
use nativeview_interop::traits::{ColorScheme as TraitColorScheme, Locale, ReactiveTraitStore, TraitStore};
use nativeview_reactive::{LocalSignal, ScopeId};
use nativeview_store::NodeStore;
use nativeview_system_env::{
    system_env_devtools_plugin, system_env_devtools_plugin_with_traits, ColorScheme, ContrastLevel,
    LocaleSnapshot, MemorySystemEnv, RawColorScheme, RawContrastLevel, SystemEnvBridge,
    SystemEnvEvent, SystemEnvLocaleChangedEvent, SystemEnvThemeChangedEvent, TextDirection,
    ThemeSnapshot,
};
use nativeview_tables::tables::{DebugId, TextContent};
use nativeview_view::devtools::PluginSurfaceView;
use nativeview_view::ReactiveSurface;

fn inspect_ctx(store: &NodeStore) -> PluginInspectContext<'_> {
    PluginInspectContext {
        store,
        viewport: Viewport::default(),
        selected_node: None,
        dark_mode: true,
    }
}

#[test]
fn system_env_devtools_plugin_publishes_theme_and_locale_events_on_bus() {
    let initial_theme = ThemeSnapshot {
        color_scheme: Some(ColorScheme::Light),
        contrast: ContrastLevel::Standard,
        reduced_motion: false,
        font_scale_x1000: 1000,
        scale_factor_x100: 200,
        ..ThemeSnapshot::default()
    };
    let initial_locale = LocaleSnapshot {
        tag: "en-US".to_owned(),
        language: "en".to_owned(),
        region: "US".to_owned(),
        text_direction: TextDirection::Ltr,
        uses_24h_clock: true,
        timezone: "Europe/Berlin".to_owned(),
    };
    let env = Arc::new(MemorySystemEnv::with_initial(initial_theme, initial_locale));
    let bus = Arc::new(TypedEventBus::new());

    let theme_events: Arc<Mutex<Vec<SystemEnvThemeChangedEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let locale_events: Arc<Mutex<Vec<SystemEnvLocaleChangedEvent>>> =
        Arc::new(Mutex::new(Vec::new()));
    let bridge_events: Arc<Mutex<Vec<SystemEnvEvent>>> = Arc::new(Mutex::new(Vec::new()));

    let te = Arc::clone(&theme_events);
    let _sub_theme = bus.subscribe::<SystemEnvThemeChangedEvent, _>(false, move |ev| {
        te.lock().expect("lock").push(ev.clone());
    });
    let le = Arc::clone(&locale_events);
    let _sub_locale = bus.subscribe::<SystemEnvLocaleChangedEvent, _>(false, move |ev| {
        le.lock().expect("lock").push(ev.clone());
    });
    let be = Arc::clone(&bridge_events);
    let _sub_bridge = SystemEnvBridge::subscribe_events(&bus, move |ev| {
        be.lock().expect("lock").push(ev.clone());
    });

    let mut plugin = system_env_devtools_plugin(Arc::clone(&env), Arc::clone(&bus));
    assert_eq!(plugin.meta().id, "nv.theme_env");

    let store = NodeStore::new();
    let pctx = inspect_ctx(&store);

    // Toggling theme emits SystemEnvThemeChangedEvent and does NOT emit locale events.
    plugin
        .invoke("set_color_scheme", &[("scheme".into(), PluginValue::str("dark"))], &pctx)
        .expect("set_color_scheme");
    plugin
        .invoke("set_high_contrast", &[("enabled".into(), PluginValue::Bool(true))], &pctx)
        .expect("set_high_contrast");
    plugin
        .invoke("set_reduced_motion", &[("enabled".into(), PluginValue::Bool(true))], &pctx)
        .expect("set_reduced_motion");
    plugin
        .invoke("set_text_scale", &[("scale".into(), PluginValue::Float(1.5))], &pctx)
        .expect("set_text_scale");

    assert_eq!(locale_events.lock().expect("lock").len(), 0);
    {
        let evs = theme_events.lock().expect("lock");
        assert_eq!(evs.len(), 4);
        let last = evs.last().expect("last theme event");
        assert_eq!(last.snapshot.color_scheme, RawColorScheme::Dark);
        assert_eq!(last.snapshot.contrast, RawContrastLevel::High);
        assert!(last.snapshot.reduced_motion);
        assert_eq!(last.snapshot.font_scale_x1000, 1500);
        assert_eq!(last.snapshot.scale_factor_x100, 200);
    }
    let stored_theme = env.theme();
    assert_eq!(stored_theme.color_scheme, Some(ColorScheme::Dark));
    assert_eq!(stored_theme.contrast, ContrastLevel::High);
    assert!(stored_theme.reduced_motion);
    assert_eq!(stored_theme.font_scale_x1000, 1500);

    // Switching locale emits SystemEnvLocaleChangedEvent (preserving timezone & 24h clock)
    // and does NOT emit spurious theme events.
    plugin
        .invoke("set_locale", &[("tag".into(), PluginValue::str("ar-EG"))], &pctx)
        .expect("set_locale");

    assert_eq!(theme_events.lock().expect("lock").len(), 4);
    {
        let evs = locale_events.lock().expect("lock");
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].locale.tag, "ar-EG");
        assert_eq!(evs[0].locale.language, "ar");
        assert_eq!(evs[0].locale.region, "EG");
        assert_eq!(evs[0].locale.text_direction, TextDirection::Rtl);
        assert_eq!(evs[0].locale.timezone, "Europe/Berlin");
        assert!(evs[0].locale.uses_24h_clock);
    }
    assert_eq!(env.locale().tag, "ar-EG");
    assert_eq!(env.locale().text_direction, TextDirection::Rtl);
    assert_eq!(bridge_events.lock().expect("lock").len(), 5);
}

#[test]
fn system_env_devtools_plugin_ui_click_publishes_real_bus_event() {
    let env = Arc::new(MemorySystemEnv::new());
    let bus = Arc::new(TypedEventBus::new());
    let traits = ReactiveTraitStore::new_root(TraitStore::new());

    let theme_hits = Arc::new(Mutex::new(Vec::<SystemEnvThemeChangedEvent>::new()));
    let hits_cb = Arc::clone(&theme_hits);
    let _sub = bus.subscribe::<SystemEnvThemeChangedEvent, _>(false, move |ev| {
        hits_cb.lock().expect("lock").push(ev.clone());
    });

    let mut plugin = system_env_devtools_plugin_with_traits(
        traits.clone(),
        Arc::clone(&env),
        Arc::clone(&bus),
    );
    let inspected = NodeStore::new();
    let pctx = inspect_ctx(&inspected);
    let frame0 = plugin.mount_ui(&pctx).expect("mount_ui");

    let pending_ev: Rc<RefCell<Option<PluginUiEvent>>> = Rc::new(RefCell::new(None));
    let ev_sink = Rc::clone(&pending_ev);
    let frame_slot: Rc<Cell<Option<LocalSignal<Option<PluginSurfaceFrame>>>>> =
        Rc::new(Cell::new(None));
    let slot_init = Rc::clone(&frame_slot);

    let mut host = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
        let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(frame0));
        slot_init.set(Some(sig));
        PluginSurfaceView::new("sysenv-host", sig, move |ev| {
            *ev_sink.borrow_mut() = Some(ev);
        })
    });
    host.reconcile(FrameId(1));

    let dark_btn = host
        .store()
        .live_nodes()
        .find(|&id| {
            host.store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == "theme-scheme-dark")
        })
        .expect("theme-scheme-dark button");
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::from_raw_or_null(1), dark_btn, TimestampUs(100), 2.0, 2.0);
    host.dispatch_events(batch.as_validated());

    let ev = pending_ev.borrow_mut().take().expect("forwarded press");
    let delta = plugin.dispatch_ui_event(&ev, &pctx).expect("delta");
    host.run_in_runtime(|| frame_slot.get().expect("slot").set(Some(delta)));
    host.reconcile(FrameId(2));

    assert_eq!(traits.peek::<TraitColorScheme>(), TraitColorScheme::Dark);
    assert_eq!(traits.peek::<Locale>().as_str(), "en-US");
    assert_eq!(env.theme().color_scheme, Some(ColorScheme::Dark));
    let recorded = theme_hits.lock().expect("lock");
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].snapshot.color_scheme, RawColorScheme::Dark);
    assert!(host.store().live_nodes().any(|id| {
        host.store()
            .try_row::<TextContent>(id)
            .is_some_and(|t| t.text() == "Dark")
    }));
}
