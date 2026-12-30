//! Tests for DevTools UI Component Page toggle, ancestor stack switcher, inherit-by-default
//! surroundings controls, in-app close / selection sync, and `SetComponentPage` protocol dispatch.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_engine::devtools::{
    ComponentInfo, ComponentPageAxisInfo, ComponentPageRequest, ComponentPageStatus,
    ComponentPageSurroundings, ComponentQuery, ComponentUse, DevToolsRequest, DevToolsResponse,
    NodeDetailInfo, SourcePlace, SourceRequest, TreeNodeInfo, TreeSnapshot,
};
use nativeview_tables::tables::{DebugId, TextContent};
use nativeview_view::{Node, ReactiveSurface};

use nativeview_devtools::{
    DevToolsCallbacks, DevToolsDockMode, DevToolsState, FnTransport, devtools_view,
};

fn place(file: &str, line: u32, col: u32) -> SourcePlace {
    SourcePlace {
        file: file.into(),
        line,
        col,
        ..SourcePlace::default()
    }
}

#[test]
fn devtools_component_page_toggle_and_surroundings_controls_drive_protocol() {
    let sent: Rc<RefCell<Vec<DevToolsRequest>>> = Rc::new(RefCell::new(Vec::new()));
    let sent_t = Rc::clone(&sent);
    let card_place = place("src/card.rs", 10, 8);
    let card_place_t = card_place.clone();

    let mock_surr = Rc::new(Cell::new(ComponentPageSurroundings::default()));
    let mock_surr_t = Rc::clone(&mock_surr);
    let transport = Rc::new(RefCell::new(FnTransport(move |req: &DevToolsRequest| {
        sent_t.borrow_mut().push(req.clone());
        match req {
            DevToolsRequest::GetTree { .. } => DevToolsResponse::Tree(TreeSnapshot {
                viewport_w: 800.0,
                viewport_h: 600.0,
                scale_factor: 1.0,
                total_live_nodes: 2,
                overlay_flags: nativeview_engine::devtools::OverlayFlags::EMPTY,
                selected_node: Some(2),
                hovered_node: None,
                nodes: vec![
                    TreeNodeInfo {
                        node_id: nativeview_abi::NodeId::from_raw_or_null(1),
                        parent_id: nativeview_abi::NodeId::NULL,
                        depth: 0,
                        child_count: 1,
                        primary_table: "container".into(),
                        component: None,
                        test_id: None,
                        text_preview: None,
                        place: None,
                        component_used: None,
                        rect: None,
                        warnings: 0,
                        dirty_commits: 0,
                        has_overrides: false,
                    },
                    TreeNodeInfo {
                        node_id: nativeview_abi::NodeId::from_raw_or_null(2),
                        parent_id: nativeview_abi::NodeId::from_raw_or_null(1),
                        depth: 1,
                        child_count: 0,
                        primary_table: "container".into(),
                        component: Some("KpiCard".into()),
                        test_id: Some("kpi".into()),
                        text_preview: None,
                        place: Some(card_place_t.clone()),
                        component_used: None,
                        rect: None,
                        warnings: 0,
                        dirty_commits: 0,
                        has_overrides: false,
                    },
                ],
            }),
            DevToolsRequest::GetNodeDetail { node_id: 2, .. } => {
                DevToolsResponse::NodeDetail(NodeDetailInfo {
                    node_id: nativeview_abi::NodeId::from_raw_or_null(2),
                    parent_id: nativeview_abi::NodeId::from_raw_or_null(1),
                    children: vec![],
                    primary_table: "container".into(),
                    test_id: Some("kpi".into()),
                    components: vec![ComponentUse {
                        name: "KpiCard".into(),
                        defined: Some(card_place_t.clone()),
                        used: None,
                        inputs: vec![],
                    }],
                    place: Some(card_place_t.clone()),
                    rect: None,
                    box_edges: None,
                    warnings: 0,
                    stacking_reasons: 0,
                    z_index: None,
                    dirty_commits: 0,
                    paint_reemits: 0,
                    layout_commits: 0,
                    forced_pseudo: 0,
                    overridden_fields: vec![],
                    tables: vec![],
                })
            }
            DevToolsRequest::Source(SourceRequest::Read(_)) => {
                DevToolsResponse::Source(Default::default())
            }
            DevToolsRequest::Source(SourceRequest::Component(ComponentQuery::Place(_))) => {
                DevToolsResponse::Component(ComponentInfo {
                    name: "KpiCard".into(),
                    file: "src/card.rs".into(),
                    line: 10,
                    col: 8,
                    props: vec![],
                    recipe: None,
                    uses: vec![],
                    shared: vec![],
                })
            }
            DevToolsRequest::SetComponentPage(ComponentPageRequest::Open {
                surroundings, ..
            }) => {
                mock_surr_t.set(*surroundings);
                DevToolsResponse::ComponentPage(ComponentPageStatus {
                    open: true,
                    component: Some("KpiCard".into()),
                    defined: Some(card_place_t.clone()),
                    active_uses: 2,
                    repeatable: true,
                    missing_inputs: vec![],
                    axes: vec![ComponentPageAxisInfo {
                        name: "variant".into(),
                        is_bool: false,
                        cases: vec!["Default".into(), "Compact".into()],
                        active_case: Some(0),
                    }],
                    surroundings: *surroundings,
                    overlay_root: Some(900),
                })
            }
            DevToolsRequest::SetComponentPage(ComponentPageRequest::UpdateSurroundings(surr)) => {
                mock_surr_t.set(*surr);
                DevToolsResponse::ComponentPage(ComponentPageStatus {
                    open: true,
                    component: Some("KpiCard".into()),
                    defined: Some(card_place_t.clone()),
                    active_uses: 2,
                    repeatable: true,
                    missing_inputs: vec![],
                    axes: vec![],
                    surroundings: *surr,
                    overlay_root: Some(900),
                })
            }
            DevToolsRequest::SetComponentPage(ComponentPageRequest::Status) => {
                DevToolsResponse::ComponentPage(ComponentPageStatus {
                    open: true,
                    component: Some("KpiCard".into()),
                    defined: Some(card_place_t.clone()),
                    active_uses: 2,
                    repeatable: true,
                    missing_inputs: vec![],
                    axes: vec![],
                    surroundings: mock_surr_t.get(),
                    overlay_root: Some(900),
                })
            }
            DevToolsRequest::SetComponentPage(ComponentPageRequest::Close) => {
                DevToolsResponse::ComponentPage(ComponentPageStatus::default())
            }
            _ => DevToolsResponse::Ack {
                ok: true,
                message: "ok".into(),
            },
        }
    })));

    let state_slot: Rc<RefCell<Option<DevToolsState>>> = Rc::new(RefCell::new(None));
    let state_init = Rc::clone(&state_slot);
    let mut panel = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let state = DevToolsState::new(
            transport,
            DevToolsDockMode::Right,
            DevToolsCallbacks::default(),
        );
        *state_init.borrow_mut() = Some(state.clone());
        Node::new().child(devtools_view(state))
    });
    panel.reconcile(FrameId(1));

    let has_tid = |s: &ReactiveSurface, tid: &str| {
        s.store().live_nodes().any(|id| {
            s.store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == tid)
        })
    };
    let has_text = |s: &ReactiveSurface, needle: &str| {
        s.store().live_nodes().any(|id| {
            s.store()
                .try_row::<TextContent>(id)
                .is_some_and(|t| t.text().contains(needle))
        })
    };

    let state = state_slot.borrow().clone().unwrap();
    // 1. Default surroundings inherit the app's environment (`None`, `interactive = false`).
    let init_surr = panel.run_in_runtime(|| state.component_page_surroundings());
    assert_eq!(init_surr, ComponentPageSurroundings::default());
    assert!(has_tid(&panel, "nv-dt-component-page-toggle"));

    // 2. Open Component Page -> sends Open with inherit surroundings and shows controls.
    panel.run_in_runtime(|| state.open_component_page());
    panel.reconcile(FrameId(2));
    assert!(panel.run_in_runtime(|| state.component_page_open()));
    assert!(has_tid(&panel, "nv-dt-component-page-controls"));
    assert!(has_tid(&panel, "nv-dt-cp-auto"));
    assert!(has_tid(&panel, "nv-dt-cp-dark"));
    assert!(has_tid(&panel, "nv-dt-cp-interactive"));
    assert!(has_text(&panel, "KpiCard"));

    // 3. Toggle surroundings -> sends UpdateSurroundings with explicit overrides.
    panel.run_in_runtime(|| {
        state.toggle_component_page_dark();
        state.toggle_component_page_high_contrast();
        state.set_component_page_text_scale(1.5);
        state.set_component_page_preview_width(390.0);
        state.toggle_component_page_interactive();
    });
    panel.reconcile(FrameId(3));
    let surr = panel.run_in_runtime(|| state.component_page_surroundings());
    assert_eq!(surr.dark, Some(true));
    assert_eq!(surr.high_contrast, Some(true));
    assert_eq!(surr.text_scale, Some(1.5));
    assert_eq!(surr.preview_width, Some(390.0));
    assert!(surr.interactive);

    // 4. Close Component Page -> sends Close and hides surroundings strip.
    panel.run_in_runtime(|| state.close_component_page());
    panel.reconcile(FrameId(4));
    assert!(!panel.run_in_runtime(|| state.component_page_open()));
    assert!(!has_tid(&panel, "nv-dt-component-page-controls"));
}

#[path = "component_page/selection.rs"]
mod selection;
