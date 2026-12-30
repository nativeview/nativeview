//! End-to-end & unit tests for Studio Slice 4E structural editing UX in `nativeview-devtools`.
#![cfg(test)]

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput,
    PointerEventInput, SurfaceId, TimestampUs,
};
use nativeview_app::ReactiveRuntimeApp;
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

#[path = "structure/interactions.rs"]
mod interactions;
#[path = "structure/actions.rs"]
mod actions;
#[path = "structure/focus.rs"]
mod focus;
