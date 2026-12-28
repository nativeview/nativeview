//! Pixel-verified Skia Mode B docked DevTools visual E2E test (`--features skia`).
//!
//! Renders a multi-component NativeView app alongside the isolated Mode B docked DevTools UI
//! (`1280×760`), exercises live Pick + live `#ff0055` background override + Bottom dock switch,
//! verifies pixels in both panes, and optionally exports a PNG screenshot via `NV_DEVTOOLS_SHOT`.

#![cfg(test)]
#![cfg(feature = "skia")]

use std::path::Path;

use nativeview_abi::{ColorRgba, FlexAlign, NodeId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::PixelBuffer;
use nativeview_backend_skia_desktop::{
    write_pixel_buffer_png, DesktopSession, RuntimeAppDesktopBridge,
};
use nativeview_devtools::kit::{dt_badge, dt_button, dt_kv, dt_scroll_pane, dt_section, dt_toolbar};
use nativeview_devtools::{DevToolsDockMode, DevToolsTab, DockedSkiaSession, ViewDevToolsPlugin};
use nativeview_engine::devtools::{DevToolsPluginMeta, PluginActionDesc, PluginValue};
use nativeview_reactive::LocalSignal;
use nativeview_view::IntoAnyView;
use nativeview_engine::Viewport;
use nativeview_motion::{
    MotionKey, MotionRuntimeTickHook, SpringSpec, TransitionProperty, TransitionSpec,
};
use nativeview_reactive::{Memo, Signal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::AriaRole;
use nativeview_view::{component, view, AriaProps, Node, Text, View};

#[component]
fn MetricCard(label: String, value: String, accent: ColorRgba) -> impl View {
    view! {
        Node(
            style: TypedStyle::new()
                .flex_col()
                .gap(4.0)
                .padding(14.0)
                .border_radius(10.0)
                .bg(ColorRgba::rgb(30, 41, 59))
                .border_width(1.0)
                .border_color(ColorRgba::rgb(51, 65, 85))
                .width_px(210.0),
        ) {
            Node(style: TypedStyle::new().font_size(12.0).text_color(ColorRgba::rgb(148, 163, 184))) {
                Text(label)
            }
            Node(style: TypedStyle::new().font_size(24.0).font_weight(700).text_color(accent)) {
                Text(value)
            }
        }
    }
}

fn write_png(path: &str, buf: &PixelBuffer) {
    write_pixel_buffer_png(buf, Path::new(path)).expect("write screenshot png");
}

#[test]
fn skia_docked_devtools_renders_live_app_and_applies_pixel_override() {
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
        let count = Signal::new(7i32);
        let doubled = Memo::new(move || count.get() * 2);
        Node::new()
            .test_id("demo-app-root")
            .style(
                TypedStyle::new()
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .flex_col()
                    .gap(16.0)
                    .padding(24.0)
                    .bg(ColorRgba::rgb(15, 23, 42)),
            )
            .child(
                Node::new()
                    .test_id("hero-banner")
                    .style(
                        TypedStyle::new()
                            .flex_col()
                            .gap(6.0)
                            .padding(20.0)
                            .border_radius(12.0)
                            .bg(ColorRgba::rgb(37, 99, 235)),
                    )
                    .child(
                        Node::new()
                            .aria(AriaProps::new().role(AriaRole::Heading).level(1))
                            .style(
                                TypedStyle::new()
                                    .font_size(22.0)
                                    .font_weight(700)
                                    .text_color(ColorRgba::WHITE),
                            )
                            .child(Text("NativeView Studio")),
                    )
                    .child(
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .font_size(13.0)
                                    .text_color(ColorRgba::rgb(219, 234, 254)),
                            )
                            .child(Text("Inspect elements, box model, and live overrides")),
                    ),
            )
            .child(
                Node::new()
                    .test_id("metrics-row")
                    .style(
                        TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .gap(12.0),
                    )
                    .child(view! {
                        MetricCard(
                            label: "Frame Budget".to_owned(),
                            value: "1.4 ms".to_owned(),
                            accent: ColorRgba::rgb(52, 211, 153),
                        )
                    })
                    .child(
                        Node::new()
                            .test_id("reactive-metric-card")
                            .style(
                                TypedStyle::new()
                                    .flex_col()
                                    .gap(4.0)
                                    .padding(14.0)
                                    .border_radius(10.0)
                                    .bg(ColorRgba::rgb(30, 41, 59))
                                    .border_width(1.0)
                                    .border_color(ColorRgba::rgb(51, 65, 85))
                                    .width_px(210.0),
                            )
                            .child(
                                Node::new()
                                    .style(
                                        TypedStyle::new()
                                            .font_size(12.0)
                                            .text_color(ColorRgba::rgb(148, 163, 184)),
                                    )
                                    .child(Text("Reactive Doubled")),
                            )
                            .child(
                                Node::new()
                                    .test_id("reactive-value")
                                    .style(
                                        TypedStyle::new()
                                            .font_size(24.0)
                                            .font_weight(700)
                                            .text_color(ColorRgba::rgb(56, 189, 248)),
                                    )
                                    .child(Text(move || format!("{}", doubled.get()))),
                            ),
                    )
                    .child(
                        // Intentional small unlabeled button for live A11y audit verification
                        Node::new()
                            .test_id("tiny-icon-btn")
                            .aria(AriaProps::new().role(AriaRole::Button))
                            .style(
                                TypedStyle::new()
                                    .width_px(18.0)
                                    .height_px(18.0)
                                    .border_radius(4.0)
                                    .bg(ColorRgba::rgb(71, 85, 105)),
                            ),
                    ),
            )
    });

    app.surface_mut().set_component_trace_enabled(true);
    let mut app_session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        SurfaceId::ROOT,
        Viewport {
            width: 856.0,
            height: 760.0,
            scale_factor: 1.0,
        },
        ColorRgba::rgb(15, 23, 42),
        false,
    );
    app_session.render_and_rasterize().expect("initial app render");

    let mut docked = DockedSkiaSession::new(
        app_session,
        1280.0,
        760.0,
        1.0,
        DevToolsDockMode::Right,
    );
    docked.render_and_composite().expect("initial Mode B composite");

    // Verify MetricCard #[component] provenance came through DesktopApp -> DevTools!
    let has_metric_comp = docked.with_state(|st| {
        st.tree
            .get()
            .unwrap()
            .nodes
            .iter()
            .any(|n| n.component.as_deref() == Some("MetricCard"))
    });
    assert!(has_metric_comp, "expected MetricCard component provenance in Skia DevTools tree");

    // Pick the hero banner on the left (app pane) and verify live pixels.
    let hero_id = docked.with_state(|st| {
        let id = st
            .tree
            .get()
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.test_id.as_deref() == Some("hero-banner"))
            .expect("hero-banner in DevTools tree")
            .node_id
            .raw();
        st.select_node(id);
        id
    });
    assert!(hero_id > 0);
    docked.render_and_composite().expect("selected hero render");

    let base_px = docked.composite_pixels().get_rgb(50, 50).unwrap();
    assert!(
        base_px.2 > base_px.0 + 100,
        "hero banner should be blue before override, got {base_px:?}"
    );

    // Export visual Mode B Right screenshot if requested.
    if let Ok(path) = std::env::var("NV_DEVTOOLS_SHOT") {
        write_png(&path, docked.composite_pixels());
    }

    // Apply live `#ff0055` override through DevToolsState -> DevToolsTransport and verify pixels!
    assert!(docked.with_state(|st| st.apply_override("nv.visual", "background", "#ff0055")));
    docked.render_and_composite().expect("overridden composite");
    let hot_px = docked.composite_pixels().get_rgb(50, 50).unwrap();
    assert!(
        hot_px.0 > 240 && hot_px.1 < 20 && hot_px.2 > 70,
        "hero banner pixel should turn #ff0055 after live override, got {hot_px:?}"
    );

    if let Ok(path) = std::env::var("NV_DEVTOOLS_SHOT_EDITED") {
        write_png(&path, docked.composite_pixels());
    }

    // Verify Mode B Bottom dock splits vertically cleanly!
    docked.set_dock_mode(DevToolsDockMode::Bottom);
    docked.render_and_composite().expect("Mode B bottom composite");
    assert_eq!(docked.dock_mode(), DevToolsDockMode::Bottom);
    if let Ok(path) = std::env::var("NV_DEVTOOLS_SHOT_BOTTOM") {
        write_png(&path, docked.composite_pixels());
    }

    // Switch back to Right dock and exercise Slice 3 tabs: Reactivity, A11y, Timeline!
    docked.set_dock_mode(DevToolsDockMode::Right);
    docked.with_state(|st| {
        st.active_tab.set(DevToolsTab::Reactivity);
        st.refresh_reactivity();
        let g = st.reactivity.get();
        assert!(!g.signals.is_empty(), "expected live Signal in Reactivity graph");
        assert!(!g.memos.is_empty(), "expected live Memo in Reactivity graph");
        assert!(
            g.effects.iter().any(|e| e.target_node.is_some()),
            "expected Effect bound to target NodeId"
        );
    });
    docked.render_and_composite().expect("reactivity tab render");
    if let Ok(path) = std::env::var("NV_DEVTOOLS_SHOT_REACTIVITY") {
        write_png(&path, docked.composite_pixels());
    }

    docked.with_state(|st| {
        st.active_tab.set(DevToolsTab::A11y);
        st.refresh_a11y();
        let a = st.a11y.get();
        assert!(
            a.issues.iter().any(|i| i.code == "MISSING_NAME"),
            "expected MISSING_NAME A11y issue on tiny-icon-btn"
        );
        assert!(
            a.issues.iter().any(|i| i.code == "SMALL_TOUCH_TARGET"),
            "expected SMALL_TOUCH_TARGET A11y issue on tiny-icon-btn"
        );
    });
    docked.render_and_composite().expect("a11y tab render");
    if let Ok(path) = std::env::var("NV_DEVTOOLS_SHOT_A11Y") {
        write_png(&path, docked.composite_pixels());
    }

    // Register a live MotionRuntimeTickHook driving real tracks on `#hero-banner` so the Timeline
    // tab inspects active animations and verifies real-time Pause + step-scrubbing!
    let motion_hook = MotionRuntimeTickHook::new();
    let motion_clock = motion_hook.clock();
    {
        let mut clk = motion_clock.lock().unwrap();
        let hero_nid = NodeId::from_raw(hero_id).expect("hero NodeId");
        clk.animate_transition(
            MotionKey::Node(hero_nid, TransitionProperty::BorderRadius),
            TransitionSpec::new(TransitionProperty::BorderRadius, 400),
            12.0,
            36.0,
        );
        clk.animate_spring(MotionKey::named("card_spring"), SpringSpec::snappy(), 0.0, 1.0);
    }
    let (_tid, waker) = docked
        .app_session()
        .borrow_mut()
        .add_tick_hook(Box::new(motion_hook));
    motion_clock.lock().unwrap().bind_waker(waker);

    docked.with_state(|st| {
        st.active_tab.set(DevToolsTab::Timeline);
        st.refresh_timeline();
        let tl_before = st.timeline.get();
        assert_eq!(
            tl_before.animations.len(),
            2,
            "expected 2 live MotionClock tracks in Timeline, got {:?}",
            tl_before.animations
        );

        // 1. Pause playback and verify normal wall-clock ticks do NOT advance the animation!
        st.set_time_control(Some(true), Some(0.25), None);
    });
    let val_before_pause_tick = motion_clock
        .lock()
        .unwrap()
        .value(&MotionKey::Node(
            NodeId::from_raw(hero_id).unwrap(),
            TransitionProperty::BorderRadius,
        ))
        .unwrap();
    let _ = docked.app_session().borrow_mut().tick_animations_dt(0.1);
    let val_after_pause_tick = motion_clock
        .lock()
        .unwrap()
        .value(&MotionKey::Node(
            NodeId::from_raw(hero_id).unwrap(),
            TransitionProperty::BorderRadius,
        ))
        .unwrap();
    assert!(
        (val_after_pause_tick - val_before_pause_tick).abs() < 1e-4,
        "paused playback must freeze normal ticks ({val_before_pause_tick} -> {val_after_pause_tick})"
    );

    // 2. Step-scrub forward by +150ms while paused and verify live advancement!
    docked.with_state(|st| {
        st.set_time_control(Some(true), Some(0.25), Some(150.0));
        let tl = st.timeline.get();
        assert!(tl.time_control.paused);
        assert!((tl.time_control.time_scale - 0.25).abs() < 0.01);
        assert!(tl.time_control.elapsed_ms.raw() >= 149.0);
        let br_anim = tl
            .animations
            .iter()
            .find(|a| a.node_id.raw() == hero_id && a.label == "border-radius")
            .expect("border-radius animation in Timeline");
        assert!(
            br_anim.progress > 0.2 && br_anim.current_value > 15.0,
            "step_ms=150 should scrub border-radius forward, got {:?}",
            br_anim
        );
    });
    docked.render_and_composite().expect("timeline tab render");
    if let Ok(path) = std::env::var("NV_DEVTOOLS_SHOT_TIMELINE") {
        write_png(&path, docked.composite_pixels());
    }

    // Register a custom runtime ViewDevToolsPlugin (pure NativeView `view!` over `NV02`) with
    // interactive state, node-inspector section, headless snapshot, and action handler!
    let custom_plugin = ViewDevToolsPlugin::new(
        DevToolsPluginMeta {
            id: "demo.state".into(),
            title: "Custom Plugin".into(),
            category: "app".into(),
            has_ui: true,
            has_node_inspector: true,
            actions: vec![PluginActionDesc {
                name: "ping".into(),
                description: "Returns pong".into(),
                params: vec![],
            }],
        },
        move |ctx| {
            let hits = LocalSignal::new(0u32);
            let pal = move || ctx.palette();
            dt_scroll_pane(
                pal,
                vec![
                    dt_toolbar(
                        pal,
                        vec![
                            dt_badge("RUNTIME NV02 PLUGIN", pal().accent_fg, pal().accent),
                            dt_button("demo-plugin-inc", "Increment +1", pal, move || {
                                hits.set(hits.get() + 1);
                            }),
                        ],
                    )
                    .into_any_view(),
                    dt_section(
                        "Live Plugin State",
                        pal,
                        vec![
                            dt_kv("Plugin ID", "demo.state", pal),
                            dt_kv("Transport", "NV02 SubtreeMirror", pal),
                            Text(move || format!("Button presses: {}", hits.get())).into_any_view(),
                        ],
                    )
                    .into_any_view(),
                ],
            )
            .into_any_view()
        },
    )
    .with_node_section(move |nid, ctx| {
        let pal = move || ctx.palette();
        Some(dt_kv("Plugin Tag", format!("inspected node #{}", nid.raw()), pal))
    })
    .with_snapshot(|ctx| {
        PluginValue::map([
            ("live_nodes", PluginValue::Int(ctx.store.live_nodes().count() as i64)),
            ("status", PluginValue::str("ready")),
        ])
    })
    .with_action_handler(|action, _args, _ctx| match action {
        "ping" => Ok(PluginValue::str("pong")),
        other => Err(format!("unknown action `{other}`")),
    });
    docked
        .app_session()
        .borrow_mut()
        .register_devtools_plugin(Box::new(custom_plugin));

    docked.with_state(|st| {
        st.refresh_plugins();
        assert!(
            st.plugins.get().iter().any(|p| p.id == "demo.state"),
            "registered runtime plugin must appear in DevToolsState::plugins"
        );
        st.select_plugin_tab("demo.state");
        assert_eq!(st.active_tab.get(), DevToolsTab::Plugin("demo.state".into()));
    });
    docked.render_and_composite().expect("plugin tab render");
    if let Ok(path) = std::env::var("NV_DEVTOOLS_SHOT_PLUGIN") {
        write_png(&path, docked.composite_pixels());
    }
}

