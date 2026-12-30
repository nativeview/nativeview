//! Cells on a screen: what has room, and what is drawn.

use nativeview_abi::ColorRgba;
use nativeview_backend_skia::PixelBuffer;
use nativeview_engine::{LayoutRect, StoreBackend};
use nativeview_tables::tables::{TextContent, Typography, WhiteSpace};
use nativeview_view::ChildrenFn;

use super::*;

const WIDTH: u32 = 900;
const HEIGHT: u32 = 420;
/// As many physical pixels are one logical pixel.
const SCALE: u32 = 2;

/// The deals as a table on a screen.
fn drawn(theme: Theme, schema: Schema, columns: Vec<Column>, spec: ViewSpec) -> Sheet {
    let spec = ViewSpec { layout: Layout { kind: "table".to_owned(), ..Layout::default() }, ..spec };
    Sheet::on(Some(screen(WIDTH as f32, HEIGHT as f32)), schema, spec, move |table| {
        let columns = columns.clone();
        let view = ChildrenFn::new(move || {
            CollectionView::builder().table(table).columns(columns.clone()).test_id("deals").build().into_any_view()
        });
        ThemeProvider::builder().theme(theme).children(view).build().into_any_view()
    })
}

impl Sheet {
    fn skia(&self) -> &SkiaBackend {
        self.screen.as_ref().expect("a screen")
    }

    fn draw(&self, ground: ColorRgba) -> PixelBuffer {
        let mut pixels = PixelBuffer::new(WIDTH * SCALE, HEIGHT * SCALE);
        self.skia().rasterize_with_store(self.surface.store(), &mut pixels, ground);
        pixels
    }

    /// How many colours there are in the middle of a node: more than one if something is drawn on it.
    fn colours_in(&self, node: NodeId) -> usize {
        let pixels = self.draw(ColorRgba::WHITE);
        let rect = self.skia().visual_rect_of(self.surface.store(), node).expect("a place");
        let inner = |from: f32, size: f32| {
            let scale = SCALE as f32;
            ((from + size * 0.25) * scale) as u32..((from + size * 0.75) * scale) as u32
        };
        let mut seen = std::collections::BTreeSet::new();
        for y in inner(rect.y, rect.height) {
            for x in inner(rect.x, rect.width) {
                seen.insert(pixels.get_rgb(x, y).expect("a pixel"));
            }
        }
        seen.len()
    }

    fn width_of(&self, node: NodeId) -> f32 {
        self.skia().layout_of(node).expect("a size").width
    }
}

fn tags() -> Schema {
    let tags = ["Renewal", "Partner", "Inbound", "Pilot"];
    schema_of(FieldType::choices(tags))
}

/// The tags are not in the last column, because that one takes all the room there is.
fn schema_of(tags: FieldType) -> Schema {
    let fields = vec![Field::new("title", FieldType::Text), Field::new("tags", tags), Field::new("amount", FieldType::Number)];
    Schema::new("deals", fields).expect("a schema")
}

/// The number at the end of the tags, if there is one.
fn number(sheet: &Sheet) -> Option<String> {
    let texts = nativeview_test_support::text::subtree_texts(sheet.surface.store(), sheet.node("deals-cell-0-1"), TextScope::All);
    texts.into_iter().find(|text| text.starts_with('+'))
}

#[test]
fn tags_without_room_are_counted() {
    let of = |width: f32| {
        let mut sheet = drawn(Theme::LIGHT, tags(), vec![Column::new("tags").width(width)], seeing(&["title", "tags", "amount"]));
        sheet.set("a", "tags", many(&["Renewal", "Partner", "Inbound", "Pilot"]));
        sheet
    };
    let numbers: Vec<_> = (6..40).map(|width| number(&of(width as f32 * 10.0))).collect();
    // The more room there is, the fewer are hidden, until all are there.
    let mut left = numbers.clone();
    left.dedup();
    assert_eq!(left, [Some("+3".to_owned()), Some("+2".to_owned()), Some("+1".to_owned()), None], "{numbers:?}");

    // Whoever hears the cell hears all of them, and no number.
    let mut sheet = of(150.0);
    assert!(number(&sheet).is_some());
    assert_eq!(sheet.says("deals-cell-0-1"), "RenewalPartnerInboundPilot");

    // Taking some away makes room for the others.
    sheet.set("a", "tags", many(&["Renewal", "Pilot"]));
    assert_eq!(number(&sheet), None);
    sheet.set("a", "tags", many(&["Pilot"]));
    assert_eq!((number(&sheet), sheet.says("deals-cell-0-1")), (None, "Pilot".to_owned()));
}

