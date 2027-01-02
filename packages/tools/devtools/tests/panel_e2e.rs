//! End-to-end tests driving `nativeview-devtools` (`DevToolsView` + `DevToolsState`) inside an
//! isolated `ReactiveSurface` against a separate inspected app surface over `DevToolsTransport`,
//! verifying zero observer effect, search/collapse, Mode B ↔ Mode A switching, live field edits,
//! and reset.
#![cfg(test)]

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_devtools::{
    build_devtools_app, DevToolsCallbacks, DevToolsDockMode, DevToolsTab, FnTransport,
    OVERLAY_BOX_MODEL, OVERLAY_PICKER,
};
use nativeview_engine::semantics::StaticSemanticOracle;
use nativeview_engine::devtools::{
    DevToolsAgent, DevToolsContext, DevToolsRequest, DevToolsResponse, DevToolsStore, NodeHeatInfo,
    SourceAnswer, SourcePlace, SourceRequest, PSEUDO_HOVER,
};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_layout::compute_node_diagnostics;
use nativeview_store::{ChangeSet, NodeStore, Transaction};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{TextContent, Visual};
use nativeview_tables::TestIdExt;
use nativeview_test_support::text::{test_id_text, TextScope};
use nativeview_view::{component, view, ReactiveSurface, View};

#[component]
fn DemoCard(title: String) -> impl View {
    view! {
        Node(
            test_id: "demo-card",
            style: TypedStyle::new()
                .width_px(180.0)
                .height_px(90.0)
                .margin_top(12.0)
                .padding(10.0)
                .bg(ColorRgba::rgb(37, 99, 235)),
        ) {
            Text(title)
        }
    }
}

struct InspectedFixture {
    surface: ReactiveSurface,
    backend: HeadlessBackend,
    agent: DevToolsAgent,
    viewport: Viewport,
    overlay_flags: u8,
    selected: Option<nativeview_abi::NodeId>,
    hovered: Option<nativeview_abi::NodeId>,
}

impl InspectedFixture {
    fn new() -> Self {
        Self::with_view(|| {
            view! {
                Node(
                    test_id: "app-root",
                    style: TypedStyle::new().width_px(400.0).height_px(300.0).flex_col(),
                ) {
                    DemoCard(title: "Live Card".to_owned())
                }
            }
        })
    }

    fn with_view<V: View + 'static>(root: impl FnOnce() -> V + 'static) -> Self {
        let viewport = Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        };
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, root);
        surface.set_component_trace_enabled(true);
        let mut backend = HeadlessBackend::new();
        backend.set_viewport(SurfaceId::ROOT, viewport);
        surface.commit_to(FrameId(1), &mut backend).unwrap();
        Self {
            surface,
            backend,
            agent: DevToolsAgent::new(),
            viewport,
            overlay_flags: 0,
            selected: None,
            hovered: None,
        }
    }

    fn handle(&mut self, req: &DevToolsRequest) -> DevToolsResponse {
        struct SurfaceMut<'a> {
            surface: &'a mut ReactiveSurface,
            backend: &'a mut HeadlessBackend,
        }
        impl DevToolsStore for SurfaceMut<'_> {
            fn store(&self) -> &NodeStore {
                self.surface.store()
            }
            fn edit(&mut self, f: &mut dyn FnMut(&mut Transaction<'_>)) -> Result<(), String> {
                let mut changes = ChangeSet::default();
                {
                    let mut tx = self.surface.store_mut().tx();
                    f(&mut tx);
                    tx.commit_into(&mut changes);
                }
                if !changes.is_empty() {
                    self.backend
                        .commit(self.surface.store(), &changes)
                        .map_err(|e| e.to_string())?;
                }
                Ok(())
            }
        }

        let vp = self.viewport;
        let overlay_flags = self.overlay_flags;
        let selected = self.selected;
        let hovered = self.hovered;
        let is_mutation = matches!(
            req,
            DevToolsRequest::SetFieldOverride { .. } | DevToolsRequest::ResetOverrides { .. }
        );
        let (resp, effects) = if is_mutation {
            let mut sm = SurfaceMut {
                surface: &mut self.surface,
                backend: &mut self.backend,
            };
            self.agent
                .handle(req, &mut sm, &DevToolsContext::noop(vp))
        } else {
            let backend = &self.backend;
            let ctx = DevToolsContext {
                viewport: vp,
                overlay_flags: nativeview_engine::devtools::OverlayFlags(overlay_flags),
                selected_node: selected,
                hovered_node: hovered,
                layout_of: &|id| backend.layout_of(id),
                styles: &StaticSemanticOracle,
                background_of: &|store, id| {
                    Some(backend.scene().style_cascade().scalar(store, id, Visual::BACKGROUND))
                },
                diagnostics_of: &|s, id, rect| {
                    compute_node_diagnostics(s, id, rect, vp, backend.layout_engine().box_edges_of(id))
                },
                hit_test: &|s, x, y| backend.scene().hit_test_painted(s, x, y),
                heat_of: &|_| NodeHeatInfo::default(),
                origins_of: &|nodes, fields| self.surface.origins_of(nodes, fields),
                reactivity_graph: &|| self.surface.reactivity_graph_wire(),
                animations: &Vec::new,
                component_page: &|r| self.surface.component_page(r),
            };
            let mut ro = nativeview_engine::devtools::ReadOnlyStore(self.surface.store());
            self.agent.handle(req, &mut ro, &ctx)
        };
        if let Some(f) = effects.overlay_flags {
            self.overlay_flags = f.bits();
        }
        if let Some(sel) = effects.selected_node {
            self.selected = sel;
        }
        if let Some(hov) = effects.hovered_node {
            self.hovered = hov;
        }
        resp
    }
}

