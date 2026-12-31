//! The page of a record.

use std::cell::RefCell;

use nativeview_abi::PasteEventInput;
use nativeview_engine::press_focus_target;
use nativeview_engine::semantics::StaticSemanticOracle;
use nativeview_style::StyleEnv;
use nativeview_tables::tables::{AriaRole, CursorKind};
use nativeview_view::ScopedTheme;

use super::cells::many;
use super::*;

const TITLE: &str = "deals-field-0-editor-input";
const ALL: [&str; 7] = ["title", "stage", "owner", "amount", "closes", "tags", "done"];

/// What the button beside a reference has opened.
type Followed = Rc<RefCell<Vec<(String, String)>>>;

/// The page of a deal on a screen that people touch or not, and what was opened from there.
fn on(width: f32, is_touch: bool, schema: Schema, mut spec: ViewSpec) -> (Sheet, Followed) {
    spec.layout.kind = "record".to_owned();
    let followed = Followed::default();
    let log = Rc::clone(&followed);
    let sheet = Sheet::on(Some(screen(width, 800.0)), schema, spec, move |table| {
        let log = Rc::clone(&log);
        let view = CollectionView::builder()
            .table(table)
            .test_id("deals")
            .on_follow(move |to: Reference| log.borrow_mut().push((to.table, to.record.as_str().to_owned())))
            .build();
        let env = StyleEnv { coarse_pointer: is_touch, ..StyleEnv::default() };
        ScopedTheme::builder().env(env).children(view.into_any_view()).into_any_view()
    });
    (sheet, followed)
}

/// The page of the deal `c`.
fn page(fields: &[&str]) -> Sheet {
    on(480.0, false, deals(), only("c", fields)).0
}

fn only(record: &str, fields: &[&str]) -> ViewSpec {
    ViewSpec { filter: Some(Formula::Id.equals(EntityId::from(record))), ..seeing(fields) }
}

impl Sheet {
    /// Presses keys while the page has the focus.
    fn keys_on_page(&mut self, keys: &str) {
        for key in keys.split(' ') {
            self.key("deals-grid", key);
        }
    }

    /// Pastes a text while the page has the focus.
    fn paste_on_page(&mut self, text: &str) {
        let node = self.node("deals-grid");
        self.send(|batch, at| assert!(batch.push_paste(PasteEventInput::text(SurfaceId::ROOT, node, at, text))));
    }

    /// Clicks or taps a place on the screen while people edit in `editor`. Hosts move the focus as the core says, and the
    /// views hear of that.
    fn press_beside(&mut self, editor: &str, (x, y): (f32, f32)) {
        let (store, field) = (self.surface.store(), self.node(editor));
        let hit = self.skia().hit_test_any(store, x, y);
        let target = press_focus_target(store, &StaticSemanticOracle, hit, Some(field));
        if target == Some(field) {
            return;
        }
        self.blur(editor);
        if let Some(node) = target.filter(|node| self.surface.store().is_live(*node)) {
            self.send(|batch, at| batch.push_focus(SurfaceId::ROOT, node, at));
        }
    }

    /// The field that screen readers are at.
    fn active(&self) -> String {
        super::list::attribute(&self.tag_of("deals-grid"), "aria-activedescendant")
    }

    /// The fields that are marked as selected.
    fn selected_fields(&self) -> Vec<usize> {
        let is_selected = |at: &usize| {
            let id = format!("deals-field-{at}");
            self.has(&id) && super::list::attribute(&self.tag_of(&id), "aria-selected") == "true"
        };
        (0..ALL.len()).filter(is_selected).collect()
    }
}

#[test]
fn the_fields_of_a_record_stand_below_each_other() {
    let page = page(&ALL);
    let said: Vec<_> = (0..ALL.len()).map(|at| page.says(&format!("deals-field-{at}"))).collect();
    assert_eq!(said[..6], ["C", "Won", "Ann Bell", "30", "Dec 31, 2026", "hot"]);
    let rects: Vec<_> = (0..ALL.len()).map(|at| page.rect(&format!("deals-field-{at}"))).collect();
    assert!(rects.windows(2).all(|two| two[0].y + two[0].height <= two[1].y), "{rects:?}");
    // The values are in one column behind the names of their fields, and nothing leaves the screen.
    assert!(rects[1..].windows(2).all(|two| two[0].x == two[1].x && two[0].height == two[1].height), "{rects:?}");
    assert!(rects.iter().all(|rect| rect.x + rect.width <= 480.0));
    assert!(page.says("deals-line-1").starts_with("Stage") && page.says("deals-line-3").starts_with("Amount"));
    // What the record is called stands above them, and has no other name.
    assert!(!page.has("deals-line-0") && rects[0].height > rects[1].height);
    // Its text begins where the names of the fields do.
    assert_eq!(rects[0].x + 10.0, page.rect("deals-line-1").x);
    assert!(!page.has("deals-footer"), "there is nothing to count");
}

