//! What an app can show without a build, and what it is told.

use nativeview_style_live::{call_program, class_program, value_program, Code, Expr, Part};

use crate::{live_edits, LiveEdit};

fn edits(built: &str, now: &str) -> Vec<LiveEdit> {
    live_edits(built, now).unwrap_or_else(|e| panic!("{e}\n{built}\n{now}"))
}

/// Why `now` needs a build.
fn refused(built: &str, now: &str) -> String {
    assert_ne!(built, now);
    match live_edits(built, now) {
        Ok(edits) => panic!("{edits:?}\n{built}\n{now}"),
        Err(why) => why.to_string(),
    }
}

/// Line and column of the only `mark` in `text`.
fn at(text: &str, mark: &str) -> (u32, u32) {
    assert_eq!(text.matches(mark).count(), 1, "`{mark}` in `{text}`");
    let before = &text[..text.find(mark).unwrap()];
    let line = before.matches('\n').count();
    let column = before.rsplit('\n').next().unwrap().chars().count();
    (line as u32 + 1, column as u32 + 1)
}

fn edit(built: &str, mark: &str, code: Code) -> LiveEdit {
    let (line, column) = at(built, mark);
    LiveEdit { line, column, code }
}

fn class(built: &str, literal: &str, now: &str) -> LiveEdit {
    edit(built, literal, Code::Style(class_program(now).unwrap()))
}

fn value(built: &str, mark: &str, now: &str) -> LiveEdit {
    edit(built, mark, Code::Value(value_program(now).unwrap()))
}

/// `now` are the calls that stand where `call` was built.
fn call(built: &str, call: &str, now: &[&str]) -> LiveEdit {
    let mut code: Vec<Expr> = now.iter().map(|c| call_program(c).unwrap()).collect();
    edit(built, call, Code::Style(if code.len() == 1 { code.remove(0) } else { Expr::Block(code) }))
}

#[track_caller]
fn assert_edits(built: &str, now: &str, expected: &[LiveEdit]) {
    assert_eq!(edits(built, now), expected, "{now}");
}

