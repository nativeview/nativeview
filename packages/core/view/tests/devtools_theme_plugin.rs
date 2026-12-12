#![cfg(feature = "devtools")]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{ColorRgba, EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_engine::devtools::{
    DevToolsPlugin, PluginInspectContext, PluginSurfaceFrame, PluginUiEvent, PluginValue,
};
use nativeview_engine::Viewport;
use nativeview_interop::traits::{
    BuiltinTraits, ColorScheme, HighContrast, HostToolkit, Locale, PlatformOs, ReactiveTraitStore,
    ReducedMotion, SafeAreaInsets, ScaleFactor, TextScale, TraitStore, UiDensity,
};
use nativeview_reactive::{LocalSignal, ScopeId};
use nativeview_store::NodeStore;
use nativeview_style::{SemanticColor, ThemeValues};
use nativeview_tables::tables::{DebugId, TextContent};
use nativeview_view::devtools::{
    theme_env_devtools_plugin, PluginSurfaceView, ThemeEnvDevToolsHandle, INSPECTED_SEMANTIC_COLORS,
};
use nativeview_view::ReactiveSurface;

fn seeded_traits() -> ReactiveTraitStore {
    let mut store = TraitStore::from_builtins(BuiltinTraits::for_platform(
        PlatformOs::MacOs,
        HostToolkit::Skia,
    ));
    store.set::<ScaleFactor>(2.0);
    let _ = store.update_viewport(1280.0, 800.0);
    ReactiveTraitStore::new_root(store)
}

fn inspect_ctx(store: &NodeStore) -> PluginInspectContext<'_> {
    PluginInspectContext {
        store,
        viewport: Viewport {
            width: 1280.0,
            height: 800.0,
            scale_factor: 2.0,
        },
        selected_node: None,
        dark_mode: true,
    }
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
    assert!(!delta.reset);
    assert!(!delta.nv02_bytes.is_empty());

    host.run_in_runtime(|| {
        frame_slot.get().expect("frame signal").set(Some(delta));
    });
    host.reconcile(FrameId(frame_num));
}

fn host_has_text(host: &ReactiveSurface, expected: &str) -> bool {
    host.store().live_nodes().any(|id| {
        host.store()
            .try_row::<TextContent>(id)
            .is_some_and(|t| t.text() == expected)
    })
}

