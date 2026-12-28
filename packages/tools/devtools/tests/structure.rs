//! End-to-end & unit tests for Studio Slice 4E structural editing UX in `nativeview-devtools`.
#![cfg(test)]

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput,
    PointerEventInput, SurfaceId, TimestampUs,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_devtools::structure::{
    DRAG_THRESHOLD_PX, DropValidity, HOVER_EXPAND_DELAY_MS, InsertCategory, RowDragFeedback,
    can_accept_children, clamp_menu_position, compute_drop_zone, compute_drop_zone_norm,
    default_insert_args, exceeds_drag_threshold, filter_catalog_entries, find_node_for_place,
    is_descendant_of, is_editable_source_place, is_valid_component_name, same_source_file,
    sibling_move_target, structural_place_of, update_hover_expand, validate_drop_target,
};
use nativeview_devtools::{
    DevToolsCallbacks, DevToolsDockMode, DevToolsPalette, DevToolsState, FnTransport, SourceReply,
    build_devtools_app,
};
use nativeview_engine::devtools::{
    ComponentCatalogEntry, ComponentCatalogProp, ComponentUse, DevToolsRequest, DevToolsResponse,
    NodeDetailInfo, OverlayFlags, SourceAnswer, SourceChange, SourceEdit, SourcePlace,
    SourcePlacement, SourceRequest, TreeNodeInfo, TreeSnapshot,
};
use nativeview_tables::TestIdExt;
use nativeview_test_support::text::{TextScope, test_id_text};
use nativeview_text_input::TextInputEventBufExt;
use nativeview_ui::Theme;

const PANEL: u32 = 144;

fn place(file: &str, line: u32, col: u32) -> SourcePlace {
    SourcePlace {
        file: file.into(),
        line,
        col,
        code: Some(format!("{file}:{line}")),
        ..SourcePlace::default()
    }
}

#[allow(clippy::too_many_arguments)]
fn node_with_used(
    id: u32,
    parent: u32,
    depth: u16,
    children: u32,
    table: &str,
    component: Option<&str>,
    text_preview: Option<&str>,
    src: Option<SourcePlace>,
    used: Option<SourcePlace>,
) -> TreeNodeInfo {
    TreeNodeInfo {
        node_id: nativeview_abi::NodeId::from_raw_or_null(id),
        parent_id: nativeview_abi::NodeId::from_raw_or_null(parent),
        depth,
        child_count: children,
        primary_table: table.into(),
        component: component.map(str::to_owned),
        test_id: None,
        text_preview: text_preview.map(str::to_owned),
        place: src,
        component_used: used,
        rect: None,
        warnings: 0,
        dirty_commits: 0,
        has_overrides: false,
    }
}

#[allow(clippy::too_many_arguments)]
fn node(
    id: u32,
    parent: u32,
    depth: u16,
    children: u32,
    table: &str,
    component: Option<&str>,
    text_preview: Option<&str>,
    src: Option<SourcePlace>,
) -> TreeNodeInfo {
    node_with_used(
        id,
        parent,
        depth,
        children,
        table,
        component,
        text_preview,
        src,
        None,
    )
}

fn sample_catalog() -> Vec<ComponentCatalogEntry> {
    let prop = |name: &str, ty: &str, required: bool| ComponentCatalogProp {
        name: name.into(),
        ty: ty.into(),
        required,
    };
    vec![
        ComponentCatalogEntry {
            name: "Node".into(),
            source: "primitive".into(),
            accepts_children: true,
            file: None,
            props: vec![prop("class", "&str", false)],
        },
        ComponentCatalogEntry {
            name: "Text".into(),
            source: "primitive".into(),
            accepts_children: false,
            file: None,
            props: vec![prop("text", "&str", true)],
        },
        ComponentCatalogEntry {
            name: "KpiCard".into(),
            source: "project".into(),
            accepts_children: false,
            file: Some("app/src/kpi.rs".into()),
            props: vec![prop("title", "String", true), prop("count", "u32", true)],
        },
        ComponentCatalogEntry {
            name: "Button".into(),
            source: "library".into(),
            accepts_children: false,
            file: Some("nativeview-ui/src/components/button.rs".into()),
            props: vec![prop("label", "Prop<String>", true)],
        },
        ComponentCatalogEntry {
            name: "Badge".into(),
            source: "library".into(),
            accepts_children: false,
            file: Some("nativeview-ui/src/components/badge.rs".into()),
            props: vec![prop("label", "Prop<String>", true)],
        },
    ]
}

struct MockEnv {
    tree: TreeSnapshot,
    catalog: Vec<ComponentCatalogEntry>,
    requests: Vec<SourceRequest>,
    overlay_selected: Vec<Option<u32>>,
    tree_refreshes: usize,
    can_undo: bool,
    can_redo: bool,
    disconnected: bool,
    next_id: u32,
    next_error: Option<String>,
    next_catalog_error: Option<String>,
    hold_extract: bool,
    pending_extract_reply: Option<SourceReply>,
    stale_insert_refreshes: usize,
    deferred_insert_node: Option<TreeNodeInfo>,
}

impl MockEnv {
    fn new() -> Self {
        let nodes = vec![
            node(
                1,
                0,
                0,
                3,
                "nv.layout",
                Some("Page"),
                None,
                Some(place("app/src/page.rs", 10, 5)),
            ),
            node(
                2,
                1,
                1,
                1,
                "nv.visual",
                Some("Card"),
                None,
                Some(place("app/src/page.rs", 12, 9)),
            ),
            node(
                3,
                2,
                2,
                0,
                "nv.text",
                None,
                Some("Alpha"),
                Some(place("app/src/page.rs", 13, 13)),
            ),
            node(
                4,
                1,
                1,
                0,
                "nv.text",
                None,
                Some("Beta"),
                Some(place("app/src/page.rs", 16, 9)),
            ),
            node(
                5,
                1,
                1,
                0,
                "nv.visual",
                Some("Other"),
                None,
                Some(place("app/src/other.rs", 20, 9)),
            ),
            node(
                6,
                1,
                1,
                0,
                "nv.visual",
                Some("Button"),
                None,
                Some(place("nativeview-ui/src/components/button.rs", 42, 9)),
            ),
        ];
        Self {
            tree: TreeSnapshot {
                viewport_w: 800.0,
                viewport_h: 600.0,
                scale_factor: 1.0,
                total_live_nodes: nodes.len() as u32,
                overlay_flags: OverlayFlags::EMPTY,
                selected_node: Some(2),
                hovered_node: None,
                nodes,
            },
            catalog: sample_catalog(),
            requests: Vec::new(),
            overlay_selected: Vec::new(),
            tree_refreshes: 0,
            can_undo: false,
            can_redo: false,
            disconnected: false,
            next_id: 20,
            next_error: None,
            next_catalog_error: None,
            hold_extract: false,
            pending_extract_reply: None,
            stale_insert_refreshes: 0,
            deferred_insert_node: None,
        }
    }