#[test]
fn a_long_tag_leaves_room_for_the_number() {
    let long = "A tag with a name that is much longer than any column";
    let schema = schema_of(FieldType::choices([long, "Pilot"]));
    let mut sheet = drawn(Theme::LIGHT, schema, vec![Column::new("tags").width(140.0)], seeing(&["title", "tags", "amount"]));
    sheet.set("a", "tags", many(&[long, "Pilot"]));
    assert_eq!(number(&sheet), Some("+1".to_owned()));
    // It stays like this.
    for _ in 0..4 {
        sheet.frame();
        assert_eq!(number(&sheet), Some("+1".to_owned()));
    }
    let cell = sheet.node("deals-cell-0-1");
    assert!(sheet.width_of(cell) <= 140.5, "{}", sheet.width_of(cell));
}

/// Where a text in the second cell of a record is.
fn rect_in(sheet: &Sheet, record: usize, says: &str) -> LayoutRect {
    let store = sheet.surface.store();
    let mut open = vec![sheet.node(&format!("deals-cell-{record}-1"))];
    let mut nodes = std::iter::from_fn(|| {
        let node = open.pop()?;
        open.extend_from_slice(store.children(node));
        Some(node)
    });
    let text = nodes.find(|&node| store.try_row::<TextContent>(node).is_some_and(|row| row.text() == says));
    sheet.skia().layout_of(text.expect(says)).expect("a place")
}

/// How wide the name of a tag in the first record is.
fn width_of_tag(sheet: &Sheet, name: &str) -> f32 {
    rect_in(sheet, 0, name).width
}

/// A column has its values at one end, and tags are no other than numbers and texts there.
#[test]
fn tags_stand_at_the_end_that_the_column_says() {
    let mut seen = std::collections::BTreeSet::new();
    for is_end_aligned in [false, true] {
        for width in [70.0, 90.0, 150.0, 200.0, 235.0, 400.0] {
            let column = Column::new("tags").width(width).align_end(is_end_aligned);
            let mut sheet = drawn(Theme::LIGHT, tags(), vec![column], seeing(&["title", "tags", "amount"]));
            sheet.set("a", "tags", many(&["Renewal", "Partner", "Inbound", "Pilot"]));
            sheet.set("b", "tags", many(&["Pilot"]));
            sheet.set("c", "tags", many(&["Renewal"]));
            (0..3).for_each(|_| sheet.frame());
            let number = number(&sheet);
            let what = format!("{width} {is_end_aligned} {number:?}");
            let end = |rect: LayoutRect| rect.x + rect.width;
            if is_end_aligned {
                // One alone is where it always was. The number has no box around it as a tag has.
                let (last, edge) = match &number {
                    Some(number) => {
                        let cell = sheet.skia().layout_of(sheet.node("deals-cell-0-1")).expect("a place");
                        (end(rect_in(&sheet, 0, number)), end(cell) - 10.0)
                    }
                    None => (end(rect_in(&sheet, 0, "Pilot")), end(rect_in(&sheet, 1, "Pilot"))),
                };
                assert!((last - edge).abs() < 1.5, "{what}: {last} {edge}");
            } else {
                assert_eq!(rect_in(&sheet, 0, "Renewal").x, rect_in(&sheet, 2, "Renewal").x, "{what}");
            }
            seen.insert(number);
        }
    }
    assert_eq!(seen.len(), 4, "{seen:?}");
}

/// Its room is an estimate. In the font of the iPhone, that is a fiftieth of a pixel less than it needs.
#[test]
fn the_number_of_hidden_tags_never_ends_in_dots() {
    let mut sheet = drawn(Theme::LIGHT, tags(), vec![Column::new("tags").width(90.0)], seeing(&["title", "tags", "amount"]));
    sheet.set("a", "tags", many(&["Renewal", "Partner", "Inbound", "Pilot"]));
    (0..3).for_each(|_| sheet.frame());
    let number = number(&sheet).expect("some are hidden");
    let store = sheet.surface.store();
    let mut nodes = vec![sheet.node("deals-cell-0-1")];
    let found = loop {
        let node = nodes.pop().expect("the number");
        if store.try_row::<TextContent>(node).is_some_and(|row| row.text() == number) {
            break node;
        }
        nodes.extend_from_slice(store.children(node));
    };
    let style = store.try_row::<Typography>(found).expect("a style");
    assert_eq!((style.max_lines(), style.white_space()), (None, WhiteSpace::NoWrap));
}