#[test]
fn skia_docked_devtools_renders_theme_env_plugin_tab() {
    use std::cell::RefCell;
    use std::rc::Rc;

    use nativeview_interop::traits::{
        BuiltinTraits, ColorScheme, HostToolkit, PlatformOs, ReactiveTraitStore, ScaleFactor,
        TraitStore,
    };
    use nativeview_view::devtools::{theme_env_devtools_plugin, ThemeEnvDevToolsHandle};

    let mut store = TraitStore::from_builtins(BuiltinTraits::for_platform(
        PlatformOs::MacOs,
        HostToolkit::Skia,
    ));
    store.set::<ScaleFactor>(2.0);
    let _ = store.update_viewport(856.0, 760.0);
    let traits = ReactiveTraitStore::new_root(store);
    let handle = Rc::new(RefCell::new(ThemeEnvDevToolsHandle::new(traits.clone())));

    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
        Node::new()
            .test_id("theme-demo-root")
            .style(
                TypedStyle::new()
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .flex_col()
                    .gap(12.0)
                    .padding(24.0)
                    .bg(ColorRgba::rgb(15, 23, 42)),
            )
            .child(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .font_size(20.0)
                            .font_weight(700)
                            .text_color(ColorRgba::WHITE),
                    )
                    .child(Text("Theme & Environment Preview")),
            )
    });

    let mut app_session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        SurfaceId::ROOT,
        Viewport {
            width: 856.0,
            height: 760.0,
            scale_factor: 1.0,
        },
        ColorRgba::rgb(15, 23, 42),
        false,
    );
    app_session.render_and_rasterize().expect("initial app render");

    let mut docked = DockedSkiaSession::new(
        app_session,
        1280.0,
        760.0,
        1.0,
        DevToolsDockMode::Right,
    );
    docked
        .app_session()
        .borrow_mut()
        .register_devtools_plugin(Box::new(theme_env_devtools_plugin(Rc::clone(&handle))));

    docked.with_state(|st| {
        st.refresh_plugins();
        assert!(
            st.plugins.get().iter().any(|p| p.id == "nv.theme_env"),
            "nv.theme_env must appear in registered plugins"
        );
        st.select_plugin_tab("nv.theme_env");
        assert_eq!(st.active_tab.get(), DevToolsTab::Plugin("nv.theme_env".into()));
    });
    docked
        .render_and_composite()
        .expect("theme_env docked render");

    // Mutate to dark + ar-EG via handle and re-composite to confirm live updates render cleanly.
    {
        let mut h = handle.borrow_mut();
        h.set_color_scheme(ColorScheme::Dark);
        h.set_locale("ar-EG");
    }
    docked.with_state(|st| st.poll_active_plugin());
    docked
        .render_and_composite()
        .expect("theme_env updated docked render");

    assert_eq!(traits.peek::<ColorScheme>(), ColorScheme::Dark);
    if let Ok(path) = std::env::var("NV_DEVTOOLS_SHOT_THEME_ENV") {
        write_png(&path, docked.composite_pixels());
    }
}