#[test]
fn every_kind_of_class_string_is_found() {
    let built = r##"
use ä::tw;
const CARD: StyleSpec = tw!("p-1");
const LIST: StyleSpec = style::tw![r#"p-2"#];
recipe! {
    struct Chip {
        slots: { root },
        base: { root: "p-3" },
        variants: { big: bool { true => { root: "p-4" } } },
    }
}
fn page() -> impl View {
    view! {
        Node(class: "p-5") {
            if x { Text("ä", class: "p-6", id: "x-0") } else { {view! { Card(class: "p-7") }} }
        }
    }
}
"##;
    for n in 1..=7 {
        let quoted = if n == 2 { format!("r#\"p-{n}\"#") } else { format!("\"p-{n}\"") };
        let now = built.replace(&quoted, &quoted.replace("p-", "m-"));
        assert_edits(built, &now, &[class(built, &quoted, &format!("m-{n}"))]);
    }
    // All at once, with lines above that move them.
    let now = format!("// moved\n\n{}", built.replace("\"p-", "\"m-"));
    assert_eq!(edits(built, &now).len(), 7);
}

#[test]
fn any_other_string_needs_a_build() {
    let built = r#"fn f() { let a = Card { class: "p-1" }; view! { Card("p-2", title: "p-3") { {f("p-4")} } } }"#;
    for n in 1..=4 {
        assert_eq!(refused(built, &built.replace(&format!("p-{n}"), "p-9")), "`\"p-9\"` is new here");
    }
}

#[test]
fn text_in_a_macro_that_is_no_class_needs_a_build() {
    let built = r#"
macro_rules! chip { ($c:literal) => { tw!("p-1") }; }
recipe! {
    #[doc = "A chip"]
    #[cfg(feature = "chips")]
    struct Chip { slots: { root }, base: { root: "p-2" } }
}
"#;
    for text in ["\"p-1\"", "\"A chip\"", "\"chips\""] {
        assert_eq!(refused(built, &built.replace(text, "\"Another one\"")), "`\"Another one\"` is new here");
    }
    assert_edits(built, &built.replace("p-2", "p-3"), &[class(built, "\"p-2\"", "p-3")]);
}

/// The app has no place of a class that set nothing when it was built.
#[test]
fn the_first_class_of_an_element_needs_a_build() {
    for empty in ["", " \n "] {
        let built = format!("view! {{ Text(\"a\", class: \"{empty}\") }}");
        let now = built.replace(&format!("class: \"{empty}"), "class: \"p-4");
        assert_eq!(refused(&built, &now), format!("\"{empty}\" was empty"));
    }
    // The other way around it still has one.
    let built = "view! { Text(\"a\", class: \"p-4\") }";
    assert_edits(built, &built.replace("p-4", ""), &[class(built, "\"p-4\"", "")]);
}

#[test]
fn the_same_classes_written_in_another_way_are_no_edit() {
    let built = r#"view! { Text("a", class: "p-1") }"#;
    for now in [r##"view! { Text("a", class: r#"p-1"#) }"##, r#"view! { Text("a", class: "p\x2d1") }"#] {
        assert_edits(built, now, &[]);
    }
}

const CHAIN: &str = "
fn card() -> TypedStyle {
    TypedStyle::new()
        .padding(4.0)
        .gap(self.gap)
        // Why it is round.
        .radius(2.0)
        .on_state_with(InteractionState::HOVER, |p| p.opacity(0.5))
}
";

#[test]
fn a_call_with_another_value_is_an_edit_of_that_call() {
    let now = CHAIN.replace("padding(4.0)", "padding( 8.0 )").replace("opacity(0.5)", "opacity(0.6)");
    assert_edits(
        CHAIN,
        &now,
        &[
            call(CHAIN, "padding(4.0)", &["padding(8.0)"]),
            call(
                CHAIN,
                "on_state_with(InteractionState::HOVER, |p| p.opacity(0.5))",
                &["on_state_with(InteractionState::HOVER, |p| p.opacity(0.6))"],
            ),
        ],
    );
}

#[test]
fn a_style_can_start_in_other_ways() {
    for built in ["TypedStyle::default().padding(4.0)", "TypedStyle::row().padding(4.0)"] {
        assert_edits(built, &built.replace("4.0", "8.0"), &[call(built, "padding(4.0)", &["padding(8.0)"])]);
    }
    assert_eq!(refused("TypedStyle::row().gap(1.0)", "TypedStyle::col().gap(1.0)"), "`col` is new here");
}

#[test]
fn spaces_and_comments_between_calls_are_no_edit() {
    let now = CHAIN.replace("\n        .", ".").replace("// Why it is round.", "").replace("4.0", "/* px */ 4.0");
    assert_edits(CHAIN, &now, &[]);
}

#[test]
fn a_call_that_is_gone_sets_nothing() {
    let now = CHAIN.replace("\n        .radius(2.0)", "");
    assert_edits(CHAIN, &now, &[call(CHAIN, "radius(2.0)", &[])]);
    let now = CHAIN.replace("\n        .padding(4.0)", "").replace("\n        .radius(2.0)", "");
    assert_edits(CHAIN, &now, &[call(CHAIN, "padding(4.0)", &[]), call(CHAIN, "radius(2.0)", &[])]);
}

#[test]
fn a_new_call_belongs_to_one_that_is_there() {
    // Behind the one before it.
    let now = CHAIN.replace(".padding(4.0)", ".padding(4.0).width_px(1.0).height_px(2.0)");
    assert_edits(CHAIN, &now, &[call(CHAIN, "padding(4.0)", &["padding(4.0)", "width_px(1.0)", "height_px(2.0)"])]);
    // The one before is calculated, so in front of the one after it.
    let now = CHAIN.replace(".gap(self.gap)", ".gap(self.gap).width_px(1.0).height_px(2.0)");
    assert_edits(CHAIN, &now, &[call(CHAIN, "radius(2.0)", &["width_px(1.0)", "height_px(2.0)", "radius(2.0)"])]);
    // At the start, together with a change of the one it is put to.
    let now = CHAIN.replace(".padding(4.0)", ".width_px(1.0).padding(5.0)");
    assert_edits(CHAIN, &now, &[call(CHAIN, "padding(4.0)", &["width_px(1.0)", "padding(5.0)"])]);
    // In place of one that is gone.
    let now = CHAIN.replace(".radius(2.0)", ".width_px(1.0).height_px(2.0)");
    assert_edits(CHAIN, &now, &[call(CHAIN, "radius(2.0)", &["width_px(1.0)", "height_px(2.0)"])]);
}

#[test]
fn calls_that_changed_places_do_so_in_the_app() {
    let built = "TypedStyle::new().padding(4.0).padding_left(1.0)";
    let now = "TypedStyle::new().padding_left(1.0).padding(4.0)";
    // `padding_left` stays, and the other one is behind it now.
    assert_edits(built, now, &[
        call(built, "padding(4.0)", &[]),
        call(built, "padding_left(1.0)", &["padding_left(1.0)", "padding(4.0)"]),
    ]);
}

const PAGE: &str = r#"view! {
    Node(opacity: 0.5, width: Length::points(40.0), z_index: 1, test_id: "page") {
        "Hello"
        Text("Plans", font_size: 12.0)
        Text("{count} items of {total:.1}")
        Card(title: "Card", wide: true) { "Inside" }
        if on { "On" } else { Text("Off", display: Display::None) }
    }
}"#;