/// A name that wraps would end after a word, look as if it had room, and make the cell go back and forth.
#[test]
fn a_tag_of_several_words_ends_where_the_room_ends() {
    for (names, scale) in [(["Annual Enterprise", "Q4"], 1.0), (["Harbour and Sons Ltd", "A"], 1.0), (["Annual Enterprise", "A"], 2.0)] {
        let of = |width: f32| {
            let columns = vec![Column::new("tags").width(width)];
            let schema = schema_of(FieldType::choices(names));
            let mut sheet = drawn(Theme::LIGHT.with_text_scale(scale), schema, columns, seeing(&["title", "tags", "amount"]));
            sheet.set("a", "tags", many(&names));
            sheet
        };
        let whole = width_of_tag(&of(800.0), names[0]);
        let mut before = None;
        for width in (90..500).step_by(5) {
            let mut sheet = of(width as f32);
            let first = (number(&sheet), width_of_tag(&sheet, names[0]));
            for _ in 0..3 {
                sheet.frame();
            }
            assert_eq!((number(&sheet), width_of_tag(&sheet, names[0])), first, "{names:?} {width}");
            // It takes all of the room that is added, until it is whole.
            if let Some(before) = before {
                assert!(first.1 >= whole.min(before + 4.0_f32) - 0.5, "{names:?} {width}: {first:?} after {before} of {whole}");
            }
            before = Some(first.1);
        }
        assert_eq!(before, Some(whole));
    }
}

/// The number takes its room only from where it stands.
#[test]
fn a_tag_is_whole_where_all_have_room() {
    let of = |width: f32| {
        let schema = schema_of(FieldType::choices(["Enterprise", "Q4"]));
        let mut sheet = drawn(Theme::LIGHT, schema, vec![Column::new("tags").width(width)], seeing(&["title", "tags", "amount"]));
        sheet.set("a", "tags", many(&["Enterprise", "Q4"]));
        sheet
    };
    let width = |sheet: &Sheet| width_of_tag(sheet, "Enterprise");
    let whole = width(&of(600.0));
    let mut was_whole = false;
    for step in 100..240 {
        let mut sheet = of(step as f32);
        let first = (number(&sheet), width(&sheet));
        assert_eq!(first.0.is_none(), first.0.is_none() && first.1 == whole, "{step}: {first:?} of {whole}");
        // Where one is hidden and where not does not change with the next frames, and more room never hides one.
        for _ in 0..3 {
            sheet.frame();
        }
        assert_eq!((number(&sheet), width(&sheet)), first, "{step}");
        assert!(first.0.is_none() || !was_whole, "{step}");
        was_whole |= first.0.is_none();
    }
    assert!(was_whole);
}

#[test]
fn a_checked_box_has_a_tick() {
    let mut sheet = drawn(Theme::LIGHT, deals(), Vec::new(), seeing(&["title", "done"]));
    let mark = sheet.with_role("deals-cell-1-1", AriaRole::Checkbox);
    assert_eq!(sheet.colours_in(mark), 1);
    sheet.set("b", "done", EntityValue::Bool(true));
    assert!(sheet.colours_in(mark) > 1);
}

#[test]
fn an_editor_shows_its_text() {
    let mut sheet = drawn(Theme::LIGHT, deals(), Vec::new(), seeing(&["title", "stage"]));
    sheet.set("b", "title", text("MMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMM"));
    sheet.open(1, 0, None);
    let input = sheet.node("deals-cell-1-0-editor-input");
    assert!(sheet.colours_in(input) > 1);
    // It covers the whole cell, so that nothing of the old text looks out.
    let (cell, cover) = (sheet.node("deals-cell-1-0"), sheet.node("deals-cell-1-0-editor"));
    assert!((sheet.width_of(cell) - sheet.width_of(cover)).abs() < 2.0);
}

#[test]
fn the_ring_of_a_day_at_the_edge_of_the_calendar_is_whole() {
    let mut sheet = drawn(Theme::LIGHT, deals(), Vec::new(), seeing(&["title", "closes", "amount"]));
    let ring = Theme::LIGHT.border.focus;
    // A Saturday, a Sunday, and the first and the last day that this month shows.
    for (day, date) in [(-5, "2026-12-26"), (-4, "2026-12-27"), (-32, "2026-11-29"), (9, "2027-01-09")] {
        sheet.set("a", "closes", EntityValue::Int(LAST_DAY + day));
        sheet.open(0, 1, None);
        for step in 1..30 {
            sheet.surface.tick(sheet.now_us / 1_000 + step * 40);
            sheet.frame();
        }
        let node = sheet.node(&format!("deals-cell-0-1-editor-calendar-cell-{date}"));
        let rect = sheet.screen.as_ref().unwrap().visual_rect_of(sheet.surface.store(), node).unwrap();
        let pixels = sheet.draw(ColorRgba::WHITE);
        // It is 2 pixels wide and 2 pixels away from the day.
        let (x, y) = (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
        for (x, y) in [(rect.x - 3.0, y), (rect.x + rect.width + 3.0, y), (x, rect.y - 3.0), (x, rect.y + rect.height + 3.0)] {
            let seen = pixels.get_rgb((x * SCALE as f32) as u32, (y * SCALE as f32) as u32).unwrap();
            assert_eq!(seen, (ring.r, ring.g, ring.b), "{date} at {x}, {y} in {rect:?}");
        }
        sheet.key("deals-cell-0-1-editor-input", "Escape");
    }
}
