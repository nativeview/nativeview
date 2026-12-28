//! Exhaustive TDD suite for structural `Move`, `Wrap`, and `Unwrap` operations: cross-scope
//! capture guards, no-op moves, multiline raw strings, safety guards, unbraced `match` arms,
//! auto-imports, `ElementId` & `PlaceMove` tracking, and byte-exact Undo/Redo.

use std::path::Path;

use crate::{EditError, Placement, Project, plan_move, plan_unwrap, plan_wrap};

#[test]
fn move_reorders_preserves_multiline_raw_strings_and_duplicate_element_ids() {
    let src = r##"fn page() -> impl View {
    view! {
        Node(class: "flex-col") {
            Node(class: "p-2") {
                Text(r#"first
unindented raw line
end"#)
            }
            Text("Dup")
            Text("Dup")
        }
    }
}
"##;
    let path = Path::new("src/page.rs");
    let mut project = Project::new();
    project.insert(path, src);
    project.built(1);

    let first_dup = src.find(r#"Text("Dup")"#).unwrap();
    let second_dup = src.rfind(r#"Text("Dup")"#).unwrap();
    let id_dup1 = project
        .document(path)
        .unwrap()
        .element_at(first_dup)
        .unwrap();
    let id_dup2 = project
        .document(path)
        .unwrap()
        .element_at(second_dup)
        .unwrap();
    assert_ne!(id_dup1, id_dup2);

    // 1. Swap the two identical `Text("Dup")` siblings -> exact `MovedRange` swaps `ElementId`s!
    project
        .move_node(path, second_dup, first_dup, Placement::Before)
        .unwrap();
    let t1 = project.document(path).unwrap().text().to_owned();
    assert_eq!(
        project
            .document(path)
            .unwrap()
            .element_at(t1.find(r#"Text("Dup")"#).unwrap()),
        Some(id_dup2)
    );
    assert_eq!(
        project
            .document(path)
            .unwrap()
            .element_at(t1.rfind(r#"Text("Dup")"#).unwrap()),
        Some(id_dup1)
    );

    // Undo restores original duplicate identities!
    project.undo().unwrap();
    assert_eq!(project.document(path).unwrap().text(), src);
    assert_eq!(
        project.document(path).unwrap().element_at(first_dup),
        Some(id_dup1)
    );
    assert_eq!(
        project.document(path).unwrap().element_at(second_dup),
        Some(id_dup2)
    );

    // 2. Move the multiline raw-string `Text(r#"..."#)` OUT of its inner `Node` to after `Dup`:
    //    continuation line `unindented raw line` MUST stay untouched at column 1!
    let raw_text_off = src.find("Text(r#\"").unwrap();
    let raw_id = project
        .document(path)
        .unwrap()
        .element_at(raw_text_off)
        .unwrap();
    project
        .move_node(path, raw_text_off, second_dup, Placement::After)
        .unwrap();
    let t2 = project.document(path).unwrap().text().to_owned();
    assert!(
        t2.contains("Text(r#\"first\nunindented raw line\nend\"#)"),
        "raw string continuation lines must NEVER be re-indented:\n{t2}"
    );
    assert_eq!(
        project
            .document(path)
            .unwrap()
            .element_at(t2.find("Text(r#\"").unwrap()),
        Some(raw_id)
    );
    let moves = project
        .document(path)
        .unwrap()
        .place_moves_since(1)
        .unwrap();
    assert!(!moves.is_empty());
}

#[test]
fn move_rejects_invalid_targets_and_detects_noops() {
    let src = "\
#[component]
fn A() -> impl View {
    view! {
        Node {
            Node(class: \"box\") {
                Text(\"Inner\")
            }
            Text(\"Leaf\")
        }
    }
}

#[component]
fn B() -> impl View {
    view! {
        Node {
            Text(\"Other\")
        }
    }
}
";
    let box_off = src.find("Node(class: \"box\")").unwrap();
    let inner_off = src.find(r#"Text("Inner")"#).unwrap();
    let leaf_off = src.find(r#"Text("Leaf")"#).unwrap();
    let other_off = src.find(r#"Text("Other")"#).unwrap();

    // Self-move
    assert!(plan_move(src, box_off, box_off, Placement::After).is_err());
    // Ancestor into descendant
    assert!(plan_move(src, box_off, inner_off, Placement::Before).is_err());
    // Move into leaf
    assert!(plan_move(src, inner_off, leaf_off, Placement::InsideFirst).is_err());
    // Cross-component move
    let cross = plan_move(src, leaf_off, other_off, Placement::After).unwrap_err();
    assert!(
        cross
            .to_string()
            .contains("different functions or components")
    );

    // No-op moves return empty patch!
    let noop1 = plan_move(src, box_off, leaf_off, Placement::Before).unwrap();
    assert!(noop1.patch.is_empty());
    let noop2 = plan_move(src, leaf_off, box_off, Placement::After).unwrap();
    assert!(noop2.patch.is_empty());
    let root_off = src.find("Node {").unwrap();
    let noop3 = plan_move(src, box_off, root_off, Placement::InsideFirst).unwrap();
    assert!(noop3.patch.is_empty());
    let noop4 = plan_move(src, leaf_off, root_off, Placement::InsideLast).unwrap();
    assert!(noop4.patch.is_empty());
}

#[test]
fn move_cross_scope_capture_guard_refuses_bound_vars_and_allows_independent_nodes() {
    let src = "\
fn page(items: Vec<Item>, opt: Option<String>, state: State) -> impl View {
    view! {
        Node {
            Text(\"Dest\")
            for item in items {
                Text(\"{item.name}\")
                Text(\"StaticInFor\")
            }
            if let Some(title) = opt {
                Text(title)
            }
            match state {
                State::Ready(payload) => {
                    Text(payload)
                    Card(payload: \"literal_not_capture\")
                }
                _ => ()
            }
        }
    }
}
";
    let dest_off = src.find(r#"Text("Dest")"#).unwrap();

    // Refuses moving `Text("{item.name}")` out of `for item in items` naming `item`!
    let err_for = plan_move(
        src,
        src.find(r#"Text("{item.name}")"#).unwrap(),
        dest_off,
        Placement::After,
    )
    .unwrap_err();
    assert!(err_for.to_string().contains("`item`"), "{err_for}");

    // Allows moving `Text("StaticInFor")` out of `for` (no capture of `item`).
    let ok_static = plan_move(
        src,
        src.find(r#"Text("StaticInFor")"#).unwrap(),
        dest_off,
        Placement::After,
    );
    assert!(ok_static.is_ok(), "{ok_static:?}");

    // Refuses moving `Text(title)` out of `if let Some(title)` naming `title`!
    let err_if = plan_move(
        src,
        src.find("Text(title)").unwrap(),
        dest_off,
        Placement::After,
    )
    .unwrap_err();
    assert!(err_if.to_string().contains("`title`"), "{err_if}");

    // Refuses moving `Text(payload)` out of `match` arm naming `payload`!
    let err_match = plan_move(
        src,
        src.find("Text(payload)").unwrap(),
        dest_off,
        Placement::After,
    )
    .unwrap_err();
    assert!(err_match.to_string().contains("`payload`"), "{err_match}");

    // Allows moving `Card(payload: "literal_not_capture")` where `payload` is ONLY a prop label!
    let ok_label = plan_move(
        src,
        src.find("Card(payload:").unwrap(),
        dest_off,
        Placement::After,
    );
    assert!(
        ok_label.is_ok(),
        "prop label `payload:` must not trigger false positive: {ok_label:?}"
    );
}

#[test]
fn wrap_validates_wrapper_preserves_raw_strings_adds_import_and_tracks_element_id() {
    let src = r##"use nativeview_ui::Button;

#[component]
fn NoKids(title: String) -> impl View {
    view! { Text(title) }
}

fn page() -> impl View {
    view! {
        Node {
            #[cfg(feature = "x")]
            Text(r#"hello
raw line
end"#)
        }
    }
}
"##;
    let path = Path::new("src/page.rs");
    let mut project = Project::new();
    project.insert(path, src);

    let target_off = src.find("Text(r#\"").unwrap();
    let target_id = project
        .document(path)
        .unwrap()
        .element_at(target_off)
        .unwrap();

    // Refuses leaf wrapper (`Text`, `LeafNode`) and component without `children` prop (`NoKids`).
    assert!(plan_wrap(src, target_off, "Text", &[]).is_err());
    assert!(plan_wrap(src, target_off, "LeafNode", &[]).is_err());
    let err_nokids = plan_wrap(
        src,
        target_off,
        "NoKids",
        &[("title".into(), "\"x\".into()".into())],
    )
    .unwrap_err();
    assert!(
        err_nokids
            .to_string()
            .contains("does not accept `children`")
    );

    // Wraps in `Card(class: "p-4")` -> auto-imports `Card`, keeps `#[cfg]` inside wrapper,
    // keeps raw string continuation line unindented, and preserves `ElementId`!
    let applied = project
        .wrap_node(
            path,
            target_off,
            "Card",
            &[("class".into(), "\"p-4\"".into())],
        )
        .unwrap();
    let after = project.document(path).unwrap().text().to_owned();
    assert!(
        after.contains("use nativeview_ui::{Button, Card};"),
        "{after}"
    );
    assert!(
        after.contains(
            "Card(class: \"p-4\") {\n                #[cfg(feature = \"x\")]\n                Text(r#\"hello\nraw line\nend\"#)\n            }"
        ),
        "{after}"
    );
    let focus = applied.edit.new_focus_offset.unwrap();
    assert!(after[focus..].starts_with("Card(class: \"p-4\")"));
    assert_eq!(
        project
            .document(path)
            .unwrap()
            .element_at(after.find("Text(r#\"").unwrap()),
        Some(target_id)
    );

    // Undo restores exact original bytes & identity!
    project.undo().unwrap();
    assert_eq!(project.document(path).unwrap().text(), src);
    assert_eq!(
        project.document(path).unwrap().element_at(target_off),
        Some(target_id)
    );
}

#[test]
fn unwrap_enforces_safety_guards_preserves_comments_raw_strings_match_arms_and_element_ids() {
    let src = r##"fn page(flag: bool) -> impl View {
    view! {
        Node {
            Node(class: "p-4") {
                // keep inner comment
                Text(r#"line1
raw line
end"#)
                Text("Second")
            }
            Node(on_click: move || {}) {
                Text("HandlerChild")
            }
            Node(test_id: "box") {
                Text("IdChild")
            }
            Card {
                Text("CardChild")
            }
            Node {}
            match flag {
                true => Node(class: "m-2") {
                    Text("Arm1")
                    Text("Arm2")
                },
                false => (),
            }
        }
    }
}
"##;
    let path = Path::new("src/unwrap.rs");
    let mut project = Project::new();
    project.insert(path, src);

    // Refuses empty container, handler, test_id, non-primitive Card without `force`.
    assert!(matches!(
        plan_unwrap(src, src.find("Node {}").unwrap(), false),
        Err(EditError::Structure(ref m)) if m.contains("remove")
    ));
    assert!(plan_unwrap(src, src.find("Node(on_click").unwrap(), false).is_err());
    assert!(plan_unwrap(src, src.find("Node(test_id").unwrap(), false).is_err());
    assert!(plan_unwrap(src, src.find("Card {").unwrap(), false).is_err());
    // With `force = true`, Card unwraps cleanly!
    assert!(plan_unwrap(src, src.find("Card {").unwrap(), true).is_ok());

    // Plain `Node(class: "p-4")` unwraps without `force`, preserving inner comment, raw string,
    // and BOTH children's `ElementId`s!
    let c1_off = src.find("Text(r#\"").unwrap();
    let c2_off = src.find(r#"Text("Second")"#).unwrap();
    let id1 = project.document(path).unwrap().element_at(c1_off).unwrap();
    let id2 = project.document(path).unwrap().element_at(c2_off).unwrap();

    project
        .unwrap_node(path, src.find("Node(class: \"p-4\")").unwrap(), false)
        .unwrap();
    let after = project.document(path).unwrap().text().to_owned();
    assert!(
        after.contains(
            "            // keep inner comment\n            Text(r#\"line1\nraw line\nend\"#)\n            Text(\"Second\")"
        ),
        "{after}"
    );
    assert_eq!(
        project
            .document(path)
            .unwrap()
            .element_at(after.find("Text(r#\"").unwrap()),
        Some(id1)
    );
    assert_eq!(
        project
            .document(path)
            .unwrap()
            .element_at(after.find(r#"Text("Second")"#).unwrap()),
        Some(id2)
    );

    // Undo restores exact original bytes!
    project.undo().unwrap();
    assert_eq!(project.document(path).unwrap().text(), src);

    // Unwrapping container with 2 children in unbraced `match` arm keeps `{ ... }` braces valid!
    let arm_unwrap = plan_unwrap(src, src.find("Node(class: \"m-2\")").unwrap(), false).unwrap();
    let arm_after = arm_unwrap.patch.apply(src);
    assert!(
        arm_after.contains("true => {\n                    Text(\"Arm1\")\n                    Text(\"Arm2\")\n                },"),
        "{arm_after}"
    );
}
