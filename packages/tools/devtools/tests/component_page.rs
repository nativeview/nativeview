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

/// H3 + M2: Selecting a node inside `App > Button > Pressable > Pressable` opens `Button` by
/// default (not `Pressable`), lets the user pick any ancestor from the stack switcher, syncs
/// immediately after an in-app Escape close (reopening in one click), and updates/closes when
/// selecting another node.
#[test]
fn devtools_component_page_ancestor_picker_and_in_app_close_and_selection_sync() {
    let app_open = Rc::new(Cell::new(false));
    let opened_targets: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let close_count = Rc::new(Cell::new(0u32));

    let app_open_t = Rc::clone(&app_open);
    let opened_t = Rc::clone(&opened_targets);
    let close_t = Rc::clone(&close_count);

    let app_place = place("src/app.rs", 1, 1);
    let btn_place = place("src/button.rs", 40, 8);
    let press_place = place("src/pressable.rs", 12, 8);
    let badge_place = place("src/badge.rs", 17, 8);

    let transport = Rc::new(RefCell::new(FnTransport(
        move |req: &DevToolsRequest| match req {
            DevToolsRequest::GetTree { .. } => DevToolsResponse::Tree(TreeSnapshot {
                viewport_w: 800.0,
                viewport_h: 600.0,
                scale_factor: 1.0,
                total_live_nodes: 4,
                overlay_flags: nativeview_engine::devtools::OverlayFlags::EMPTY,
                selected_node: Some(2),
                hovered_node: None,
                nodes: vec![
                    TreeNodeInfo {
                        node_id: nativeview_abi::NodeId::from_raw_or_null(1),
                        parent_id: nativeview_abi::NodeId::NULL,
                        depth: 0,
                        child_count: 3,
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
                        component: Some("Pressable".into()),
                        test_id: Some("btn-inner".into()),
                        text_preview: None,
                        place: Some(press_place.clone()),
                        component_used: None,
                        rect: None,
                        warnings: 0,
                        dirty_commits: 0,
                        has_overrides: false,
                    },
                    TreeNodeInfo {
                        node_id: nativeview_abi::NodeId::from_raw_or_null(3),
                        parent_id: nativeview_abi::NodeId::from_raw_or_null(1),
                        depth: 1,
                        child_count: 0,
                        primary_table: "container".into(),
                        component: Some("Badge".into()),
                        test_id: Some("badge".into()),
                        text_preview: None,
                        place: Some(badge_place.clone()),
                        component_used: None,
                        rect: None,
                        warnings: 0,
                        dirty_commits: 0,
                        has_overrides: false,
                    },
                    TreeNodeInfo {
                        node_id: nativeview_abi::NodeId::from_raw_or_null(4),
                        parent_id: nativeview_abi::NodeId::from_raw_or_null(1),
                        depth: 1,
                        child_count: 0,
                        primary_table: "container".into(),
                        component: None,
                        test_id: Some("bare-node".into()),
                        text_preview: None,
                        place: None,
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
                    test_id: Some("btn-inner".into()),
                    components: vec![
                        ComponentUse {
                            name: "App".into(),
                            defined: Some(app_place.clone()),
                            used: None,
                            inputs: vec![],
                        },
                        ComponentUse {
                            name: "Button".into(),
                            defined: Some(btn_place.clone()),
                            used: None,
                            inputs: vec![],
                        },
                        ComponentUse {
                            name: "Pressable".into(),
                            defined: Some(press_place.clone()),
                            used: None,
                            inputs: vec![],
                        },
                        ComponentUse {
                            name: "Pressable".into(),
                            defined: Some(press_place.clone()),
                            used: None,
                            inputs: vec![],
                        },
                    ],
                    place: Some(press_place.clone()),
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
            DevToolsRequest::GetNodeDetail { node_id: 3, .. } => {
                DevToolsResponse::NodeDetail(NodeDetailInfo {
                    node_id: nativeview_abi::NodeId::from_raw_or_null(3),
                    parent_id: nativeview_abi::NodeId::from_raw_or_null(1),
                    children: vec![],
                    primary_table: "container".into(),
                    test_id: Some("badge".into()),
                    components: vec![
                        ComponentUse {
                            name: "App".into(),
                            defined: Some(app_place.clone()),
                            used: None,
                            inputs: vec![],
                        },
                        ComponentUse {
                            name: "Badge".into(),
                            defined: Some(badge_place.clone()),
                            used: None,
                            inputs: vec![],
                        },
                    ],
                    place: Some(badge_place.clone()),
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
            DevToolsRequest::GetNodeDetail { node_id: 4, .. } => {
                DevToolsResponse::NodeDetail(NodeDetailInfo {
                    node_id: nativeview_abi::NodeId::from_raw_or_null(4),
                    parent_id: nativeview_abi::NodeId::from_raw_or_null(1),
                    children: vec![],
                    primary_table: "container".into(),
                    test_id: Some("bare-node".into()),
                    components: vec![],
                    place: None,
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
            DevToolsRequest::Source(SourceRequest::Component(q)) => {
                let name = match q {
                    ComponentQuery::Place(p) if p.file == "src/button.rs" => "Button",
                    ComponentQuery::Place(p) if p.file == "src/pressable.rs" => "Pressable",
                    ComponentQuery::Place(p) if p.file == "src/badge.rs" => "Badge",
                    ComponentQuery::Place(_) => "App",
                    ComponentQuery::Name(n) => n.as_str(),
                };
                DevToolsResponse::Component(ComponentInfo {
                    name: name.into(),
                    file: "src/x.rs".into(),
                    line: 1,
                    col: 1,
                    props: vec![],
                    recipe: None,
                    uses: vec![],
                    shared: vec![],
                })
            }
            DevToolsRequest::SetComponentPage(ComponentPageRequest::Open {
                defined,
                meta,
                surroundings,
                ..
            }) => {
                let name = meta
                    .as_ref()
                    .map(|m| m.name.clone())
                    .or_else(|| defined.as_ref().map(|d| d.file.clone()))
                    .unwrap_or_default();
                opened_t.borrow_mut().push(name.clone());
                app_open_t.set(true);
                DevToolsResponse::ComponentPage(ComponentPageStatus {
                    open: true,
                    component: Some(name),
                    defined: defined.clone(),
                    active_uses: 1,
                    repeatable: true,
                    missing_inputs: vec![],
                    axes: vec![],
                    surroundings: *surroundings,
                    overlay_root: Some(900),
                })
            }
            DevToolsRequest::SetComponentPage(ComponentPageRequest::Status) => {
                DevToolsResponse::ComponentPage(ComponentPageStatus {
                    open: app_open_t.get(),
                    overlay_root: app_open_t.get().then_some(900),
                    ..ComponentPageStatus::default()
                })
            }
            DevToolsRequest::SetComponentPage(ComponentPageRequest::Close) => {
                app_open_t.set(false);
                close_t.set(close_t.get() + 1);
                DevToolsResponse::ComponentPage(ComponentPageStatus::default())
            }
            _ => DevToolsResponse::Ack {
                ok: true,
                message: "ok".into(),
            },
        },
    )));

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

    let state = state_slot.borrow().clone().unwrap();

    // H3: Default target for `App > Button > Pressable > Pressable` is `Button` (index 1)!
    assert_eq!(
        panel.run_in_runtime(|| state.selected_component_page_target_index()),
        Some(1)
    );
    panel.run_in_runtime(|| state.toggle_component_page());
    panel.reconcile(FrameId(2));
    assert_eq!(opened_targets.borrow().as_slice(), ["Button"]);

    // Stack switcher pills exist for all 4 ancestors; picking index 2 switches to `Pressable`.
    let has_tid = |s: &ReactiveSurface, tid: &str| {
        s.store().live_nodes().any(|id| {
            s.store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == tid)
        })
    };
    assert!(has_tid(&panel, "nv-dt-cp-stack"));
    assert!(has_tid(&panel, "nv-dt-cp-target-1"));
    assert!(has_tid(&panel, "nv-dt-cp-target-2"));
    panel.run_in_runtime(|| state.select_component_page_target(2));
    assert_eq!(opened_targets.borrow().as_slice(), ["Button", "Pressable"]);

    // M2a: Simulate in-app Escape closing the overlay without notifying DevTools.
    // One click on `toggle_component_page()` syncs Status and reopens immediately!
    app_open.set(false);
    panel.run_in_runtime(|| state.toggle_component_page());
    assert!(panel.run_in_runtime(|| state.component_page_open()));
    assert_eq!(opened_targets.borrow().len(), 3);

    // M2b: Selecting another node inside `Badge` switches the open Component Page to `Badge`.
    panel.run_in_runtime(|| state.select_node(3));
    assert_eq!(
        opened_targets.borrow().last().map(String::as_str),
        Some("Badge")
    );

    // M2c: Selecting a bare node with no enclosing component closes the Component Page cleanly.
    panel.run_in_runtime(|| state.select_node(4));
    assert!(!panel.run_in_runtime(|| state.component_page_open()));
    assert_eq!(close_count.get(), 1);
}

/// #4, #12, LOW #14:
/// - Selecting a node INSIDE the open Component Page overlay keeps the page alive (zero Close/re-Open);
/// - Toggling `interactive` in-app then clicking Dark in DevTools preserves `interactive == true`;
/// - Open/Status errors leave `component_page_open() == false` and populate `status_error`;
/// - Stacked `Pressable > Pressable` pills send distinct `stack_index: Some(2)` vs `Some(3)`.
#[test]
fn devtools_overlay_selection_preserves_page_syncs_interactive_errors_and_stack_index() {
    type OpenCall = (Option<u32>, Option<u16>);
    let app_surr = Rc::new(Cell::new(ComponentPageSurroundings::default()));
    let open_calls: Rc<RefCell<Vec<OpenCall>>> = Rc::new(RefCell::new(Vec::new()));
    let close_calls = Rc::new(Cell::new(0u32));
    let fail_next_open = Rc::new(Cell::new(false));

    let surr_t = Rc::clone(&app_surr);
    let opens_t = Rc::clone(&open_calls);
    let closes_t = Rc::clone(&close_calls);
    let fail_t = Rc::clone(&fail_next_open);

    let press_place = place("src/pressable.rs", 12, 8);
    let btn_place = place("src/button.rs", 40, 8);

    let transport = Rc::new(RefCell::new(FnTransport(
        move |req: &DevToolsRequest| match req {
            DevToolsRequest::GetTree { .. } => DevToolsResponse::Tree(TreeSnapshot {
                viewport_w: 800.0,
                viewport_h: 600.0,
                scale_factor: 1.0,
                total_live_nodes: 4,
                overlay_flags: nativeview_engine::devtools::OverlayFlags::EMPTY,
                selected_node: Some(2),
                hovered_node: None,
                nodes: vec![
                    TreeNodeInfo {
                        node_id: nativeview_abi::NodeId::from_raw_or_null(1),
                        parent_id: nativeview_abi::NodeId::NULL,
                        depth: 0,
                        child_count: 2,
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
                        component: Some("Button".into()),
                        test_id: Some("app-btn".into()),
                        text_preview: None,
                        place: Some(btn_place.clone()),
                        component_used: None,
                        rect: None,
                        warnings: 0,
                        dirty_commits: 0,
                        has_overrides: false,
                    },
                    TreeNodeInfo {
                        node_id: nativeview_abi::NodeId::from_raw_or_null(900),
                        parent_id: nativeview_abi::NodeId::from_raw_or_null(1),
                        depth: 1,
                        child_count: 1,
                        primary_table: "container".into(),
                        component: None,
                        test_id: Some("nv-comp-page-overlay".into()),
                        text_preview: None,
                        place: None,
                        component_used: None,
                        rect: None,
                        warnings: 0,
                        dirty_commits: 0,
                        has_overrides: false,
                    },
                    TreeNodeInfo {
                        node_id: nativeview_abi::NodeId::from_raw_or_null(905),
                        parent_id: nativeview_abi::NodeId::from_raw_or_null(900),
                        depth: 2,
                        child_count: 0,
                        primary_table: "container".into(),
                        component: None,
                        test_id: Some("nv-comp-page-preview::app-btn".into()),
                        text_preview: None,
                        place: Some(btn_place.clone()),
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
                    test_id: Some("app-btn".into()),
                    components: vec![
                        ComponentUse {
                            name: "Button".into(),
                            defined: Some(btn_place.clone()),
                            used: None,
                            inputs: vec![],
                        },
                        ComponentUse {
                            name: "Pressable".into(),
                            defined: Some(press_place.clone()),
                            used: None,
                            inputs: vec![],
                        },
                        ComponentUse {
                            name: "Pressable".into(),
                            defined: Some(press_place.clone()),
                            used: None,
                            inputs: vec![],
                        },
                    ],
                    place: Some(btn_place.clone()),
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
            DevToolsRequest::GetNodeDetail { node_id: 905, .. } => {
                DevToolsResponse::NodeDetail(NodeDetailInfo {
                    node_id: nativeview_abi::NodeId::from_raw_or_null(905),
                    parent_id: nativeview_abi::NodeId::from_raw_or_null(900),
                    children: vec![],
                    primary_table: "container".into(),
                    test_id: Some("nv-comp-page-preview::app-btn".into()),
                    components: vec![],
                    place: Some(btn_place.clone()),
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
            DevToolsRequest::SetComponentPage(ComponentPageRequest::Open {
                node_id,
                stack_index,
                surroundings,
                ..
            }) => {
                if fail_t.replace(false) {
                    return DevToolsResponse::Error {
                        code: 500,
                        message: "scope died during open".into(),
                    };
                }
                opens_t.borrow_mut().push((*node_id, *stack_index));
                surr_t.set(*surroundings);
                DevToolsResponse::ComponentPage(ComponentPageStatus {
                    open: true,
                    component: Some("Button".into()),
                    overlay_root: Some(900),
                    surroundings: *surroundings,
                    ..ComponentPageStatus::default()
                })
            }
            DevToolsRequest::SetComponentPage(ComponentPageRequest::UpdateSurroundings(surr)) => {
                surr_t.set(*surr);
                DevToolsResponse::ComponentPage(ComponentPageStatus {
                    open: true,
                    component: Some("Button".into()),
                    overlay_root: Some(900),
                    surroundings: *surr,
                    ..ComponentPageStatus::default()
                })
            }
            DevToolsRequest::SetComponentPage(ComponentPageRequest::Status) => {
                DevToolsResponse::ComponentPage(ComponentPageStatus {
                    open: true,
                    component: Some("Button".into()),
                    overlay_root: Some(900),
                    surroundings: surr_t.get(),
                    ..ComponentPageStatus::default()
                })
            }
            DevToolsRequest::SetComponentPage(ComponentPageRequest::Close) => {
                closes_t.set(closes_t.get() + 1);
                DevToolsResponse::ComponentPage(ComponentPageStatus::default())
            }
            _ => DevToolsResponse::Ack {
                ok: true,
                message: "ok".into(),
            },
        },
    )));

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
    let state = state_slot.borrow().clone().unwrap();

    // Open Component Page on `Button` (index 0).
    panel.run_in_runtime(|| state.open_component_page());
    assert!(panel.run_in_runtime(|| state.component_page_open()));
    assert_eq!(open_calls.borrow().as_slice(), [(Some(2), Some(0))]);

    // LOW #14: Selecting stacked Pressable index 1 vs index 2 sends distinct `stack_index`!
    panel.run_in_runtime(|| state.select_component_page_target(1));
    panel.run_in_runtime(|| state.select_component_page_target(2));
    assert_eq!(
        open_calls.borrow().as_slice(),
        [(Some(2), Some(0)), (Some(2), Some(1)), (Some(2), Some(2))]
    );

    // #4: Selecting preview node 905 INSIDE overlay 900 keeps the Component Page open untouched!
    let opens_before = open_calls.borrow().len();
    panel.run_in_runtime(|| state.select_node(905));
    assert!(panel.run_in_runtime(|| state.component_page_open()));
    assert_eq!(
        open_calls.borrow().len(),
        opens_before,
        "selecting inside overlay must not re-open"
    );
    assert_eq!(
        close_calls.get(),
        0,
        "selecting inside overlay must not close the Component Page"
    );
    assert_eq!(panel.run_in_runtime(|| state.selected_id.get()), Some(905));

    // #12a: Simulate user toggling Interactive ON in-app, then clicking Dark in DevTools ->
    // DevTools syncs `interactive: true` before sending Dark!
    let mut in_app = app_surr.get();
    in_app.interactive = true;
    app_surr.set(in_app);
    panel.run_in_runtime(|| state.set_component_page_dark(Some(true)));
    assert_eq!(app_surr.get().dark, Some(true));
    assert!(
        app_surr.get().interactive,
        "clicking Dark in DevTools must preserve in-app interactive=true"
    );

    // #12b: Open returning an Error sets open = false and preserves status_error!
    panel.run_in_runtime(|| state.select_node(2));
    fail_next_open.set(true);
    panel.run_in_runtime(|| state.open_component_page());
    assert!(!panel.run_in_runtime(|| state.component_page_open()));
    assert_eq!(
        panel.run_in_runtime(|| state.status_error.get()).as_deref(),
        Some("scope died during open")
    );
}