    fn detail(&self, id: u32) -> NodeDetailInfo {
        let info = self
            .tree
            .nodes
            .iter()
            .find(|n| n.node_id.raw() == id)
            .cloned()
            .unwrap_or_else(|| self.tree.nodes[0].clone());
        let comps = info
            .component
            .as_ref()
            .map(|c| {
                vec![ComponentUse {
                    name: c.clone(),
                    defined: info.place.clone(),
                    used: info.place.clone(),
                    inputs: Vec::new(),
                }]
            })
            .unwrap_or_default();
        NodeDetailInfo {
            node_id: info.node_id,
            parent_id: info.parent_id,
            children: self
                .tree
                .nodes
                .iter()
                .filter(|n| n.parent_id == info.node_id)
                .map(|n| n.node_id.raw())
                .collect(),
            primary_table: info.primary_table,
            test_id: info.test_id,
            components: comps,
            place: info.place,
            rect: info.rect,
            box_edges: None,
            warnings: 0,
            stacking_reasons: 0,
            z_index: None,
            dirty_commits: 0,
            paint_reemits: 0,
            layout_commits: 0,
            forced_pseudo: 0,
            overridden_fields: Vec::new(),
            tables: Vec::new(),
        }
    }

    fn handle_source(&mut self, req: &SourceRequest) -> DevToolsResponse {
        self.requests.push(req.clone());
        if self.disconnected {
            return DevToolsResponse::Error {
                code: 501,
                message: "not connected to nv dev".into(),
            };
        }
        if let Some(err) = self.next_error.take()
            && matches!(req, SourceRequest::Edit(_))
        {
            return DevToolsResponse::Error {
                code: 400,
                message: err,
            };
        }
        match req {
            SourceRequest::Read(asked) => DevToolsResponse::Source(SourceAnswer {
                places: asked.iter().map(|q| q.place.clone()).collect(),
                can_undo: self.can_undo,
                can_redo: self.can_redo,
                ..SourceAnswer::default()
            }),
            SourceRequest::ListComponents => {
                if let Some(err) = self.next_catalog_error.take() {
                    return DevToolsResponse::Error {
                        code: 500,
                        message: err,
                    };
                }
                DevToolsResponse::Source(SourceAnswer {
                    components: self.catalog.clone(),
                    can_undo: self.can_undo,
                    can_redo: self.can_redo,
                    ..SourceAnswer::default()
                })
            }
            SourceRequest::Undo => {
                self.can_undo = false;
                self.can_redo = true;
                DevToolsResponse::Source(SourceAnswer {
                    saved: vec!["app/src/page.rs".into()],
                    can_undo: false,
                    can_redo: true,
                    ..SourceAnswer::default()
                })
            }
            SourceRequest::Redo => {
                self.can_undo = true;
                self.can_redo = false;
                DevToolsResponse::Source(SourceAnswer {
                    saved: vec!["app/src/page.rs".into()],
                    can_undo: true,
                    can_redo: false,
                    ..SourceAnswer::default()
                })
            }
            SourceRequest::Open(_) => DevToolsResponse::Source(SourceAnswer::default()),
            SourceRequest::Edit(edit) => {
                self.can_undo = true;
                self.can_redo = false;
                let focus = match &edit.change {
                    SourceChange::Insert { tag, text, .. } => {
                        let new_id = self.next_id;
                        self.next_id += 1;
                        let new_line = 30 + new_id;
                        let new_place = SourcePlace {
                            file: edit.place.file.clone(),
                            line: if self.stale_insert_refreshes > 0 {
                                0
                            } else {
                                new_line
                            },
                            col: if self.stale_insert_refreshes > 0 {
                                0
                            } else {
                                9
                            },
                            ..SourcePlace::default()
                        };
                        let inserted = node(
                            new_id,
                            1,
                            1,
                            0,
                            if tag == "Text" {
                                "nv.text"
                            } else {
                                "nv.visual"
                            },
                            (tag != "Text" && tag != "Node").then_some(tag.as_str()),
                            text.as_deref(),
                            Some(new_place),
                        );
                        if self.stale_insert_refreshes > 0 {
                            self.deferred_insert_node = Some(inserted);
                        } else {
                            self.tree.nodes.push(inserted);
                            self.tree.total_live_nodes = self.tree.nodes.len() as u32;
                        }
                        Some(SourcePlace {
                            file: edit.place.file.clone(),
                            line: 0,
                            col: 0,
                            now: Some((new_line, 9)),
                            ..SourcePlace::default()
                        })
                    }
                    SourceChange::ExtractComponent { name } => {
                        let new_id = self.next_id;
                        self.next_id += 1;
                        let new_line = 40 + new_id;
                        self.tree.nodes.push(node(
                            new_id,
                            1,
                            1,
                            0,
                            "nv.visual",
                            Some(name.as_str()),
                            None,
                            Some(place(&edit.place.file, new_line, 9)),
                        ));
                        self.tree.total_live_nodes = self.tree.nodes.len() as u32;
                        Some(SourcePlace {
                            file: edit.place.file.clone(),
                            line: 0,
                            col: 0,
                            now: Some((new_line, 9)),
                            ..SourcePlace::default()
                        })
                    }
                    SourceChange::Move { .. }
                    | SourceChange::Wrap { .. }
                    | SourceChange::Unwrap { .. } => Some(SourcePlace {
                        file: edit.place.file.clone(),
                        line: 0,
                        col: 0,
                        now: Some((16, 9)),
                        ..SourcePlace::default()
                    }),
                    SourceChange::Remove => None,
                    _ => None,
                };
                DevToolsResponse::Source(SourceAnswer {
                    saved: vec![edit.place.file.clone()],
                    can_undo: true,
                    can_redo: false,
                    focus_place: focus,
                    ..SourceAnswer::default()
                })
            }
            _ => DevToolsResponse::Source(SourceAnswer::default()),
        }
    }
}

struct Harness {
    app: ReactiveRuntimeApp,
    state: DevToolsState,
    env: Rc<RefCell<MockEnv>>,
    time: u64,
}

impl Harness {
    fn new(env: MockEnv) -> Self {
        Self::new_with_dev_status(env, false, None)
    }

