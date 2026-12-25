//! What each edit does to the source around it.

use std::path::Path;

use crate::{Document, Edit, EditError, Input, Project};

/// Edits at the first place that starts with `at`.
fn try_edit(source: &str, at: &str, required: &[&str], edit: &Edit) -> Result<String, EditError> {
    let offset = source.find(at).unwrap_or_else(|| panic!("no `{at}` in {source}"));
    let required: Vec<String> = required.iter().map(|r| (*r).to_owned()).collect();
    let path = Path::new("test.rs");
    let mut project = Project::new();
    project.insert(path, source);
    project.edit(path, offset, &required, edit)?;
    let edited = project.document(path).unwrap().text().to_owned();
    if edited != source {
        project.undo().expect("an edit can be undone");
        assert_eq!(project.document(path).unwrap().text(), source, "undo of {edit:?}");
        project.redo().expect("an undone edit can be made again");
        assert_eq!(project.document(path).unwrap().text(), edited, "redo of {edit:?}");
    }
    Ok(edited)
}

#[track_caller]
fn check(source: &str, at: &str, edit: &Edit, expected: &str) {
    assert_eq!(try_edit(source, at, &[], edit).as_deref(), Ok(expected));
}

fn classes(remove: &str, add: &str) -> Edit {
    let words = |text: &str| text.split_whitespace().map(str::to_owned).collect();
    Edit::Classes { remove: words(remove), add: words(add) }
}

fn set(name: &str, value: &str) -> Edit {
    Edit::Set { input: Input::Named(name.into()), value: value.into() }
}

#[test]
fn a_class_changes_where_it_stands() {
    for (before, remove, add, after) in [
        ("p-4 gap-2", "p-4", "p-6", "p-6 gap-2"),
        ("flex-row  p-4\tgap-2", "p-4", "p-6", "flex-row  p-6\tgap-2"),
        ("p-4 gap-2 m-1", "gap-2", "", "p-4 m-1"),
        ("p-4 gap-2 m-1", "p-4", "", "gap-2 m-1"),
        ("p-4 gap-2 m-1", "m-1", "", "p-4 gap-2"),
        ("p-4 gap-2 m-1", "p-4 gap-2 m-1", "", ""),
        ("p-4 gap-2 m-1", "p-4 gap-2 m-1", "p-1", "p-1"),
        ("p-4", "", "gap-2 m-1", "p-4 gap-2 m-1"),
        ("p-4 ", "", "gap-2", "p-4 gap-2 "),
        ("", "", "p-4", "p-4"),
        ("p-4 m-1", "m-1 p-4", "a b c", "b a c"),
        // The last one of two equal classes is the one that counts.
        ("p-4 hover:p-4 p-4", "p-4", "p-6", "p-4 hover:p-4 p-6"),
        ("p-4 p-4", "p-4 p-4", "", ""),
        ("p-4 gap-2 m-1", "p-4 gap-2", "", "m-1"),
        ("p-4 gap-2 m-1 z-1", "gap-2 m-1", "", "p-4 z-1"),
        ("p-4 gap-2 m-1 z-1", "p-4 m-1", "", "gap-2 z-1"),
        ("p-4 gap-2 m-1", "p-4 gap-2", "p-6", "p-6 m-1"),
        // Written over several lines, and with escapes.
        ("p-4 \\\n    gap-2", "gap-2", "", "p-4"),
        ("p-4 \\\n    gap-2", "p-4", "", "gap-2"),
        ("p-4 \\\r\n    gap-2 m-1", "gap-2", "gap-4", "p-4 \\\r\n    gap-4 m-1"),
        ("p-4\\ngap-2", "p-4", "p-6", "p-6\\ngap-2"),
        ("p-4\n    gap-2\n    ", "", "m-1", "p-4\n    gap-2 m-1\n    "),
    ] {
        let source = |c: &str| format!("fn f() {{ tw!(\"{c}\") }} // \"p-4\"");
        check(&source(before), "\"", &classes(remove, add), &source(after));
    }
}

#[test]
fn classes_are_found_from_the_argument_too() {
    let source = "view! { Node(class: \"p-4\") { \"p-4\" } }";
    check(source, "class:", &classes("p-4", "p-6"), "view! { Node(class: \"p-6\") { \"p-4\" } }");
}

