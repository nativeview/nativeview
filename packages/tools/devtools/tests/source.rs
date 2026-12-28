//! Values in the source are changed in the panel: typing shows them, Enter or leaving saves them,
//! Escape takes them back.
#![cfg(test)]

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, KeyEventInput, SurfaceId, TimestampUs};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_devtools::{
    DevToolsCallbacks, DevToolsDockMode, DevToolsState, FnTransport, SourceReply,
    build_devtools_app,
};
use nativeview_engine::devtools::{
    ComponentUse, DevToolsRequest, DevToolsResponse, NodeDetailInfo, SourceAnswer, SourceChange,
    SourcePlace, SourceRequest, SourceValue, TreeNodeInfo, TreeSnapshot, WireFieldSnapshot,
    WireTableSnapshot, WireValue,
};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Accessibility, Interaction};
use nativeview_test_support::text::{TextScope, test_id_text};
use nativeview_text_input::TextInputEventBufExt;

const PANEL: u32 = 99;

/// The source of an app with one card, and what the panel asked for.
#[derive(Default)]
struct Source {
    class: String,
    title: String,
    requests: Vec<SourceRequest>,
    /// The app does not know the code, only `nv dev` does.
    bare: bool,
    /// Whether there is something to undo, and to redo.
    steps: (bool, bool),
    /// Somebody else changed what was edited.
    is_overwritten: bool,
    /// The app has no `nv dev`.
    is_alone: bool,
}

fn place(line: u32, code: String) -> SourcePlace {
    SourcePlace {
        file: "app/src/card.rs".into(),
        line,
        col: 9,
        code: Some(code),
        ..SourcePlace::default()
    }
}

/// A place with a value to type over.
fn valued(line: u32, code: String, name: &str, text: &str) -> SourcePlace {
    valued_variant(line, code, name, text, None)
}

fn valued_variant(
    line: u32,
    code: String,
    name: &str,
    text: &str,
    variant: Option<&str>,
) -> SourcePlace {
    SourcePlace {
        value: Some(SourceValue {
            name: name.into(),
            text: text.into(),
            variant: variant.map(str::to_owned),
        }),
        ..place(line, code)
    }
}

impl Source {
    fn detail(&self, node_id: u32) -> NodeDetailInfo {
        let field = |name: &str, place| WireFieldSnapshot {
            name: name.into(),
            kind: 0,
            optional: false,
            effects: 0,
            is_default: false,
            is_explicit: true,
            value: WireValue::F32(1.0),
            is_flags: false,
            variants: Vec::new(),
            places: vec![place],
        };
        // The value at each place, and one in the source of a library, which nobody can change.
        let layout = vec![
            field("padding_top", self.at(4)),
            field("gap", self.at(5)),
            field("width", self.at(4)),
            field("height", place(90, "height(1.0)".into())),
        ];
        let mut detail = NodeDetailInfo {
            node_id: nativeview_abi::NodeId::from_raw_or_null(node_id),
            parent_id: nativeview_abi::NodeId::NULL,
            children: Vec::new(),
            primary_table: "nv.visual".into(),
            test_id: None,
            components: vec![ComponentUse {
                name: "Card".into(),
                defined: Some(place(2, "Card(title: String)".into())),
                used: Some(place(20, format!("Card::new({:?})", self.title))),
                inputs: vec![("title".into(), self.at(20))],
            }],
            place: Some(place(4, "Node(".into())),
            rect: None,
            box_edges: None,
            warnings: 0,
            stacking_reasons: 0,
            z_index: None,
            dirty_commits: 0,
            paint_reemits: 0,
            layout_commits: 0,
            forced_pseudo: 0,
            overridden_fields: Vec::new(),
            tables: vec![WireTableSnapshot {
                key: 1,
                name: "nv.layout".into(),
                inherited: false,
                events: Vec::new(),
                fields: layout,
            }],
        };
        if self.bare {
            for (_, place) in detail.questions() {
                (place.code, place.value) = (None, None);
            }
        }
        detail
    }