#[test]
fn a_text_is_shown_wherever_it_stands() {
    // A text belongs to its element, and one without an element to itself.
    for (built, now, place, text) in [
        ("\"Hello\"", "\"Hi {{you}}\"", "\"Hello\"", "Hi {you}"),
        ("\"Inside\"", "r#\"In \"side\"\"#", "\"Inside\"", "In \"side\""),
        ("\"On\"", "\"\"", "\"On\"", ""),
        ("\"Plans\"", "\"Größe\\n😀\"", "Text(\"Plans", "Größe\n😀"),
        ("\"Off\"", "\"Of\"", "Text(\"Off", "Of"),
    ] {
        let code = Code::Value(Expr::Str(text.into()));
        assert_edits(PAGE, &PAGE.replace(built, now), &[edit(PAGE, place, code)]);
    }
    // The same text, written in another way.
    assert_edits(PAGE, &PAGE.replace("\"Hello\"", "r\"Hello\""), &[]);
}

#[test]
fn a_text_with_expressions_keeps_those_of_the_build() {
    let str = |text: &str| Part::Str(text.into());
    let place = "Text(\"{count}";
    for (now, parts) in [
        ("{count} things of {total:.1}", vec![Part::Hole(0), str(" things of "), Part::Hole(1)]),
        ("{total:.1}: { count }", vec![Part::Hole(1), str(": "), Part::Hole(0)]),
        ("{count}{count}", vec![Part::Hole(0), Part::Hole(0)]),
        ("Nothing", vec![str("Nothing")]),
    ] {
        let now = PAGE.replace("{count} items of {total:.1}", now);
        assert_edits(PAGE, &now, &[edit(PAGE, place, Code::Text(parts))]);
    }
    for (now, why) in [
        ("{size} items", "`{size}` is new here"),
        ("{total}", "`{total}` is new here"),
        ("{total:.2}", "`{total}` is new here"),
    ] {
        assert_eq!(refused(PAGE, &PAGE.replace("{count} items of {total:.1}", now)), why);
    }
    // Each place keeps its own expression, and only what can be read again is shown again.
    let built = "view! { \"{next()} {next()} {total} {count.get()}\" }";
    let holes = |now: &str| {
        let now = built.replace("{next()} {next()} {total} {count.get()}", now);
        let edits = live_edits(built, &now).map_err(|why| why.to_string())?;
        let Code::Text(parts) = &edits[0].code else { panic!("{edits:?}") };
        Ok::<_, String>(parts.iter().filter_map(|p| if let Part::Hole(n) = p { Some(*n) } else { None }).collect::<Vec<_>>())
    };
    assert_eq!(holes("{next()}-{next()}"), Ok(vec![0, 1]));
    assert_eq!(holes("{total}{count.get()}{total}{count.get()}"), Ok(vec![2, 3, 2, 3]));
    assert_eq!(holes("{next()}{next()}{next()}"), Err("`{next()}` is new here".into()));
    let error = refused(PAGE, &PAGE.replace("Hello", "Hello {name}"));
    assert_eq!(error, "\"Hello {name}\" has an expression in it");
}

/// Only one of them is in the build, and both have the place of the element.
#[test]
fn a_text_that_depends_on_the_build_needs_one() {
    let built = "view! { Text(#[cfg(a)] \"A\", #[cfg(not(a))] \"B\") Text(#[cfg(a)] \"C\") }";
    for text in ["A", "B", "C"] {
        assert!(refused(built, &built.replace(&format!("\"{text}\""), "\"new\"")).contains("is new here"));
    }
}

