//! `rsx!` structure: control-flow heads, `dioxus-rsx` templates, native tags and targeting.

use super::super::patch::TypedRsxPatch;
use super::{assert_tier2_reason, diff_rsx_source, expect_patch, typed_patch};

fn component(body: &str) -> String {
    format!(
        "fn c(state: State, items: Vec<Item>, x: u8, on: bool) -> Element {{\n    rsx! {{\n        view {{\n            test_id: \"root\",\n            {body}\n        }}\n    }}\n}}\n"
    )
}

fn patch(old: &str, new: &str) -> TypedRsxPatch {
    typed_patch(old, new)
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("expected a typed patch"))
}

#[test]
fn pattern_and_head_literals_are_rust_not_rsx_text() {
    let heads = [
        "if let State { label: \"ready\", .. } = state { view { \"ok\" } }",
        "for Item { tag: \"ready\", .. } in items { view { \"ok\" } }",
        "if { let s = \"ready\"; s == x } { view { \"ok\" } }",
        "if match x { 1 => \"ready\" == \"a\", _ => false } { view { \"ok\" } }",
        "if let Some(a) = x && let P { q: \"ready\" } = state { view { \"ok\" } }",
        "if (S { a: \"ready\" }).ok() { view { \"ok\" } }",
        "if on { view { \"no\" } } else if let S { a: \"ready\" } = state { view { \"ok\" } }",
        "if if on { \"ready\" == x } else { false } { view { \"ok\" } }",
        "if if on { true } else if x { \"ready\" == x } else { false } { view { \"ok\" } }",
        "match if on { \"ready\" } else { \"b\" } { _ => rsx! { view { \"ok\" } } }",
    ];
    for head in heads {
        let base = component(head);
        assert_tier2_reason(
            &base,
            &base.replacen("\"ready\"", "\"steady\"", 1),
            "structural or logic edit",
        );
        let body_edit = base.replace("\"ok\"", "\"fine\"");
        if head.starts_with("match") {
            // Arms are Rust: their `rsx!` is a separate call with no static owner.
            assert_tier2_reason(&base, &body_edit, "without a static `test_id` owner");
            continue;
        }
        let msg = expect_patch(diff_rsx_source("c.rs", &base, &body_edit, 2));
        assert_eq!(
            msg.text_replacements,
            vec![("ok".into(), "fine".into())],
            "{head}"
        );
        assert_eq!(msg.target_test_id.as_deref(), Some("root"), "{head}");
    }
}

#[test]
fn templates_follow_dioxus_rsx_dfs_indices_and_take_one_parent_slot() {
    let base = component(
        "text { \"a\" } if on { text { \"b\" } } else { text { \"e\" } } for i in 0..2 { text { \"c\" } } Card { text { \"k\" } } rsx! { text { \"n\" } } { let v = 1; } text { \"d\" }",
    );
    let edited = ["a", "b", "e", "c", "k", "n", "d"]
        .iter()
        .fold(base.clone(), |src, t| {
            src.replace(&format!("\"{t}\""), &format!("\"{t}!\""))
        });
    let patch = patch(&base, &edited);
    let coords: Vec<_> = patch
        .text_changes
        .iter()
        .map(|c| {
            let t = c.target.template;
            (
                c.old.as_str(),
                (t.line, t.column, t.index),
                c.target.node_path.clone(),
            )
        })
        .collect();
    let nested_column = base
        .lines()
        .nth(4)
        .and_then(|l| l.find("rsx!"))
        .unwrap_or(0) as u32
        + 1;
    assert_eq!(
        coords,
        vec![
            ("a", (2, 5, 0), vec![0, 0, 0]),
            ("b", (2, 5, 1), vec![0, 0]),
            ("e", (2, 5, 2), vec![0, 0]),
            ("c", (2, 5, 3), vec![0, 0]),
            ("k", (2, 5, 4), vec![0, 0],),
            // A nested `rsx!` is its own call (`line!()` / `column!()` of its invocation).
            ("n", (5, nested_column, 0), vec![0, 0]),
            // `text "a"`, the if/else, the for, `Card`, the nested `rsx!` and the block: slot 6.
            ("d", (2, 5, 0), vec![0, 6, 0]),
        ]
    );
    assert!(
        patch
            .text_changes
            .iter()
            .all(|c| c.target.test_id.as_deref() == Some("root"))
    );
}