    fn at(&self, line: u32) -> SourcePlace {
        match line {
            4 => valued(4, format!("{:?}", self.class), "class", &self.class),
            5 => valued(5, "gap(2.0)".into(), "gap", "2.0"),
            20 => valued(
                20,
                format!("Card::new({:?})", self.title),
                "title",
                &self.title,
            ),
            _ => place(line, "code".into()),
        }
    }

    fn tree(uses: u32) -> TreeSnapshot {
        let node = |node_id| TreeNodeInfo {
            node_id: nativeview_abi::NodeId::from_raw_or_null(node_id),
            parent_id: nativeview_abi::NodeId::NULL,
            depth: 0,
            child_count: 0,
            primary_table: "nv.visual".into(),
            component: Some("Card".into()),
            test_id: None,
            text_preview: None,
            place: None,
            component_used: None,
            rect: None,
            warnings: 0,
            dirty_commits: 0,
            has_overrides: false,
        };
        TreeSnapshot {
            viewport_w: 400.0,
            viewport_h: 300.0,
            scale_factor: 1.0,
            total_live_nodes: uses,
            overlay_flags: nativeview_engine::devtools::OverlayFlags::EMPTY,
            selected_node: Some(1),
            hovered_node: None,
            nodes: (1..=uses).map(node).collect(),
        }
    }

    fn answer(&mut self, request: &SourceRequest) -> DevToolsResponse {
        self.requests.push(request.clone());
        let mut answer = SourceAnswer::default();
        match request {
            SourceRequest::Read(asked) => {
                (answer.can_undo, answer.can_redo) = self.steps;
                answer.places = asked
                    .iter()
                    .map(|asked| self.at(asked.place.line))
                    .collect();
            }
            SourceRequest::Edit(edit) => {
                let SourceChange::Type { input, text } = &edit.change else {
                    panic!("{edit:?}")
                };
                match input {
                    _ if text.contains("wrong") => {
                        return DevToolsResponse::Error {
                            code: 400,
                            message: "no such class".into(),
                        };
                    }
                    Some(_) => self.title = text.clone(),
                    None if edit.place.line == 4 => self.class = text.clone(),
                    None => {}
                }
                self.steps = (true, false);
                (answer.can_undo, answer.can_redo) = self.steps;
                answer.needs_build = text.contains("build").then(|| "`GAP` needs a build".into());
            }
            SourceRequest::Undo if self.is_overwritten => {
                self.steps = (false, false);
                return DevToolsResponse::Error {
                    code: 400,
                    message: "there is nothing to undo".into(),
                };
            }
            SourceRequest::Undo => {
                self.class = "p-4".into();
                self.steps = (false, true);
                (answer.can_undo, answer.can_redo) = self.steps;
            }
            _ => {}
        }
        DevToolsResponse::Source(answer)
    }
}

struct Panel {
    app: ReactiveRuntimeApp,
    state: DevToolsState,
    source: Rc<RefCell<Source>>,
    time: u64,
}

impl Panel {
    fn new(
        source: Source,
        callbacks: impl FnOnce(&Rc<RefCell<Source>>) -> DevToolsCallbacks,
    ) -> Self {
        let source = Rc::new(RefCell::new(source));
        let asked = Rc::clone(&source);
        let transport = Rc::new(RefCell::new(FnTransport(
            move |request: &DevToolsRequest| match request {
                DevToolsRequest::GetTree { .. } => DevToolsResponse::Tree(Source::tree(3)),
                DevToolsRequest::GetNodeDetail { node_id, .. } => {
                    DevToolsResponse::NodeDetail(asked.borrow().detail(*node_id))
                }
                DevToolsRequest::Source(_) if asked.borrow().is_alone => DevToolsResponse::Error {
                    code: 501,
                    message: "not connected".into(),
                },
                DevToolsRequest::Source(request) => asked.borrow_mut().answer(request),
                _ => DevToolsResponse::Ack {
                    ok: true,
                    message: String::new(),
                },
            },
        )));
        let callbacks = callbacks(&source);
        let surface = SurfaceId::from_raw_or_null(PANEL);
        let (app, state) =
            build_devtools_app(surface, transport, DevToolsDockMode::Right, callbacks);
        let mut panel = Self {
            app,
            state,
            source,
            time: 0,
        };
        panel.draw();
        // Whether `nv dev` is there.
        panel.requests();
        panel
    }

