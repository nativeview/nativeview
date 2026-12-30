//! Tests of [`CollectionView`]: deals on a surface without a window.

mod adding;
mod board;
mod cells;
mod coming_back;
mod gallery;
mod layouts;
mod list;
mod phrases;
mod record;
mod table;

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, PointerEventInput, SurfaceId, TimestampUs,
};
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia::text::CosmicTextEngine;
use nativeview_collection_view::prelude::*;
use nativeview_engine::semantics::query::SemanticTree;
use nativeview_engine::semantics::{effective_semantic_role, hidden_by};
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_layout::TaffyStoreLayout;
use nativeview_query::{
    CommitOutcome, EntityId, EntityRow, EntityStore, EntityValue, FieldMap, ManualClock, MutationQueue, Shared, SnapshotStamp,
};
use nativeview_reactive::LocalSignal;
use nativeview_store::NodeId;
use nativeview_svg_skia::SvgSkiaSystem;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Accessibility, DebugId, FocusRequestToken, Interaction};
use nativeview_text_input_skia::TextInputSkiaSystem;
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, IntoAnyView, ReactiveSurface};

/// Five deals `a` to `e`, in the order of their ids, on a surface that is 900 pixels wide.
struct Sheet {
    surface: ReactiveSurface,
    store: EntityStore,
    table: UseTable,
    spec: LocalSignal<ViewSpec>,
    rules: LocalSignal<Rules>,
    environment: LocalSignal<Environment>,
    /// Lays everything out and draws it. Without it, nodes have the sizes that the test gives them.
    screen: Option<SkiaBackend>,
    now_us: u64,
}

/// `ann` and `bob` have names, everybody else has none.
struct People;

const PEOPLE: [(&str, &str); 2] = [("ann", "Ann Bell"), ("bob", "Bob Carr")];

impl Names for People {
    fn name(&self, _: &str, id: &EntityId) -> Option<String> {
        PEOPLE.iter().find(|(known, _)| *known == id.as_str()).map(|(_, name)| (*name).to_owned())
    }

    fn find(&self, _: &str, name: &str) -> Option<EntityId> {
        PEOPLE.iter().find(|(_, known)| *known == name).map(|(id, _)| (*id).into())
    }

    fn search(&self, _: &str, text: &str, limit: usize) -> Vec<(EntityId, String)> {
        let text = text.to_lowercase();
        let found = PEOPLE.iter().filter(|(_, name)| name.to_lowercase().contains(&text)).take(limit);
        found.map(|(id, name)| ((*id).into(), (*name).to_owned())).collect()
    }
}

fn text(text: &str) -> EntityValue {
    EntityValue::Text(text.to_owned())
}

/// Fields of every kind. The last day of 2026 is day 20,818.
fn deals() -> Schema {
    let lead = ChoiceOption::new("lead").named("Lead").tinted(Tint::Gray);
    let won = ChoiceOption::new("won").named("Won").tinted(Tint::Hue(150));
    Schema::new("deals", vec![
        Field::new("title", FieldType::Text).named("Deal"),
        Field::new("stage", FieldType::choice([lead, won])).named("Stage"),
        Field::new("owner", FieldType::reference("people")).named("Owner"),
        Field::new("amount", FieldType::Number).named("Amount"),
        Field::new("closes", FieldType::Date).named("Closes"),
        Field::new("tags", FieldType::choices(["hot", "big"])).named("Tags"),
        Field::new("done", FieldType::Checkbox).named("Done"),
        Field::new("parent", FieldType::reference("deals")).named("Part of"),
    ])
    .expect("the fields have different ids")
}

fn records() -> [EntityRow; 5] {
    let rows = [("a", "lead", 10), ("b", "lead", 20), ("c", "won", 30), ("d", "won", 40), ("e", "lead", 50)];
    rows.map(|(id, stage, amount)| {
        let fields = [
            ("title", text(&id.to_uppercase())),
            ("stage", text(stage)),
            ("owner", EntityValue::Ref("ann".into())),
            ("amount", EntityValue::Float(f64::from(amount))),
            ("closes", EntityValue::Int(20_818)),
            ("tags", EntityValue::List(vec![text("hot")])),
        ];
        EntityRow::new(id, FieldMap::from(fields.map(|(field, value)| (field.to_owned(), value))), 1)
    })
}

