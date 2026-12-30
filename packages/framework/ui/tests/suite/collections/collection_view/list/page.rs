//! A list in a page that scrolls.

use nativeview_style::TypedStyle;
use nativeview_tables::Overflow;
use nativeview_view::Node;

use super::*;

/// The deals below something else, in a page that is 400 pixels high.
fn in_page(spec: ViewSpec) -> Phone {
    let spec = ViewSpec { layout: Layout { kind: "list".to_owned(), ..spec.layout }, ..spec };
    let sheet = Sheet::on(Some(screen(390.0, 400.0)), deals(), spec, |table| {
        let look = CollectionLook { is_in_page: true, ..CollectionLook::default() };
        let list = CollectionView::builder().table(table).look(look).test_id("deals").build();
        let page = Node::new().test_id("page").style(|| {
            TypedStyle::new().flex_col().width_px(390.0).height_px(400.0).overflow_y(Overflow::Scroll)
        });
        page.child(Node::new().style(|| TypedStyle::new().height_px(260.0).flex_shrink(0.0)))
            .child(Node::new().test_id("place").style(|| TypedStyle::new().flex_col().flex_shrink(0.0)).child(list))
            .into_any_view()
    });
    sheet.into()
}

/// The lines there are, and how high they are together.
fn lines(phone: &Phone) -> (usize, f32) {
    let ids = (0..).map(|at| format!("deals-line-{at}")).take_while(|id| phone.has(id));
    let heights: Vec<f32> = ids.map(|id| phone.rect(&id).height).collect();
    (heights.len(), heights.iter().sum())
}

#[test]
fn a_list_in_a_page_is_as_high_as_its_records() {
    let mut phone = in_page(seeing(&["title", "amount"]));
    let (count, height) = lines(&phone);
    assert_eq!(count, 5, "all of them, also those below the edge of the page");
    let add = phone.rect("deals-add").height;
    assert_eq!(phone.rect("deals-grid").height, height + add);
    let place = phone.rect("place").height;
    assert!(place >= height + add && place < height + add + 60.0, "nothing else but the footer: {place} {height}");
    phone.act(|table| table.collection().delete(["a", "b"].map(Into::into))).expect("they are there");
    phone.settle();
    let (count, less) = lines(&phone);
    assert_eq!((count, phone.rect("deals-grid").height), (3, less + add));
    phone.act(|table| table.collection().delete(["c", "d", "e"].map(Into::into))).expect("they are there");
    phone.settle();
    assert!(phone.has("deals-empty") && phone.rect("deals-empty").height >= 100.0);
}

/// There, a name is not cut. In a list that scrolls by itself, every record has the same room.
#[test]
fn a_long_name_takes_as_many_lines_as_it_needs() {
    let long = &"They want the second pier first, and the crane is back in spring when the ice is gone. ".repeat(2);
    let mut phone = in_page(seeing(&["title", "amount"]));
    let one = phone.rect("deals-line-2").height;
    phone.set("c", "title", text(long));
    phone.settle();
    assert!(phone.rect("deals-line-2").height > one + 30.0, "{one} {:?}", phone.rect("deals-line-2"));
    let (_, height) = lines(&phone);
    assert_eq!(phone.rect("deals-grid").height, height + phone.rect("deals-add").height);
    // So does the name of a new one while people type it.
    phone.tap("deals-add");
    let (short, id) = (phone.rect("deals-title").height, "deals-title-editor-input");
    phone.type_in(id, long);
    let typed = phone.rect("deals-title").height;
    assert!(typed > short + 30.0, "{short} {typed}");
    phone.type_in(id, "");
    assert_eq!(phone.rect("deals-title").height, short, "it gets small again");
    phone.type_in(id, long);
    // The server has it now, under another id, and people go on.
    phone.confirm("n");
    phone.settle();
    assert_eq!(phone.rect("deals-title").height, typed);
    phone.key(id, "Enter");
    assert!(!phone.is_editing(), "a name has no lines of its own");

    let mut phone = Phone::on(
        Some(screen(390.0, 700.0)), nativeview_ui::theme::Theme::LIGHT, deals(), seeing(&["title", "amount"]),
        TraitOverrides::new(), CollectionLook::default(),
    );
    phone.set("c", "title", text(long));
    phone.settle();
    assert_eq!(phone.rect("deals-line-2").height, phone.rect("deals-line-1").height);
}

#[test]
fn a_page_scrolls_to_the_line_of_the_keys() {
    let mut phone = in_page(seeing(&["title", "amount"]));
    let node = phone.node("deals-grid");
    phone.send(|batch, at| batch.push_focus_with_flags(SurfaceId::ROOT, node, at, EventFlags::FOCUS_VISIBLE));
    // Where the top and the bottom of a line are in the page as people see it.
    let seen = |phone: &Phone, id: &str| {
        let (rect, (_, scrolled)) = (phone.rect(id), phone.skia().scroll_offset(phone.node("page")));
        (rect.y - scrolled, rect.y + rect.height - scrolled)
    };
    assert_eq!(seen(&phone, "deals-line-0").0, 260.0, "the first line can be seen, so nothing moves");
    assert!(seen(&phone, "deals-line-4").0 > 400.0);
    for (keys, line) in [("ArrowDown ArrowDown ArrowDown ArrowDown", 4), ("ArrowUp", 3), ("ArrowDown", 4), ("Meta+ArrowUp", 0)] {
        phone.keys(keys);
        phone.wait(2);
        let (top, bottom) = seen(&phone, &format!("deals-line-{line}"));
        assert!(top >= 0.0 && bottom <= 400.0, "{keys}: line {line} from {top} to {bottom}");
    }
}

/// A record with two tags stands in two groups. People type in one of them, and the other one waits for what they say.
#[test]
fn only_the_name_that_people_edit_grows() {
    let mut spec = seeing(&["title", "amount"]);
    spec.groups = vec![Group::new("tags")];
    let mut phone = in_page(spec);
    phone.set("c", "tags", EntityValue::List(vec![text("hot"), text("big")]));
    phone.settle();
    let name = |id: &str, phone: &Phone| phone.says(id).starts_with('C');
    let both = (0..12).map(|at| format!("deals-line-{at}")).filter(|id| phone.has(id) && name(id, &phone)).collect::<Vec<_>>();
    let [first, second] = both.as_slice() else { panic!("it stands in {both:?}") };
    let one = phone.rect(second).height;
    assert_eq!(phone.rect(first).height, one);
    for ((edited, other), nth) in [((first, second), 0), ((second, first), 1)] {
        phone.act(|table| {
            let is_it = |record: &usize| {
                table.select(CellAt { record: *record, field: 0 });
                assert!(table.edit(None), "a name can be edited");
                table.editing().is_some_and(|edit| edit.record.as_str() == "c")
            };
            assert!((0..8).filter(is_it).nth(nth).is_some(), "it stands there {nth}");
        });
        phone.settle();
        phone.type_in("deals-title-editor-input", &"Cranes and piers and more of them ".repeat(5));
        phone.settle();
        assert!(phone.rect(edited).height > one + 30.0, "{:?} {one}", phone.rect(edited));
        assert_eq!(phone.rect(other).height, one);
        phone.key("deals-title-editor-input", "Escape");
        phone.settle();
    }
}
