//! The list.

mod changing;
mod content;
mod drawn;
mod going;
mod page;
mod room;

use std::cell::RefCell;

use nativeview_interop::traits::{
    ContainerSize, KeyboardInsetFlags, KeyboardInsets, Locale, ReducedMotion, SafeAreaInsets, TraitOverrides,
};
use nativeview_abi::ScrollEventInput;
use nativeview_engine::ext::frame::TickDemand;
use nativeview_view::{Text, TraitScope};

use super::*;

const TOUCH: u8 = 2;
const MOUSE: u8 = 0;

/// The deals as a list on a phone, and which of them were opened.
pub(super) struct Phone {
    sheet: Sheet,
    opened: Rc<RefCell<Vec<String>>>,
}

impl std::ops::Deref for Phone {
    type Target = Sheet;

    fn deref(&self) -> &Sheet {
        &self.sheet
    }
}

impl std::ops::DerefMut for Phone {
    fn deref_mut(&mut self) -> &mut Sheet {
        &mut self.sheet
    }
}

impl From<Sheet> for Phone {
    fn from(sheet: Sheet) -> Self {
        Self { sheet, opened: Rc::default() }
    }
}

impl Phone {
    pub(super) fn new(spec: ViewSpec) -> Self {
        Self::with(spec, TraitOverrides::new(), CollectionLook::default())
    }

    pub(super) fn with(spec: ViewSpec, traits: TraitOverrides, look: CollectionLook) -> Self {
        Self::of(deals(), spec, traits, look)
    }

    pub(super) fn of(schema: Schema, spec: ViewSpec, traits: TraitOverrides, look: CollectionLook) -> Self {
        let mut phone = Self::on(None, Theme::LIGHT, schema, spec, traits, look);
        phone.resize("deals-list", 390.0, 700.0);
        phone.resize("deals-grid", 390.0, 600.0);
        phone
    }

