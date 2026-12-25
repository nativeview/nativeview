//! What a tool is told about a place, and what typing over it writes.

use crate::{read, Asked, Document, Edit, EditError};

/// What stands at the first `at` in `source`, and the value there: its name and its text.
fn at(source: &str, at: &str, input: Option<&str>) -> (String, Option<(String, String)>) {
    let offset = source.find(at).unwrap_or_else(|| panic!("no `{at}` in {source}"));
    let required = ["title".to_owned()];
    let code = read(source, &[Asked { offset, input, required: &required }]).remove(0).expect("something stands there");
    (code.text, code.value.map(|v| (v.name, v.text)))
}

#[track_caller]
fn assert_value(source: &str, place: &str, name: &str, text: &str) {
    let value = at(source, place, None).1;
    assert_eq!(value, Some((name.to_owned(), text.to_owned())), "{place} in {source}");
}

const PAGE: &str = r##"view! {
    Node(class: "p-4 \
        gap-2", width: Length::percent(50.0), z_index: -1, on: move || a) {
        "Hello"
        Text("a {{b}}", class: r#"m-1"#)
        Text("{count} items")
        Card("Plans", wide: true, size: Size::Large)
        Card(title: "Prices" // the title
        )
        Node(test_id: "a {{b}} {0}")
    }
}
tw!("p-1"); TypedStyle::new().gap(2.0).inset(1.0, 2.0).margin(gap + 1.0);
Card::new("Offers").wide(false)"##;

#[test]
fn a_value_has_a_name_and_the_text_the_program_reads() {
    assert_value(PAGE, "\"p-4", "class", "p-4 gap-2");
    assert_value(PAGE, "r#\"m-1", "class", "m-1");
    assert_value(PAGE, "\"p-1\"", "class", "p-1");
    assert_value(PAGE, "\"Hello\"", "text", "Hello");
    assert_value(PAGE, "Text(\"a", "text", "a {b}");
    assert_value(PAGE, "Text(\"{count}", "text", "{count} items");
    assert_value(PAGE, "z_index", "z_index", "-1");
    assert_value(PAGE, "wide: true", "wide", "true");
    assert_value(PAGE, "size:", "size", "Size::Large");
    assert_value(PAGE, "title:", "title", "Prices");
    assert_value(PAGE, "test_id:", "test_id", "a {{b}} {0}");
    assert_value(PAGE, "gap(2.0)", "gap", "2.0");
}

#[test]
fn what_is_calculated_has_no_value() {
    for place in ["width:", "on:", "inset(", "margin(", "Node(", "Card(\"Plans", "move ||"] {
        assert_eq!(at(PAGE, place, None).1, None, "{place}");
    }
}

#[test]
fn an_input_is_found_however_it_is_given() {
    for (place, input, text) in [
        ("Card(\"Plans", "title", Some("Plans")),
        ("Card(\"Plans", "wide", Some("true")),
        ("wide: true", "wide", Some("true")),
        ("title:", "title", Some("Prices")),
        ("Card::new(", "title", Some("Offers")),
        ("Card::new(", "wide", Some("false")),
        ("wide(false)", "wide", Some("false")),
        // `a` is not the start of `a_b`.
        ("wide(false)", "wid", None),
        ("Card(\"Plans", "body", None),
    ] {
        let value = at(PAGE, place, Some(input)).1;
        assert_eq!(value, text.map(|text| (input.to_owned(), text.to_owned())), "{input} at {place}");
    }
}

#[test]
fn the_code_ends_where_it_ends() {
    for (place, code) in [
        ("\"Hello\"", "\"Hello\""),
        ("Text(\"a", "Text(\"a {{b}}\", class: r#\"m-1\"#)"),
        ("title:", "title: \"Prices\""),
        ("on:", "on: move || a"),
        ("gap(2.0)", "gap(2.0)"),
        ("Card::new", "Card::new(\"Offers\")"),
        ("Length::percent", "Length::percent(50.0)"),
    ] {
        assert_eq!(at(PAGE, place, None).0, code, "{place}");
    }
    assert_eq!(at("let a = b + f(1, 2) + 3, c;", "b", None).0, "b + f(1, 2) + 3");
    assert_eq!(at("match kind { _ => 1 }", "kind", None).0, "kind");
}