#[test]
fn a_value_of_an_element_is_shown_at_its_name() {
    for (built, now, place) in [
        ("0.5", "0.25", "opacity"),
        ("Length::points(40.0)", "Length::AUTO", "width"),
        ("z_index: 1", "z_index: -1", "z_index"),
        ("z_index: 1", "z_index: Some(4)", "z_index"),
        ("z_index: 1", "z_index: None", "z_index"),
        ("\"page\"", "None", "test_id"),
        ("12.0", "14.5", "font_size"),
        ("Display::None", "Display::Flex", "display"),
        ("\"page\"", "\"start\"", "test_id"),
    ] {
        let value_now = now.rsplit(": ").next().unwrap();
        assert_edits(PAGE, &PAGE.replace(built, now), &[value(PAGE, place, value_now)]);
    }
    for (built, now, why) in [
        ("0.5", "half", "`half` needs a build"),
        ("0.5", "move || 0.5 * a.get()", "needs a build"),
        ("0.5", "1", "`1` is of another type"),
        ("0.5", "0.8f64", "`0.8f64` needs a build"),
        ("0.5", "Some(0.5)", "is of another type"),
        ("z_index: 1", "z_index: 3_000_000_000", "is of another type"),
        ("z_index: 1", "z_index: 2u8", "`2u8` needs a build"),
        ("z_index: 1", "z_index: Some(\"x\")", "is of another type"),
        ("z_index: 1", "z_index: Some(None)", "is of another type"),
        ("z_index: 1", "z_index: Some(2.0).unwrap()", "is of another type"),
        ("\"page\"", "Some(\"page\")", "is of another type"),
        ("Length::points(40.0)", "Dimension::Auto", "is of another type"),
        // An input of a component goes through the code of the component.
        ("wide: true", "wide: false", "`false` is new here"),
        ("\"Card\"", "\"Cards\"", "`\"Cards\"` is new here"),
        ("opacity: 0.5", "opacity: 0.5, height: Length::AUTO", "`height` is new here"),
        (", z_index: 1", "", "is new here"),
    ] {
        let error = refused(PAGE, &PAGE.replace(built, now));
        assert!(error.contains(why), "{now}: {error}");
    }
}

/// What was calculated in the build has no value at its place that could be replaced.
#[test]
fn a_calculated_value_stays_one_until_the_next_build() {
    let built = "view! { Node(opacity: half) }";
    assert_eq!(refused(built, &built.replace("half", "0.5")), "`half` needs a build");
}

#[test]
fn everything_is_shown_together() {
    let built = r#"view! { Text("Plans", class: "p-1", opacity: 0.5, style: TypedStyle::new().gap(1.0)) }"#;
    let now = r#"
        // Moved.
        view! {
            Text("Prices", class: "p-2", opacity: 1.0, style: TypedStyle::new().gap(2.0))
        }"#;
    assert_edits(built, now, &[
        edit(built, "Text", Code::Value(Expr::Str("Prices".into()))),
        class(built, "\"p-1\"", "p-2"),
        value(built, "opacity", "1.0"),
        call(built, "gap(1.0)", &["gap(2.0)"]),
    ]);
}

#[test]
fn what_the_app_cannot_do_needs_a_build() {
    let built = "view! { Text(\"a\", class: \"p-1\", style: TypedStyle::new().gap(gap)) }";
    for (from, to, why) in [
        ("class: \"p-1\", ", "", "`style` is new here"),
        ("TypedStyle::new().gap(gap)", "style", "`style` is new here"),
        ("class: \"p-1\"", "class: tw!(\"p-1\"), class: \"p-2\"", "`tw` is new here"),
        ("Text(", "Title(", "`Title` is new here"),
        (") }", ") Node() }", "`Node` is new here"),
        ("gap(gap)", "gap(gap + 1.0 - 2.0)", "`gap + 1.0 - 2.0` needs a build"),
        ("gap(gap)", "gap(size)", "`size` needs a build"),
        (".gap(gap)", ".gap(gap).padding(1.0)", "`padding(1.0)` was added"),
        ("p-1", "p-one", "p-one"),
        ("\"a\"", "\"a", "syntax error"),
    ] {
        let error = refused(built, &built.replace(from, to));
        assert!(error.contains(why), "{to}: {error}");
    }
    // Nothing is there yet that could take the first call.
    refused("TypedStyle::new()", "TypedStyle::new().gap(1.0)");
    assert_eq!(refused("fn a() {} fn b() {}", "fn a() {}"), "`fn` is gone");
}

/// The list is written by hand, and a value that is missing would need a build for no reason.
#[test]
fn every_value_that_an_element_writes_is_listed() {
    let node = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../core/view/src/node");
    let mut found: Vec<String> = Vec::new();
    for file in ["fast_lanes.rs", "anchor.rs", "class/mod.rs"] {
        let source = std::fs::read_to_string(node.join(file)).unwrap();
        for function in source.split("pub fn ").skip(1) {
            let body = function.split("pub fn ").next().unwrap_or_default();
            let name = body.split(['<', '(']).next().unwrap_or_default();
            // `anchor_scope_all()` and `group()` take no value.
            let takes_value = body.contains("mut self, ") || body.contains("mut self,\n");
            if body.contains("push_fast(") && takes_value {
                found.push(name.to_owned());
            }
        }
    }
    found.sort();
    found.retain(|name| name != "maintain_visible_content_position");
    let listed: Vec<&str> = crate::live::VALUES.iter().map(|(name, _)| *name).collect();
    assert_eq!(found, listed);
}

