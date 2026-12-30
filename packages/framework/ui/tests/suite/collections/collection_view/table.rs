//! The table.

mod columns;
mod cost;
mod drag;
mod drawn;
mod groups;
mod rows;

use nativeview_abi::ScrollEventInput;
use nativeview_accessibility_web::TableSemanticsWebSystem;
use nativeview_backend_web::WebBackend;
use nativeview_collection_view::prelude::field;
use nativeview_interop::traits::{Locale, TraitOverrides};
use nativeview_reactive::Callback;
use nativeview_test_support::text::{TextScope, subtree_text};
use nativeview_view::{Text, TraitScope};

use super::*;

const NONE: EventFlags = EventFlags::EMPTY;
const SHIFT: EventFlags = EventFlags::MOD_SHIFT;
/// The header is 32 pixels high, and a record 34.
const HEADER: f32 = 32.0;
const ROW: f32 = 34.0;

fn at(record: usize, field: usize) -> CellAt {
    CellAt { record, field }
}

/// The middle of a line in the first column, unless something is scrolled.
fn y_of(line: usize) -> f32 {
    HEADER + ROW * line as f32 + ROW / 2.0
}

/// A [`Sheet`] that shows its records as a table.
struct Grid(Sheet);

impl std::ops::Deref for Grid {
    type Target = Sheet;

    fn deref(&self) -> &Sheet {
        &self.0
    }
}

impl std::ops::DerefMut for Grid {
    fn deref_mut(&mut self) -> &mut Sheet {
        &mut self.0
    }
}

impl Grid {
    fn new(spec: ViewSpec, view: impl Fn(UseTable) -> AnyView + 'static) -> Self {
        Self(Sheet::new(spec, view))
    }

    fn show(spec: ViewSpec) -> Self {
        Self(Sheet::show("table", spec))
    }

    /// The same from right to left.
    fn mirrored(spec: ViewSpec) -> Self {
        Self::new(spec, |table| {
            let rtl = TraitOverrides::new().with::<Locale>(Locale::new("ar"));
            let view = CollectionView::builder().table(table).test_id("deals").build();
            TraitScope::new(rtl, view).into_any_view()
        })
    }

    /// The page as HTML, also with what it says about rows and columns.
    fn page(&self) -> String {
        let mut web = WebBackend::new();
        web.register_table_system(TableSemanticsWebSystem);
        web.render_html(self.surface.store())
    }

    /// Changes what people can do.
    fn allow(&mut self, change: impl FnOnce(&mut Rules)) {
        let rules = self.rules;
        self.act(|_| rules.with_mut(change));
    }

    /// The start tag of a node in the page, with its attributes.
    fn tag(&self, id: &str) -> String {
        let html = self.page();
        let id = format!("data-testid=\"{id}\"");
        let at = html.find(&id).unwrap_or_else(|| unreachable!("there is no {id} in the page"));
        let start = html[..at].rfind('<').expect("a tag begins");
        html[start..=at + html[at..].find('>').expect("a tag ends")].to_owned()
    }

    fn text(&self, id: &str) -> String {
        subtree_text(self.surface.store(), self.node(id), TextScope::Accessible)
    }

    /// How many records there are in the view.
    fn count(&self) -> usize {
        self.surface.runtime().run(|| self.table.view().read(|view| view.root().len())).expect("the view is open")
    }

    fn cursor(&self) -> Option<CellAt> {
        self.surface.runtime().run(|| self.table.selection(|selection| selection.cursor()))
    }

    fn range(&self) -> Option<(CellAt, CellAt)> {
        self.surface.runtime().run(|| self.table.selection(|selection| selection.range()))
    }

    fn edited(&self) -> Option<(String, String)> {
        let edit = self.surface.runtime().run(|| self.table.editing());
        edit.map(|edit| (edit.record.as_str().to_owned(), edit.field))
    }