#[test]
fn classes_that_do_not_fit_are_refused() {
    let source = "view! { Node(class: \"p-4\", style: pick(a)) }";
    let at = |place: &str, edit: &Edit| try_edit(source, place, &[], edit).unwrap_err();
    assert_eq!(at("\"p-4", &classes("p-5", "")), EditError::NoClass("p-5".into()));
    assert_eq!(at("\"p-4", &classes("p-4 p-4", "")), EditError::NoClass("p-4".into()));
    assert_eq!(at("style:", &classes("", "p-4")), EditError::NotLiteral("pick(a)".into()));
    for bad in ["", "a b", "a\"b", "{x}", "a\\", "p-4\0", "a\u{7f}"] {
        let edit = Edit::Classes { remove: Vec::new(), add: vec![bad.into()] };
        assert_eq!(at("\"p-4", &edit), EditError::BadClass(bad.into()));
    }
}

#[test]
fn a_string_with_an_expression_in_it_holds_no_classes() {
    let refused = try_edit("view! { Text(\"{count} items\") }", "Text", &[], &classes("items", "")).unwrap_err();
    assert_eq!(refused, EditError::NotLiteral("\"{count} items\"".into()));
}

#[test]
fn a_text_is_written_the_way_the_place_reads_it() {
    let text = |t: &str| Edit::Text(t.into());
    // In `view!`, a brace starts an expression.
    check("view! { Text(\"a\") }", "Text", &text("{b}"), "view! { Text(\"{{b}}\") }");
    check("view! { \"a\" }", "\"a\"", &text("say \"b\""), "view! { \"say \\\"b\\\"\" }");
    // Only in a text: an input of an element or a component is plain Rust.
    check("view! { Card(title: \"a\") }", "title", &text("{"), "view! { Card(title: \"{\") }");
    check("view! { if on { Text(\"a\") } else { \"b\" } }", "\"b\"", &text("}"), "view! { if on { Text(\"a\") } else { \"}}\" } }");
    // In plain Rust it does not, also not inside of an expression of `view!`.
    check("Text(\"a\")", "Text", &text("{b}"), "Text(\"{b}\")");
    check("view! { {Card::new(\"a\")} }", "Card", &text("{b}"), "view! { {Card::new(\"{b}\")} }");
    check("let raw = r#\"a\"#;", "r#", &text("b \"c\" \\ d"), "let raw = r#\"b \"c\" \\ d\"#;");
    check("let raw = r\"a\";", "r\"", &text("b \"c\""), "let raw = r#\"b \"c\"\"#;");
    let refused = try_edit("Text(title)", "Text", &[], &text("b")).unwrap_err();
    assert_eq!(refused, EditError::NotLiteral("title".into()));
    assert_eq!(refused.to_string(), "`title` is calculated, so it has to be changed in the code");
}

#[test]
fn an_input_is_replaced_or_added_like_the_others() {
    for (before, name, value, after) in [
        ("Card(a: 1)", "a", "2", "Card(a: 2)"),
        ("Card(a: 1, b: 2)", "c", "3", "Card(a: 1, b: 2, c: 3)"),
        ("Card(a: 1,)", "c", "3", "Card(a: 1, c: 3)"),
        ("Card()", "c", "3", "Card(c: 3)"),
        ("Card { \"x\" }", "c", "3", "Card(c: 3) { \"x\" }"),
        ("ui::Card::<u8>(a: 1) { \"x\" }", "c", "3", "ui::Card::<u8>(a: 1, c: 3) { \"x\" }"),
        ("Card(\"text\")", "c", "3", "Card(\"text\", c: 3)"),
        ("Card(a: f(1, 2), b: |x, y| x)", "b", "g", "Card(a: f(1, 2), b: g)"),
        // One per line, with and without a last comma, and with a comment that stays where it is.
        ("Card(\n        a: 1,\n    )", "c", "3", "Card(\n        a: 1,\n        c: 3,\n    )"),
        ("Card(\n        a: 1\n    )", "c", "3", "Card(\n        a: 1,\n        c: 3\n    )"),
        ("Card(\n        a: 1, // one\n    )", "c", "3", "Card(\n        a: 1, // one\n        c: 3,\n    )"),
        ("Card(\n        a: 1 // one\n    )", "c", "3", "Card(\n        a: 1, // one\n        c: 3\n    )"),
        ("Card(\n        a: 1)", "c", "3", "Card(\n        a: 1,\n        c: 3)"),
        ("Card(\n        a: 1,)", "c", "3", "Card(\n        a: 1,\n        c: 3,)"),
    ] {
        let source = |c: &str| format!("view! {{\n    Node {{\n    {c}\n    Card(a: 9) }} }}");
        let at = before.split(['(', ' ']).next().unwrap();
        check(&source(before), at, &set(name, value), &source(after));
    }
}