/// The calls that the app ends up with are those of the new source, whichever way they got there.
#[test]
fn edits_of_calls_add_up_to_the_new_source() {
    let built = "a TypedStyle::new().gap(1.0).padding(2.0) b tw!(\"p-1\") c TypedStyle::new().gap(3.0) d";
    let mut state = 7u32;
    let mut random = |n: u32| {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (state >> 16) % n
    };
    let calls = ["gap(1.0)", "gap(2.0)", "padding(2.0)", "padding(5.0)", "radius(1.0)", "opacity(0.5)"];
    for _ in 0..3_000 {
        let mut chain = || {
            let n = random(5);
            let calls: Vec<&str> = (0..n).map(|_| calls[random(6) as usize]).collect();
            calls
        };
        let (first, second) = (chain(), chain());
        let code = |calls: &[&str]| calls.iter().map(|c| format!(".{c}")).collect::<String>();
        let now = format!("a TypedStyle::new(){} b tw!(\"p-1\") c TypedStyle::new(){} d", code(&first), code(&second));
        let edits = edits(built, &now);
        // What stands at the built places, one after another, is what stands in the source.
        let shown = |was: &[&str], from: usize| -> Vec<Expr> {
            let mut from = from;
            let mut shown = Vec::new();
            for call in was {
                let offset = from + built[from..].find(call).unwrap();
                from = offset + call.len();
                match edits.iter().find(|e| e.column as usize == offset + 1).map(|e| &e.code) {
                    Some(Code::Style(Expr::Block(code))) => shown.extend(code.iter().cloned()),
                    Some(Code::Style(code)) => shown.push(code.clone()),
                    Some(other) => panic!("{other:?}"),
                    None => shown.push(call_program(call).unwrap()),
                }
            }
            shown
        };
        let expected = |calls: &[&str]| calls.iter().map(|c| call_program(c).unwrap()).collect::<Vec<_>>();
        assert_eq!(shown(&["gap(1.0)", "padding(2.0)"], 0), expected(&first), "{now}");
        assert_eq!(shown(&["gap(3.0)"], built.find(" c ").unwrap()), expected(&second), "{now}");
    }
}

#[test]
fn live_edits_columns_match_rustc_location_for_tabs_cjk_and_emoji() {
    struct StyleProbe;
    impl StyleProbe {
        fn new() -> Self {
            Self
        }
        #[track_caller]
        fn gap(self, _: f32) -> &'static core::panic::Location<'static> {
            core::panic::Location::caller()
        }
    }

    // "StyleProbe" and "TypedStyle" are both 10 ASCII chars, so replacing StyleProbe -> TypedStyle
    // preserves every exact line and column reported by rustc's `Location::caller()`.
    #[rustfmt::skip]
    let locs = [
	    StyleProbe::new().gap(1.0),
        /*中文*/ StyleProbe::new().gap(1.0),
        /*😀*/ StyleProbe::new().gap(1.0),
        /* 合計 + éé + é */ StyleProbe::new().gap(1.0),
    ];

    let src = include_str!("live.rs");
    let first = locs[0].line() as usize;
    let last = locs[locs.len() - 1].line() as usize;
    let lines: Vec<String> = src
        .lines()
        .enumerate()
        .map(|(idx, line)| {
            let n = idx + 1;
            if n == 1 {
                "fn probe() {".to_owned()
            } else if n == first - 1 {
                "let _ = [".to_owned()
            } else if (first..=last).contains(&n) {
                line.replace("StyleProbe", "TypedStyle")
            } else if n == last + 1 {
                "];".to_owned()
            } else if n == last + 2 {
                "}".to_owned()
            } else {
                String::new()
            }
        })
        .collect();
    let built = lines.join("\n");
    let now = built.replace(".gap(1.0)", ".gap(9.0)");
    let got = edits(&built, &now);
    let places: Vec<(u32, u32)> = got.iter().map(|e| (e.line, e.column)).collect();
    for loc in locs {
        assert!(
            places.contains(&(loc.line(), loc.column())),
            "expected live_edits to emit rustc Location {}:{}, got {:?}",
            loc.line(),
            loc.column(),
            places
        );
    }
}