#[test]
fn the_arrows_go_from_field_to_field() {
    let mut page = page(&ALL);
    page.focus("deals-grid");
    for (keys, at) in [
        ("ArrowDown", 0), ("ArrowDown", 1), ("ArrowDown ArrowDown", 3), ("ArrowUp", 2), ("End", 6), ("ArrowDown", 6),
        ("Home", 0), ("ArrowUp", 0), ("PageDown", 6), ("PageUp", 0), ("Meta+ArrowDown", 6), ("Meta+ArrowUp", 0),
        // Nothing is beside a field.
        ("ArrowRight", 0), ("ArrowLeft", 0), ("Tab", 1), ("Shift+Tab", 0),
    ] {
        page.keys_on_page(keys);
        let is_new = at == 0 && page.active().is_empty();
        assert!(is_new || page.active() == format!("deals-field-{at}"), "{keys}: {}", page.active());
    }
    page.keys_on_page("ArrowDown Shift+ArrowDown Shift+ArrowDown");
    assert_eq!(page.selected_fields(), [1, 2, 3]);
    page.keys_on_page("Escape");
    assert_eq!(page.selected_fields(), [1]);
}

#[test]
fn one_press_edits_and_keys_go_on() {
    let mut page = page(&ALL);
    page.click("deals-field-3", 1, EventFlags::EMPTY);
    assert!(page.is_editing() && page.takes_focus("deals-field-3-editor-input"));
    page.type_in("deals-field-3-editor-input", "45");
    let asked = page.asks();
    page.key("deals-field-3-editor-input", "Enter");
    // People stay with the field, and the page has the focus again.
    assert_eq!((page.value("c", "amount"), page.active()), (EntityValue::Float(45.0), "deals-field-3".to_owned()));
    assert_ne!(page.asks(), asked);

    // Tab goes on to the next field, and typing there replaces its value.
    page.keys_on_page("Enter");
    page.key("deals-field-3-editor-input", "Tab");
    assert_eq!((page.is_editing(), page.active()), (false, "deals-field-4".to_owned()));
    page.keys_on_page("Home Z");
    assert_eq!(page.input(TITLE), ("Z".to_owned(), 1, 1));
    page.key(TITLE, "Escape");
    assert_eq!((page.value("c", "title"), page.active()), (text("C"), "deals-field-0".to_owned()));

    // The name of a field is a part of it.
    page.click("deals-line-3", 1, EventFlags::EMPTY);
    assert!(page.has("deals-field-3-editor-input"));
    page.key("deals-field-3-editor-input", "Escape");
    page.keys_on_page("Meta+z");
    assert_eq!(page.value("c", "amount"), EntityValue::Float(30.0));
}

#[test]
fn a_box_is_checked_and_not_edited() {
    let mut page = page(&ALL);
    let is_done = |page: &Sheet| page.value("c", "done") == EntityValue::Bool(true);
    page.click("deals-field-6", 1, EventFlags::EMPTY);
    assert!(is_done(&page) && !page.is_editing());
    page.click("deals-line-6", 1, EventFlags::EMPTY);
    assert!(!is_done(&page));
    page.keys_on_page("Space");
    assert!(is_done(&page));
    page.keys_on_page("Enter");
    assert!(!is_done(&page));
    // On the box itself, a press does the same: it selects the field and checks it, and with Shift it only selects.
    let press = |page: &mut Sheet, flags: EventFlags| {
        let node = page.with_role("deals-field-6", AriaRole::Checkbox);
        page.send(|batch, at| {
            batch.push_pointer(PointerEventInput {
                pointer_id: 1, buttons: 1, pointer_type: 0, flags,
                ..PointerEventInput::at(SurfaceId::ROOT, node, at, InteractionEvent::PointerDown, 1.0, 1.0)
            });
            batch.push_press(SurfaceId::ROOT, node, at, 1.0, 1.0);
        });
    };
    page.keys_on_page("Home");
    press(&mut page, EventFlags::MOD_SHIFT);
    assert_eq!((page.selected_fields().len(), is_done(&page)), (7, false));
    page.keys_on_page("Home");
    press(&mut page, EventFlags::EMPTY);
    assert_eq!((page.active(), is_done(&page)), ("deals-field-6".to_owned(), true));
    page.click("deals-field-4", 1, EventFlags::MOD_SHIFT);
    assert_eq!((page.selected_fields(), page.is_editing()), (vec![4, 5, 6], false));
}