#[test]
fn devtools_ui_isolates_store_picks_edits_switches_dock_modes_and_resets() {
    let fixture = Rc::new(RefCell::new(InspectedFixture::new()));
    let app_initial_nodes = fixture.borrow().surface.store().live_nodes().count();

    let fx_t = Rc::clone(&fixture);
    let transport = Rc::new(RefCell::new(FnTransport(move |req: &DevToolsRequest| {
        fx_t.borrow_mut().handle(req)
    })));

    let dock_events: Rc<RefCell<Vec<DevToolsDockMode>>> = Rc::new(RefCell::new(Vec::new()));
    let dock_log = Rc::clone(&dock_events);
    let callbacks = DevToolsCallbacks {
        on_dock_change: Some(Rc::new(move |mode| {
            dock_log.borrow_mut().push(mode);
        })),
        ..DevToolsCallbacks::default()
    };

    // Build isolated DevTools surface in default Mode B (`Right` docked) and mount Frame 1.
    let (mut dt_app, dt_state) = build_devtools_app(
        SurfaceId::from_raw_or_null(99),
        transport,
        DevToolsDockMode::Right,
        callbacks,
    );
    let _ = dt_app.surface_mut().reconcile_frame(FrameId(1));

    // Zero observer effect: inspected app's live node count did NOT grow when DevTools mounted!
    assert_eq!(
        fixture.borrow().surface.store().live_nodes().count(),
        app_initial_nodes
    );
    // Meanwhile the isolated DevTools surface rendered its own UI tree with toolbar + tree + inspector.
    assert!(dt_app.surface().store().find_by_test_id("nv-devtools-root").is_some());
    assert!(dt_app.surface().store().find_by_test_id("nv-devtools-toolbar").is_some());
    assert!(dt_app.surface().store().find_by_test_id("nv-devtools-tree-pane").is_some());
    assert!(dt_app.surface().store().find_by_test_id("nv-devtools-inspector-pane").is_some());

    // Search filters tree to `DemoCard` while preserving ancestor chain.
    dt_app.surface().run_in_runtime(|| {
        dt_state.search_query.set("demo-card".to_owned());
        let rows = dt_state.visible_tree_rows();
        assert!(rows.iter().any(|r| r.test_id.as_deref() == Some("demo-card")));
        assert!(rows.iter().any(|r| r.component.as_deref() == Some("DemoCard")));
        dt_state.search_query.set(String::new());

        // Picker mode + live hit-test at (40, 40) selects DemoCard (or its text child) and loads detail!
        dt_state.toggle_overlay_flag(OVERLAY_PICKER);
        assert_ne!(dt_state.overlay_flags.get() & OVERLAY_PICKER, 0);
        let picked = dt_state.pick_at(40.0, 40.0).expect("hit inside DemoCard");
        assert_eq!(dt_state.overlay_flags.get() & OVERLAY_PICKER, 0);
        assert_ne!(dt_state.overlay_flags.get() & OVERLAY_BOX_MODEL, 0);
        assert_eq!(dt_state.selected_id.get(), Some(picked));

        // Select `demo-card` explicitly and verify component stack + box model edges!
        let card_id = dt_state
            .tree
            .get()
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.test_id.as_deref() == Some("demo-card"))
            .unwrap()
            .node_id
            .raw();
        dt_state.select_node(card_id);
        let detail = dt_state.detail.get().expect("detail loaded");
        assert_eq!(detail.components.len(), 1);
        assert_eq!(detail.components[0].name, "DemoCard");
        let edges = detail.box_edges.expect("box edges computed");
        assert!((edges.margin[0] - 12.0).abs() < 0.5);
        assert!((edges.padding[0] - 10.0).abs() < 0.5);

        // Live field override updates the inspected app's Visual::background!
        assert!(dt_state.apply_override("nv.visual", "background", "#ff0055"));
        let card_nid = nativeview_abi::NodeId::from_raw(card_id).unwrap();
        assert_eq!(
            fixture.borrow().surface.store().row::<Visual>(card_nid).background(),
            nativeview_store::Rgba::rgb(0xff, 0x00, 0x55)
        );

        // Invalid override surfaces inline error without crashing.
        assert!(!dt_state.apply_override("nv.visual", "background", "not-a-color"));
        assert!(dt_state.status_error.get().is_some());

        // Forced pseudo-state toggles cleanly.
        dt_state.toggle_forced_pseudo(PSEUDO_HOVER);
        assert_eq!(dt_state.detail.get().unwrap().forced_pseudo, PSEUDO_HOVER);

        // Reset restores the exact original blue color!
        dt_state.reset_overrides(false);
        assert_eq!(
            fixture.borrow().surface.store().row::<Visual>(card_nid).background(),
            nativeview_store::Rgba::rgb(37, 99, 235)
        );

        // Switch from Mode B (Right -> Bottom) to Mode A (Detached pop-out) and verify callback.
        dt_state.set_dock_mode(DevToolsDockMode::Bottom);
        dt_state.set_dock_mode(DevToolsDockMode::Detached);
        dt_state.active_tab.set(DevToolsTab::Warnings);
    });

    // Reconcile DevTools UI after all state updates & verify box-model / warnings view rendered cleanly.
    let _ = dt_app.surface_mut().reconcile_frame(FrameId(2));
    assert!(dt_app
        .surface()
        .store()
        .find_by_test_id("nv-devtools-warnings-pane")
        .is_some());
    assert_eq!(
        *dock_events.borrow(),
        vec![DevToolsDockMode::Bottom, DevToolsDockMode::Detached]
    );
    // Inspected app's TextContent is untouched throughout.
    let fx = fixture.borrow();
    let has_text = fx
        .surface
        .store()
        .live_nodes()
        .any(|id| fx.surface.store().try_row::<TextContent>(id).is_some_and(|t| t.text() == "Live Card"));
    assert!(has_text);
    drop(fx);

    // Register a runtime ViewDevToolsPlugin dynamically AFTER boot and verify tab + snapshot + action.
    use nativeview_devtools::kit::{dt_button, dt_scroll_pane, dt_section};
    use nativeview_devtools::ViewDevToolsPlugin;
    use nativeview_engine::devtools::{DevToolsPluginMeta, PluginValue};
    use nativeview_reactive::LocalSignal;
    use nativeview_view::{IntoAnyView, Text};

    let plugin = ViewDevToolsPlugin::new(
        DevToolsPluginMeta {
            id: "test.live_plugin".into(),
            title: "Live".into(),
            category: "test".into(),
            has_ui: true,
            has_node_inspector: true,
            actions: vec![],
        },
        move |ctx| {
            let count = LocalSignal::new(0u32);
            let pal = move || ctx.palette();
            dt_scroll_pane(
                pal,
                vec![dt_section(
                    "Live Counter",
                    pal,
                    vec![
                        Text(move || format!("Clicks: {}", count.get())).into_any_view(),
                        dt_button("live-inc", "+1", pal, move || count.set(count.get() + 1)),
                    ],
                )
                .into_any_view()],
            )
            .into_any_view()
        },
    )
    .with_node_section(|nid, ctx| {
        let pal = move || ctx.palette();
        Some(nativeview_devtools::kit::dt_kv("Extra", format!("#{}", nid.raw()), pal))
    })
    .with_snapshot(|_| PluginValue::map([("ok", PluginValue::Bool(true))]));

    fixture.borrow_mut().agent.register_plugin(Box::new(plugin));
    dt_app.surface().run_in_runtime(|| {
        dt_state.refresh_plugins();
        assert_eq!(dt_state.plugins.get().len(), 1);
        dt_state.select_plugin_tab("test.live_plugin");
    });
    let _ = dt_app.surface_mut().reconcile_frame(FrameId(3));

    assert!(dt_app
        .surface()
        .store()
        .live_nodes()
        .any(|id| dt_app.surface().store().try_row::<TextContent>(id).is_some_and(|t| t.text() == "Clicks: 0")));

    // Click the mirrored button inside the DevTools panel and verify incremental NV02 update!
    let inc_btn = dt_app
        .surface()
        .store()
        .find_by_test_id("live-inc")
        .expect("mirrored live-inc button");
    let mut click_batch = nativeview_abi::EventBatchBuf::new();
    click_batch.push_press(
        SurfaceId::from_raw_or_null(99),
        inc_btn,
        nativeview_abi::TimestampUs(10),
        4.0,
        4.0,
    );
    dt_app.surface_mut().dispatch_events(click_batch.as_validated());
    let _ = dt_app.surface_mut().reconcile_frame(FrameId(4));
    assert!(dt_app
        .surface()
        .store()
        .live_nodes()
        .any(|id| dt_app.surface().store().try_row::<TextContent>(id).is_some_and(|t| t.text() == "Clicks: 1")));
}