#[test]
fn a_line_ends_as_the_others_do() {
    let source = "view! {\r\n    Card(\r\n        a: 1,\r\n    )\r\n}";
    check(source, "Card", &set("b", "2"), "view! {\r\n    Card(\r\n        a: 1,\r\n        b: 2,\r\n    )\r\n}");
    let two = "view! {\r\n    Card(\r\n        a: 1,\r\n        b: 2,\r\n    )\r\n}";
    check(two, "Card", &Edit::Unset("b".into()), source);
}

/// Whatever is written into it, the string is still at its place.
#[test]
fn a_text_can_be_edited_again_at_the_same_place() {
    for literal in ["\"a\"", "r\"a\"", "r#\"a\"#"] {
        let mut document = Document::new(format!("let text = {literal};"));
        document.built(1);
        for text in ["b \"c\"", "\"#", "", "d\\", "e"] {
            let at = document.find(1, 1, 12).unwrap_or_else(|| panic!("{literal} is gone before `{text}`"));
            document.edit(at, &[], &Edit::Text(text.into())).unwrap();
            assert!(syn::parse_str::<syn::Stmt>(document.text()).is_ok(), "{}", document.text());
        }
    }
}

#[test]
fn an_input_that_is_taken_away_leaves_no_trace() {
    for (before, name, after) in [
        ("Card(a: 1, b: 2, c: 3)", "a", "Card(b: 2, c: 3)"),
        ("Card(a: 1, b: 2, c: 3)", "b", "Card(a: 1, c: 3)"),
        ("Card(a: 1, b: 2, c: 3)", "c", "Card(a: 1, b: 2)"),
        ("Card(a: 1)", "a", "Card()"),
        ("Card(a: 1,)", "a", "Card()"),
        ("Card(a: 1) { \"x\" }", "a", "Card { \"x\" }"),
        ("Card(\n        a: 1,\n        b: 2, // two\n        c: 3,\n    )", "b", "Card(\n        a: 1,\n        c: 3,\n    )"),
        ("Card(\n        // about a\n        a: 1,\n        b: 2\n    )", "b", "Card(\n        // about a\n        a: 1,\n    )"),
        ("Card(\n        a: 1, b: 2,\n    )", "a", "Card(\n        b: 2,\n    )"),
        ("Card(#[cfg(x)] a: 1, b: 2)", "a", "Card(b: 2)"),
        // A comment is not an argument.
        ("Card(a: 1, /* keep */ b: 2)", "b", "Card(a: 1 /* keep */ )"),
        ("Card(a: 1 /* keep */, b: 2)", "b", "Card(a: 1 /* keep */ )"),
        ("Card(a: 1, // keep\n        b: 2)", "b", "Card(a: 1 // keep\n        )"),
        ("Card(a: 1, /* keep */ b: 2)", "a", "Card( /* keep */ b: 2)"),
        ("Card(a: 1 /* keep */, b: 2)", "a", "Card( /* keep */ b: 2)"),
        ("Card(/* keep */ a: 1) { \"x\" }", "a", "Card(/* keep */ ) { \"x\" }"),
        ("Card(a: 1, /* keep */) { \"x\" }", "a", "Card( /* keep */) { \"x\" }"),
    ] {
        let source = |c: &str| format!("view! {{\n    Node {{\n    {c}\n    Card(a: 9) }} }}");
        check(&source(before), "Card", &Edit::Unset(name.into()), &source(after));
    }
    let missing = try_edit("view! { Card(a: 1) }", "Card", &[], &Edit::Unset("b".into())).unwrap_err();
    assert_eq!(missing, EditError::NoInput("b".into()));
}

#[test]
fn builders_are_edited_the_same_way() {
    let chain = "Card::builder()\n        .title(\"A\") // the title\n        .wide(true)\n        .build()";
    check(chain, "Card", &set("wide", "false"), &chain.replace("wide(true)", "wide(false)"));
    check(chain, "Card", &set("round", "true"), &chain.replace("builder()", "builder()\n        .round(true)"));
    check(chain, "Card", &Edit::Unset("wide".into()), &chain.replace("        .wide(true)\n", ""));
    check("Card::new(a).wide(true)", "Card", &Edit::Unset("wide".into()), "Card::new(a)");
    check("Card::new(a)", "Card", &set("wide", "true"), "Card::new(a).wide(true)");
    check("Card::new(a).wide(x).wide(y)", "Card", &set("wide", "z"), "Card::new(a).wide(x).wide(z)");
    check("Card::new(a).wide(x).b().wide(y)", "Card", &Edit::Unset("wide".into()), "Card::new(a).b()");
    // An input that every use has to give stands in `new`.
    let source = "Card::new(\"A\", make(1, 2)).wide(true)";
    let edited = try_edit(source, "Card", &["title", "body"], &set("body", "None"));
    assert_eq!(edited.as_deref(), Ok("Card::new(\"A\", None).wide(true)"));
    let missing = try_edit("Card::new(a)", "Card", &["title", "body"], &set("body", "None")).unwrap_err();
    assert_eq!(missing, EditError::NoInput("body".into()));
    // Or first in `view!`.
    let edited = try_edit("view! { Card(\"A\", wide: true) }", "Card", &["title"], &set("title", "\"B\""));
    assert_eq!(edited.as_deref(), Ok("view! { Card(\"B\", wide: true) }"));
    let edited = try_edit("view! { Card(title: \"A\") }", "Card", &["title"], &set("title", "\"B\""));
    assert_eq!(edited.as_deref(), Ok("view! { Card(title: \"B\") }"));
}