#[test]
fn what_people_cannot_change_can_still_be_read_and_copied() {
    let mut page = page(&ALL);
    let rules = page.rules;
    page.act(|_| rules.with_mut(|rules| rules.edit = EditOn::NEVER));
    for id in ["deals-field-0", "deals-field-3", "deals-field-6", "deals-line-3"] {
        page.click(id, 1, EventFlags::EMPTY);
        assert!(!page.is_editing(), "{id}");
    }
    page.keys_on_page("Enter 5 Backspace");
    assert_eq!((page.value("c", "amount"), page.active()), (EntityValue::Float(30.0), "deals-field-3".to_owned()));
    assert!(page.tag_of("deals-grid").contains("aria-readonly=\"true\""));
    // The app can want people to start with the keyboard only.
    page.act(|_| rules.with_mut(|rules| rules.edit = EditOn { double_click: false, ..EditOn::default() }));
    page.click("deals-field-3", 1, EventFlags::EMPTY);
    assert!(!page.is_editing());
    let looks_like_a_button = |page: &Sheet, id: &str| {
        page.surface.store().try_row::<Interaction>(page.node(id)).is_some_and(|row| row.cursor() == CursorKind::Pointer)
    };
    assert!(!looks_like_a_button(&page, "deals-field-3"), "a click only selects it");
    page.keys_on_page("Enter");
    assert!(page.is_editing());
    page.act(|_| rules.with_mut(|rules| rules.edit = EditOn::default()));
    assert!(looks_like_a_button(&page, "deals-field-3"));
}

#[test]
fn a_field_without_a_value_says_so_and_takes_one() {
    let mut page = page(&ALL);
    let height = page.rect("deals-field-1").height;
    for field in ALL {
        page.set("c", field, EntityValue::Null);
    }
    let said: Vec<_> = (0..6).map(|at| page.says(&format!("deals-field-{at}"))).collect();
    assert_eq!(said, ["Untitled", "Empty", "Empty", "Empty", "Empty", "Empty"]);
    assert_eq!(page.rect("deals-field-1").height, height, "nothing moves");
    page.click("deals-field-3", 1, EventFlags::EMPTY);
    assert!(!page.says("deals-field-3").contains("Empty"));
    page.type_in("deals-field-3-editor-input", "7");
    page.key("deals-field-3-editor-input", "Enter");
    assert_eq!(page.says("deals-field-3"), "7");
}

/// A deal with a note, which has more to say than fits in a line.
fn with_note(is_touch: bool) -> Sheet {
    let mut fields = deals().fields().to_vec();
    fields.push(Field::new("note", FieldType::Text));
    let schema = Schema::new("deals", fields).expect("the fields have different ids");
    let (mut page, _) = on(480.0, is_touch, schema, only("c", &["title", "note", "amount"]));
    page.set("c", "note", text("They want the second pier first.\nCall again in spring, when the ice is gone and the crane is back."));
    page
}

#[test]
fn a_long_text_takes_as_many_lines_as_it_needs() {
    let mut page = with_note(false);
    let (one, note) = (page.rect("deals-field-2").height, page.rect("deals-field-1"));
    assert!(note.height > 2.0 * one, "{} {one}", note.height);
    assert!(page.rect("deals-field-2").y >= note.y + note.height);
    let (id, field) = ("deals-field-1-editor-input", page.node("deals-field-1"));
    page.click("deals-field-1", 1, EventFlags::EMPTY);
    // The editor has the same place, and grows while people type.
    assert_eq!(page.rect_of(field).height, note.height);
    let old = page.input(id).0;
    page.type_in(id, &format!("{old}\n\n"));
    assert!(page.rect_of(field).height > note.height + one, "a line that is not written yet is there already");
    assert_eq!(page.rect("deals-field-1-editor").height, page.rect_of(field).height);
    page.type_in(id, "Short");
    assert_eq!(page.rect_of(field).height, one);
    // A new line needs Shift.
    page.key(id, "Shift+Enter");
    assert!(page.is_editing());
    page.key(id, "Enter");
    assert_eq!((page.value("c", "note"), page.is_editing()), (text("Short"), false));
}