#[test]
fn only_native_tags_have_patchable_attributes_and_static_test_ids() {
    for element in [
        "my_card { padding: 8.0 }",
        "ui::view { test_id: \"v\", padding: 8.0 }",
        "Card { test_id: \"c\", padding: 8.0 }",
    ] {
        let base = component(element);
        assert_tier2_reason(
            &base,
            &base.replace("8.0", "9.0"),
            "structural or logic edit",
        );
    }
    // A component's `test_id` is a prop: text inside it belongs to the nearest native ancestor.
    let base = component("Card { test_id: \"card\", \"inside\" } view { view { \"deep\" } }");
    let edited = base
        .replace("\"inside\"", "\"in\"")
        .replace("\"deep\"", "\"deeper\"");
    let patch = patch(&base, &edited);
    let owners: Vec<_> = patch
        .text_changes
        .iter()
        .map(|c| c.target.test_id.as_deref())
        .collect();
    assert_eq!(owners, vec![Some("root"), Some("root")]);
    for tag in [
        "view",
        "div",
        "text",
        "span",
        "p",
        "a",
        "pressable",
        "button",
        "scrollview",
        "image",
        "textinput",
        "input",
    ] {
        let base = component(&format!("{tag} {{ test_id: \"t\", opacity: 1.0 }}"));
        let msg = expect_patch(diff_rsx_source(
            "c.rs",
            &base,
            &base.replace("1.0", "0.5"),
            2,
        ));
        assert_eq!(msg.target_test_id.as_deref(), Some("t"), "{tag}");
    }
}

#[test]
fn static_test_id_rules_match_debug_id() {
    // The last `test_id` alias wins, like `DebugId`.
    let base = component("view { test_id: \"a\", \"data-testid\": \"b\", padding: 1.0 }");
    let msg = expect_patch(diff_rsx_source(
        "c.rs",
        &base,
        &base.replace("1.0", "2.0"),
        2,
    ));
    assert_eq!(msg.target_test_id.as_deref(), Some("b"));
    // A dynamic or empty last value leaves the element without a static id...
    for own in [
        "test_id: \"a\", testID: name,",
        "test_id: \"row-{x}\",",
        "test_id: \"\",",
    ] {
        let base = component(&format!("view {{ {own} padding: 1.0, \"txt\" }}"));
        assert_tier2_reason(
            &base,
            &base.replace("1.0", "2.0"),
            "without a static `test_id` owner",
        );
        // ...and never shadows the static ancestor for text.
        let msg = expect_patch(diff_rsx_source(
            "c.rs",
            &base,
            &base.replace("\"txt\"", "\"t2\""),
            2,
        ));
        assert_eq!(msg.target_test_id.as_deref(), Some("root"), "{own}");
    }
}

#[test]
fn ambiguous_targets_rebuild() {
    let dup = component(
        "view { test_id: \"dup\", padding: 1.0 } view { test_id: \"dup\", padding: 1.0 }",
    );
    assert_tier2_reason(
        &dup,
        &dup.replacen("1.0", "2.0", 1),
        "duplicated `test_id` \"dup\"",
    );
    let same = component("text { \"Same\" } view { text { \"Same\" } }");
    assert_tier2_reason(
        &same,
        &same.replacen("\"Same\"", "\"Other\"", 1),
        "occurs more than once",
    );
    // Unique within its own owner even though the file repeats it elsewhere.
    let scoped = component("view { test_id: \"x\", \"Same\" } view { test_id: \"y\", \"Same\" }");
    let msg = expect_patch(diff_rsx_source(
        "c.rs",
        &scoped,
        &scoped.replacen("\"Same\"", "\"Other\"", 1),
        2,
    ));
    assert_eq!(msg.target_test_id.as_deref(), Some("x"));
    let orphan = "fn a() -> Element {\n    rsx! { view { \"Hi\" } }\n}\n";
    assert_tier2_reason(
        orphan,
        &orphan.replace("Hi", "Ho"),
        "without a static `test_id` owner",
    );
}

#[test]
fn attribute_reordering_or_renaming_is_structural() {
    let base = component("view { test_id: \"v\", padding: 8.0, gap: 4.0 }");
    assert_tier2_reason(
        &base,
        &base.replace("padding: 8.0, gap: 4.0", "gap: 4.0, padding: 8.0"),
        "structural or logic edit",
    );
    assert_tier2_reason(
        &base,
        &base.replace("gap: 4.0", "margin: 4.0"),
        "structural",
    );
    assert_tier2_reason(
        &base,
        &base.replace("test_id: \"v\"", "test_id: \"w\""),
        "structural",
    );
}