    pub(super) fn on(
        screen: Option<SkiaBackend>, theme: Theme, schema: Schema, mut spec: ViewSpec, traits: TraitOverrides,
        look: CollectionLook,
    ) -> Self {
        if spec.layout.kind.is_empty() {
            spec.layout.kind = "list".to_owned();
        }
        let opened = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&opened);
        let sheet = Sheet::on(screen, schema, spec, move |table| {
            let log = Rc::clone(&log);
            let view = CollectionView::builder()
                .table(table)
                .test_id("deals")
                .look(look)
                .on_open(move |id: EntityId| log.borrow_mut().push(id.as_str().to_owned()))
                .build();
            let view = ThemeProvider::builder().theme(theme).children(view.into_any_view()).build();
            TraitScope::new(traits.clone(), view.into_any_view()).into_any_view()
        });
        Self { sheet, opened }
    }

    pub(super) fn opened(&self) -> String {
        self.opened.take().concat()
    }

    /// What screen readers say about the lines, from top to bottom.
    pub(super) fn labels(&self) -> Vec<String> {
        let html = self.html();
        (0..).map_while(|at| Some(attribute(tag(&html, &format!("deals-line-{at}"))?, "aria-label"))).collect()
    }

    /// The first letters of the labels.
    pub(super) fn lines(&self) -> String {
        self.labels().iter().map(|label| label.split(',').next().unwrap_or_default().to_owned()).collect::<Vec<_>>().join(" ")
    }

    /// The opening tag of a node.
    pub(super) fn tag(&self, id: &str) -> String {
        tag(&self.html(), id).expect(id).to_owned()
    }

    /// The texts in a line, from the start to the end.
    fn texts(&self, line: usize) -> Vec<String> {
        let html = self.html();
        let from = html.find(&marker(&format!("deals-line-{line}"))).expect("the line");
        let rest = &html[from..];
        let to = [format!("deals-line-{}", line + 1), "deals-add".to_owned(), "deals-footer".to_owned()];
        let to = to.iter().filter_map(|id| rest.find(&marker(id))).min().unwrap_or(rest.len());
        let texts = rest[..to].split('>').skip(1).filter_map(|part| part.split('<').next());
        texts.map(str::trim).filter(|text| !text.is_empty() && *text != "Delete").map(str::to_owned).collect()
    }

    /// Which lines are selected.
    pub(super) fn selected(&self) -> Vec<usize> {
        let html = self.html();
        let is_selected = |at: &usize| {
            tag(&html, &format!("deals-line-{at}")).is_some_and(|tag| attribute(tag, "aria-selected") == "true")
        };
        (0..200).filter(is_selected).collect()
    }

    /// The line of the keyboard.
    pub(super) fn cursor(&self) -> String {
        attribute(&self.tag("deals-grid"), "aria-activedescendant")
    }

    pub(super) fn keys(&mut self, keys: &str) {
        for key in keys.split(' ') {
            self.key("deals-grid", key);
        }
    }

    pub(super) fn tap(&mut self, id: &str) {
        self.click(id, 1, EventFlags::EMPTY);
    }

    fn touch(&mut self, id: &str, event: InteractionEvent, pointer_type: u8, x: f32) {
        let node = self.node(id);
        self.now_us += 15_000;
        self.send(|batch, at| {
            let buttons = u16::from(event != InteractionEvent::PointerUp);
            batch.push_pointer(PointerEventInput {
                pointer_id: 7, buttons, pointer_type, ..PointerEventInput::at(SurfaceId::ROOT, node, at, event, x, 20.0)
            });
        });
    }

    /// Pulls a line sideways, and lets it go.
    fn pull(&mut self, line: usize, pointer_type: u8, by: f32) {
        self.hold(line, pointer_type, by);
        self.touch(&format!("deals-line-{line}-front"), InteractionEvent::PointerUp, pointer_type, 200.0 + by);
        self.settle();
    }

    /// Pulls a line sideways, and keeps the finger there.
    fn hold(&mut self, line: usize, pointer_type: u8, by: f32) {
        let id = format!("deals-line-{line}-front");
        self.touch(&id, InteractionEvent::PointerDown, pointer_type, 200.0);
        for step in 1..=10 {
            self.touch(&id, InteractionEvent::PointerMove, pointer_type, 200.0 + by * step as f32 / 10.0);
        }
        // A finger that rests has no speed.
        for _ in 0..10 {
            self.touch(&id, InteractionEvent::PointerMove, pointer_type, 200.0 + by);
        }
    }

    /// Lets everything that moves come to rest.
    pub(super) fn settle(&mut self) {
        for _ in 0..120 {
            self.now_us += 16_000;
            self.sheet.surface.tick(self.sheet.now_us / 1_000);
            self.frame();
        }
    }

    /// How far a line is pulled aside.
    fn pulled(&self, line: usize) -> f32 {
        let front = self.node(&format!("deals-line-{line}-front"));
        self.surface.store().try_row::<nativeview_tables::tables::Transform>(front).map_or(0.0, |row| row.translate_x())
    }

    pub(super) fn scroll(&mut self, y: f32) {
        let node = self.node("deals-grid");
        self.send(|batch, timestamp| {
            batch.push_scroll(ScrollEventInput {
                surface: SurfaceId::ROOT, node, timestamp, x: 0.0, y, content_width: 390.0, content_height: 1.0e6,
            });
        });
        self.now_us += 400_000;
        self.sheet.surface.tick(self.sheet.now_us / 1_000);
        self.frame();
    }

    /// Lines wait for later frames to get their content if the machine is slow. This goes on until no frame has anything
    /// left to do. Timers go on: they run by the clock of the machine.
    fn catch_up(&mut self) {
        for turn in 0.. {
            assert!(turn < 1_000, "there is always something left to do");
            if self.surface.tick_demand(self.now_us / 1_000) != TickDemand::NextFrame {
                return;
            }
            self.now_us += 200_000;
            self.sheet.surface.tick(self.sheet.now_us / 1_000);
            self.frame();
        }
    }

    /// Where the list was asked to scroll to last.
    pub(super) fn asked_to_scroll(&self) -> Option<f32> {
        let grid = self.node("deals-grid");
        self.surface.store().try_row::<nativeview_tables::tables::Scroll>(grid)?.requested_scroll_y()
    }

    /// Gets records from the server: these too, or only these.
    pub(super) fn get(&mut self, rows: impl IntoIterator<Item = EntityRow>, stamp: u64, only: bool) {
        self.store.apply_table_snapshot("deals", rows, SnapshotStamp::new(stamp, stamp), only);
        self.frame();
    }

    pub(super) fn type_text(&mut self, text: &str) {
        self.act(|table| table.type_text(text.to_owned()));
    }
}

pub(super) fn row(id: &str, fields: &[(&str, EntityValue)]) -> EntityRow {
    EntityRow::new(id, fields.iter().map(|(field, value)| ((*field).to_owned(), value.clone())).collect::<FieldMap>(), 1)
}

fn marker(id: &str) -> String {
    format!("data-testid=\"{id}\"")
}

fn tag<'a>(html: &'a str, id: &str) -> Option<&'a str> {
    let at = html.find(&marker(id))?;
    let start = html[..at].rfind('<')?;
    Some(&html[start..at + html[at..].find('>')?])
}

pub(super) fn attribute(tag: &str, name: &str) -> String {
    let from = tag.split_once(&format!(" {name}=\"")).map(|(_, rest)| rest);
    from.and_then(|rest| rest.split('"').next()).unwrap_or_default().to_owned()
}

fn set(sheet: &mut Phone, record: &str, field: &str, value: EntityValue) {
    sheet.act(|table| table.set(&record.into(), field, &value));
}

fn rules(phone: &mut Phone, change: impl FnOnce(&mut Rules)) {
    let rules = phone.rules;
    phone.act(|_| rules.with_mut(change));
}

/// The deals with a second line, in groups that add up.
fn deep() -> ViewSpec {
    ViewSpec {
        totals: vec![Total { field: Some("amount".to_owned()), aggregate: Aggregate::Sum }],
        ..by_stage()
    }
}

/// A list of so many records `r00000`, `r00001` and so on.
fn long(count: usize) -> Phone {
    let mut phone = Phone::new(seeing(&["title", "amount"]));
    let rows = (0..count).map(|at| {
        row(&format!("r{at:05}"), &[("title", text(&format!("R{at}"))), ("amount", EntityValue::Float(at as f64))])
    });
    phone.get(rows, 2, true);
    phone
}