#[test]
fn a_keyboard_on_the_screen_begins_new_lines() {
    let mut page = with_note(true);
    assert!(page.rect("deals-field-2").height >= 44.0, "a finger finds it");
    let id = "deals-field-1-editor-input";
    page.click("deals-field-1", 1, EventFlags::EMPTY);
    page.key(id, "Enter");
    assert!(page.is_editing());
    page.type_in(id, "One\nTwo");
    page.blur(id);
    assert_eq!((page.value("c", "note"), page.is_editing()), (text("One\nTwo"), false));
    // What a record is called has no lines.
    page.click("deals-field-0", 1, EventFlags::EMPTY);
    page.key(TITLE, "Enter");
    assert!(!page.is_editing());
}

#[test]
fn a_long_name_is_not_cut() {
    let mut page = page(&["title", "amount"]);
    let height = page.rect("deals-field-0").height;
    page.set("c", "title", text("The harbour bridge between the old town and the new one, with a lane for bicycles"));
    assert!(page.rect("deals-field-0").height > 1.5 * height);
    page.set("c", "title", text(&"Rheinschifffahrtsgesellschaft".repeat(4)));
    let rect = page.rect("deals-field-0");
    assert!(rect.x + rect.width <= 480.0 && rect.height > 1.5 * height, "one word is no wider than the page: {rect:?}");
}

#[test]
fn all_tags_can_be_seen() {
    let tags = ["hot", "big", "new", "from last year", "needs a visit", "waits for the bank"];
    let schema = Schema::new("deals", vec![
        Field::new("title", FieldType::Text), Field::new("tags", FieldType::choices(tags)),
    ]);
    let (mut page, _) = on(360.0, false, schema.expect("a schema"), only("c", &["title", "tags"]));
    let one = page.rect("deals-field-1").height;
    page.set("c", "tags", many(&tags));
    let said = page.says("deals-field-1");
    assert!(tags.iter().all(|tag| said.contains(tag)) && !said.contains('+'), "{said}");
    assert!(page.rect("deals-field-1").height > one + 20.0);
}

#[test]
fn a_record_that_a_field_refers_to_can_be_opened() {
    let fields = ["title", "owner", "parent", "tags"];
    let (mut page, followed) = on(480.0, false, deals(), only("c", &fields));
    // One that has none has no button.
    assert!(page.has("deals-follow-1") && !page.has("deals-follow-2") && !page.has("deals-follow-3"));
    assert!(page.tag_of("deals-follow-1").contains("aria-label=\"Open Ann Bell\""));
    page.click("deals-follow-1", 1, EventFlags::EMPTY);
    assert_eq!(followed.take(), [("people".to_owned(), "ann".to_owned())]);
    assert!(!page.is_editing(), "the button is not the value");
    page.set("c", "parent", EntityValue::Ref("a".into()));
    page.click("deals-follow-2", 1, EventFlags::EMPTY);
    // Space opens as in every layout, and Enter edits.
    page.act(|table| table.select(CellAt { record: 0, field: 1 }));
    page.keys_on_page("Space");
    assert_eq!(followed.take(), [("deals".to_owned(), "a".to_owned()), ("people".to_owned(), "ann".to_owned())]);
    page.keys_on_page("Enter");
    assert!(page.is_editing() && followed.take().is_empty());
    page.key("deals-field-1-editor-input", "Escape");
    page.set("c", "owner", EntityValue::Null);
    assert!(!page.has("deals-follow-1"));
    // Without a way to open one, there is no button, and Space edits.
    let mut page = Sheet::show("record", only("c", &fields));
    assert!(!page.has("deals-follow-1"));
    page.act(|table| table.select(CellAt { record: 0, field: 1 }));
    page.keys_on_page("Space");
    assert!(page.is_editing());
}

