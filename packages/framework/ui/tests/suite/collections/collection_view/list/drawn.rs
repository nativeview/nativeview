//! The list on a screen: what has room, and what is in line.

use nativeview_abi::ColorRgba;
use nativeview_backend_skia::PixelBuffer;
use nativeview_engine::{LayoutRect, StoreBackend};
use nativeview_tables::tables::TextContent;
use nativeview_ui::theme::Theme;

use super::*;

/// The deals on a screen that is 700 pixels high.
fn drawn(width: f32, theme: Theme, locale: &str, schema: Schema, spec: ViewSpec) -> Phone {
    let traits = TraitOverrides::new().with::<Locale>(Locale::new(locale));
    Phone::on(Some(screen(width, 700.0)), theme, schema, spec, traits, CollectionLook::default())
}

impl Phone {
    fn rect(&self, id: &str) -> LayoutRect {
        self.rect_of(self.node(id))
    }

    fn rect_of(&self, node: NodeId) -> LayoutRect {
        self.screen.as_ref().expect("a screen").layout_of(node).expect("a place on it")
    }

    /// Where a text in a line is.
    fn text_rect(&self, line: usize, text: &str) -> LayoutRect {
        let store = self.surface.store();
        let mut nodes = vec![self.node(&format!("deals-line-{line}"))];
        loop {
            let node = nodes.pop().expect("a text like this in the line");
            if store.try_row::<TextContent>(node).is_some_and(|row| row.text() == text) {
                return self.rect_of(node);
            }
            nodes.extend_from_slice(store.children(node));
        }
    }
}

#[test]
fn a_total_ends_where_the_numbers_below_it_end() {
    let total = |field: &str, aggregate| Total { field: Some(field.to_owned()), aggregate };
    let totals = vec![total("amount", Aggregate::Sum), total("closes", Aggregate::Max)];
    for (width, locale) in [(320.0, "en-US"), (390.0, "en-US"), (900.0, "en-US"), (390.0, "ar"), (900.0, "ar")] {
        let one = ViewSpec { totals: totals.clone(), ..by_stage() };
        let two = ViewSpec { groups: vec![Group::new("stage"), Group::new("owner")], ..one.clone() };
        for (spec, headings) in [(one, 1), (two, 2)] {
            let phone = drawn(width, Theme::LIGHT, locale, deals(), spec);
            let end = |line: usize, text: &str| {
                let rect = phone.text_rect(line, text);
                if locale == "ar" { rect.x } else { rect.x + rect.width }
            };
            for line in 0..headings {
                let (total, number) = (end(line, "80"), end(headings, "10"));
                assert!((total - number).abs() < 1.0, "{total} {number}, {width} {locale} {line} of {headings}");
            }
        }
    }
}

/// Lines with one tag and with several are of the same height. What gets shorter for them is a name, and never a date.
#[test]
fn several_tags_change_neither_the_height_nor_the_date() {
    let schema = Schema::new("deals", vec![
        Field::new("title", FieldType::Text),
        Field::new("owner", FieldType::Text),
        Field::new("closes", FieldType::Date),
        Field::new("tags", FieldType::choices(["Inbound", "Large", "Renewal"])),
    ]);
    let tags = |tags: &[&str]| EntityValue::List(tags.iter().map(|tag| text(tag)).collect());
    let name = "Bartholomew Featherstonehaugh-Cholmondeley";
    for scale in [1.0, 1.5, 2.0] {
        let theme = Theme::LIGHT.with_text_scale(scale);
        let mut phone = drawn(390.0, theme, "en-US", schema.clone().unwrap(), seeing(&["title", "owner", "closes", "tags"]));
        for (id, own) in [("a", &["Inbound", "Large"][..]), ("b", &["Large"]), ("c", &["Renewal", "Inbound", "Large"])] {
            set(&mut phone, id, "owner", text(name));
            set(&mut phone, id, "tags", tags(own));
        }
        phone.settle();
        let lines = [0, 1, 2].map(|line| phone.rect(&format!("deals-line-{line}")).height);
        // Where a line begins decides to which half of a pixel its height is rounded.
        assert!(lines.iter().all(|height| (height - lines[1]).abs() < 0.6), "{scale} {lines:?}");
        let date = phone.texts(1).into_iter().find(|text| text.contains("202")).expect("a date");
        let dates = [0, 1, 2].map(|line| phone.text_rect(line, &date).width);
        assert_eq!(dates, [dates[1]; 3], "{scale}");
        let names = [0, 1].map(|line| phone.text_rect(line, name).width);
        assert!(names[0] < names[1], "{names:?}");
        // At the end of the line, too.
        phone.act(|table| table.spec().with_mut(|spec| spec.fields = ["title", "owner", "closes"].map(str::to_owned).to_vec()));
        phone.settle();
        assert_eq!([0, 1, 2].map(|line| phone.text_rect(line, &date).width), dates, "{scale}");
    }
}

