//! Exhaustive TDD suite for structural `Insert` and `Remove` operations across CRLF/LF, tabs vs
//! spaces, inline `{}` expansion, comments, `#[cfg]`, unbraced `match` arms, prop validation,
//! auto-imports, and byte-exact Undo/Redo + `ElementId` preservation.

use std::path::Path;

use crate::{EditError, Placement, Project, plan_insert, plan_remove};

#[test]
fn insert_before_after_and_inside_with_undo_redo_and_element_id_preservation() {
    let src = "\
fn page() -> impl View {
    view! {
        Node(class: \"flex-col\") {
            // keep above
            Text(\"First\") // keep inline
            Text(\"Second\")
        }
    }
}
";
    let path = Path::new("src/page.rs");
    let mut project = Project::new();
    project.insert(path, src);

    let first_off = src.find(r#"Text("First")"#).unwrap();
    let second_off = src.find(r#"Text("Second")"#).unwrap();
    let id_first = project
        .document(path)
        .unwrap()
        .element_at(first_off)
        .unwrap();
    let id_second = project
        .document(path)
        .unwrap()
        .element_at(second_off)
        .unwrap();

    // 1. Insert Before `Text("First")`
    let applied = project
        .insert_node(
            path,
            first_off,
            Placement::Before,
            "Text",
            &[("class".into(), "\"text-xs\"".into())],
            Some("Zero"),
        )
        .unwrap();
    let text1 = project.document(path).unwrap().text().to_owned();
    assert!(text1.contains("// keep above\n            Text(\"Zero\", class: \"text-xs\")\n            Text(\"First\") // keep inline"));
    assert_eq!(
        project
            .document(path)
            .unwrap()
            .element_at(text1.find(r#"Text("First")"#).unwrap()),
        Some(id_first)
    );
    assert_eq!(
        project
            .document(path)
            .unwrap()
            .element_at(text1.find(r#"Text("Second")"#).unwrap()),
        Some(id_second)
    );
    let focus1 = applied.edit.new_focus_offset.unwrap();
    assert!(text1[focus1..].starts_with(r#"Text("Zero""#));

    // 2. Insert After `Text("First")` (preserves `// keep inline` on First's line!)
    let first_off2 = text1.find(r#"Text("First")"#).unwrap();
    project
        .insert_node(
            path,
            first_off2,
            Placement::After,
            "LeafNode",
            &[("class".into(), "\"h-1\"".into())],
            None,
        )
        .unwrap();
    let text2 = project.document(path).unwrap().text().to_owned();
    assert!(
        text2.contains("Text(\"First\") // keep inline\n            LeafNode(class: \"h-1\")\n            Text(\"Second\")"),
        "trailing inline comment must stay on First's line:\n{text2}"
    );

    // 3. Undo both steps restores EXACT original bytes and ElementIds!
    project.undo().unwrap();
    assert_eq!(project.document(path).unwrap().text(), text1);
    project.undo().unwrap();
    assert_eq!(project.document(path).unwrap().text(), src);
    assert_eq!(
        project.document(path).unwrap().element_at(first_off),
        Some(id_first)
    );
    assert_eq!(
        project.document(path).unwrap().element_at(second_off),
        Some(id_second)
    );
}

#[test]
fn insert_expands_childless_node_empty_braces_and_inline_children_to_multiline() {
    // (a) Childless `Node(class: "p-4")` -> expands `{ ... }`.
    let src1 = "fn f() {\n    view! {\n        Node(class: \"p-4\")\n    }\n}\n";
    let edit1 = plan_insert(
        src1,
        src1.find("Node(").unwrap(),
        Placement::InsideFirst,
        "Text",
        &[],
        Some("Hi"),
    )
    .unwrap();
    assert_eq!(
        edit1.patch.apply(src1),
        "fn f() {\n    view! {\n        Node(class: \"p-4\") {\n            Text(\"Hi\")\n        }\n    }\n}\n"
    );

    // (b) Empty braces `Node {}` -> expands cleanly.
    let src2 = "fn f() {\n    view! {\n        Node {}\n    }\n}\n";
    let edit2 = plan_insert(
        src2,
        src2.find("Node").unwrap(),
        Placement::InsideLast,
        "Text",
        &[],
        Some("Hi"),
    )
    .unwrap();
    assert_eq!(
        edit2.patch.apply(src2),
        "fn f() {\n    view! {\n        Node {\n            Text(\"Hi\")\n        }\n    }\n}\n"
    );

    // (c) Inline `{ Child() }` -> expands cleanly to multiline AND preserves Child's ElementId!
    let src3 = "fn f() {\n    view! {\n        Node { Child() }\n    }\n}\n";
    let path = Path::new("src/f.rs");
    let mut project = Project::new();
    project.insert(path, src3);
    let child_id = project
        .document(path)
        .unwrap()
        .element_at(src3.find("Child()").unwrap())
        .unwrap();
    project
        .insert_node(
            path,
            src3.find("Node").unwrap(),
            Placement::InsideLast,
            "Text",
            &[],
            Some("B"),
        )
        .unwrap();
    let after = project.document(path).unwrap().text();
    assert_eq!(
        after,
        "fn f() {\n    view! {\n        Node {\n            Child()\n            Text(\"B\")\n        }\n    }\n}\n"
    );
    assert_eq!(
        project
            .document(path)
            .unwrap()
            .element_at(after.find("Child()").unwrap()),
        Some(child_id),
        "expanding inline container must preserve existing child's ElementId"
    );

    // (d) `InsideAt(1)` inserts between 2 children; `InsideAt(3)` fails out of bounds.
    let node_off = after.find("Node").unwrap();
    let mid = plan_insert(
        after,
        node_off,
        Placement::InsideAt(1),
        "LeafNode",
        &[],
        None,
    )
    .unwrap();
    let mid_src = mid.patch.apply(after);
    assert!(mid_src.contains("Child()\n            LeafNode()\n            Text(\"B\")"));
    let oob = plan_insert(
        after,
        node_off,
        Placement::InsideAt(3),
        "LeafNode",
        &[],
        None,
    );
    assert!(matches!(oob, Err(EditError::Structure(ref m)) if m.contains("out of bounds")));
}

#[test]
fn insert_validates_leaves_component_signatures_and_auto_imports() {
    let card_def = "\
#[component]
pub fn Badge(label: String, #[prop(default)] tone: u8) -> impl View {
    view! { Text(label) }
}
";
    let page_src = "\
use nativeview_ui::Button;

#[component]
fn Page() -> impl View {
    view! {
        Node {
            Text(\"Hello\")
            LeafNode()
            \"Bare\"
            Badge(label: \"ok\")
        }
    }
}
";
    let card_path = Path::new("src/badge.rs");
    let page_path = Path::new("src/page.rs");
    let mut project = Project::new();
    project.insert(card_path, card_def);
    project.insert(page_path, page_src);

    // Refuses Inside* on Text, LeafNode, TextLit, and childless component Badge!
    for needle in [r#"Text("Hello")"#, "LeafNode()", r#""Bare""#, "Badge("] {
        let off = page_src.find(needle).unwrap();
        let err = project
            .insert_node(page_path, off, Placement::InsideFirst, "Node", &[], None)
            .unwrap_err();
        assert!(
            matches!(err, EditError::Structure(_)),
            "expected leaf refusal for `{needle}`, got {err:?}"
        );
    }

    // Refuses unknown prop, missing required prop, and invalid expr syntax on Badge!
    let text_off = page_src.find(r#"Text("Hello")"#).unwrap();
    let err_missing = project
        .insert_node(page_path, text_off, Placement::After, "Badge", &[], None)
        .unwrap_err();
    assert!(
        err_missing
            .to_string()
            .contains("missing required prop `label`")
    );

    let err_unknown = project
        .insert_node(
            page_path,
            text_off,
            Placement::After,
            "Badge",
            &[
                ("label".into(), "\"x\"".into()),
                ("bogus".into(), "1".into()),
            ],
            None,
        )
        .unwrap_err();
    assert!(err_unknown.to_string().contains("unknown prop `bogus`"));

    let err_expr = project
        .insert_node(
            page_path,
            text_off,
            Placement::After,
            "Badge",
            &[("label".into(), "1 +".into())],
            None,
        )
        .unwrap_err();
    assert!(matches!(err_expr, EditError::BadValue(_)));

    // Inserting `Card` (known nativeview_ui component) extends `use nativeview_ui::Button;` -> `{Button, Card}`!
    let applied = project
        .insert_node(
            page_path,
            text_off,
            Placement::After,
            "Card",
            &[("class".into(), "\"p-4\"".into())],
            None,
        )
        .unwrap();
    let after_ui = project.document(page_path).unwrap().text().to_owned();
    assert!(
        after_ui.contains("use nativeview_ui::{Button, Card};"),
        "{after_ui}"
    );
    let focus = applied.edit.new_focus_offset.unwrap();
    assert!(
        after_ui[focus..].starts_with("Card(class: \"p-4\")"),
        "focus shifted for use import!"
    );

    // Inserting cross-file project component `Badge` adds `use crate::badge::Badge;`!
    let text_off2 = after_ui.find(r#"Text("Hello")"#).unwrap();
    project
        .insert_node(
            page_path,
            text_off2,
            Placement::Before,
            "Badge",
            &[("label".into(), "\"New\".into()".into())],
            None,
        )
        .unwrap();
    let after_proj = project.document(page_path).unwrap().text();
    assert!(
        after_proj.contains("use crate::badge::Badge;"),
        "{after_proj}"
    );
    assert!(
        after_proj.contains("Badge(label: \"New\".into())"),
        "{after_proj}"
    );
}

#[test]
fn insert_handles_unbraced_match_arm_cfg_attrs_crlf_tabs_and_separators() {
    // (a) Unbraced match arm -> braces arm & preserves target ElementId!
    let match_src = "\
fn f(x: bool) {
    view! {
        match x {
            true => Text(\"Yes\"),
            false => Text(\"No\"),
        }
    }
}
";
    let path = Path::new("src/m.rs");
    let mut project = Project::new();
    project.insert(path, match_src);
    let yes_off = match_src.find(r#"Text("Yes")"#).unwrap();
    let yes_id = project.document(path).unwrap().element_at(yes_off).unwrap();
    project
        .insert_node(
            path,
            yes_off,
            Placement::Before,
            "Text",
            &[],
            Some("Before"),
        )
        .unwrap();
    let after = project.document(path).unwrap().text();
    assert!(
        after.contains("true => {\n                Text(\"Before\")\n                Text(\"Yes\")\n            },"),
        "{after}"
    );
    assert_eq!(
        project
            .document(path)
            .unwrap()
            .element_at(after.find(r#"Text("Yes")"#).unwrap()),
        Some(yes_id)
    );

    // (b) Never splits `#[cfg(...)]` from target!
    let cfg_src = "\
fn f() {
    view! {
        Node {
            #[cfg(feature = \"a\")]
            Text(\"Gated\")
        }
    }
}
";
    let gated_tag_off = cfg_src.find(r#"Text("Gated")"#).unwrap();
    let ed = plan_insert(
        cfg_src,
        gated_tag_off,
        Placement::Before,
        "Text",
        &[],
        Some("Top"),
    )
    .unwrap();
    let res = ed.patch.apply(cfg_src);
    assert!(
        res.contains(
            "Text(\"Top\")\n            #[cfg(feature = \"a\")]\n            Text(\"Gated\")"
        ),
        "#[cfg] must remain attached to Text(\"Gated\"):\n{res}"
    );

    // (c) CRLF + tabs + comma separators preserved!
    let crlf_tabs = "fn f() {\r\n\tview! {\r\n\t\tNode {\r\n\t\t\tText(\"A\"),\r\n\t\t\tText(\"B\"),\r\n\t\t}\r\n\t}\r\n}\r\n";
    let ed_ct = plan_insert(
        crlf_tabs,
        crlf_tabs.find(r#"Text("A")"#).unwrap(),
        Placement::After,
        "Text",
        &[],
        Some("Mid"),
    )
    .unwrap();
    assert_eq!(
        ed_ct.patch.apply(crlf_tabs),
        "fn f() {\r\n\tview! {\r\n\t\tNode {\r\n\t\t\tText(\"A\"),\r\n\t\t\tText(\"Mid\"),\r\n\t\t\tText(\"B\"),\r\n\t\t}\r\n\t}\r\n}\r\n"
    );
}

#[test]
fn remove_handles_multiline_comments_inline_siblings_match_arm_cfg_and_undo() {
    // (a) Multiline with surrounding comments, `#[cfg]`, and trailing inline comment on another line.
    let src = "\
fn f() {
    view! {
        Node { // container comment
            // comment above
            #[cfg(test)]
            Text(\"DeleteMe\"),
            // comment below
            Text(\"Keep\") // keep comment
        }
    }
}
";
    let path = Path::new("src/rm.rs");
    let mut project = Project::new();
    project.insert(path, src);
    let del_off = src.find(r#"Text("DeleteMe")"#).unwrap();
    let del_id = project.document(path).unwrap().element_at(del_off).unwrap();
    let keep_id = project
        .document(path)
        .unwrap()
        .element_at(src.find(r#"Text("Keep")"#).unwrap())
        .unwrap();

    project.remove_node(path, del_off).unwrap();
    let after = project.document(path).unwrap().text();
    assert_eq!(
        after,
        "\
fn f() {
    view! {
        Node { // container comment
            // comment above
            // comment below
            Text(\"Keep\") // keep comment
        }
    }
}
"
    );
    assert_eq!(
        project
            .document(path)
            .unwrap()
            .element_at(after.find(r#"Text("Keep")"#).unwrap()),
        Some(keep_id)
    );

    // Undo restores exact bytes AND original `ElementId` of deleted node!
    project.undo().unwrap();
    assert_eq!(project.document(path).unwrap().text(), src);
    assert_eq!(
        project.document(path).unwrap().element_at(del_off),
        Some(del_id)
    );

    // (b) Inline siblings: removes ONLY the node + one separator, never the whole line!
    let inline1 = "view! { Node { A() B() } }";
    let r1 = plan_remove(inline1, inline1.find("A()").unwrap()).unwrap();
    assert_eq!(r1.patch.apply(inline1), "view! { Node { B() } }");
    let r2 = plan_remove(inline1, inline1.find("B()").unwrap()).unwrap();
    assert_eq!(r2.patch.apply(inline1), "view! { Node { A() } }");

    let inline2 = "view! { Node { A(), B() } }";
    let r3 = plan_remove(inline2, inline2.find("A()").unwrap()).unwrap();
    assert_eq!(r3.patch.apply(inline2), "view! { Node { B() } }");
    let r4 = plan_remove(inline2, inline2.find("B()").unwrap()).unwrap();
    assert_eq!(r4.patch.apply(inline2), "view! { Node { A() } }");

    // (c) Unbraced match arm: replaces with `()`!
    let arm_src = "view! { match x { true => Target(), false => Other() } }";
    let r5 = plan_remove(arm_src, arm_src.find("Target()").unwrap()).unwrap();
    assert_eq!(
        r5.patch.apply(arm_src),
        "view! { match x { true => (), false => Other() } }"
    );
}