#[test]
fn a_page_shows_the_record_with_the_cursor_or_the_first() {
    let mut page = on(480.0, false, deals(), seeing(&["title", "amount"])).0;
    assert_eq!(page.says("deals-field-0"), "A");
    page.act(|table| table.select(CellAt { record: 3, field: 1 }));
    assert_eq!((page.says("deals-field-0"), page.active()), ("D".to_owned(), "deals-field-1".to_owned()));
    // The keys stay with it.
    page.keys_on_page("ArrowDown ArrowUp Enter");
    page.type_in("deals-field-0-editor-input", "Dora");
    page.key("deals-field-0-editor-input", "Enter");
    assert_eq!((page.says("deals-field-0"), page.value("d", "title")), ("Dora".to_owned(), text("Dora")));
}

/// A view can have several records. On the page of one, all that people do is about that one.
#[test]
fn the_records_that_a_page_does_not_show_stay_as_they_are() {
    let mut page = on(480.0, false, deals(), seeing(&["title", "amount"])).0;
    let titles = |page: &Sheet| ["a", "b", "c"].map(|id| page.value(id, "title"));
    page.focus("deals-grid");
    page.keys_on_page("Meta+a");
    assert_eq!(page.selected_fields(), [0, 1]);
    page.keys_on_page("Backspace");
    assert_eq!(titles(&page), [EntityValue::Null, text("B"), text("C")]);
    assert_eq!((page.value("a", "amount"), page.value("b", "amount")), (EntityValue::Null, EntityValue::Float(20.0)));
    // Several were selected in the table before.
    page.act(|table| table.spec().with_mut(|spec| spec.layout.kind = "table".to_owned()));
    page.act(|table| {
        table.select(CellAt { record: 1, field: 0 });
        table.extend(CellAt { record: 2, field: 0 });
    });
    page.act(|table| table.spec().with_mut(|spec| spec.layout.kind = "record".to_owned()));
    page.keys_on_page("Backspace");
    assert_eq!(titles(&page), [EntityValue::Null, EntityValue::Null, text("C")]);
}

#[test]
fn a_page_without_its_record_says_so_until_it_is_there() {
    let mut page = page(&["title", "amount"]);
    page.act(|table| table.collection().delete([EntityId::from("c")])).expect("it is there");
    assert!(!page.has("deals-field-0") && page.says("deals-grid").contains("This record is not here"));
    // Screen readers say so, too. The region for that is always there.
    let said = |page: &Sheet| page.html().matches("This record is not here").count();
    assert_eq!(said(&page), 2);
    page.act(|table| table.collection().undo()).expect("there is something to undo");
    assert_eq!((page.says("deals-field-0").as_str(), said(&page)), ("C", 0));
}

#[test]
fn the_pictures_of_a_record_are_no_lines() {
    let mut fields = deals().fields().to_vec();
    fields.extend(["photo", "logo"].map(|id| Field::new(id, FieldType::Text)));
    let schema = Schema::new("deals", fields).expect("the fields have different ids");
    let mut spec = only("c", &["title", "photo", "logo", "amount"]);
    spec.layout.roles = [("cover", "photo"), ("avatar", "logo")].map(|(role, id)| (role.to_owned(), id.to_owned())).into();
    let (mut page, _) = on(480.0, false, schema, spec);
    assert!(page.says("deals-line-1").starts_with("Amount") && !page.has("deals-field-2"));
    let title = page.rect("deals-field-0");
    assert!(title.x > 36.0 && title.y > 200.0, "a large picture above, a round one beside it: {title:?}");
    page.set("c", "photo", text("https://example.com/c.jpg"));
    assert_eq!(page.pictures_and_texts("deals-grid").0, ["https://example.com/c.jpg"]);
    // The keys do not go there, and what people do to all fields leaves the pictures alone.
    page.focus("deals-grid");
    page.keys_on_page("Home ArrowDown");
    assert_eq!(page.active(), "deals-field-1");
    page.keys_on_page("ArrowDown");
    assert_eq!(page.active(), "deals-field-1");
    page.keys_on_page("Meta+a Backspace");
    let left = ["title", "amount", "photo"].map(|field| page.value("c", field));
    assert_eq!(left, [EntityValue::Null, EntityValue::Null, text("https://example.com/c.jpg")]);
    // In another layout, they are fields as all others.
    page.act(|table| table.spec().with_mut(|spec| spec.layout.kind = "table".to_owned()));
    assert_eq!(page.act(|table| table.fields()), ["title", "photo", "logo", "amount"]);
    page.act(|table| table.spec().with_mut(|spec| spec.layout.kind = "record".to_owned()));
    assert_eq!(page.act(|table| table.fields()), ["title", "amount"]);
}