    fn amount(&self, record: &str) -> EntityValue {
        self.surface.runtime().run(|| self.table.value(&record.into(), "amount"))
    }

    /// Goes with a pointer that is down on `from` through some places, and leaves it down.
    fn pull(&mut self, from: &str, start: (f32, f32), through: &[(f32, f32)]) {
        self.pointer(from, InteractionEvent::PointerDown, start.0, start.1, NONE);
        for (x, y) in through {
            self.pointer("deals-grid", InteractionEvent::PointerMove, *x, *y, NONE);
        }
    }

    fn release(&mut self, x: f32, y: f32) {
        self.pointer("deals-grid", InteractionEvent::PointerUp, x, y, NONE);
    }

    fn touch(&mut self, id: &str, event: InteractionEvent, x: f32, y: f32) {
        let node = self.node(id);
        self.send(|batch, at| {
            batch.push_pointer(PointerEventInput {
                pointer_id: 7,
                buttons: u16::from(event != InteractionEvent::PointerUp),
                pointer_type: nativeview_abi::NV_POINTER_TYPE_TOUCH,
                flags: NONE,
                ..PointerEventInput::at(SurfaceId::ROOT, node, at, event, x, y)
            });
        });
    }

    fn tap(&mut self, id: &str) {
        self.touch(id, InteractionEvent::PointerDown, 5.0, 5.0);
        self.touch(id, InteractionEvent::PointerUp, 5.0, 5.0);
        let node = self.node(id);
        self.send(|batch, at| batch.push_press_with_detail(SurfaceId::ROOT, node, at, 5.0, 5.0, 1));
    }