#[test]
fn nothing_is_read_where_nothing_starts() {
    let ask = |source: &str, offset| read(source, &[Asked { offset, input: None, required: &[] }]);
    assert_eq!(ask("Text(\"a\")", 1), [None]);
    assert_eq!(ask("Text(\"a\")", 99), [None]);
    assert_eq!(ask("Text(\"open", 0), [None]);
}

/// What is typed is what is shown afterwards, and nothing else changes.
#[test]
fn typing_over_a_value_shows_what_was_typed() {
    for (place, input, typed, written) in [
        ("\"p-4", None, "p-6", "\"p-6\""),
        ("r#\"m-1", None, "say \"#", "r##\"say \"#\"##"),
        ("\"Hello\"", None, "{x} \"y\"", r#""{{x}} \"y\"""#),
        ("Text(\"{count}", None, "\"{left:>3}\" of {count + 1} {{all}}", r#"Text("\"{left:>3}\" of {count + 1} {{all}}")"#),
        ("z_index", None, "12", "z_index: 12"),
        ("size:", None, "Size::Small", "size: Size::Small"),
        ("gap(2.0)", None, "3.5", "gap(3.5)"),
        // Only a text has expressions in it.
        ("Card(\"Plans", Some("title"), "{x}", "Card(\"{x}\", wide: true, size: Size::Large)"),
        ("title:", Some("title"), "a\\b", r#"title: "a\\b""#),
        ("Card::new(", Some("title"), "{x}", "Card::new(\"{x}\")"),
        ("Card::new(", Some("wide"), "true", "Card::new(\"Offers\")"),
    ] {
        let offset = PAGE.find(place).unwrap();
        let path = std::path::Path::new("page.rs");
        let mut project = crate::Project::new();
        project.insert(path, PAGE);
        let edit = Edit::Type { input: input.map(str::to_owned), text: typed.into() };
        project.edit(path, offset, &["title".to_owned()], &edit).unwrap_or_else(|e| panic!("{place}: {e}"));
        let now = project.document(path).unwrap().text().to_owned();
        let (code, value) = {
            let required = ["title".to_owned()];
            let code = read(&now, &[Asked { offset, input, required: &required }]).remove(0).unwrap();
            (code.text, code.value.map(|v| v.text))
        };
        assert_eq!((code.as_str(), value.as_deref()), (written, Some(typed)), "{place}");
        project.undo();
        assert_eq!(project.document(path).unwrap().text(), PAGE);
    }
}

/// Without an expression it is a text like any other from then on.
#[test]
fn an_expression_can_go() {
    let offset = PAGE.find("Text(\"{count}").unwrap();
    let mut document = Document::new(PAGE);
    document.edit(offset, &[], &Edit::Type { input: None, text: "{{no}} items".into() }).unwrap();
    assert_value(document.text(), "Text(\"{{no}}", "text", "{no} items");
    document.edit(offset, &[], &Edit::Type { input: None, text: "{no} items".into() }).unwrap();
    assert_value(document.text(), "Text(\"{{no}}", "text", "{no} items");
}

#[test]
fn what_cannot_be_typed_there_is_refused() {
    let edit = |place: &str, text: &str| {
        let edit = Edit::Type { input: None, text: text.into() };
        Document::new(PAGE).edit(PAGE.find(place).unwrap(), &[], &edit).unwrap_err()
    };
    assert_eq!(edit("z_index", "1 +"), EditError::BadValue("1 +".into()));
    assert_eq!(edit("z_index", ""), EditError::BadValue(String::new()));
    for text in ["{", "{count", "count}", "{}", "{0}", "{1 +} items", "{let x = 1}"] {
        assert_eq!(edit("Text(\"{count}", text), EditError::BadValue(text.into()));
    }
    assert_eq!(edit("width:", "Length::AUTO"), EditError::NotLiteral("Length::percent(50.0)".into()));
}