/// A cover that is named first is no name, and the initials of the name are no field of their own.
#[test]
fn the_first_field_that_is_no_cover_is_the_name() {
    for (role, field) in [("cover", "owner"), ("avatar", "title")] {
        let mut spec = only("c", &["owner", "title", "amount"]);
        if role == "avatar" {
            spec.fields.remove(0);
        }
        spec.layout.roles = [(role.to_owned(), field.to_owned())].into();
        let page = on(480.0, false, deals(), spec).0;
        assert_eq!((page.says("deals-field-0").as_str(), page.says("deals-field-1").as_str()), ("C", "30"), "{role}");
        assert!(!page.has("deals-line-0") && !page.has("deals-field-2"), "{role}");
    }
    // Only a text can be a name, so another field that is a picture is no line, also if it is the first.
    let mut spec = only("c", &["amount", "title", "stage"]);
    spec.layout.roles = [("avatar".to_owned(), "amount".to_owned())].into();
    let mut page = on(480.0, false, deals(), spec).0;
    assert_eq!((page.says("deals-field-0").as_str(), page.says("deals-field-1").as_str()), ("C", "Won"));
    assert!(!page.has("deals-line-0") && !page.has("deals-field-2"));
    assert_eq!(page.act(|table| table.fields()), ["title", "stage"]);
}

/// Several lines are the lines of one text, if people are in a text.
#[test]
fn a_text_with_lines_is_pasted_into_its_field() {
    let mut fields = deals().fields().to_vec();
    fields.push(Field::new("note", FieldType::Text));
    let schema = Schema::new("deals", fields).expect("the fields have different ids");
    let mut page = on(480.0, false, schema, seeing(&["title", "note", "amount", "stage"])).0;
    let others = |page: &mut Sheet| page.act(|table| table.collection().with(|all| all.len()));
    let count = others(&mut page);
    let at = |page: &mut Sheet, field: usize| page.act(|table| table.select(CellAt { record: 1, field }));
    at(&mut page, 1);
    page.paste_on_page("First, the pier.\r\n  Then\tthe \"crane\".\n\nCall again\n");
    assert_eq!(page.value("b", "note"), text("First, the pier.\n  Then\tthe \"crane\".\n\nCall again"));
    // What a record is called has no lines.
    at(&mut page, 0);
    page.paste_on_page("Harbour\n   bridge\n");
    assert_eq!(page.value("b", "title"), text("Harbour bridge"));
    // Values go down the fields, from where people are.
    at(&mut page, 2);
    page.paste_on_page("7\nWon");
    assert_eq!((page.value("b", "amount"), page.value("b", "stage")), (EntityValue::Float(7.0), text("won")));
    assert!(!page.has("deals-message"), "all of them had a place");
    // A row of a table does, too.
    at(&mut page, 0);
    page.paste_on_page("Pier\tLater\t8\tLead");
    let values = ["title", "note", "stage"].map(|field| page.value("b", field));
    assert_eq!((values, page.value("b", "amount")), (["Pier", "Later", "lead"].map(text), EntityValue::Float(8.0)));
    // Nothing goes to the next record, or makes a new one.
    at(&mut page, 2);
    page.paste_on_page("1\tLead\n2\tLead\n3\tLead\n4\tLead\n5\tLead");
    assert_eq!((page.value("b", "amount"), page.value("c", "amount")), (EntityValue::Float(1.0), EntityValue::Float(30.0)));
    assert_eq!((page.value("c", "title"), page.value("c", "stage")), (text("C"), text("won")));
    assert!(page.says("deals-message").contains("8 cells could not"), "{}", page.says("deals-message"));
    assert_eq!(others(&mut page), count);
    // What nobody can change stays as it is, whatever is pasted.
    let rules = page.rules;
    page.act(|_| rules.with_mut(|rules| rules.edit = EditOn::NEVER));
    at(&mut page, 1);
    page.paste_on_page("One\nTwo");
    assert_eq!(page.value("b", "note"), text("Later"));
}