/// A screen of this size in logical pixels. Two physical pixels are one of them.
fn screen(width: f32, height: f32) -> SkiaBackend {
    let text = std::sync::Arc::new(CosmicTextEngine::new());
    let mut skia = SkiaBackend::with_layout_and_text_engine(TaffyStoreLayout::new(), text);
    skia.register_table_system(SvgSkiaSystem);
    skia.register_table_system(TextInputSkiaSystem::new());
    skia.set_viewport(SurfaceId::ROOT, Viewport { width, height, scale_factor: 2.0 });
    skia
}

fn commit(surface: &mut ReactiveSurface, frame: FrameId, screen: Option<&mut SkiaBackend>) {
    if let Some(screen) = screen {
        surface.commit_to(frame, screen).expect("the screen takes the frame");
    } else {
        let _ = surface.reconcile(frame);
    }
}

impl Sheet {
    /// Shows a view of the deals as `view` draws it.
    fn new(spec: ViewSpec, view: impl Fn(UseTable) -> AnyView + 'static) -> Self {
        Self::of(deals(), spec, view)
    }

    /// Shows a view of deals with these fields as `view` draws it.
    fn of(schema: Schema, spec: ViewSpec, view: impl Fn(UseTable) -> AnyView + 'static) -> Self {
        let mut sheet = Self::on(None, schema, spec, view);
        for id in ["deals-root", "deals-table", "deals-body", "deals-list"] {
            if sheet.has(id) {
                sheet.resize(id, 900.0, 600.0);
            }
        }
        sheet
    }