    /// Scrolls as the host does.
    fn scroll(&mut self, x: f32, y: f32) {
        let node = self.node("deals-body");
        self.send(|batch, timestamp| {
            batch.push_scroll(ScrollEventInput {
                surface: SurfaceId::ROOT,
                node,
                timestamp,
                x,
                y,
                content_width: 10_000.0,
                content_height: 100_000.0,
            });
        });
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

    /// Adds this many records behind the others.
    fn add(&mut self, count: usize) {
        let more = (0..count).map(|at| {
            let fields = FieldMap::from([("title".to_owned(), text(&format!("Deal {at}")))]);
            EntityRow::new(format!("z{at:05}"), fields, 1)
        });
        let rows = records().into_iter().chain(more);
        self.store.apply_table_snapshot("deals", rows, SnapshotStamp::new(2, 2), true);
        self.frame();
    }
}

#[test]
fn a_table_has_a_header_and_records_and_adds_more() {
    let mut sheet = Grid::show(seeing(&["title", "stage", "amount"]));
    assert_eq!(sheet.text("deals-head-0"), "Deal");
    assert_eq!(sheet.text("deals-head-2"), "Amount");
    assert_eq!((sheet.text("deals-cell-0-0"), sheet.text("deals-cell-4-1")), ("A".into(), "Lead".into()));
    assert!(!sheet.has("deals-cell-5-0"));
    assert_eq!(sheet.text("deals-add"), "New");

    sheet.click("deals-add", 1, NONE);
    assert_eq!(sheet.count(), 6);
    assert_eq!(sheet.edited().map(|(_, field)| field), Some("title".into()), "people can type its name at once");

    // Without the right to add, nothing offers it.
    sheet.act(|table| table.cancel());
    sheet.allow(|rules| rules.add = false);
    assert!(!sheet.has("deals-add"));
}

#[test]
fn a_click_selects_and_a_second_one_edits() {
    let mut sheet = Grid::show(seeing(&["title", "stage", "amount"]));
    sheet.click("deals-cell-1-0", 1, NONE);
    assert_eq!((sheet.cursor(), sheet.edited()), (Some(at(1, 0)), None));
    sheet.click("deals-cell-1-0", 2, NONE);
    assert_eq!(sheet.edited(), Some(("b".into(), "title".into())));
    assert!(sheet.has("deals-cell-1-0-editor"));

    // A click somewhere else keeps what was typed.
    sheet.act(|table| table.type_text("Bee".to_owned()));
    sheet.click("deals-cell-3-2", 1, NONE);
    assert_eq!((sheet.cursor(), sheet.edited()), (Some(at(3, 2)), None));
    assert_eq!(sheet.text("deals-cell-1-0"), "Bee");
    assert!(!sheet.has("deals-cell-1-0-editor"));

    sheet.click("deals-cell-1-0", 1, SHIFT);
    assert_eq!((sheet.cursor(), sheet.range()), (Some(at(3, 2)), Some((at(1, 0), at(3, 2)))));
    // The other buttons are for menus.
    let node = sheet.node("deals-cell-0-0");
    sheet.send(|batch, at| {
        let down = PointerEventInput::at(SurfaceId::ROOT, node, at, InteractionEvent::PointerDown, 5.0, 5.0);
        batch.push_pointer(PointerEventInput { buttons: 2, flags: NONE.with_pointer_button(2), ..down });
    });
    assert_eq!(sheet.range(), Some((at(1, 0), at(3, 2))));
}

/// The first click ends the edit in another cell, and what was typed there sorts it elsewhere. The second click still
/// means the record that people pointed at.
#[test]
fn a_click_means_the_record_under_the_pointer() {
    let sort = vec![Sort { field: "title".into(), order: Order::Ascending }];
    let mut sheet = Grid::show(ViewSpec { sort, ..seeing(&["title", "amount"]) });
    sheet.click("deals-cell-0-0", 2, NONE);
    sheet.act(|table| table.type_text("Zoo".to_owned()));
    // `A` becomes `Zoo` and goes to the end. `C` moves up by one.
    sheet.click("deals-cell-2-0", 1, NONE);
    assert_eq!(sheet.text("deals-cell-1-0"), "C");
    assert_eq!(sheet.cursor(), Some(at(1, 0)));
    assert_eq!(sheet.text("deals-cell-4-0"), "Zoo");
}

#[test]
fn how_an_edit_starts_can_be_chosen_and_turned_off() {
    let mut sheet = Grid::show(seeing(&["title", "amount"]));
    sheet.allow(|rules| rules.edit = EditOn { click: true, ..EditOn::default() });
    sheet.click("deals-cell-0-0", 1, NONE);
    assert_eq!(sheet.edited(), Some(("a".into(), "title".into())));

    sheet.allow(|rules| *rules = Rules::read_only());
    sheet.act(|table| table.cancel());
    sheet.click("deals-cell-0-0", 2, NONE);
    assert_eq!(sheet.edited(), None);
    assert!(!sheet.has("deals-knob") && !sheet.has("deals-add"));
    assert!(sheet.tag("deals-grid").contains("aria-readonly=\"true\""));
    // It is what people can do with the columns that counts, and not how that was said.
    sheet.allow(|rules| *rules = Rules { fields: [("amount".to_owned(), EditOn::default())].into(), ..Rules::read_only() });
    assert!(!sheet.tag("deals-grid").contains("aria-readonly=\"true\""));
    sheet.allow(|rules| {
        let never = ["title", "amount"].map(|field| (field.to_owned(), EditOn::NEVER));
        *rules = Rules { fields: never.into(), ..Rules::default() };
    });
    assert!(sheet.tag("deals-grid").contains("aria-readonly=\"true\""));
}

#[test]
fn keys_move_scroll_and_edit() {
    let mut sheet = Grid::show(seeing(&["title", "stage", "amount"]));
    sheet.add(200);
    let node = sheet.node("deals-grid");
    sheet.send(|batch, at| batch.push_focus_with_flags(SurfaceId::ROOT, node, at, EventFlags::FOCUS_VISIBLE));
    assert_eq!(sheet.cursor(), Some(at(0, 0)), "the arrow keys need a place to start");

    sheet.key("deals-grid", "ArrowDown");
    sheet.key("deals-grid", "ArrowRight");
    assert_eq!(sheet.cursor(), Some(at(1, 1)));
    assert!(sheet.tag("deals-grid").contains("aria-activedescendant=\"deals-cell-1-1\""));

    sheet.key("deals-grid", "Meta+ArrowDown");
    assert_eq!(sheet.cursor(), Some(at(204, 1)));
    assert!(sheet.has("deals-cell-204-1") && !sheet.has("deals-cell-0-1"), "it scrolls there");
    assert!(sheet.has("deals-head-0"), "the header stays");
    sheet.key("deals-grid", "Meta+ArrowUp");
    assert!(sheet.has("deals-cell-0-1") && !sheet.has("deals-cell-204-1"));

    // 568 pixels are left below the header, which are 16 records. The last one is the first of the next page.
    sheet.key("deals-grid", "PageDown");
    assert_eq!(sheet.cursor(), Some(at(15, 1)));
    sheet.key("deals-grid", "PageUp");

    sheet.key("deals-grid", "ArrowRight");
    sheet.key("deals-grid", "7");
    assert_eq!(sheet.edited(), Some(("a".into(), "amount".into())));
    assert!(!sheet.tag("deals-grid").contains("aria-activedescendant"), "the focus is in the editor");
    sheet.act(|table| table.commit(true, false));
    assert_eq!((sheet.amount("a"), sheet.cursor()), (EntityValue::Float(7.0), Some(at(1, 2))));

    sheet.key("deals-grid", "Meta+Backspace");
    assert_eq!(sheet.count(), 204);
    sheet.key("deals-grid", "Meta+z");
    assert_eq!(sheet.count(), 205);
    sheet.key("deals-grid", "Meta+Enter");
    assert_eq!(sheet.count(), 206);
    assert!(sheet.edited().is_some());
}

#[test]
fn an_edit_that_people_scroll_away_is_kept_and_ends() {
    let mut sheet = Grid::show(seeing(&["title", "amount"]));
    sheet.add(200);
    sheet.click("deals-cell-1-0", 2, NONE);
    sheet.act(|table| table.type_text("Kept".to_owned()));
    sheet.scroll(0.0, 20.0);
    assert!(sheet.edited().is_some(), "it is still on the screen");
    // The grid still has the cell, but it is behind the header, and its editor would hang above other records.
    sheet.scroll(0.0, 2.0 * ROW);
    assert_eq!(sheet.edited(), None);
    sheet.scroll(0.0, 0.0);
    assert_eq!(sheet.text("deals-cell-1-0"), "Kept");
    sheet.click("deals-cell-1-0", 2, NONE);
    sheet.act(|table| table.type_text("Kept again".to_owned()));
    sheet.scroll(0.0, 3_000.0);
    assert_eq!(sheet.edited(), None);
    sheet.scroll(0.0, 0.0);
    assert_eq!(sheet.text("deals-cell-1-0"), "Kept again");

    // An edit that begins out of sight comes into sight.
    sheet.click("deals-cell-1-0", 1, NONE);
    sheet.scroll(0.0, 3_000.0);
    sheet.key("deals-grid", "x");
    assert_eq!(sheet.edited(), Some(("b".into(), "title".into())));
    assert!(sheet.has("deals-cell-1-0-editor"));
}

/// Another window beside this one takes room, and nobody means to end an edit with that.
#[test]
fn an_edit_goes_on_in_a_narrower_window() {
    let mut sheet = Grid::show(seeing(&["title", "stage", "owner", "amount", "closes"]));
    sheet.click("deals-cell-1-3", 2, NONE);
    sheet.act(|table| table.type_text("7".to_owned()));
    sheet.resize("deals-body", 500.0, 600.0);
    assert_eq!(sheet.edited(), Some(("b".into(), "amount".into())));
    assert!(sheet.has("deals-cell-1-3-editor"));
}

/// Somebody else sorts the record elsewhere or deletes it while it is edited.
#[test]
fn an_edit_follows_its_record() {
    let sort = vec![Sort { field: "amount".into(), order: Order::Ascending }];
    let mut sheet = Grid::show(ViewSpec { sort, ..seeing(&["title", "amount"]) });
    sheet.add(200);
    sheet.click("deals-cell-0-0", 2, NONE);
    sheet.act(|table| table.type_text("Mine".to_owned()));
    sheet.act(|table| table.set(&"a".into(), "amount", &EntityValue::Float(45.0)));
    assert_eq!(sheet.edited(), Some(("a".into(), "title".into())));
    assert!(sheet.has("deals-cell-3-0-editor") && !sheet.has("deals-cell-0-0-editor"));
    let asked = sheet.asks();
    sheet.act(|table| table.collection().delete(["a".into()]).unwrap());
    assert_eq!(sheet.edited(), None);
    assert!(!sheet.html().contains("-editor\""));
    assert_ne!(sheet.asks(), asked, "the editor had the focus");
    // The same if people may not change the field any more.
    sheet.click("deals-cell-0-0", 2, NONE);
    let asked = sheet.asks();
    sheet.allow(|rules| rules.fields = [("title".to_owned(), EditOn::NEVER)].into());
    assert_eq!(sheet.edited(), None);
    assert_ne!(sheet.asks(), asked);
}

#[test]
fn a_finger_scrolls_and_a_tap_selects() {
    let mut sheet = Grid::show(seeing(&["title", "amount"]));
    sheet.touch("deals-cell-1-0", InteractionEvent::PointerDown, 20.0, y_of(1));
    assert_eq!(sheet.cursor(), None, "it may be about to scroll");
    for y in [90.0, 120.0, 200.0] {
        sheet.touch("deals-grid", InteractionEvent::PointerMove, 20.0, y);
    }
    sheet.touch("deals-grid", InteractionEvent::PointerCancel, 20.0, 200.0);
    assert_eq!(sheet.cursor(), None);

    sheet.tap("deals-cell-1-0");
    assert_eq!((sheet.cursor(), sheet.edited()), (Some(at(1, 0)), None));
    sheet.tap("deals-cell-2-0");
    assert_eq!((sheet.cursor(), sheet.edited()), (Some(at(2, 0)), None));
    sheet.tap("deals-cell-2-0");
    assert_eq!(sheet.edited(), Some(("c".into(), "title".into())), "a tap on the selected cell edits it");
}

#[test]
fn a_record_opens_on_its_own() {
    let opened = Rc::new(Cell::new(None));
    let slot = Rc::clone(&opened);
    let mut sheet = Grid::new(seeing(&["title", "amount"]), move |table| {
        let slot = Rc::clone(&slot);
        CollectionView::builder()
            .table(table)
            .test_id("deals")
            .on_open(move |record: EntityId| slot.set(Some(record)))
            .build()
            .into_any_view()
    });
    assert!(!sheet.has("deals-show-2"));
    sheet.pointer("deals-cell-2-1", InteractionEvent::PointerMove, 400.0, y_of(2), NONE);
    sheet.pointer("deals-show-2", InteractionEvent::PointerDown, 200.0, y_of(2), NONE);
    let node = sheet.node("deals-show-2");
    sheet.send(|batch, at| batch.push_press(SurfaceId::ROOT, node, at, 200.0, 80.0));
    assert_eq!(opened.take(), Some("c".into()));
    assert_eq!(sheet.cursor(), None, "the button is no click on the cell");

    sheet.click("deals-cell-1-0", 1, NONE);
    sheet.key("deals-grid", " ");
    assert_eq!(opened.take(), Some("b".into()));
}

#[test]
fn an_empty_table_says_so() {
    let mut sheet = Grid::show(seeing(&["title"]));
    sheet.act(|table| table.collection().delete(["a", "b", "c", "d", "e"].map(Into::into)).unwrap());
    assert_eq!(sheet.text("deals-empty"), "No records yetNew record");
    assert!(sheet.has("deals-head-0"), "people see what a record would have");
    sheet.key("deals-grid", "ArrowDown");
    assert_eq!(sheet.cursor(), None);
    let node = sheet.node("deals-add");
    sheet.send(|batch, at| batch.push_press(SurfaceId::ROOT, node, at, 5.0, 5.0));
    assert_eq!(sheet.count(), 1);
    assert!(!sheet.has("deals-empty") && sheet.has("deals-cell-0-0-editor"));

    let nobody = field("title").equals("nobody");
    let mut sheet = Grid::show(ViewSpec { filter: Some(nobody), ..seeing(&["title"]) });
    assert!(sheet.text("deals-empty").starts_with("No records match the filter"));
    sheet.allow(|rules| rules.add = false);
    assert_eq!(sheet.text("deals-empty"), "No records match the filter");

    // With groups, the record gets the first there is, or the one for those without a value.
    let mut sheet = Grid::show(ViewSpec { groups: vec![Group::new("owner")], ..seeing(&["title"]) });
    sheet.act(|table| table.collection().delete(["a", "b", "c", "d", "e"].map(Into::into)).unwrap());
    let node = sheet.node("deals-add");
    sheet.send(|batch, at| batch.push_press(SurfaceId::ROOT, node, at, 5.0, 5.0));
    assert_eq!((sheet.count(), sheet.act(|table| table.problem())), (1, None));
    assert!(sheet.edited().is_some());
}

#[test]
fn an_app_can_say_something_else_about_an_empty_table() {
    let mut sheet = Grid::new(seeing(&["title"]), |table| {
        let empty = Callback::new(|()| Text("Import your deals").into_any_view());
        CollectionView::builder().table(table).test_id("deals").empty(empty).build().into_any_view()
    });
    sheet.act(|table| table.collection().delete(["a", "b", "c", "d", "e"].map(Into::into)).unwrap());
    assert_eq!(sheet.text("deals-empty"), "Import your deals");
}

#[test]
fn screen_readers_hear_where_they_are() {
    let sort = vec![Sort { field: "amount".into(), order: Order::Descending }];
    let mut sheet = Grid::show(ViewSpec { sort, ..seeing(&["title", "stage", "amount"]) });
    let grid = sheet.tag("deals-grid");
    for part in [
        "role=\"grid\"",
        "tabindex=\"0\"",
        "aria-label=\"Records\"",
        "aria-multiselectable=\"true\"",
        "aria-rowcount=\"7\"",
        "aria-colcount=\"3\"",
    ] {
        assert!(grid.contains(part), "{part} is missing in {grid}");
    }
    assert_eq!(sheet.html().matches("tabindex=\"0\"").count(), 1, "the table is one stop of the Tab key");
    let head = sheet.tag("deals-head-2");
    for part in ["role=\"columnheader\"", "aria-sort=\"descending\"", "aria-rowindex=\"1\"", "aria-colindex=\"3\""] {
        assert!(head.contains(part), "{part} is missing in {head}");
    }
    assert!(!sheet.tag("deals-head-0").contains("aria-sort"));

    sheet.click("deals-cell-1-1", 1, NONE);
    let cell = sheet.tag("deals-cell-1-1");
    for part in [
        "role=\"gridcell\"",
        "aria-selected=\"true\"",
        "aria-rowindex=\"3\"",
        "aria-colindex=\"2\"",
        "id=\"deals-cell-1-1\"",
    ] {
        assert!(cell.contains(part), "{part} is missing in {cell}");
    }
    assert!(sheet.tag("deals-cell-1-0").contains("role=\"rowheader\""));
    assert!(sheet.tag("deals-cell-2-1").contains("aria-selected=\"false\""));

    // A click by a screen reader has no pointer.
    let node = sheet.node("deals-cell-3-0");
    sheet.send(|batch, at| batch.push_press(SurfaceId::ROOT, node, at, 0.0, 0.0));
    assert_eq!(sheet.cursor(), Some(at(3, 0)));
    let node = sheet.node("deals-head-0");
    sheet.send(|batch, at| batch.push_press(SurfaceId::ROOT, node, at, 0.0, 0.0));
    assert!(sheet.tag("deals-head-0").contains("aria-sort=\"ascending\""));

    sheet.allow(|rules| {
        rules.fields.insert("stage".into(), EditOn::NEVER);
    });
    assert!(sheet.tag("deals-cell-0-1").contains("aria-readonly=\"true\""));
    assert!(!sheet.tag("deals-cell-0-0").contains("aria-readonly=\"true\""));
}

/// Rounded corners, the bar at the bottom and a keyboard on the screen take room from a table too.
#[test]
fn nothing_of_the_system_covers_a_table() {
    use nativeview_interop::traits::{ContainerSize, KeyboardInsetFlags, KeyboardInsets, SafeAreaInsets};
    use nativeview_store::Length;
    use nativeview_tables::tables::Layout;

    let height = |keyboard: f32| {
        let mut sheet = Grid::new(seeing(&["title"]), move |table| {
            let traits = TraitOverrides::new()
                .with::<SafeAreaInsets>(SafeAreaInsets::new(0.0, 44.0, 21.0, 30.0))
                .with::<ContainerSize>(ContainerSize::new(844.0, 390.0))
                .with::<KeyboardInsets>(KeyboardInsets::new(keyboard, 250, KeyboardInsetFlags::VISIBLE));
            let view = CollectionView::builder().table(table).test_id("deals").build();
            TraitScope::new(traits, view).into_any_view()
        });
        sheet.frame();
        let row = |id: &str| sheet.surface.store().row::<Layout>(sheet.node(id));
        let sides = (row("deals-table").padding_left(), row("deals-table").padding_right());
        assert_eq!(sides, (Length::points(30.0), Length::points(44.0)));
        row("deals-below").min_height()
    };
    assert_eq!(height(0.0), Length::points(21.0));
    assert_eq!(height(200.0), Length::points(200.0));
}

/// The button that opens a record does not lie on its number, and has the colour of the cell.
#[test]
fn the_button_of_a_record_stays_beside_its_value() {
    use nativeview_tables::tables::Layout;

    let mut sheet = Grid::new(seeing(&["amount", "title"]), |table| {
        CollectionView::builder().table(table).test_id("deals").on_open(|_: EntityId| ()).build().into_any_view()
    });
    sheet.click("deals-cell-1-0", 1, NONE);
    let at_start = |sheet: &Grid| {
        let store = sheet.surface.store();
        let node = store.parent(sheet.node("deals-show-1")).unwrap();
        let row = store.row::<Layout>(node);
        (!row.inset_left().is_auto(), !row.inset_right().is_auto())
    };
    assert_eq!(at_start(&sheet), (true, false), "a number ends at the right");
    sheet.act(|table| table.spec().with_mut(|spec| spec.fields.reverse()));
    assert_eq!(at_start(&sheet), (false, true));
    // Where records are below others, the start belongs to what opens them.
    sheet.act(|table| table.spec().with_mut(|spec| {
        spec.fields.reverse();
        spec.nest = Some("parent".to_owned());
    }));
    assert_eq!(at_start(&sheet), (false, true));
    // What was typed is there when the record opens.
    sheet.act(|table| assert!(table.edit(None)));
    sheet.act(|table| table.type_text("21".to_owned()));
    let node = sheet.node("deals-show-1");
    sheet.send(|batch, at| batch.push_press(SurfaceId::ROOT, node, at, 0.0, 0.0));
    assert_eq!((sheet.edited(), sheet.amount("b")), (None, EntityValue::Float(21.0)));
}
