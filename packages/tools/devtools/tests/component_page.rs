//! Tests for DevTools UI Component Page toggle, surroundings controls, and `SetComponentPage`
//! protocol dispatch.

use std::cell::RefCell;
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
    devtools_view, DevToolsCallbacks, DevToolsDockMode, DevToolsState, FnTransport,
};

#[test]
fn devtools_component_page_toggle_and_surroundings_controls_drive_protocol() {
    let sent: Rc<RefCell<Vec<DevToolsRequest>>> = Rc::new(RefCell::new(Vec::new()));
    let sent_t = Rc::clone(&sent);

    let place = SourcePlace {
        file: "src/card.rs".into(),
        line: 10,
        col: 8,
        ..SourcePlace::default()
    };

    let transport = Rc::new(RefCell::new(FnTransport(move |req: &DevToolsRequest| {
        sent_t.borrow_mut().push(req.clone());
        match req {
            DevToolsRequest::GetTree { .. } => DevToolsResponse::Tree(TreeSnapshot {
                viewport_w: 800.0,
                viewport_h: 600.0,
                scale_factor: 1.0,
                total_live_nodes: 2,
                overlay_flags: 0,
                selected_node: Some(2),
                hovered_node: None,
                nodes: vec![
                    TreeNodeInfo {
                        node_id: 1,
                        parent_id: 0,
                        depth: 0,
                        child_count: 1,
                        primary_table: "container".into(),
                        component: None,
                        test_id: None,
                        text_preview: None,
                        place: None,
                        rect: None,
                        warnings: 0,
                        dirty_commits: 0,
                        has_overrides: false,
                    },
                    TreeNodeInfo {
                        node_id: 2,
                        parent_id: 1,
                        depth: 1,
                        child_count: 0,
                        primary_table: "container".into(),
                        component: Some("KpiCard".into()),
                        test_id: Some("kpi".into()),
                        text_preview: None,
                        place: Some(place.clone()),
                        rect: None,
                        warnings: 0,
                        dirty_commits: 0,
                        has_overrides: false,
                    },
                ],
            }),
            DevToolsRequest::GetNodeDetail { node_id: 2, .. } => {
                DevToolsResponse::NodeDetail(NodeDetailInfo {
                    node_id: 2,
                    parent_id: 1,
                    children: vec![],
                    primary_table: "container".into(),
                    test_id: Some("kpi".into()),
                    components: vec![ComponentUse {
                        name: "KpiCard".into(),
                        defined: Some(place.clone()),
                        used: None,
                        inputs: vec![],
                    }],
                    place: Some(place.clone()),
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
            }) => DevToolsResponse::ComponentPage(ComponentPageStatus {
                open: true,
                component: Some("KpiCard".into()),
                defined: Some(place.clone()),
                active_uses: 2,
                repeatable: true,
                missing_inputs: vec![],
                axes: vec![ComponentPageAxisInfo {
                    name: "variant".into(),
                    is_bool: false,
                    cases: vec!["Default".into(), "Compact".into()],
                    active_case: 0,
                }],
                surroundings: *surroundings,
            }),
            DevToolsRequest::SetComponentPage(ComponentPageRequest::UpdateSurroundings(surr)) => {
                DevToolsResponse::ComponentPage(ComponentPageStatus {
                    open: true,
                    component: Some("KpiCard".into()),
                    defined: Some(place.clone()),
                    active_uses: 2,
                    repeatable: true,
                    missing_inputs: vec![],
                    axes: vec![],
                    surroundings: *surr,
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
        let state = DevToolsState::new(transport, DevToolsDockMode::Right, DevToolsCallbacks::default());
        *state_init.borrow_mut() = Some(state.clone());
        Node::new().child(devtools_view(state))
    });
    panel.reconcile(FrameId(1));

    let has_tid = |s: &ReactiveSurface, tid: &str| {
        s.store()
            .live_nodes()
            .any(|id| s.store().try_row::<DebugId>(id).is_some_and(|d| d.test_id() == tid))
    };
    let has_text = |s: &ReactiveSurface, needle: &str| {
        s.store()
            .live_nodes()
            .any(|id| s.store().try_row::<TextContent>(id).is_some_and(|t| t.text().contains(needle)))
    };

    // Component Page toggle button is rendered for the selected component.
    assert!(has_tid(&panel, "nv-dt-component-page-toggle"));
    assert!(!has_tid(&panel, "nv-dt-component-page-controls"));

    let state = state_slot.borrow().clone().unwrap();
    panel.run_in_runtime(|| {
        assert!(state.can_open_component_page());
        state.toggle_component_page();
    });
    panel.reconcile(FrameId(2));

    // Controls strip appears with surroundings chips.
    assert!(has_tid(&panel, "nv-dt-component-page-controls"));
    assert!(has_tid(&panel, "nv-dt-cp-dark"));
    assert!(has_tid(&panel, "nv-dt-cp-hc"));
    assert!(has_tid(&panel, "nv-dt-cp-scale-150"));
    assert!(has_tid(&panel, "nv-dt-cp-width-390"));
    assert!(has_text(&panel, "KpiCard · 2 active · 1 axes"));

    // Updating surroundings sends `UpdateSurroundings` without closing.
    panel.run_in_runtime(|| {
        state.toggle_component_page_dark();
        state.toggle_component_page_high_contrast();
        state.set_component_page_text_scale(1.5);
        state.set_component_page_preview_width(390.0);
    });
    panel.reconcile(FrameId(3));

    assert!(sent.borrow().iter().any(|r| matches!(
        r,
        DevToolsRequest::SetComponentPage(ComponentPageRequest::UpdateSurroundings(
            ComponentPageSurroundings {
                dark: true,
                high_contrast: true,
                text_scale,
                preview_width,
            }
        )) if (*text_scale - 1.5).abs() < 1e-4 && (*preview_width - 390.0).abs() < 1e-4
    )));

    // Closing sends `Close` and hides controls strip.
    panel.run_in_runtime(|| {
        state.toggle_component_page();
    });
    panel.reconcile(FrameId(4));
    assert!(!has_tid(&panel, "nv-dt-component-page-controls"));
}