#[test]
fn theme_env_plugin_metadata_snapshot_and_all_headless_actions() {
    let traits = seeded_traits();
    let theme_changes = Rc::new(Cell::new(0usize));
    let env_changes = Rc::new(Cell::new(0usize));
    let last_theme = Rc::new(RefCell::new(None::<ThemeValues>));

    let tc = Rc::clone(&theme_changes);
    let lt = Rc::clone(&last_theme);
    let ec = Rc::clone(&env_changes);

    let handle = Rc::new(RefCell::new(
        ThemeEnvDevToolsHandle::new(traits.clone())
            .on_theme_change(move |tv| {
                tc.set(tc.get() + 1);
                *lt.borrow_mut() = Some(tv);
            })
            .on_env_change(move |_env| {
                ec.set(ec.get() + 1);
            }),
    ));
    let mut plugin = theme_env_devtools_plugin(Rc::clone(&handle));

    let meta = plugin.meta();
    assert_eq!(meta.id, "nv.theme_env");
    assert_eq!(meta.title, "Theme & Env");
    assert_eq!(meta.category, "environment");
    assert!(meta.has_ui);
    assert_eq!(meta.actions.len(), 10);

    let store = NodeStore::new();
    let pctx = inspect_ctx(&store);

    // Verify initial snapshot structure.
    let snap = plugin.snapshot(&pctx);
    assert_eq!(snap.get("color_scheme").and_then(PluginValue::as_str), Some("light"));
    assert_eq!(snap.get("high_contrast").and_then(PluginValue::as_bool), Some(false));
    assert_eq!(snap.get("reduced_motion").and_then(PluginValue::as_bool), Some(false));
    assert_eq!(snap.get("locale").and_then(PluginValue::as_str), Some("en-US"));
    assert_eq!(snap.get("direction").and_then(PluginValue::as_str), Some("ltr"));
    let host = snap.get("host").expect("host section");
    assert_eq!(host.get("platform_os").and_then(PluginValue::as_str), Some("MacOs"));
    assert_eq!(host.get("host_toolkit").and_then(PluginValue::as_str), Some("Skia"));
    assert_eq!(host.get("size_class").and_then(PluginValue::as_str), Some("Expanded"));
    assert_eq!(host.get("orientation").and_then(PluginValue::as_str), Some("Landscape"));
    assert_eq!(host.get("scale_factor").and_then(PluginValue::as_f64), Some(2.0));
    let theme_colors = snap
        .get("theme")
        .and_then(|t| t.get("colors"))
        .expect("theme.colors");
    for role in INSPECTED_SEMANTIC_COLORS {
        assert!(
            theme_colors.get(role.as_str()).is_some(),
            "missing semantic color role `{}` in snapshot",
            role.as_str()
        );
    }

    // 1. set_color_scheme
    plugin
        .invoke("set_color_scheme", &[("scheme".into(), PluginValue::str("dark"))], &pctx)
        .expect("set_color_scheme");
    assert_eq!(traits.peek::<ColorScheme>(), ColorScheme::Dark);
    assert!(last_theme.borrow().as_ref().expect("theme cb").is_dark);

    // 2. set_high_contrast
    plugin
        .invoke("set_high_contrast", &[("enabled".into(), PluginValue::Bool(true))], &pctx)
        .expect("set_high_contrast");
    assert!(traits.peek::<HighContrast>());
    assert!(last_theme.borrow().as_ref().expect("theme cb").high_contrast);

    // 3. set_reduced_motion
    plugin
        .invoke("set_reduced_motion", &[("enabled".into(), PluginValue::Bool(true))], &pctx)
        .expect("set_reduced_motion");
    assert!(traits.peek::<ReducedMotion>());

    // 4. set_text_scale
    plugin
        .invoke("set_text_scale", &[("scale".into(), PluginValue::Float(1.5))], &pctx)
        .expect("set_text_scale");
    assert!((traits.peek::<TextScale>() - 1.5).abs() < 1e-4);

    // 5. set_density
    plugin
        .invoke("set_density", &[("density".into(), PluginValue::str("compact"))], &pctx)
        .expect("set_density");
    assert_eq!(traits.peek::<UiDensity>(), UiDensity::Compact);

    // 6. set_locale (RTL)
    let loc_res = plugin
        .invoke("set_locale", &[("tag".into(), PluginValue::str("ar-EG"))], &pctx)
        .expect("set_locale");
    assert_eq!(traits.peek::<Locale>().as_str(), "ar-EG");
    assert!(traits.peek::<Locale>().is_rtl());
    assert_eq!(loc_res.get("direction").and_then(PluginValue::as_str), Some("rtl"));

    // 7. set_safe_area (preset + explicit edges)
    plugin
        .invoke("set_safe_area", &[("preset".into(), PluginValue::str("dynamic_island"))], &pctx)
        .expect("set_safe_area preset");
    assert_eq!(
        traits.peek::<SafeAreaInsets>(),
        SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0)
    );
    plugin
        .invoke(
            "set_safe_area",
            &[
                ("top".into(), PluginValue::Float(12.0)),
                ("right".into(), PluginValue::Float(16.0)),
                ("bottom".into(), PluginValue::Float(20.0)),
                ("left".into(), PluginValue::Float(16.0)),
            ],
            &pctx,
        )
        .expect("set_safe_area explicit");
    assert_eq!(
        traits.peek::<SafeAreaInsets>(),
        SafeAreaInsets::new(12.0, 16.0, 20.0, 16.0)
    );

    // 8. set_base_radius
    plugin
        .invoke("set_base_radius", &[("radius".into(), PluginValue::Float(16.0))], &pctx)
        .expect("set_base_radius");
    assert!((handle.borrow().theme().base_radius - 16.0).abs() < 1e-4);

    // 9. set_token_color (#RGB, #RRGGBB, #RRGGBBAA)
    plugin
        .invoke(
            "set_token_color",
            &[
                ("role".into(), PluginValue::str("primary")),
                ("color".into(), PluginValue::str("#ff0055")),
            ],
            &pctx,
        )
        .expect("set_token_color");
    assert_eq!(
        handle.borrow().theme().color(SemanticColor::Primary),
        ColorRgba::rgb(255, 0, 85)
    );
    plugin
        .invoke(
            "set_token_color",
            &[
                ("role".into(), PluginValue::str("accent")),
                ("color".into(), PluginValue::str("#0f8")),
            ],
            &pctx,
        )
        .expect("set_token_color 3-digit hex");
    assert_eq!(
        handle.borrow().theme().color(SemanticColor::Accent),
        ColorRgba::rgb(0, 255, 136)
    );

    // 10. reset_overrides
    plugin
        .invoke("reset_overrides", &[], &pctx)
        .expect("reset_overrides");
    assert!((handle.borrow().theme().base_radius - 8.0).abs() < 1e-4);
    assert_ne!(
        handle.borrow().theme().color(SemanticColor::Primary),
        ColorRgba::rgb(255, 0, 85)
    );
    assert!(theme_changes.get() >= 5);
    assert!(env_changes.get() >= 7);

    // Error-handling edge cases.
    assert!(plugin.invoke("set_color_scheme", &[("scheme".into(), PluginValue::str("sepia"))], &pctx).is_err());
    assert!(plugin.invoke("set_text_scale", &[("scale".into(), PluginValue::Float(-1.0))], &pctx).is_err());
    assert!(plugin.invoke("set_density", &[("density".into(), PluginValue::str("huge"))], &pctx).is_err());
    assert!(plugin.invoke("set_locale", &[("tag".into(), PluginValue::str("   "))], &pctx).is_err());
    assert!(plugin.invoke("set_safe_area", &[("preset".into(), PluginValue::str("unknown"))], &pctx).is_err());
    assert!(plugin.invoke("set_base_radius", &[("radius".into(), PluginValue::Float(-4.0))], &pctx).is_err());
    assert!(plugin.invoke("set_token_color", &[("role".into(), PluginValue::str("primary")), ("color".into(), PluginValue::str("€"))], &pctx).is_err());
    assert!(plugin.invoke("unknown_action", &[], &pctx).is_err());
}