    fn over_nv_dev() -> Self {
        let source = Source {
            class: "p-4".into(),
            title: "Plans".into(),
            ..Source::default()
        };
        Self::new(source, |_| DevToolsCallbacks::default())
    }

    fn draw(&mut self) {
        self.time += 1;
        let _ = self.app.surface_mut().reconcile_frame(FrameId(self.time));
    }

    #[track_caller]
    fn send(
        &mut self,
        id: &str,
        push: impl FnOnce(&mut EventBatchBuf, SurfaceId, nativeview_abi::NodeId, TimestampUs),
    ) {
        let store = self.app.surface().store();
        let node = store
            .find_by_test_id(id)
            .unwrap_or_else(|| panic!("no `{id}` in the panel"));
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

    fn type_text(&mut self, id: &str, text: &str) {
        self.send(id, |batch, surface, node, at| {
            batch.push_text_change(surface, node, at, text)
        });
    }

    fn enter(&mut self, id: &str, text: &str) {
        self.send(id, |batch, surface, node, at| {
            batch.push_submit(surface, node, at, text)
        });
    }

    fn leave(&mut self, id: &str) {
        self.send(id, |batch, surface, node, at| {
            batch.push_blur(surface, node, at)
        });
    }

    fn press(&mut self, id: &str) {
        self.send(id, |batch, surface, node, at| {
            batch.push_press(surface, node, at, 1.0, 1.0)
        });
    }

    fn key(&mut self, id: &str, key: &str) {
        self.send(id, |batch, surface, node, timestamp| {
            batch.push_key_down(KeyEventInput::new(surface, node, timestamp, key));
        });
    }

    fn escape(&mut self, id: &str) {
        self.key(id, "Escape");
    }

    /// The requests since the last call, in short.
    fn requests(&self) -> Vec<String> {
        let edit = |what: &str, edit: &nativeview_engine::devtools::SourceEdit| {
            let change = match &edit.change {
                SourceChange::Type { input: None, text } => text.clone(),
                SourceChange::Type {
                    input: Some(input),
                    text,
                } => format!("{input}={text}"),
                other => format!("{other:?}"),
            };
            format!("{what} {} {change}", edit.place.line)
        };
        let short = |request: SourceRequest| match request {
            SourceRequest::Preview(e) => edit("show", &e),
            SourceRequest::Edit(e) => edit("save", &e),
            other => format!("{other:?}"),
        };
        std::mem::take(&mut self.source.borrow_mut().requests)
            .into_iter()
            .map(short)
            .collect()
    }

    fn text(&self, id: &str) -> String {
        test_id_text(self.app.surface().store(), id, TextScope::All)
    }

    fn has(&self, id: &str) -> bool {
        self.app.surface().store().find_by_test_id(id).is_some()
    }
}

const CLASS: &str = "nv-dt-source-class-card.rs-4-9";
const GAP: &str = "nv-dt-source-gap-card.rs-5-9";
const TITLE: &str = "nv-dt-source-title-card.rs-20-9";

#[test]
fn the_values_of_a_node_are_listed_once_with_their_scope() {
    let panel = Panel::over_nv_dev();
    for id in [CLASS, GAP, TITLE] {
        assert!(panel.has(id), "{id}");
    }
    assert!(
        !panel.has("nv-dt-source-height-card.rs-90-9"),
        "that is the source of a library"
    );
    assert_eq!(panel.text("nv-dt-source-this-use"), "This Card");
    assert_eq!(
        panel.text("nv-dt-source-all-uses"),
        "Every Card: 3 on screen"
    );
    let store = panel.app.surface().store();
    let input = store.find_by_test_id(CLASS).unwrap();
    let label = store.row::<Accessibility>(input).label().to_owned();
    assert_eq!(label, "class, app/src/card.rs line 4");
}

#[test]
fn typing_shows_a_value_and_enter_saves_it() {
    let mut panel = Panel::over_nv_dev();
    panel.type_text(CLASS, "p-");
    panel.type_text(CLASS, "p-6");
    panel.type_text(CLASS, "p-6");
    assert_eq!(panel.requests(), ["show 4 p-", "show 4 p-6"]);
    panel.enter(CLASS, "p-6");
    // Leaving the field afterwards saves nothing again.
    panel.leave(CLASS);
    assert_eq!(panel.requests(), ["save 4 p-6"]);
    panel.type_text(GAP, "8.0");
    panel.enter(GAP, "8.0");
    panel.enter(TITLE, "Prices");
    assert_eq!(
        panel.requests(),
        ["show 5 8.0", "save 5 8.0", "save 20 title=Prices"]
    );
}

#[test]
fn leaving_a_field_saves_what_was_typed() {
    let mut panel = Panel::over_nv_dev();
    panel.leave(CLASS);
    assert!(panel.requests().is_empty(), "nothing was typed");
    panel.type_text(CLASS, "p-6");
    panel.leave(CLASS);
    assert_eq!(panel.requests(), ["show 4 p-6", "save 4 p-6"]);
    // Back to what it was is no change.
    panel.type_text(CLASS, "p-8");
    panel.type_text(CLASS, "p-6");
    panel.leave(CLASS);
    assert_eq!(panel.requests(), ["show 4 p-8", "show 4 p-6", "EndPreview"]);
}

#[test]
fn escape_takes_back_what_was_typed() {
    let mut panel = Panel::over_nv_dev();
    panel.escape(CLASS);
    assert!(panel.requests().is_empty());
    panel.type_text(CLASS, "p-6");
    panel.escape(CLASS);
    panel.leave(CLASS);
    assert_eq!(panel.requests(), ["show 4 p-6", "EndPreview"]);
}

#[test]
fn undo_is_offered_when_there_is_something_to_undo() {
    let mut panel = Panel::over_nv_dev();
    assert!(!panel.has("nv-dt-source-undo") && !panel.has("nv-dt-source-redo"));
    panel.enter(CLASS, "p-6");
    panel.press("nv-dt-source-undo");
    assert_eq!(panel.requests(), ["save 4 p-6", "Undo"]);
    assert!(!panel.has("nv-dt-source-undo"), "there was one change");
    panel.press("nv-dt-source-redo");
    assert_eq!(panel.requests(), ["Redo"]);
}

#[test]
fn a_change_that_is_refused_says_why() {
    let mut panel = Panel::over_nv_dev();
    panel.enter(CLASS, "wrong");
    assert!(panel.text("nv-dt-error").contains("no such class"));
    panel.enter(CLASS, "p-6");
    assert!(!panel.has("nv-dt-error"));
}

/// The DevTools inside of a page ask the app directly, and `nv dev` on a way of its own, where the
/// answer comes later.
#[test]
fn answers_may_come_later() {
    type Waiting = Rc<RefCell<Vec<(SourceRequest, SourceReply)>>>;
    let waiting: Waiting = Rc::default();
    let queue = Rc::clone(&waiting);
    let source = Source {
        class: "p-4".into(),
        title: "Plans".into(),
        bare: true,
        ..Source::default()
    };
    let mut panel = Panel::new(source, move |_| DevToolsCallbacks {
        source: Some(Rc::new(move |request, reply| {
            queue.borrow_mut().push((request, reply))
        })),
        ..DevToolsCallbacks::default()
    });
    assert!(!panel.has(CLASS), "the app does not know its code");
    let answer_all = |panel: &mut Panel| {
        let asked: Vec<_> = waiting.borrow_mut().drain(..).collect();
        for (request, reply) in asked {
            let answer = panel.source.borrow_mut().answer(&request);
            panel.app.surface().run_in_runtime(|| reply(answer));
        }
        panel.draw();
    };
    answer_all(&mut panel);
    assert!(panel.has(CLASS) && panel.has(GAP));
    let requests = panel.source.borrow().requests.clone();
    let read = requests.iter().rev().find_map(|request| match request {
        SourceRequest::Read(asked) if !asked.is_empty() => Some(asked.clone()),
        _ => None,
    });
    let mut lines: Vec<_> = read
        .unwrap()
        .iter()
        .map(|asked| (asked.place.line, asked.input.is_some()))
        .collect();
    lines.sort_unstable();
    assert_eq!(
        lines,
        [
            (2, false),
            (4, false),
            (5, false),
            (20, false),
            (20, true),
            (90, false)
        ],
        "each once"
    );

    panel.enter(CLASS, "p-6");
    answer_all(&mut panel);
    answer_all(&mut panel);
    assert_eq!(panel.source.borrow().class, "p-6");
    let shown = panel
        .app
        .surface()
        .run_in_runtime(|| panel.state.detail.get())
        .unwrap();
    assert_eq!(
        shown.tables[0].fields[0].places[0].code.as_deref(),
        Some("\"p-6\"")
    );
}

/// Going from one field to the next saves the first one. The second one must not lose the focus.
#[test]
fn the_fields_stay_while_a_change_is_saved() {
    let mut panel = Panel::over_nv_dev();
    let input = |panel: &Panel, id: &str| panel.app.surface().store().find_by_test_id(id).unwrap();
    let before = [CLASS, GAP, TITLE].map(|id| input(&panel, id));
    panel.type_text(CLASS, "p-6 gap-1");
    panel.leave(CLASS);
    panel.press("nv-dt-source-undo");
    assert_eq!([CLASS, GAP, TITLE].map(|id| input(&panel, id)), before);
}

#[test]
fn another_node_ends_what_was_typed() {
    let mut panel = Panel::over_nv_dev();
    panel.type_text(CLASS, "p-6");
    panel.requests();
    panel
        .app
        .surface()
        .run_in_runtime(|| panel.state.select_node(2));
    panel.draw();
    assert_eq!(panel.requests(), ["EndPreview"]);
    panel.type_text(CLASS, "p-6");
    panel.requests();
    panel.app.surface().run_in_runtime(|| panel.state.close());
    assert_eq!(panel.requests(), ["EndPreview"]);
}

#[test]
fn a_step_that_is_gone_is_not_offered_again() {
    let mut panel = Panel::over_nv_dev();
    panel.enter(CLASS, "p-6");
    assert!(panel.has("nv-dt-source-undo"));
    panel.source.borrow_mut().is_overwritten = true;
    panel.press("nv-dt-source-undo");
    assert!(panel.text("nv-dt-error").contains("nothing to undo"));
    assert!(!panel.has("nv-dt-source-undo"));
}

#[test]
fn the_note_about_a_build_goes_when_the_app_is_read_again() {
    let mut panel = Panel::over_nv_dev();
    panel.enter(CLASS, "build");
    assert_eq!(
        panel.text("nv-dt-note"),
        "Saved. It is on screen after a build: `GAP` needs a build"
    );
    panel.app.surface().run_in_runtime(|| panel.state.refresh());
    panel.draw();
    assert!(!panel.has("nv-dt-note"));
}

#[test]
fn buttons_and_links_work_with_the_keyboard() {
    let mut panel = Panel::over_nv_dev();
    panel.enter(CLASS, "p-6");
    panel.requests();
    let store = panel.app.surface().store();
    let undo = store.find_by_test_id("nv-dt-source-undo").unwrap();
    assert!(store.row::<Interaction>(undo).focusable());
    panel.key("nv-dt-source-undo", "Enter");
    panel.key("nv-dt-source-redo", " ");
    panel.key("nv-dt-place-element", "Enter");
    let requests = panel.requests();
    assert_eq!(requests[..2], ["Undo", "Redo"]);
    assert!(requests[2].starts_with("Open("), "{requests:?}");
}

/// Without `nv dev` places are named, but nothing pretends to open them.
#[test]
fn an_app_without_nv_dev_only_names_places() {
    let source = Source {
        class: "p-4".into(),
        title: "Plans".into(),
        bare: true,
        is_alone: true,
        ..Source::default()
    };
    let panel = Panel::new(source, |_| DevToolsCallbacks::default());
    let store = panel.app.surface().store();
    let place = store.find_by_test_id("nv-dt-place-element").unwrap();
    assert!(panel.text("nv-dt-place-element").contains("card.rs:4"));
    assert!(!store.row::<Interaction>(place).focusable());
    assert!(!panel.has("nv-dt-source"));
}

#[test]
fn multi_file_save_surfaces_saved_filenames_in_status_note() {
    let answer = SourceAnswer {
        saved: vec!["src/card.rs".into(), "src/recipe.rs".into()],
        can_undo: true,
        ..SourceAnswer::default()
    };
    let transport = Rc::new(RefCell::new(FnTransport(
        move |req: &DevToolsRequest| match req {
            DevToolsRequest::GetTree { .. } => DevToolsResponse::Tree(Source::tree(3)),
            DevToolsRequest::GetNodeDetail { node_id, .. } => {
                DevToolsResponse::NodeDetail(Source::default().detail(*node_id))
            }
            DevToolsRequest::Source(SourceRequest::Undo) => {
                DevToolsResponse::Source(answer.clone())
            }
            _ => DevToolsResponse::Source(SourceAnswer::default()),
        },
    )));
    let surface = SurfaceId::from_raw_or_null(PANEL);
    let (mut app, state) = build_devtools_app(
        surface,
        transport,
        DevToolsDockMode::Right,
        DevToolsCallbacks::default(),
    );
    let _ = app.surface_mut().reconcile_frame(FrameId(1));
    app.surface().run_in_runtime(|| state.undo_source());
    let _ = app.surface_mut().reconcile_frame(FrameId(2));
    let store = app.surface().store();
    let note = store
        .find_by_test_id("nv-dt-note")
        .expect("multi-file save note rendered");
    let mut text = String::new();
    let mut stack = vec![note];
    while let Some(id) = stack.pop() {
        let t = store
            .row::<nativeview_tables::tables::TextContent>(id)
            .text();
        if !t.is_empty() {
            text.push_str(t);
        }
        stack.extend(store.children(id).iter().rev().copied());
    }
    assert_eq!(text, "Saved 2 files (card.rs, recipe.rs)");
}

#[test]
fn new_variant_flow_and_three_group_source_display_with_shared_readout() {
    let variant_added: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let added_cb = Rc::clone(&variant_added);
    let transport = Rc::new(RefCell::new(FnTransport(
        move |req: &DevToolsRequest| match req {
            DevToolsRequest::GetTree { .. } => DevToolsResponse::Tree(Source::tree(3)),
            DevToolsRequest::GetNodeDetail { node_id, .. } => {
                let active = added_cb.borrow().clone();
                let field = |name: &str, p: SourcePlace| WireFieldSnapshot {
                    name: name.into(),
                    kind: 0,
                    optional: false,
                    effects: 0,
                    is_default: false,
                    is_explicit: true,
                    value: WireValue::F32(1.0),
                    is_flags: false,
                    variants: Vec::new(),
                    places: vec![p],
                };
                let class_place = match active.as_deref() {
                    Some(v) => valued_variant(14, "\"p-4\"".into(), "class", "p-4", Some(v)),
                    None => valued(4, "\"p-4\"".into(), "class", "p-4"),
                };
                let fields = vec![
                    field("padding_top", class_place),
                    field("gap", valued(5, "gap(2.0)".into(), "gap", "2.0")),
                ];
                DevToolsResponse::NodeDetail(NodeDetailInfo {
                    node_id: nativeview_abi::NodeId::from_raw_or_null(*node_id),
                    parent_id: nativeview_abi::NodeId::NULL,
                    children: Vec::new(),
                    primary_table: "nv.visual".into(),
                    test_id: None,
                    components: vec![ComponentUse {
                        name: "Card".into(),
                        defined: Some(place(2, "Card(title: String)".into())),
                        used: Some(place(20, "Card::new(\"Plans\")".into())),
                        inputs: vec![(
                            "title".into(),
                            valued(20, "Card::new(\"Plans\")".into(), "title", "Plans"),
                        )],
                    }],
                    place: Some(place(4, "Node(".into())),
                    rect: None,
                    box_edges: None,
                    warnings: 0,
                    stacking_reasons: 0,
                    z_index: None,
                    dirty_commits: 0,
                    paint_reemits: 0,
                    layout_commits: 0,
                    forced_pseudo: 0,
                    overridden_fields: Vec::new(),
                    tables: vec![WireTableSnapshot {
                        key: 1,
                        name: "nv.layout".into(),
                        inherited: false,
                        events: Vec::new(),
                        fields,
                    }],
                })
            }
            DevToolsRequest::Source(SourceRequest::Edit(edit)) => match &edit.change {
                SourceChange::AddVariant { name } if name == "bad" => DevToolsResponse::Error {
                    code: 400,
                    message: "variant name must be a PascalCase Rust identifier".into(),
                },
                SourceChange::AddVariant { name } => {
                    *added_cb.borrow_mut() = Some(name.clone());
                    DevToolsResponse::Source(SourceAnswer {
                        saved: vec!["src/card.rs".into()],
                        can_undo: true,
                        shared: vec![place(6, "TypedStyle::new().gap(2.0)".into())],
                        ..SourceAnswer::default()
                    })
                }
                _ => DevToolsResponse::Source(SourceAnswer::default()),
            },
            _ => DevToolsResponse::Source(SourceAnswer::default()),
        },
    )));

    let surface = SurfaceId::from_raw_or_null(PANEL);
    let (app, state) = build_devtools_app(
        surface,
        transport,
        DevToolsDockMode::Right,
        DevToolsCallbacks::default(),
    );
    let mut panel = Panel {
        app,
        state,
        source: Rc::new(RefCell::new(Source::default())),
        time: 0,
    };
    panel.draw();

    // 1. "New variant" button opens form; Escape cancels it.
    assert!(panel.has("nv-dt-source-new-variant"));
    assert!(!panel.has("nv-dt-variant-form"));
    panel.press("nv-dt-source-new-variant");
    assert!(panel.has("nv-dt-variant-form"));
    panel.escape("nv-dt-variant-name");
    assert!(!panel.has("nv-dt-variant-form"));

    // 2. Invalid variant name surfaces inline error without closing the form.
    panel.press("nv-dt-source-new-variant");
    panel.type_text("nv-dt-variant-name", "bad");
    panel.enter("nv-dt-variant-name", "bad");
    assert!(panel.has("nv-dt-variant-form"));
    assert!(panel.text("nv-dt-variant-error").contains("PascalCase"));

    // 3. Valid variant name creates variant, closes form, displays all 3 groups + shared readout!
    panel.type_text("nv-dt-variant-name", "Compact");
    panel.enter("nv-dt-variant-name", "Compact");
    assert!(!panel.has("nv-dt-variant-form"));
    assert_eq!(variant_added.borrow().as_deref(), Some("Compact"));
    assert_eq!(panel.text("nv-dt-source-this-use"), "This Card");
    assert_eq!(panel.text("nv-dt-source-variant"), "Card \u{00b7} Compact");
    assert_eq!(
        panel.text("nv-dt-source-all-uses"),
        "Every Card: 3 on screen"
    );
    assert!(panel.has("nv-dt-source-shared"));
    assert!(
        panel
            .text("nv-dt-source-shared")
            .contains("Shared by all variants")
    );
    assert!(
        panel
            .text("nv-dt-source-shared")
            .contains("TypedStyle::new().gap(2.0)")
    );
}