#[test]
fn a_builder_call_changes_its_argument() {
    let at = |index: usize, value: &str| Edit::Set { input: Input::At(index), value: value.into() };
    let source = "TypedStyle::new().padding(4.0).inset(1.0, f(2.0)) // padding(4.0)";
    check(source, "padding", &at(0, "6.5"), &source.replacen("4.0", "6.5", 1));
    check(source, "inset", &at(1, "-3.0"), &source.replace("f(2.0)", "-3.0"));
    let missing = try_edit(source, "padding", &[], &at(1, "1.0")).unwrap_err();
    assert_eq!(missing.to_string(), "`argument 1` is not given at this place");
    let value = Edit::Set { input: Input::Value, value: "false".into() };
    check("view! { Card(wide: a && b, c: 1) }", "wide", &value, "view! { Card(wide: false, c: 1) }");
    // A type is no value.
    assert_eq!(try_edit("fn f(wide: bool) {}", "wide", &[], &value), Err(EditError::NoCode));
}

#[test]
fn a_value_is_one_expression() {
    for good in ["1", "-1.5", "\"a, b\"", "Some(3)", "|x, y| x + y", "move || a.get()", "A { b: 1 }", "a::<B, C>()", "{ let a = 1; a }"] {
        let edited = try_edit("view! { Card(a: 1, b: 2) }", "Card", &[], &set("a", good));
        assert_eq!(edited, Ok(format!("view! {{ Card(a: {good}, b: 2) }}")), "{good}");
    }
    for bad in ["", " ", "1, 2", "1)", "(1", "\"a", "1; 2", "1 // one", "/* */ 1", "b: 1", "#[x] 1", "1,", "1 +", "1 2", "let", "Overflow::", "let a = 1", "fn f() {}"] {
        let refused = try_edit("view! { Card(a: 1) }", "Card", &[], &set("a", bad)).unwrap_err();
        assert_eq!(refused, EditError::BadValue(bad.into()), "{bad}");
    }
}

#[test]
fn an_edit_at_no_place_is_refused() {
    let source = "view! { Card(a: 1) }";
    let path = Path::new("test.rs");
    let mut project = Project::new();
    project.insert(path, source);
    for offset in [1, source.find('(').unwrap(), source.len(), source.len() + 5] {
        assert!(project.edit(path, offset, &[], &Edit::Unset("a".into())).is_err(), "{offset}");
    }
    let broken = Document::new("fn f() { \"open").edit(0, &[], &Edit::Text(String::new()));
    assert!(matches!(broken, Err(EditError::Syntax(_))), "{broken:?}");
    assert_eq!(project.document(path).unwrap().text(), source);
    assert_eq!(project.undo(), None);
}

#[test]
fn a_view_with_an_error_does_not_stop_edits_in_others() {
    let source = "view! { Card(a: ) } view! { Tile(a: 1) }";
    check(source, "Tile", &set("a", "2"), "view! { Card(a: ) } view! { Tile(a: 2) }");
    assert_eq!(try_edit(source, "Card", &[], &set("b", "2")), Err(EditError::NoCode));
}

#[test]
fn only_the_start_of_a_name_is_a_place() {
    let source = "view! { ui::Card(a: 1) } fn Card(a: u8) {} struct Card(u8);";
    for at in ["Card(a: 1)", "Card(a: u8)", "Card(u8)"] {
        assert_eq!(try_edit(source, at, &[], &set("b", "2")), Err(EditError::NoCode), "{at}");
    }
    check("view! { Card(size: Size(1)) }", "Size(", &set("b", "2"), "view! { Card(size: Size(1).b(2)) }");
}