#[test]
fn a_long_name_gets_shorter_before_a_number_does() {
    let long = "A name that is much longer than the screen of any phone that people carry around with them";
    let schema = Schema::new("deals", vec![
        Field::new("title", FieldType::Text),
        Field::new("stage", FieldType::choice([ChoiceOption::new("lead").named(long), ChoiceOption::new("won")])),
        Field::new("amount", FieldType::Number),
    ]);
    let schema = schema.unwrap();
    let mut phone = drawn(390.0, Theme::LIGHT, "en-US", schema.clone(), deep());
    set(&mut phone, "a", "title", text(long));
    set(&mut phone, "a", "amount", EntityValue::Float(1_234_567.0));
    let wide = drawn(900.0, Theme::LIGHT, "en-US", schema, deep());
    // As wide as where there is room for everything.
    assert_eq!(phone.text_rect(2, "20").width, wide.text_rect(2, "20").width);
    let total = phone.texts(0).pop().unwrap();
    let (total, plus) = (phone.text_rect(0, &total), phone.rect("deals-add-0"));
    assert!(total.width > 50.0 && total.x + total.width <= 390.0 && plus.x + plus.width <= total.x, "{plus:?} {total:?}");
    let number = phone.texts(1).pop().unwrap();
    let (title, number) = (phone.text_rect(1, long), phone.text_rect(1, &number));
    assert!(title.x + title.width <= number.x && number.x + number.width <= 390.0, "{title:?} {number:?}");
}

#[test]
fn lines_are_high_enough_for_a_finger_and_for_large_text() {
    let spec = || ViewSpec { fields: ["title", "stage", "amount"].map(str::to_owned).to_vec(), ..ViewSpec::default() };
    let heights = |scale: f32, spec: ViewSpec| {
        let phone = drawn(390.0, Theme::LIGHT.with_text_scale(scale), "en-US", deals(), spec);
        let rects = [0, 1, 2].map(|line| phone.rect(&format!("deals-line-{line}")));
        // Nothing covers anything, and there is nothing between them.
        for (above, below) in [(0, 1), (1, 2)] {
            assert!((rects[above].y + rects[above].height - rects[below].y).abs() < 0.6, "{scale} {rects:?}");
        }
        rects.map(|rect| rect.height)
    };
    let mut last = [0.0; 3];
    for scale in [0.8, 1.0, 1.5, 3.0] {
        for spec in [seeing(&["title"]), by_stage()] {
            assert!(heights(scale, spec).iter().all(|height| *height >= 44.0), "{scale}");
        }
        let now = heights(scale, spec());
        assert!(now.iter().zip(last).all(|(now, last)| *now >= last && *now >= 44.0), "{scale}: {now:?} after {last:?}");
        last = now;
    }
    assert!(last[0] > 100.0, "{last:?}");
}

#[test]
fn every_level_is_moved_in_as_far_as_the_one_before() {
    let choice = |id: &str| Field::new(id, FieldType::choice([ChoiceOption::new(id)]));
    let fields = ["one", "two", "three", "four"];
    let schema = Schema::new("deals", vec![
        Field::new("title", FieldType::Text), choice("one"), choice("two"), choice("three"), choice("four"),
        Field::new("parent", FieldType::reference("deals")),
    ]);
    let schema = schema.unwrap();
    for locale in ["en-US", "ar"] {
        let steps = |phone: &Phone, texts: [&str; 4]| {
            let starts = [0, 1, 2, 3].map(|line| {
                let rect = phone.text_rect(line, texts[line]);
                if locale == "ar" { 390.0 - rect.x - rect.width } else { rect.x }
            });
            [starts[1] - starts[0], starts[2] - starts[1], starts[3] - starts[2]]
        };
        let is_even = |steps: [f32; 3]| steps.iter().all(|step| *step > 10.0 && (step - steps[0]).abs() < 0.6);

        let nested = ViewSpec { nest: Some("parent".to_owned()), ..seeing(&["title"]) };
        let mut phone = drawn(390.0, Theme::LIGHT, locale, schema.clone(), nested);
        for (below, above) in [("b", "a"), ("c", "b"), ("d", "c")] {
            set(&mut phone, below, "parent", EntityValue::Ref(above.into()));
        }
        assert_eq!(phone.lines(), "A B C D E");
        let found = steps(&phone, ["A", "B", "C", "D"]);
        assert!(is_even(found), "{found:?} {locale}");

        let groups = ViewSpec { groups: fields.map(Group::new).to_vec(), ..seeing(&["title"]) };
        let mut phone = drawn(390.0, Theme::LIGHT, locale, schema.clone(), groups);
        for field in fields {
            set(&mut phone, "a", field, text(field));
        }
        let found = steps(&phone, fields);
        assert!(is_even(found), "{found:?} {locale}");
    }
}

/// The lines are moved into place, so they are drawn after what is around them. The bar still is on top.
#[test]
fn the_scrollbar_is_in_front_of_the_lines() {
    let (width, height) = (390.0, 240.0);
    let traits = TraitOverrides::new().with::<Locale>(Locale::new("en-US"));
    let phone =
        Phone::on(Some(screen(width, height)), Theme::LIGHT, deals(), by_stage(), traits, CollectionLook::default());
    let mut pixels = PixelBuffer::new(width as u32 * 2, height as u32 * 2);
    phone.screen.as_ref().unwrap().rasterize_with_store(phone.surface.store(), &mut pixels, ColorRgba::WHITE);
    let at = |x: f32, y: f32| pixels.get_rgb((x * 2.0) as u32, (y * 2.0) as u32).unwrap();
    // It is somewhere in the last few pixels. Beside it is nothing else.
    let has_bar = |y: f32| (2..8).any(|from_edge| at(width - from_edge as f32, y) != at(width - 14.0, y));
    // The heading above is pinned, and in front of the list with its bar.
    let record = phone.rect("deals-line-1");
    assert!(has_bar(record.y + record.height / 2.0), "{record:?}");
}