/// Presses `test_id` in the DevTools panel.
fn press(dt_app: &mut nativeview_app::ReactiveRuntimeApp, test_id: &str, frame: u64) {
    let target = dt_app
        .surface()
        .store()
        .find_by_test_id(test_id)
        .unwrap_or_else(|| panic!("no `{test_id}` in the panel"));
    let mut batch = nativeview_abi::EventBatchBuf::new();
    batch.push_press(
        SurfaceId::from_raw_or_null(99),
        target,
        nativeview_abi::TimestampUs(frame),
        1.0,
        1.0,
    );
    dt_app.surface_mut().dispatch_events(batch.as_validated());
    let _ = dt_app.surface_mut().reconcile_frame(FrameId(frame));
}

/// Adds places to `response`, like an app that records them.
fn with_places(mut response: DevToolsResponse) -> DevToolsResponse {
    let place = |line| Some(SourcePlace { file: "app/src/card.rs".into(), line, col: 9, ..SourcePlace::default() });
    match &mut response {
        DevToolsResponse::Tree(tree) => {
            for node in &mut tree.nodes {
                node.place = place(node.node_id.raw());
            }
        }
        DevToolsResponse::NodeDetail(detail) => {
            detail.place = place(detail.node_id.raw());
            for (i, component) in detail.components.iter_mut().enumerate() {
                component.used = place(100 + i as u32);
            }
            for field in detail.tables.iter_mut().flat_map(|t| &mut t.fields) {
                field.places = place(200).into_iter().collect();
            }
        }
        _ => {}
    }
    response
}