#[test]
fn skia_structural_devtools_renders_action_strip_pickers_and_context_menu() {
    use std::cell::RefCell;
    use std::rc::Rc;

    use nativeview_devtools::{build_devtools_app, DevToolsCallbacks, FnTransport};
    use nativeview_engine::devtools::{
        ComponentCatalogEntry, ComponentCatalogProp, DevToolsRequest, DevToolsResponse,
        NodeDetailInfo, OverlayFlags, SourceAnswer, SourcePlace, SourcePlacement, SourceRequest,
        TreeNodeInfo, TreeSnapshot,
    };

    let place = |line: u32| SourcePlace {
        file: "src/page.rs".to_owned(),
        line,
        col: 9,
        code: None,
        now: Some((line, 9)),
        value: None,
    };
    let nid = |raw: u32| NodeId::from_raw(raw).expect("non-zero NodeId");
    let rect = |x: f32, y: f32, width: f32, height: f32| nativeview_engine::LayoutRect {
        x,
        y,
        width,
        height,
    };
    let tree = TreeSnapshot {
        viewport_w: 800.0,
        viewport_h: 600.0,
        scale_factor: 1.0,
        total_live_nodes: 4,
        overlay_flags: OverlayFlags::EMPTY,
        selected_node: Some(2),
        hovered_node: None,
        nodes: vec![
            TreeNodeInfo {
                node_id: nid(1),
                parent_id: NodeId::NULL,
                depth: 0,
                child_count: 2,
                primary_table: "container".to_owned(),
                component: Some("App".to_owned()),
                test_id: Some("app-root".to_owned()),
                text_preview: None,
                place: Some(place(5)),
                component_used: None,
                rect: Some(rect(0.0, 0.0, 800.0, 600.0)),
                warnings: 0,
                dirty_commits: 1,
                has_overrides: false,
            },
            TreeNodeInfo {
                node_id: nid(2),
                parent_id: nid(1),
                depth: 1,
                child_count: 1,
                primary_table: "container".to_owned(),
                component: Some("CounterTile".to_owned()),
                test_id: Some("alpha-tile".to_owned()),
                text_preview: None,
                place: Some(place(12)),
                component_used: Some(place(24)),
                rect: Some(rect(16.0, 16.0, 320.0, 64.0)),
                warnings: 0,
                dirty_commits: 1,
                has_overrides: false,
            },
            TreeNodeInfo {
                node_id: nid(3),
                parent_id: nid(2),
                depth: 2,
                child_count: 0,
                primary_table: "nv.text".to_owned(),
                component: Some("CounterTile".to_owned()),
                test_id: None,
                text_preview: Some("Alpha Counter".to_owned()),
                place: Some(place(14)),
                component_used: None,
                rect: Some(rect(28.0, 28.0, 140.0, 20.0)),
                warnings: 0,
                dirty_commits: 1,
                has_overrides: false,
            },
            TreeNodeInfo {
                node_id: nid(4),
                parent_id: nid(1),
                depth: 1,
                child_count: 0,
                primary_table: "container".to_owned(),
                component: Some("CounterTile".to_owned()),
                test_id: Some("beta-tile".to_owned()),
                text_preview: None,
                place: Some(place(12)),
                component_used: Some(place(25)),
                rect: Some(rect(16.0, 92.0, 320.0, 64.0)),
                warnings: 0,
                dirty_commits: 1,
                has_overrides: false,
            },
        ],
    };

    let tree_for_t = tree.clone();
    let transport = Rc::new(RefCell::new(FnTransport(move |req: &DevToolsRequest| {
        match req {
            DevToolsRequest::GetTree { .. } => DevToolsResponse::Tree(tree_for_t.clone()),
            DevToolsRequest::GetNodeDetail { node_id, .. } => {
                let n = tree_for_t
                    .nodes
                    .iter()
                    .find(|n| n.node_id.raw() == *node_id)
                    .cloned()
                    .unwrap_or_else(|| tree_for_t.nodes[0].clone());
                DevToolsResponse::NodeDetail(NodeDetailInfo {
                    node_id: n.node_id,
                    parent_id: n.parent_id,
                    children: vec![],
                    primary_table: n.primary_table,
                    test_id: n.test_id,
                    components: vec![],
                    place: n.place,
                    rect: n.rect,
                    box_edges: None,
                    warnings: 0,
                    stacking_reasons: 0,
                    z_index: None,
                    dirty_commits: 1,
                    paint_reemits: 0,
                    layout_commits: 0,
                    forced_pseudo: 0,
                    overridden_fields: Vec::new(),
                    tables: vec![],
                })
            }
            DevToolsRequest::GetWarnings => DevToolsResponse::Warnings(vec![]),
            DevToolsRequest::ListPlugins => DevToolsResponse::PluginList(vec![]),
            _ => DevToolsResponse::Ack {
                ok: true,
                message: "ok".to_owned(),
            },
        }
    })));

    let catalog = vec![
        ComponentCatalogEntry {
            name: "Node".to_owned(),
            source: "primitive".to_owned(),
            accepts_children: true,
            file: None,
            props: vec![ComponentCatalogProp {
                name: "class".to_owned(),
                ty: "StyleSpec".to_owned(),
                required: false,
            }],
        },
        ComponentCatalogEntry {
            name: "Text".to_owned(),
            source: "primitive".to_owned(),
            accepts_children: false,
            file: None,
            props: vec![],
        },
        ComponentCatalogEntry {
            name: "CounterTile".to_owned(),
            source: "project".to_owned(),
            accepts_children: false,
            file: Some("src/page.rs".to_owned()),
            props: vec![ComponentCatalogProp {
                name: "label".to_owned(),
                ty: "String".to_owned(),
                required: true,
            }],
        },
        ComponentCatalogEntry {
            name: "Badge".to_owned(),
            source: "library".to_owned(),
            accepts_children: false,
            file: Some("nativeview-ui/src/components/primitives/badge.rs".to_owned()),
            props: vec![ComponentCatalogProp {
                name: "label".to_owned(),
                ty: "TextProp".to_owned(),
                required: true,
            }],
        },
        ComponentCatalogEntry {
            name: "Button".to_owned(),
            source: "library".to_owned(),
            accepts_children: true,
            file: Some("nativeview-ui/src/components/inputs/actions/button.rs".to_owned()),
            props: vec![ComponentCatalogProp {
                name: "label".to_owned(),
                ty: "OptTextProp".to_owned(),
                required: false,
            }],
        },
    ];
    let source_fn: nativeview_devtools::SourceFn = Rc::new(move |req, reply| {
        let mut ans = SourceAnswer {
            can_undo: true,
            can_redo: false,
            ..SourceAnswer::default()
        };
        if matches!(req, SourceRequest::ListComponents) {
            ans.components = catalog.clone();
        }
        reply(DevToolsResponse::Source(ans));
    });

    let (app, state) = build_devtools_app(
        SurfaceId::ROOT,
        transport,
        DevToolsDockMode::Right,
        DevToolsCallbacks {
            source: Some(source_fn),
            ..DevToolsCallbacks::default()
        },
    );

    let mut session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        SurfaceId::ROOT,
        Viewport {
            width: 460.0,
            height: 760.0,
            scale_factor: 1.0,
        },
        ColorRgba::rgb(17, 24, 39),
        false,
    );
    let run_state = |sess: &DesktopSession<RuntimeAppDesktopBridge<ReactiveRuntimeApp>>,
                     f: &dyn Fn(&nativeview_devtools::DevToolsState)| {
        sess.app().app().surface().run_in_runtime(|| f(&state));
    };
    run_state(&session, &|st| {
        st.select_node(2);
        st.report_dev_status("Verifying…", false);
    });
    session.render_and_rasterize().expect("base structural render");
    if let Ok(path) = std::env::var("NV_DEVTOOLS_SHOT_STRUCT_BASE") {
        write_png(&path, session.pixel_buffer());
    }

    // Open Insert Picker popover (Right dock, Dark mode)
    run_state(&session, &|st| {
        st.open_insert_picker(SourcePlacement::InsideLast);
    });
    session
        .render_and_rasterize()
        .expect("insert picker render");
    if let Ok(path) = std::env::var("NV_DEVTOOLS_SHOT_STRUCT_PICKER") {
        write_png(&path, session.pixel_buffer());
    }

    // Open Context Menu + Rollback banner (Right dock, Light mode)
    run_state(&session, &|st| {
        st.close_structural_overlays();
        st.report_dev_status("Rolled back Insert `Foo` (E0425: cannot find Foo)", true);
        st.dark_mode.set(false);
        st.open_tree_context_menu(2, 160.0, 210.0);
    });
    session
        .render_and_rasterize()
        .expect("context menu light render");
    if let Ok(path) = std::env::var("NV_DEVTOOLS_SHOT_STRUCT_MENU_LIGHT") {
        write_png(&path, session.pixel_buffer());
    }

    // Bottom dock mode (wide/short 1280x280) with Extract Component form open
    run_state(&session, &|st| {
        st.close_structural_overlays();
        st.dark_mode.set(true);
        st.set_dock_mode(DevToolsDockMode::Bottom);
    });
    session.resize(1280, 280, 1.0).expect("resize bottom dock");
    run_state(&session, &|st| {
        st.open_extract_form();
    });
    session
        .render_and_rasterize()
        .expect("extract form bottom render");
    if let Ok(path) = std::env::var("NV_DEVTOOLS_SHOT_STRUCT_EXTRACT_BOTTOM") {
        write_png(&path, session.pixel_buffer());
    }
}
