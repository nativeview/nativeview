use crate::{component, is_literal, made_by_position, params, Param};

fn params_of(source: &str) -> Vec<Param> {
    params(source, source.find("Card").unwrap()).expect("a function")
}

#[test]
fn the_inputs_of_a_component_are_read() {
    let source = r#"
/// A card.
#[component]
pub fn Card<T: Into<Vec<(u8, u8)>>>(
    /// Shown on top.
    /// In one line.
    title: TextProp,
    items: HashMap<String, Vec<u8>>, // not documentation
    #[prop(default = Size::new(1, 2), into)]
    size: Size,
    #[prop(default)] wide: bool,
    #[prop(optional, strip_option)] mut note: Option<String>,
    #[prop(required, into)] id: String,
    on_press: impl Fn(u8, u8) -> bool + 'static,
    children: AnyView,
) -> impl View {}
"#;
    let params = params_of(source);
    let names: Vec<(&str, &str, bool)> =
        params.iter().map(|p| (p.name.as_str(), p.ty.as_str(), p.optional)).collect();
    assert_eq!(
        names,
        [
            ("title", "TextProp", false),
            ("items", "HashMap<String, Vec<u8>>", false),
            ("size", "Size", true),
            ("wide", "bool", true),
            ("note", "Option<String>", true),
            ("id", "String", false),
            ("on_press", "impl Fn(u8, u8) -> bool + 'static", false),
            ("children", "AnyView", true),
        ]
    );
    assert_eq!(params[0].doc, "Shown on top.\nIn one line.");
    assert_eq!(params[1].doc, "");
    assert_eq!(params[2].default.as_deref(), Some("Size::new(1, 2)"));
    assert_eq!(params[3].default, None);
}

#[test]
fn a_default_may_have_any_expression_in_it() {
    let source = "fn Card(#[prop(default = A < B, into)] a: bool, #[prop(default = f::<u8, u8>(1, 2), optional)] b: u8) {}";
    let params = params_of(source);
    assert_eq!(params[0].default.as_deref(), Some("A < B"));
    assert_eq!(params[1].default.as_deref(), Some("f::<u8, u8>(1, 2)"));
    assert_eq!((params.len(), params[1].name.as_str()), (2, "b"));
}

#[test]
fn a_component_without_inputs_has_none() {
    assert_eq!(params_of("fn Card() -> impl View {}"), []);
    assert_eq!(params_of("fn Card<F: Fn(u8) -> bool>(f: F) {}")[0].ty, "F");
    assert_eq!(params("struct Card(u8);", 7), None);
    assert_eq!(params("fn Card(a: u8) {}", 4), None);
    assert_eq!(params("fn Card(", 3), None);
    // Somebody is typing.
    for source in ["fn Card(#)", "fn Card(#x)", "fn Card(#[)", "fn Card(#[prop(default =)] a: u8)", "fn Card(#[prop(default"] {
        let _ = params(source, 3);
    }
    assert_eq!(params_of("fn Card(#, a: u8) {}").len(), 1);
}

#[test]
fn a_component_is_found_by_its_name() {
    let source = "fn Tile() {} #[component] #[allow(x)] pub(crate) fn Card() {} #[component] fn Tile() {} #[component]";
    assert_eq!(component(source, "Card"), source.find("Card"));
    assert_eq!(component(source, "Tile"), source.rfind("Tile"));
    assert_eq!(component(source, "Row"), None);
}

#[test]
fn an_input_that_may_be_given_by_position_is_noticed() {
    for (source, name) in [
        ("ui::Card::new(\"a\")", Some("Card")),
        ("view! { ui::Card(\"a\", wide: true) }", Some("Card")),
        ("view! { Card(title: \"a\") }", None),
        ("view! { Card(\"a\", title: \"b\") }", None),
        ("Card::new(\"a\").title(\"b\")", None),
        ("Card::new()", None),
        ("Card::builder().wide(true)", None),
        ("make(\"a\")", None),
    ] {
        let at = source.find("ui::").or_else(|| source.find("Card")).unwrap_or(0);
        assert_eq!(made_by_position(source, at, "title").as_deref(), name, "{source}");
    }
}

#[test]
fn literals_are_told_from_calculations() {
    for literal in ["1", "-1.5", "0x1f", "1_000u32", "\"a\"", "r#\"a\"#", "true", "false"] {
        assert!(is_literal(literal), "{literal}");
    }
    for code in ["", "-", "a", "-true", "-\"a\"", "1 + 1", "f()", "Size::Large", "'a'", "\"open"] {
        assert!(!is_literal(code), "{code}");
    }
}