    fn new_with_dev_status(
        env: MockEnv,
        has_dev_status_channel: bool,
        dev_status_queue: Option<Rc<RefCell<Vec<String>>>>,
    ) -> Self {
        let env = Rc::new(RefCell::new(env));
        let env_t = Rc::clone(&env);
        let env_s = Rc::clone(&env);
        let transport = Rc::new(RefCell::new(FnTransport(
            move |req: &DevToolsRequest| match req {
                DevToolsRequest::GetTree { .. } => {
                    let mut e = env_t.borrow_mut();
                    e.tree_refreshes += 1;
                    if e.deferred_insert_node.is_some() {
                        if e.stale_insert_refreshes > 0 {
                            e.stale_insert_refreshes -= 1;
                        } else if let Some(n) = e.deferred_insert_node.take() {
                            e.tree.nodes.push(n);
                            e.tree.total_live_nodes = e.tree.nodes.len() as u32;
                        }
                    }
                    DevToolsResponse::Tree(e.tree.clone())
                }
                DevToolsRequest::GetNodeDetail { node_id, .. } => {
                    DevToolsResponse::NodeDetail(env_t.borrow().detail(*node_id))
                }
                DevToolsRequest::SetOverlay { selected, .. } => {
                    if let Some(sel) = selected {
                        env_t.borrow_mut().overlay_selected.push(*sel);
                    }
                    DevToolsResponse::Ack {
                        ok: true,
                        message: String::new(),
                    }
                }
                DevToolsRequest::Source(sr) => env_t.borrow_mut().handle_source(sr),
                _ => DevToolsResponse::Ack {
                    ok: true,
                    message: String::new(),
                },
            },
        )));
        let source_fn = Rc::new(move |req: SourceRequest, reply: SourceReply| {
            let hold = matches!(
                &req,
                SourceRequest::Edit(SourceEdit {
                    change: SourceChange::ExtractComponent { .. },
                    ..
                })
            ) && env_s.borrow().hold_extract;
            if hold {
                env_s.borrow_mut().requests.push(req);
                env_s.borrow_mut().pending_extract_reply = Some(reply);
                return;
            }
            let resp = env_s.borrow_mut().handle_source(&req);
            reply(resp);
        });
        let poll_dev_statuses = dev_status_queue.map(|q| {
            Rc::new(move || std::mem::take(&mut *q.borrow_mut())) as Rc<dyn Fn() -> Vec<String>>
        });
        let surface = SurfaceId::from_raw_or_null(PANEL);
        let (app, state) = build_devtools_app(
            surface,
            transport,
            DevToolsDockMode::Right,
            DevToolsCallbacks {
                source: Some(source_fn),
                has_dev_status_channel,
                poll_dev_statuses,
                ..DevToolsCallbacks::default()
            },
        );
        let mut h = Self {
            app,
            state,
            env,
            time: 0,
        };
        h.draw();
        h.take_requests();
        h.env.borrow_mut().overlay_selected.clear();
        h
    }

    fn draw(&mut self) {
        self.time += 1;
        let _ = self.app.surface_mut().reconcile_frame(FrameId(self.time));
    }

    fn take_requests(&self) -> Vec<SourceRequest> {
        std::mem::take(&mut self.env.borrow_mut().requests)
    }

    fn has(&self, id: &str) -> bool {
        self.app.surface().store().find_by_test_id(id).is_some()
    }

    fn text(&self, id: &str) -> String {
        test_id_text(self.app.surface().store(), id, TextScope::All)
    }

    #[track_caller]
    fn dispatch(
        &mut self,
        id: &str,
        push: impl FnOnce(&mut EventBatchBuf, SurfaceId, nativeview_abi::NodeId, TimestampUs),
    ) {
        let node = self
            .app
            .surface()
            .store()
            .find_by_test_id(id)
            .unwrap_or_else(|| panic!("missing test_id `{id}`"));
        let mut batch = EventBatchBuf::new();
        push(
            &mut batch,
            SurfaceId::from_raw_or_null(PANEL),
            node,
            TimestampUs(self.time),
        );
        self.app.surface_mut().dispatch_events(batch.as_validated());
        self.draw();
    }

    fn press(&mut self, id: &str) {
        self.dispatch(id, |b, s, n, t| b.push_press(s, n, t, 4.0, 4.0));
    }

    fn context_menu(&mut self, id: &str, x: f32, y: f32) {
        self.dispatch(id, |b, s, n, t| b.push_context_menu(s, n, t, x, y));
    }

    fn type_text(&mut self, id: &str, text: &str) {
        self.dispatch(id, |b, s, n, t| b.push_text_change(s, n, t, text));
    }

    fn submit(&mut self, id: &str, text: &str) {
        self.dispatch(id, |b, s, n, t| b.push_submit(s, n, t, text));
    }

    fn key(&mut self, id: &str, key: &str, flags: EventFlags) {
        self.dispatch(id, |b, s, n, t| {
            let mut input = KeyEventInput::new(s, n, t, key);
            input.flags = flags;
            b.push_key_down(input);
        });
    }

    fn pointer(&mut self, id: &str, event: InteractionEvent, x: f32, y: f32, norm_y: Option<f32>) {
        self.pointer_buttons(id, event, x, y, norm_y, 0);
    }

    fn pointer_buttons(
        &mut self,
        id: &str,
        event: InteractionEvent,
        x: f32,
        y: f32,
        norm_y: Option<f32>,
        buttons: u16,
    ) {
        self.dispatch(id, |b, s, n, t| {
            let mut input = PointerEventInput::at(s, n, t, event, x, y);
            input.norm = norm_y.map(|ny| (0.5, ny));
            input.buttons = buttons;
            b.push_pointer(input);
        });
    }

    fn selected(&self) -> Option<u32> {
        self.app
            .surface()
            .run_in_runtime(|| self.state.selected_id.get())
    }
}