    /// The same on a screen, if there is one.
    fn on(
        mut screen: Option<SkiaBackend>, schema: Schema, spec: ViewSpec, view: impl Fn(UseTable) -> AnyView + 'static,
    ) -> Self {
        let store = EntityStore::with_outbox(Shared::new(ManualClock::new(1_000)), MutationQueue::with_client_id(1));
        store.apply_table_snapshot("deals", records(), SnapshotStamp::new(1, 1), true);
        let made = Rc::new(Cell::new(None));
        let (slot, source) = (Rc::clone(&made), store.clone());
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let spec = LocalSignal::new(spec.clone());
            let rules = LocalSignal::new(Rules { names: Rc::new(People), ..Rules::default() });
            let environment = LocalSignal::new(Environment::default());
            let table = use_collection(&source, schema.clone(), move || environment.get())
                .use_table(spec, move || rules.get());
            slot.set(Some((spec, rules, environment, table)));
            view(table)
        });
        commit(&mut surface, FrameId(1), screen.as_mut());
        let (spec, rules, environment, table) = made.get().expect("the view was made");
        let mut sheet = Self { surface, store, table, spec, rules, environment, screen, now_us: 1_000 };
        sheet.settle();
        sheet
    }

    /// Shows a view of the deals in the given layout.
    fn show(kind: &str, mut spec: ViewSpec) -> Self {
        spec.layout.kind = kind.to_owned();
        Self::new(spec, |table| CollectionView::builder().table(table).test_id("deals").build().into_any_view())
    }

    fn frame(&mut self) {
        self.now_us += 16_000;
        commit(&mut self.surface, FrameId(self.now_us / 16_000 + 1), self.screen.as_mut());
        self.settle();
    }

    /// Lets some frames of 16 milliseconds pass.
    fn wait(&mut self, frames: usize) {
        for _ in 0..frames {
            self.now_us += 16_000;
            let now = self.now_us / 1_000;
            self.surface.tick(now);
            self.frame();
        }
    }

    /// Tells the views on a screen how large they are, until that changes nothing any more.
    fn settle(&mut self) {
        for turn in 0.. {
            assert!(turn < 16, "the layout goes back and forth");
            let Some(screen) = &mut self.screen else { break };
            let mut batch = EventBatchBuf::new();
            let (at, store) = (TimestampUs(self.now_us), self.surface.store());
            screen.push_changed_layout_events(store, self.surface.last_changes(), SurfaceId::ROOT, at, &mut batch);
            if batch.is_empty() {
                break;
            }
            self.surface.dispatch_events(batch.as_validated());
            self.now_us += 16_000;
            commit(&mut self.surface, FrameId(self.now_us / 16_000 + 1), Some(screen));
        }
        self.can_all_be_reached();
    }

    /// Whatever people can use has a name and is in no other control, where screen readers would not find it. This has to be
    /// so after every step of every test.
    fn can_all_be_reached(&self) {
        let store = self.surface.store();
        let tree = SemanticTree::new(store);
        let mut nodes = vec![NodeId::ROOT];
        while let Some(node) = nodes.pop() {
            if store.try_row::<Accessibility>(node).is_some_and(|row| row.hidden()) {
                continue;
            }
            if let Some(role) = effective_semantic_role(store, node).filter(|role| role.is_control()) {
                let id = |node| store.try_row::<DebugId>(node).map(|row| row.test_id().to_owned()).unwrap_or_default();
                let name = tree.accessible_name(node);
                assert!(!name.trim().is_empty(), "a {role:?} without a name: {:?} in {:?}", id(node), store.parent(node).map(id));
                let outer = hidden_by(store, node).map(id);
                assert_eq!(outer, None, "{name:?}, a {role:?}, is in another control");
            }
            nodes.extend_from_slice(store.children(node));
        }
    }

    fn has(&self, id: &str) -> bool {
        self.surface.store().find_by_test_id(id).is_some()
    }

    fn node(&self, id: &str) -> NodeId {
        self.surface.store().find_by_test_id(id).unwrap_or_else(|| unreachable!("there is no {id}"))
    }

    fn skia(&self) -> &SkiaBackend {
        self.screen.as_ref().expect("a screen")
    }

    /// Where something is on the screen.
    fn rect(&self, id: &str) -> LayoutRect {
        self.rect_of(self.node(id))
    }

    fn rect_of(&self, node: NodeId) -> LayoutRect {
        self.skia().layout_of(node).expect("a place on it")
    }

    /// Where the middle of something is.
    fn middle(&self, id: &str) -> (f32, f32) {
        let rect = self.rect(id);
        (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
    }

    fn act<R>(&mut self, act: impl FnOnce(UseTable) -> R) -> R {
        let table = self.table;
        let result = self.surface.runtime().run(|| act(table));
        self.frame();
        result
    }

    fn send(&mut self, fill: impl FnOnce(&mut EventBatchBuf, TimestampUs)) {
        self.now_us += 1_000;
        let mut batch = EventBatchBuf::new();
        fill(&mut batch, TimestampUs(self.now_us));
        self.surface.dispatch_events(batch.as_validated());
        self.frame();
    }

    fn resize(&mut self, id: &str, width: f32, height: f32) {
        let node = self.node(id);
        self.send(|batch, at| batch.push_resize(SurfaceId::ROOT, node, at, width, height));
    }

    /// Makes the window another size.
    fn resize_screen(&mut self, width: f32, height: f32) {
        let screen = self.screen.as_mut().expect("a screen");
        screen.set_viewport(SurfaceId::ROOT, Viewport { width, height, scale_factor: 2.0 });
        self.frame();
    }

    /// Presses a key where the focus would be, for example `Shift+Tab` or `Meta+c`.
    fn key(&mut self, id: &str, key: &str) {
        let node = self.node(id);
        let (held, name) = key.rsplit_once('+').filter(|(held, _)| !held.is_empty()).unwrap_or(("", key));
        let mut flags = EventFlags::EMPTY;
        for (name, flag) in [("Shift", EventFlags::MOD_SHIFT), ("Meta", EventFlags::MOD_META), ("Alt", EventFlags::MOD_ALT)] {
            if held.contains(name) {
                flags |= flag;
            }
        }
        self.send(|batch, timestamp| {
            batch.push_key_down(KeyEventInput {
                surface: SurfaceId::ROOT, node, timestamp, key: name, code: name, flags, key_code: 0,
            });
        });
    }

    /// Moves a pointer to a place on the surface. The node is the one that hears of it.
    fn pointer(&mut self, id: &str, event: InteractionEvent, x: f32, y: f32, flags: EventFlags) {
        self.one_pointer(1, id, event, x, y, flags);
    }

    fn one_pointer(&mut self, pointer_id: u32, id: &str, event: InteractionEvent, x: f32, y: f32, flags: EventFlags) {
        let node = self.node(id);
        self.send(|batch, at| {
            let buttons = u16::from(event != InteractionEvent::PointerUp);
            batch.push_pointer(PointerEventInput {
                pointer_id, buttons, pointer_type: 0, flags,
                ..PointerEventInput::at(SurfaceId::ROOT, node, at, event, x, y)
            });
        });
    }

    /// Clicks, for the `count`th time in a row.
    fn click(&mut self, id: &str, count: u32, flags: EventFlags) {
        self.pointer(id, InteractionEvent::PointerDown, 10.0, 10.0, flags);
        self.pointer(id, InteractionEvent::PointerUp, 10.0, 10.0, flags);
        let node = self.node(id);
        self.send(|batch, at| batch.push_press_with_detail(SurfaceId::ROOT, node, at, 10.0, 10.0, count));
    }

    /// Changes whenever the table, the list or the board asks for the focus.
    fn asks(&self) -> FocusRequestToken {
        let id = if self.has("deals-lanes") { "deals-lanes" } else { "deals-grid" };
        self.surface.store().try_row::<Interaction>(self.node(id)).expect("it takes the focus").focus_request()
    }

    /// The server has the record that was added last, under this id.
    fn confirm(&mut self, id: &str) {
        self.store.with_cache_and_outbox(|cache, outbox| {
            let last = outbox.mutations().last().expect("a new record").id;
            let token = outbox.begin_dispatch(last, 2_000).expect("it goes to the server");
            let outcome = CommitOutcome { server_id: Some(id.into()), server_row: None, stamp: None };
            assert!(outbox.commit_mutation(cache, token, outcome));
        });
        self.frame();
    }

    /// The page as HTML, to look for roles, texts and colours.
    fn html(&self) -> String {
        nativeview_backend_web::WebBackend::new().render_html(self.surface.store())
    }
}