#[test]
fn theme_env_plugin_interactive_nv02_surface_roundtrip() {
    let traits = seeded_traits();
    let handle = Rc::new(RefCell::new(ThemeEnvDevToolsHandle::new(traits.clone())));
    let mut plugin = theme_env_devtools_plugin(Rc::clone(&handle));

    let inspected = NodeStore::new();
    let pctx = inspect_ctx(&inspected);
    let frame0 = plugin.mount_ui(&pctx).expect("mount_ui");
    assert!(frame0.reset);
    assert!(!frame0.nv02_bytes.is_empty());

    let pending_ev: Rc<RefCell<Option<PluginUiEvent>>> = Rc::new(RefCell::new(None));
    let ev_sink = Rc::clone(&pending_ev);
    let frame_slot: Rc<Cell<Option<LocalSignal<Option<PluginSurfaceFrame>>>>> =
        Rc::new(Cell::new(None));
    let slot_init = Rc::clone(&frame_slot);

    let mut host = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
        let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(frame0));
        slot_init.set(Some(sig));
        PluginSurfaceView::new("theme-plugin-host", sig, move |ev| {
            *ev_sink.borrow_mut() = Some(ev);
        })
    });
    host.reconcile(FrameId(1));

    assert!(host_has_text(&host, "Appearance & Accessibility"));
    assert!(host_has_text(&host, "Design Tokens (@theme)"));
    assert!(host_has_text(&host, "LTR"));

    // Click Dark mode chip.
    click_test_id(&mut host, "theme-scheme-dark", &pending_ev, &mut plugin, &pctx, &frame_slot, 2);
    assert_eq!(traits.peek::<ColorScheme>(), ColorScheme::Dark);
    assert!(handle.borrow().theme().is_dark);

    // Click ar-EG locale chip and verify live RTL badge update in mirrored NodeStore!
    click_test_id(&mut host, "theme-locale-ar-eg", &pending_ev, &mut plugin, &pctx, &frame_slot, 3);
    assert_eq!(traits.peek::<Locale>().as_str(), "ar-EG");
    assert!(host_has_text(&host, "RTL"));
    assert!(host_has_text(&host, "ar-EG (RTL)"));

    // Click Dynamic Island safe-area chip and verify inset readout updates!
    click_test_id(&mut host, "theme-safe-island", &pending_ev, &mut plugin, &pctx, &frame_slot, 4);
    assert_eq!(
        traits.peek::<SafeAreaInsets>(),
        SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0)
    );
    assert!(host_has_text(
        &host,
        "Insets: top 59px · right 0px · bottom 34px · left 0px"
    ));

    // Click 16px base_radius then Reset Overrides!
    click_test_id(&mut host, "theme-radius-16", &pending_ev, &mut plugin, &pctx, &frame_slot, 5);
    assert!((handle.borrow().theme().base_radius - 16.0).abs() < 1e-4);
    click_test_id(&mut host, "theme-reset-overrides", &pending_ev, &mut plugin, &pctx, &frame_slot, 6);
    assert!((handle.borrow().theme().base_radius - 8.0).abs() < 1e-4);

    // Mutate token color via headless invoke and verify poll_ui streams updated hex into mirrored UI!
    plugin
        .invoke(
            "set_token_color",
            &[
                ("role".into(), PluginValue::str("primary")),
                ("color".into(), PluginValue::str("#12AB34")),
            ],
            &pctx,
        )
        .expect("set_token_color");
    let polled = plugin.poll_ui(&pctx).expect("poll_ui delta");
    host.run_in_runtime(|| {
        frame_slot.get().expect("frame signal").set(Some(polled));
    });
    host.reconcile(FrameId(7));
    assert!(host_has_text(&host, "#12AB34"));
}