fn relative_luminance(c: ColorRgba) -> f64 {
    let chan = |v: u8| {
        let s = f64::from(v) / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * chan(c.r) + 0.7152 * chan(c.g) + 0.0722 * chan(c.b)
}

fn contrast_ratio(a: ColorRgba, b: ColorRgba) -> f64 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[test]
fn pure_drag_hit_testing_guards_and_hover_expand_cover_all_edge_cases() {
    assert!(!exceeds_drag_threshold(10.0, 10.0, 12.0, 12.0));
    assert!(exceeds_drag_threshold(
        10.0,
        10.0,
        10.0 + DRAG_THRESHOLD_PX,
        10.0
    ));

    assert_eq!(compute_drop_zone_norm(0.0), SourcePlacement::Before);
    assert_eq!(compute_drop_zone_norm(0.24), SourcePlacement::Before);
    assert_eq!(compute_drop_zone_norm(0.25), SourcePlacement::InsideLast);
    assert_eq!(compute_drop_zone_norm(0.50), SourcePlacement::InsideLast);
    assert_eq!(compute_drop_zone_norm(0.75), SourcePlacement::InsideLast);
    assert_eq!(compute_drop_zone_norm(0.76), SourcePlacement::After);
    assert_eq!(
        compute_drop_zone(105.0, 100.0, 40.0),
        SourcePlacement::Before
    );
    assert_eq!(
        compute_drop_zone(120.0, 100.0, 40.0),
        SourcePlacement::InsideLast
    );
    assert_eq!(
        compute_drop_zone(135.0, 100.0, 40.0),
        SourcePlacement::After
    );

    let env = MockEnv::new();
    let tree = &env.tree;
    assert!(is_descendant_of(tree, 2, 2));
    assert!(is_descendant_of(tree, 3, 2));
    assert!(is_descendant_of(tree, 3, 1));
    assert!(!is_descendant_of(tree, 4, 2));

    let src_place = place("app/src/page.rs", 12, 9);
    // Cycle refusal: self and child.
    assert!(matches!(
        validate_drop_target(tree, 2, &src_place, &tree.nodes[1], SourcePlacement::Before),
        DropValidity::Invalid { .. }
    ));
    assert!(matches!(
        validate_drop_target(tree, 2, &src_place, &tree.nodes[2], SourcePlacement::Before),
        DropValidity::Invalid { .. }
    ));
    // Leaf refusal for InsideLast, allowed for Before/After.
    assert!(!can_accept_children(&tree.nodes[3]));
    assert!(matches!(
        validate_drop_target(
            tree,
            2,
            &src_place,
            &tree.nodes[3],
            SourcePlacement::InsideLast
        ),
        DropValidity::Invalid { .. }
    ));
    assert!(matches!(
        validate_drop_target(tree, 2, &src_place, &tree.nodes[3], SourcePlacement::After),
        DropValidity::Valid(_)
    ));
    // Cross-file refusal.
    assert!(matches!(
        validate_drop_target(tree, 2, &src_place, &tree.nodes[4], SourcePlacement::Before),
        DropValidity::Invalid { .. }
    ));
    // Library file refusal.
    assert!(!is_editable_source_place(&place(
        "nativeview-ui/src/components/button.rs",
        42,
        9
    )));
    assert!(matches!(
        validate_drop_target(tree, 2, &src_place, &tree.nodes[5], SourcePlacement::Before),
        DropValidity::Invalid { .. }
    ));

    // Hover-expand timer: starts at t=100, does not expand at t=549, expands once at t=550.
    let (s1, exp1) =
        update_hover_expand(None, Some(2), Some(SourcePlacement::InsideLast), true, 100);
    assert!(exp1.is_none());
    let (s2, exp2) = update_hover_expand(
        s1,
        Some(2),
        Some(SourcePlacement::InsideLast),
        true,
        100 + HOVER_EXPAND_DELAY_MS - 1,
    );
    assert!(exp2.is_none());
    let (s3, exp3) = update_hover_expand(
        s2,
        Some(2),
        Some(SourcePlacement::InsideLast),
        true,
        100 + HOVER_EXPAND_DELAY_MS,
    );
    assert_eq!(exp3, Some(2));
    let (_s4, exp4) = update_hover_expand(
        s3,
        Some(2),
        Some(SourcePlacement::InsideLast),
        true,
        100 + HOVER_EXPAND_DELAY_MS + 100,
    );
    assert!(exp4.is_none(), "must expand only once per dwell");

    // Path, validation, menu clamping, sibling, and default prop helpers.
    assert!(same_source_file("app/src/page.rs", "src/page.rs"));
    assert!(!same_source_file("app/src/page.rs", "app/src/other.rs"));
    assert!(is_valid_component_name("HeroCard").is_ok());
    assert!(is_valid_component_name("Hero_Card").is_ok());
    assert!(is_valid_component_name("heroCard").is_err());
    assert!(is_valid_component_name("Hero-Card").is_err());
    assert!(is_valid_component_name("Node").is_err());
    assert!(is_valid_component_name("LeafNode").is_err());
    assert!(is_valid_component_name("Text").is_err());
    assert!(is_valid_component_name("Self").is_err());
    assert_eq!(
        clamp_menu_position(300.0, 500.0, 320.0, 480.0, 196.0, 276.0),
        (120.0, 200.0)
    );
    assert_eq!(
        find_node_for_place(
            tree,
            &SourcePlace {
                file: "app/src/page.rs".into(),
                line: 0,
                col: 0,
                now: Some((16, 9)),
                ..SourcePlace::default()
            }
        ),
        Some(4)
    );
    assert_eq!(
        find_node_for_place(
            tree,
            &SourcePlace {
                file: "app/src/page.rs".into(),
                line: 0,
                col: 0,
                now: Some((999, 9)),
                ..SourcePlace::default()
            }
        ),
        None,
        "must not guess an unrelated sibling at an arbitrary line distance"
    );
    assert!(sibling_move_target(tree, 2, -1).is_none());
    assert_eq!(
        sibling_move_target(tree, 2, 1).unwrap().2,
        SourcePlacement::After
    );
    assert_eq!(
        sibling_move_target(tree, 4, -1).unwrap().2,
        SourcePlacement::Before
    );

    let cat = sample_catalog();
    assert_eq!(
        filter_catalog_entries(&cat, InsertCategory::Library, "b").len(),
        2
    );
    assert_eq!(default_insert_args(&cat[1]), (vec![], Some("Text".into())));
    assert_eq!(
        default_insert_args(&cat[2]),
        (
            vec![
                ("title".into(), "\"KpiCard\".into()".into()),
                ("count".into(), "0".into()),
            ],
            None
        )
    );
    assert_eq!(
        default_insert_args(&cat[3]),
        (vec![("label".into(), "\"Button\"".into())], None)
    );
    let text_prop_entry = ComponentCatalogEntry {
        name: "Callout".into(),
        source: "project".into(),
        accepts_children: false,
        file: None,
        props: vec![ComponentCatalogProp {
            name: "body".into(),
            ty: "TextProp".into(),
            required: true,
        }],
    };
    assert_eq!(
        default_insert_args(&text_prop_entry),
        (vec![("body".into(), "\"...\"".into())], None)
    );
}

#[test]
fn insert_picker_loads_catalog_filters_inserts_and_tracks_focus_place() {
    let mut h = Harness::new(MockEnv::new());
    assert!(h.has("nv-dt-structure-bar"));
    assert!(!h.has("nv-dt-insert-picker"));

    h.press("nv-dt-act-insert");
    assert!(h.has("nv-dt-insert-picker"));
    let reqs = h.take_requests();
    assert!(
        reqs.iter()
            .any(|r| matches!(r, SourceRequest::ListComponents))
    );
    assert!(h.has("nv-dt-insert-item-Node"));
    assert!(h.has("nv-dt-insert-item-Button"));

    // Filter to UI Library + ArrowDown/ArrowUp keyboard navigation + query "but" -> only Button.
    h.press("nv-dt-insert-cat-library");
    h.key("nv-dt-insert-search", "ArrowDown", EventFlags::EMPTY);
    h.key("nv-dt-insert-search", "ArrowUp", EventFlags::EMPTY);
    h.type_text("nv-dt-insert-search", "but");
    assert!(h.has("nv-dt-insert-item-Button"));
    assert!(!h.has("nv-dt-insert-item-Node"));
    assert!(!h.has("nv-dt-insert-item-Badge"));

    // Switch placement to Before and commit via Enter.
    h.press("nv-dt-insert-place-before");
    h.submit("nv-dt-insert-search", "but");
    assert!(!h.has("nv-dt-insert-picker"));

    let reqs = h.take_requests();
    let insert_req = reqs.iter().find_map(|r| match r {
        SourceRequest::Edit(e) => Some(e),
        _ => None,
    });
    let edit = insert_req.expect("Insert RPC sent");
    assert_eq!(
        edit.change,
        SourceChange::Insert {
            placement: SourcePlacement::Before,
            tag: "Button".into(),
            props: vec![("label".into(), "\"Button\"".into())],
            text: None,
        }
    );
    // Focus automatically locked onto the newly inserted node (#20)!
    assert_eq!(h.selected(), Some(20));
}

#[test]
fn pointer_drag_reorders_respects_threshold_auto_expands_and_cancels_on_escape() {
    let mut h = Harness::new(MockEnv::new());

    // 1. Sub-threshold movement (< 4px) does NOT activate drag or send Move.
    h.pointer(
        "nv-dt-row-2",
        InteractionEvent::PointerDown,
        20.0,
        20.0,
        Some(0.5),
    );
    h.pointer(
        "nv-dt-row-4",
        InteractionEvent::PointerMove,
        21.0,
        22.0,
        Some(0.9),
    );
    assert!(!h.has("nv-dt-drag-ghost"));
    h.pointer(
        "nv-dt-row-4",
        InteractionEvent::PointerUp,
        21.0,
        22.0,
        Some(0.9),
    );
    assert!(h.take_requests().is_empty());

    // 2. Active drag cancelled by Escape sends zero Move edits.
    h.pointer(
        "nv-dt-row-2",
        InteractionEvent::PointerDown,
        20.0,
        20.0,
        Some(0.5),
    );
    h.pointer(
        "nv-dt-row-4",
        InteractionEvent::PointerMove,
        20.0,
        48.0,
        Some(0.9),
    );
    assert!(h.has("nv-dt-drag-ghost"));
    assert!(h.has("nv-dt-drop-after-4"));
    assert_eq!(
        h.app
            .surface()
            .run_in_runtime(|| h.state.drag_indicator_for_row(2)),
        RowDragFeedback::DraggingSource
    );
    assert_eq!(
        h.app
            .surface()
            .run_in_runtime(|| h.state.drag_indicator_for_row(4)),
        RowDragFeedback::DropAfter
    );
    h.pointer(
        "nv-dt-row-4",
        InteractionEvent::PointerMove,
        20.0,
        44.0,
        Some(0.5),
    );
    assert_eq!(
        h.app
            .surface()
            .run_in_runtime(|| h.state.drag_indicator_for_row(4)),
        RowDragFeedback::DropInvalid
    );
    h.key("nv-devtools-tree-list", "Escape", EventFlags::EMPTY);
    assert!(!h.has("nv-dt-drag-ghost"));
    assert!(h.take_requests().is_empty());

    h.pointer(
        "nv-dt-row-2",
        InteractionEvent::PointerDown,
        20.0,
        20.0,
        Some(0.5),
    );
    h.pointer(
        "nv-dt-row-4",
        InteractionEvent::PointerMove,
        20.0,
        48.0,
        Some(0.1),
    );
    assert_eq!(
        h.app
            .surface()
            .run_in_runtime(|| h.state.drag_indicator_for_row(4)),
        RowDragFeedback::DropBefore
    );
    h.pointer(
        "nv-dt-row-4",
        InteractionEvent::PointerCancel,
        20.0,
        48.0,
        Some(0.1),
    );
    assert!(!h.has("nv-dt-drag-ghost"));
    assert!(h.take_requests().is_empty());

    // 3. Active drag over collapsed container auto-expands after 450ms dwell.
    h.app
        .surface()
        .run_in_runtime(|| h.state.toggle_collapse(2));
    h.draw();
    assert!(!h.has("nv-dt-row-3"), "child hidden while collapsed");
    h.app.surface().run_in_runtime(|| {
        h.state.begin_tree_drag_candidate(4, 20.0, 60.0);
        h.state
            .update_tree_drag_pointer(20.0, 30.0, Some((2, Some(0.5))), 1000);
        h.state
            .update_tree_drag_pointer(20.0, 30.0, Some((2, Some(0.5))), 1460);
    });
    h.draw();
    assert!(
        h.has("nv-dt-row-3"),
        "collapsed container auto-expanded after 450ms"
    );
    h.app
        .surface()
        .run_in_runtime(|| h.state.cancel_tree_drag());
    h.draw();

    // 4. Full pointer drag of #2 to After #4 commits Move and updates focus_place!
    h.pointer(
        "nv-dt-row-2",
        InteractionEvent::PointerDown,
        20.0,
        20.0,
        Some(0.5),
    );
    h.pointer(
        "nv-dt-row-4",
        InteractionEvent::PointerMove,
        20.0,
        60.0,
        Some(0.9),
    );
    assert!(h.has("nv-dt-drop-after-4"));
    h.pointer(
        "nv-dt-row-4",
        InteractionEvent::PointerUp,
        20.0,
        60.0,
        Some(0.9),
    );
    // Synthetic click on row #2 right after drop is suppressed so focus_place (#4) sticks.
    h.press("nv-dt-row-2");
    assert_eq!(h.selected(), Some(4));
    let reqs = h.take_requests();
    let mv = reqs.iter().find_map(|r| match r {
        SourceRequest::Edit(e) => Some(e),
        _ => None,
    });
    assert_eq!(
        mv.unwrap().change,
        SourceChange::Move {
            target: place("app/src/page.rs", 16, 9),
            placement: SourcePlacement::After,
        }
    );
    assert_eq!(h.selected(), Some(4));
}

#[test]
fn action_strip_wrap_unwrap_move_remove_and_extract_form_lifecycle() {
    let mut h = Harness::new(MockEnv::new());
    // Selected is #2 (first sibling with 1 child). Move Up disabled, Move Down enabled.
    h.press("nv-dt-act-move-up");
    assert!(h.take_requests().is_empty(), "first sibling cannot move up");

    h.press("nv-dt-act-move-down");
    let reqs = h.take_requests();
    assert!(reqs.iter().any(|r| matches!(
        r,
        SourceRequest::Edit(SourceEdit {
            change: SourceChange::Move {
                placement: SourcePlacement::After,
                ..
            },
            ..
        })
    )));

    // Wrap & Unwrap on container #2 vs leaf #4.
    h.app.surface().run_in_runtime(|| h.state.select_node(2));
    h.draw();
    h.take_requests();
    h.press("nv-dt-act-wrap");
    assert!(h.take_requests().iter().any(|r| matches!(
        r,
        SourceRequest::Edit(SourceEdit {
            change: SourceChange::Wrap { tag, .. },
            ..
        }) if tag == "Node"
    )));

    h.app.surface().run_in_runtime(|| h.state.select_node(4));
    h.draw();
    h.take_requests();
    h.press("nv-dt-act-unwrap");
    assert!(
        h.take_requests().is_empty(),
        "leaf with 0 children cannot unwrap"
    );

    h.app.surface().run_in_runtime(|| h.state.select_node(2));
    h.draw();
    h.take_requests();
    h.press("nv-dt-act-unwrap");
    assert!(h.take_requests().iter().any(|r| matches!(
        r,
        SourceRequest::Edit(SourceEdit {
            change: SourceChange::Unwrap { force: false },
            ..
        })
    )));

    // Extract form: live PascalCase validation, in-flight lock, error preserving draft, and success.
    h.env.borrow_mut().hold_extract = true;
    h.press("nv-dt-act-extract");
    assert!(h.has("nv-dt-extract-form"));
    h.type_text("nv-dt-extract-input", "badName");
    assert!(h.text("nv-dt-extract-error").contains("uppercase"));
    h.submit("nv-dt-extract-input", "badName");
    assert!(
        h.take_requests().is_empty(),
        "invalid name blocked client-side"
    );

    h.type_text("nv-dt-extract-input", "HeroCard");
    assert!(!h.has("nv-dt-extract-error"));
    h.submit("nv-dt-extract-input", "HeroCard");
    assert!(h.has("nv-dt-extract-pending"));
    assert!(h.text("nv-dt-extract-pending").contains("HeroCard"));
    assert!(h.has("nv-dt-verifying-pill"));
    // Duplicate submit while building must be ignored.
    h.submit("nv-dt-extract-input", "HeroCard");
    assert_eq!(h.take_requests().len(), 1);

    // Simulate compiler error -> unlocks input, preserves draft, shows inline error & rollback banner.
    let err_reply = h.env.borrow_mut().pending_extract_reply.take().unwrap();
    h.app.surface().run_in_runtime(|| {
        err_reply(DevToolsResponse::Error {
            code: 400,
            message: "rolled back: captured variable `title`".into(),
        });
    });
    h.draw();
    assert!(h.has("nv-dt-extract-form"));
    assert!(h.text("nv-dt-extract-error").contains("rolled back"));
    assert!(h.has("nv-dt-rollback-banner"));
    h.press("nv-dt-rollback-dismiss");
    assert!(!h.has("nv-dt-rollback-banner"));

    // Retry and succeed -> form closes and focus_place selects extracted node (#20).
    h.env.borrow_mut().hold_extract = false;
    h.press("nv-dt-extract-submit");
    assert!(!h.has("nv-dt-extract-form"));
    assert_eq!(h.selected(), Some(20));

    // Delete action.
    h.app.surface().run_in_runtime(|| h.state.select_node(4));
    h.draw();
    h.take_requests();
    h.press("nv-dt-act-delete");
    assert!(h.take_requests().iter().any(|r| matches!(
        r,
        SourceRequest::Edit(SourceEdit {
            change: SourceChange::Remove,
            ..
        })
    )));
}

#[test]
fn toolbar_undo_redo_scoped_shortcuts_context_menu_and_input_guards() {
    let mut h = Harness::new(MockEnv::new());
    assert!(h.has("nv-dt-undo") && h.has("nv-dt-redo"));

    // Undo / Redo disabled initially -> clicking sends nothing.
    h.press("nv-dt-undo");
    assert!(h.take_requests().is_empty());

    // Scoped shortcut Cmd+G wraps #2, enabling Undo.
    h.key("nv-devtools-tree-list", "g", EventFlags::MOD_META);
    assert!(h.take_requests().iter().any(|r| matches!(
        r,
        SourceRequest::Edit(SourceEdit {
            change: SourceChange::Wrap { .. },
            ..
        })
    )));

    // Toolbar Undo & Redo chips work.
    h.press("nv-dt-undo");
    assert!(
        h.take_requests()
            .iter()
            .any(|r| matches!(r, SourceRequest::Undo))
    );
    h.press("nv-dt-redo");
    assert!(
        h.take_requests()
            .iter()
            .any(|r| matches!(r, SourceRequest::Redo))
    );

    // Keyboard Undo (Cmd+Z) and Redo (Cmd+Shift+Z & Ctrl+Y).
    h.key("nv-devtools-tree-list", "z", EventFlags::MOD_META);
    assert!(
        h.take_requests()
            .iter()
            .any(|r| matches!(r, SourceRequest::Undo))
    );
    h.key(
        "nv-devtools-tree-list",
        "z",
        EventFlags::MOD_META | EventFlags::MOD_SHIFT,
    );
    assert!(
        h.take_requests()
            .iter()
            .any(|r| matches!(r, SourceRequest::Redo))
    );
    h.key("nv-devtools-tree-list", "z", EventFlags::MOD_CTRL);
    assert!(
        h.take_requests()
            .iter()
            .any(|r| matches!(r, SourceRequest::Undo))
    );
    h.key("nv-devtools-tree-list", "y", EventFlags::MOD_CTRL);
    assert!(
        h.take_requests()
            .iter()
            .any(|r| matches!(r, SourceRequest::Redo))
    );

    // Alt+ArrowDown moves sibling; Cmd+Shift+G unwraps; I opens Insert picker; Escape closes it.
    h.app.surface().run_in_runtime(|| h.state.select_node(2));
    h.draw();
    h.take_requests();
    h.key("nv-devtools-tree-list", "ArrowDown", EventFlags::MOD_ALT);
    assert!(h.take_requests().iter().any(|r| matches!(
        r,
        SourceRequest::Edit(SourceEdit {
            change: SourceChange::Move { .. },
            ..
        })
    )));
    h.app.surface().run_in_runtime(|| h.state.select_node(2));
    h.draw();
    h.take_requests();
    h.key(
        "nv-devtools-tree-list",
        "g",
        EventFlags::MOD_META | EventFlags::MOD_SHIFT,
    );
    assert!(h.take_requests().iter().any(|r| matches!(
        r,
        SourceRequest::Edit(SourceEdit {
            change: SourceChange::Unwrap { .. },
            ..
        })
    )));

    // Shortcuts MUST NOT fire when in_text_input or composing or while an inline edit is active!
    h.key(
        "nv-devtools-tree-list",
        "Backspace",
        EventFlags::IN_TEXT_INPUT,
    );
    h.key("nv-devtools-tree-list", "i", EventFlags::COMPOSING);
    assert!(h.take_requests().is_empty());
    assert!(!h.has("nv-dt-insert-picker"));

    h.app.surface().run_in_runtime(|| {
        h.state
            .begin_edit("nv.visual".into(), "opacity".into(), "1.0".into());
    });
    h.draw();
    h.key("nv-devtools-tree-list", "Backspace", EventFlags::EMPTY);
    assert!(
        h.take_requests().is_empty(),
        "active inline edit blocks Backspace delete"
    );
    h.key("nv-devtools-tree-list", "Escape", EventFlags::EMPTY);
    assert!(
        h.app
            .surface()
            .run_in_runtime(|| h.state.editing.get().is_none())
    );

    // Now `I` opens insert picker, `Escape` closes it, and `Cmd+Alt+C` opens extract form.
    h.key("nv-devtools-tree-list", "i", EventFlags::EMPTY);
    assert!(h.has("nv-dt-insert-picker"));
    h.key("nv-devtools-tree-list", "Escape", EventFlags::EMPTY);
    assert!(!h.has("nv-dt-insert-picker"));
    h.key(
        "nv-devtools-tree-list",
        "c",
        EventFlags::MOD_META | EventFlags::MOD_ALT,
    );
    assert!(h.has("nv-dt-extract-form"));
    h.key("nv-devtools-tree-list", "Escape", EventFlags::EMPTY);
    assert!(!h.has("nv-dt-extract-form"));

    // Context menu: right-clicking row #4 selects it, shows menu, executes Jump to Source, dismisses.
    h.context_menu("nv-dt-row-4", 60.0, 90.0);
    assert_eq!(h.selected(), Some(4));
    assert!(h.has("nv-dt-tree-context-menu"));
    h.press("nv-dt-ctx-jump-source");
    assert!(!h.has("nv-dt-tree-context-menu"));
    assert!(
        h.take_requests()
            .iter()
            .any(|r| matches!(r, SourceRequest::Open(_)))
    );

    // Click outside backdrop dismisses context menu.
    h.context_menu("nv-dt-row-4", 60.0, 90.0);
    assert!(h.has("nv-dt-tree-context-menu"));
    h.press("nv-dt-tree-context-backdrop");
    assert!(!h.has("nv-dt-tree-context-menu"));

    // `report_dev_status` toggles verifying pill & rollback banner.
    h.app.surface().run_in_runtime(|| {
        h.state.report_dev_status("Verifying structure...", false);
    });
    h.draw();
    assert!(h.has("nv-dt-verifying-pill"));
    h.app.surface().run_in_runtime(|| {
        h.state
            .report_dev_status("Check failed; rolled back edit", true);
    });
    h.draw();
    assert!(!h.has("nv-dt-verifying-pill"));
    assert!(h.text("nv-dt-rollback-banner").contains("rolled back"));
}

#[test]
fn disconnected_hides_structural_chrome_and_light_dark_palettes_hold_contrast() {
    let mut env = MockEnv::new();
    env.disconnected = true;
    let h = Harness::new(env);
    assert!(!h.has("nv-dt-structure-bar"));
    assert!(!h.has("nv-dt-undo"));
    assert!(!h.has("nv-dt-redo"));

    // Verify Light and Dark palettes keep readable contrast across structural surfaces & overlays.
    for theme in [&Theme::DARK, &Theme::LIGHT] {
        let p = DevToolsPalette::from_theme(theme);
        assert!(contrast_ratio(p.text, p.bg_subtle) >= 4.5);
        assert!(contrast_ratio(p.text, p.bg_elevated) >= 4.5);
        assert!(contrast_ratio(p.accent_fg, p.accent) >= 4.5);
        assert!(contrast_ratio(p.error, p.bg_subtle) >= 3.0);
    }

    // Exercise Light + Dark rendering with overlays open.
    let mut h_conn = Harness::new(MockEnv::new());
    h_conn.press("nv-dt-act-insert");
    for dark in [true, false] {
        h_conn
            .app
            .surface()
            .run_in_runtime(|| h_conn.state.dark_mode.set(dark));
        h_conn.draw();
        assert!(h_conn.has("nv-dt-insert-picker"));
        assert!(h_conn.has("nv-dt-structure-bar"));
    }
}

#[test]
fn dev_status_channel_holds_verifying_until_pass_and_auto_refreshes_on_rollback() {
    let queue = Rc::new(RefCell::new(Vec::<String>::new()));
    let mut h = Harness::new_with_dev_status(MockEnv::new(), true, Some(Rc::clone(&queue)));

    // Tier-1 Wrap keeps verifying pill active until background check status arrives.
    h.press("nv-dt-act-wrap");
    assert!(
        h.has("nv-dt-verifying-pill"),
        "verifying stays active on DevStatus-enabled host"
    );

    queue.borrow_mut().push("Verifying\u{2026}".into());
    h.app.surface().run_in_runtime(|| h.state.refresh());
    h.draw();
    assert!(h.has("nv-dt-verifying-pill"));

    queue.borrow_mut().push("Background check passed".into());
    h.app.surface().run_in_runtime(|| h.state.refresh());
    h.draw();
    assert!(!h.has("nv-dt-verifying-pill"));
    assert!(!h.has("nv-dt-rollback-banner"));

    // Rollback status auto-detects error without explicit flag and triggers a tree refresh.
    h.press("nv-dt-act-wrap");
    assert!(h.has("nv-dt-verifying-pill"));
    let refreshes_before = h.env.borrow().tree_refreshes;
    h.app.surface().run_in_runtime(|| {
        h.state
            .report_dev_status("Check failed \u{2014} rolled back edit", false);
    });
    h.draw();
    assert!(!h.has("nv-dt-verifying-pill"));
    assert!(h.text("nv-dt-rollback-banner").contains("rolled back"));
    assert!(
        h.env.borrow().tree_refreshes > refreshes_before,
        "rollback status must refresh the tree immediately"
    );
}

#[test]
fn component_boundary_rows_target_call_site_and_offer_jump_to_usage() {
    let mut env = MockEnv::new();
    let card_def = place("app/src/card.rs", 4, 5);
    let card_use = place("app/src/page.rs", 12, 9);
    let btn_def = place("nativeview-ui/src/components/button.rs", 42, 9);
    let btn_use = place("app/src/page.rs", 18, 9);
    let card_inner = place("app/src/card.rs", 8, 13);
    env.tree.nodes = vec![
        node(
            1,
            0,
            0,
            2,
            "nv.layout",
            Some("Page"),
            None,
            Some(place("app/src/page.rs", 10, 5)),
        ),
        node_with_used(
            2,
            1,
            1,
            1,
            "nv.visual",
            Some("Card"),
            None,
            Some(card_def.clone()),
            Some(card_use.clone()),
        ),
        node(
            3,
            2,
            2,
            0,
            "nv.text",
            None,
            Some("Inner"),
            Some(card_inner.clone()),
        ),
        node_with_used(
            4,
            1,
            1,
            0,
            "nv.visual",
            Some("Button"),
            None,
            Some(btn_def.clone()),
            Some(btn_use.clone()),
        ),
    ];
    env.tree.total_live_nodes = 4;
    env.tree.selected_node = Some(2);

    assert_eq!(
        structural_place_of(&env.tree.nodes[1], None),
        Some(card_use.clone())
    );
    assert_eq!(
        structural_place_of(&env.tree.nodes[2], None),
        Some(card_inner.clone())
    );
    assert_eq!(
        structural_place_of(&env.tree.nodes[3], None),
        Some(btn_use.clone())
    );

    let mut h = Harness::new(env);
    // Card boundary row targets call site in page.rs, not card.rs!
    h.press("nv-dt-act-wrap");
    let wrap_edit = h
        .take_requests()
        .into_iter()
        .find_map(|r| match r {
            SourceRequest::Edit(e) => Some(e),
            _ => None,
        })
        .expect("Wrap edit sent");
    assert_eq!(wrap_edit.place, card_use);

    // Library Button row is editable via its call site in page.rs!
    h.app.surface().run_in_runtime(|| h.state.select_node(4));
    h.draw();
    h.take_requests();
    assert!(
        h.app
            .surface()
            .run_in_runtime(|| h.state.can_edit_selected_structure())
    );
    h.press("nv-dt-act-delete");
    let del_edit = h
        .take_requests()
        .into_iter()
        .find_map(|r| match r {
            SourceRequest::Edit(e) => Some(e),
            _ => None,
        })
        .expect("Delete edit sent on library component call site");
    assert_eq!(del_edit.place, btn_use);

    // Dragging Card after Button targets both call sites in page.rs!
    h.pointer(
        "nv-dt-row-2",
        InteractionEvent::PointerDown,
        20.0,
        20.0,
        Some(0.5),
    );
    h.pointer(
        "nv-dt-row-4",
        InteractionEvent::PointerMove,
        20.0,
        60.0,
        Some(0.9),
    );
    h.pointer(
        "nv-dt-row-4",
        InteractionEvent::PointerUp,
        20.0,
        60.0,
        Some(0.9),
    );
    let mv_edit = h
        .take_requests()
        .into_iter()
        .find_map(|r| match r {
            SourceRequest::Edit(e) => Some(e),
            _ => None,
        })
        .expect("Move edit sent");
    assert_eq!(mv_edit.place, card_use);
    assert_eq!(
        mv_edit.change,
        SourceChange::Move {
            target: btn_use,
            placement: SourcePlacement::After,
        }
    );

    // Context menu on Card offers both Jump to Usage (page.rs) and Jump to Source (card.rs).
    h.context_menu("nv-dt-row-2", 50.0, 70.0);
    assert!(h.has("nv-dt-ctx-jump-usage"));
    assert!(h.has("nv-dt-ctx-jump-source"));
    h.press("nv-dt-ctx-jump-usage");
    let opened = h
        .take_requests()
        .into_iter()
        .find_map(|r| match r {
            SourceRequest::Open(p) => Some(p),
            _ => None,
        })
        .expect("Jump to Usage opens call site");
    assert_eq!(opened, card_use);

    // Internal child Text still targets its own place in card.rs.
    h.app.surface().run_in_runtime(|| h.state.select_node(3));
    h.draw();
    h.take_requests();
    h.press("nv-dt-act-delete");
    let inner_del = h
        .take_requests()
        .into_iter()
        .find_map(|r| match r {
            SourceRequest::Edit(e) => Some(e),
            _ => None,
        })
        .expect("Internal element delete sent");
    assert_eq!(inner_del.place, card_inner);
}

#[test]
fn focus_place_lock_on_survives_stale_refresh_uses_pre_edit_diff_and_syncs_overlay() {
    let mut env = MockEnv::new();
    env.stale_insert_refreshes = 1;
    let mut h = Harness::new(env);

    // Insert triggers 1 immediate stale GetTree (no new node yet). Selection stays at #2.
    h.press("nv-dt-act-insert");
    h.press("nv-dt-insert-item-Node");
    assert_eq!(
        h.selected(),
        Some(2),
        "stale first refresh must not jump to an unrelated sibling"
    );

    // Next refresh delivers the Tier-1 synthetic node #20 (line: 0) -> locks on via pre_edit_ids!
    h.app.surface().run_in_runtime(|| h.state.refresh());
    h.draw();
    assert_eq!(h.selected(), Some(20));
    assert!(
        h.env.borrow().overlay_selected.contains(&Some(20)),
        "host box-model overlay must sync to focused node #20"
    );

    // Explicit user select_node cancels any pending focus so later refreshes never yank selection.
    h.env.borrow_mut().stale_insert_refreshes = 1;
    h.app.surface().run_in_runtime(|| h.state.select_node(2));
    h.draw();
    h.press("nv-dt-act-insert");
    h.press("nv-dt-insert-item-Node");
    h.app.surface().run_in_runtime(|| h.state.select_node(4));
    h.draw();
    h.app.surface().run_in_runtime(|| h.state.refresh());
    h.draw();
    assert_eq!(h.selected(), Some(4));
}

#[test]
fn root_shortcuts_orphaned_drag_catalog_error_retry_and_extract_catalog_refresh() {
    let mut env = MockEnv::new();
    env.next_catalog_error = Some("catalog scan failed".into());
    let mut h = Harness::new(env);

    // 1. Catalog error shows inline error + Retry recovers.
    h.press("nv-dt-act-insert");
    assert!(h.has("nv-dt-insert-error"));
    assert!(h.text("nv-dt-insert-error").contains("catalog scan failed"));
    h.press("nv-dt-insert-retry");
    assert!(!h.has("nv-dt-insert-error"));
    assert!(h.has("nv-dt-insert-item-Button"));

    // 2. Global Escape on nv-devtools-root closes Insert picker.
    h.key("nv-devtools-root", "Escape", EventFlags::EMPTY);
    assert!(!h.has("nv-dt-insert-picker"));

    // 3. Global Cmd+Z / Cmd+Shift+Z on nv-devtools-root trigger Undo/Redo (blocked in text inputs).
    h.press("nv-dt-act-wrap");
    h.take_requests();
    h.key(
        "nv-devtools-root",
        "z",
        EventFlags::MOD_META | EventFlags::IN_TEXT_INPUT,
    );
    assert!(h.take_requests().is_empty());
    h.key("nv-devtools-root", "z", EventFlags::MOD_META);
    assert!(
        h.take_requests()
            .iter()
            .any(|r| matches!(r, SourceRequest::Undo))
    );
    h.key(
        "nv-devtools-root",
        "z",
        EventFlags::MOD_META | EventFlags::MOD_SHIFT,
    );
    assert!(
        h.take_requests()
            .iter()
            .any(|r| matches!(r, SourceRequest::Redo))
    );

    // 4. Orphaned drag (pointer button released outside surface -> buttons == 0 on next move) cancels.
    h.pointer_buttons(
        "nv-dt-row-2",
        InteractionEvent::PointerDown,
        20.0,
        20.0,
        Some(0.5),
        1,
    );
    h.pointer_buttons(
        "nv-dt-row-4",
        InteractionEvent::PointerMove,
        20.0,
        60.0,
        Some(0.9),
        1,
    );
    assert!(h.has("nv-dt-drag-ghost"));
    h.pointer_buttons(
        "nv-dt-row-4",
        InteractionEvent::PointerMove,
        20.0,
        62.0,
        Some(0.9),
        0,
    );
    assert!(!h.has("nv-dt-drag-ghost"));
    assert!(h.take_requests().is_empty());

    // 5. PointerUp fallback on nv-devtools-root commits active drag cleanly.
    h.pointer(
        "nv-dt-row-2",
        InteractionEvent::PointerDown,
        20.0,
        20.0,
        Some(0.5),
    );
    h.pointer(
        "nv-dt-row-4",
        InteractionEvent::PointerMove,
        20.0,
        60.0,
        Some(0.9),
    );
    h.pointer(
        "nv-devtools-root",
        InteractionEvent::PointerUp,
        20.0,
        60.0,
        None,
    );
    assert!(!h.has("nv-dt-drag-ghost"));
    assert!(h.take_requests().iter().any(|r| matches!(
        r,
        SourceRequest::Edit(SourceEdit {
            change: SourceChange::Move { .. },
            ..
        })
    )));

    // 6. Successful ExtractComponent refreshes component catalog automatically.
    h.app.surface().run_in_runtime(|| h.state.select_node(2));
    h.draw();
    h.take_requests();
    h.press("nv-dt-act-extract");
    h.type_text("nv-dt-extract-input", "Summary_Card");
    assert!(!h.has("nv-dt-extract-error"));
    h.submit("nv-dt-extract-input", "Summary_Card");
    let reqs = h.take_requests();
    assert!(reqs.iter().any(|r| matches!(
        r,
        SourceRequest::Edit(SourceEdit {
            change: SourceChange::ExtractComponent { name },
            ..
        }) if name == "Summary_Card"
    )));
    assert!(
        reqs.iter()
            .any(|r| matches!(r, SourceRequest::ListComponents)),
        "ExtractComponent success must refresh the component catalog"
    );
}
