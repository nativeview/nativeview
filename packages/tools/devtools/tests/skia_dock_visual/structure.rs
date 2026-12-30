use super::*;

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