fn seeing(fields: &[&str]) -> ViewSpec {
    ViewSpec { fields: fields.iter().map(|id| (*id).to_owned()).collect(), ..ViewSpec::default() }
}

fn by_stage() -> ViewSpec {
    ViewSpec { groups: vec![Group::new("stage")], ..seeing(&["title", "amount"]) }
}

#[test]
fn a_view_is_a_table_or_a_list() {
    let mut sheet = Sheet::show("table", seeing(&["title"]));
    assert!(sheet.has("deals-table") && !sheet.has("deals-list"));
    sheet.act(|table| table.spec().with_mut(|spec| spec.layout.kind = "list".to_owned()));
    assert!(sheet.has("deals-list") && !sheet.has("deals-table"));

    // Without a word about it, that depends on the room there is.
    let mut sheet = Sheet::show("", seeing(&["title"]));
    assert!(sheet.has("deals-table"));
    sheet.resize("deals-root", 390.0, 700.0);
    assert!(sheet.has("deals-list"));
    sheet.resize("deals-root", 900.0, 700.0);
    assert!(sheet.has("deals-table"));
    assert_eq!(sheet.act(|table| table.spec().get().layout.kind), "");
}

/// Whoever has the focus keeps it when the window gets narrower.
#[test]
fn another_layout_does_not_take_the_focus() {
    let mut sheet = Sheet::show("table", seeing(&["title"]));
    sheet.act(|table| {
        table.select(CellAt::default());
        table.edit(None);
    });
    sheet.key("deals-cell-0-0-editor-input", "Escape");
    assert_ne!(sheet.asks(), FocusRequestToken::None);
    sheet.act(|table| table.spec().with_mut(|spec| spec.layout.kind = "list".to_owned()));
    assert_eq!(sheet.asks(), FocusRequestToken::None);
}