#[test]
fn with_little_room_a_name_stands_above_its_value() {
    let mut page = page(&ALL);
    let places = |page: &Sheet| (page.rect("deals-line-3"), page.rect("deals-field-3"));
    let (line, value) = places(&page);
    assert!(value.x > line.x + 100.0 && value.height == line.height);
    page.resize_screen(240.0, 800.0);
    let (line, value) = places(&page);
    assert!(value.y > line.y + 10.0 && value.y + value.height <= line.y + line.height + 0.5, "{line:?} {value:?}");
    // The text of the value begins where the name does, and has nearly all of the width.
    assert_eq!(value.x + 10.0, line.x);
    assert!(value.width > 220.0, "{value:?}");
}

/// Without looking, people hear what they are in, and how a reference opens.
#[test]
fn a_screen_reader_hears_what_a_field_is() {
    let (mut page, _) = on(480.0, false, deals(), only("c", &["title", "owner", "amount"]));
    let of = |page: &Sheet, field: usize, name: &str| {
        super::list::attribute(&page.tag_of(&format!("deals-field-{field}")), name)
    };
    assert_eq!(of(&page, 0, "aria-label"), "Deal, C");
    assert_eq!([0, 1, 2].map(|at| of(&page, at, "aria-keyshortcuts")), ["", "Space", ""]);
    page.set("c", "title", EntityValue::Null);
    assert_eq!(of(&page, 0, "aria-label"), "Deal, Untitled");
    page.set("c", "title", text("Pier"));
    page.set("c", "owner", EntityValue::Null);
    assert_eq!((of(&page, 0, "aria-label").as_str(), of(&page, 1, "aria-keyshortcuts").as_str()), ("Deal, Pier", ""));
}

#[test]
fn a_new_record_keeps_its_page_when_the_server_knows_it() {
    let mut page = on(480.0, false, deals(), seeing(&["title", "amount"])).0;
    let new = page.act(|table| table.collection().insert([FieldMap::new()])).expect("a record").remove(0);
    let at = page.act(|table| table.read(|shown| shown.view.root().records().position(|id| *id == new))).flatten();
    page.act(|table| table.select(CellAt { record: at.expect("it is there"), field: 0 }));
    page.keys_on_page("Enter");
    page.type_in(TITLE, "Oslo");
    let (editor, asked) = (page.node(TITLE), page.asks());
    page.confirm("n");
    // It is the same field, so nobody loses their place in it, or the keyboard on the screen.
    assert_eq!((page.input(TITLE).0.as_str(), page.node(TITLE), page.asks()), ("Oslo", editor, asked));
    // Its place still grows with what they type.
    let one = page.rect("deals-field-0").height;
    page.type_in(TITLE, &"Oslo and the fjord ".repeat(8));
    assert!(page.rect("deals-field-0").height > one + 30.0, "{one} {:?}", page.rect("deals-field-0"));
    page.type_in(TITLE, "Oslo");
    page.key(TITLE, "Enter");
    assert_eq!(page.value("n", "title"), text("Oslo"));
}

/// A number pad has no key that ends the edit: people press beside the field.
#[test]
fn a_press_beside_the_field_keeps_what_was_typed() {
    const AMOUNT: &str = "deals-field-3-editor-input";
    for is_touch in [false, true] {
        let mut page = on(480.0, is_touch, deals(), only("c", &ALL)).0;
        let last = page.rect("deals-field-6");
        let below = (last.x + last.width / 2.0, last.y + last.height + 60.0);
        let edge = (2.0, page.rect("deals-field-3").y + 2.0);
        for (amount, place) in [(45.0, below), (46.0, edge)] {
            page.click("deals-field-3", 1, EventFlags::EMPTY);
            page.type_in(AMOUNT, &amount.to_string());
            // In the field, people only move the caret.
            page.press_beside(AMOUNT, page.middle(AMOUNT));
            assert!(page.is_editing(), "{is_touch} {place:?}");
            page.press_beside(AMOUNT, place);
            let found = (page.value("c", "amount"), page.is_editing(), page.has(AMOUNT));
            assert_eq!(found, (EntityValue::Float(amount), false, false), "{is_touch} {place:?}");
        }
    }
}

#[test]
fn what_was_not_done_is_said_below() {
    let mut page = page(&["title", "amount"]);
    page.act(|table| {
        table.select(CellAt { record: 0, field: 1 });
        table.paste(vec![vec!["ten".to_owned()]]);
    });
    assert!(page.says("deals-message").contains("could not take the value"));
}