#[test]
fn the_inspector_shows_and_opens_the_places_in_the_source() {
    let fixture = Rc::new(RefCell::new(InspectedFixture::new()));
    let fx = Rc::clone(&fixture);
    let opened: Rc<RefCell<Vec<String>>> = Rc::default();
    let log = Rc::clone(&opened);
    let transport = Rc::new(RefCell::new(FnTransport(move |req: &DevToolsRequest| match req {
        DevToolsRequest::Source(SourceRequest::Open(place)) => {
            log.borrow_mut().push(place.to_string());
            match log.borrow().len() {
                1..=3 => DevToolsResponse::Source(SourceAnswer::default()),
                _ => DevToolsResponse::Error { code: 400, message: "no editor".to_owned() },
            }
        }
        // `nv dev` is there.
        DevToolsRequest::Source(SourceRequest::Read(asked)) => {
            let places = asked.iter().map(|question| question.place.clone()).collect();
            DevToolsResponse::Source(SourceAnswer { places, ..SourceAnswer::default() })
        }
        req => with_places(fx.borrow_mut().handle(req)),
    })));
    let (mut dt_app, dt_state) = build_devtools_app(
        SurfaceId::from_raw_or_null(99),
        transport,
        DevToolsDockMode::Right,
        DevToolsCallbacks::default(),
    );
    let _ = dt_app.surface_mut().reconcile_frame(FrameId(1));
    let detail = dt_app.surface().run_in_runtime(|| {
        let tree = dt_state.tree.get().unwrap();
        let card = tree.nodes.iter().find(|n| n.test_id.as_deref() == Some("demo-card")).unwrap();
        assert_eq!(card.place.as_ref().unwrap().line, card.node_id.raw());
        dt_state.select_node(card.node_id.raw());
        dt_state.detail.get().unwrap()
    });
    let _ = dt_app.surface_mut().reconcile_frame(FrameId(2));

    let background = detail
        .tables
        .iter()
        .flat_map(|t| &t.fields)
        .find(|f| f.name == "background")
        .expect("the card has a background");
    let used = detail.components[0].used.clone().unwrap();
    press(&mut dt_app, "nv-dt-place-element", 3);
    press(&mut dt_app, "nv-dt-place-used", 4);
    let row = test_id_text(dt_app.surface().store(), "nv-dt-place-nv.visual.background", TextScope::All);
    assert!(row.starts_with("card.rs:200"), "{row}");
    assert_eq!(*opened.borrow(), [detail.place.unwrap().to_string(), used.to_string()]);

    dt_app.surface().run_in_runtime(|| dt_state.open_source(&background.places[0]));
    assert_eq!(dt_app.surface().run_in_runtime(|| dt_state.status_error.get()), None);
    dt_app.surface().run_in_runtime(|| dt_state.open_source(&background.places[0]));
    let _ = dt_app.surface_mut().reconcile_frame(FrameId(5));
    assert!(
        dt_app.surface().store().find_by_test_id("nv-dt-error").is_some(),
        "an editor that does not open says why"
    );
}

#[path = "panel_e2e/tree_layout.rs"]
mod tree_layout;
