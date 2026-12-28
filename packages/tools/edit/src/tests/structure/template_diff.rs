//! Exhaustive TDD suite for build-vs-current `LiveTemplate` structural diffing in `live_edits`
//! and `Document::live_edits_since`.

use std::path::Path;

use nativeview_style_live::{Code, Expr, LiveTemplate, TemplateOp, class_program};
use nativeview_view_syntax::{LexTables, parse_view_body, walk_template_block};

use crate::{Document, Placement, Project, live_edits};

fn find_template(edits: &[crate::LiveEdit]) -> &LiveTemplate {
    edits
        .iter()
        .find_map(|e| match &e.code {
            Code::Template(t) => Some(t),
            _ => None,
        })
        .unwrap_or_else(|| panic!("expected Code::Template in {edits:?}"))
}

#[test]
fn swap_wrap_unwrap_insert_remove_and_undo_back_to_built() {
    let built = r#"fn page() -> impl View {
    view! {
        Node(class: "flex-col") {
            Counter(test_id: "a")
            Counter(test_id: "b")
            Text("Footer", class: "text-xs")
        }
    }
}
"#;
    // Compute expected `built_hash` via Slice 4A `walk_template_block`!
    let body_start = built.find("Node(class:").unwrap();
    let body_end = built.rfind("\n    }").unwrap();
    let body = &built[body_start..body_end];
    let tables = LexTables::tokenize(body).unwrap();
    let plan = walk_template_block(&parse_view_body(body).unwrap(), &tables.lex(body)).unwrap();

    // 1. Swap Counter("a") & Counter("b"): `Slot(1), Slot(0), Keep(1)`.
    let swapped = built.replace(
        "            Counter(test_id: \"a\")\n            Counter(test_id: \"b\")",
        "            Counter(test_id: \"b\")\n            Counter(test_id: \"a\")",
    );
    let edits = live_edits(built, &swapped).unwrap();
    assert_eq!(edits.len(), 1);
    assert_eq!((edits[0].line, edits[0].column), (3, 9));
    let tpl = find_template(&edits);
    assert_eq!(tpl.built_hash, plan.built_hash);
    assert!(
        tpl.check_against_built(plan.built_hash, plan.slot_count, plan.static_count)
            .is_ok()
    );
    assert!(matches!(
        tpl.ops.as_slice(),
        [
            TemplateOp::OpenNode { .. },
            TemplateOp::Slot(1),
            TemplateOp::Slot(0),
            TemplateOp::Keep(1),
            TemplateOp::CloseNode
        ]
    ));

    // 2. Wrap Counter("a") inside `Node(class: "p-4")`:
    let wrapped = built.replace(
        "            Counter(test_id: \"a\")",
        "            Node(class: \"p-4\") {\n                Counter(test_id: \"a\")\n            }",
    );
    let wrap_edits = live_edits(built, &wrapped).unwrap();
    let wtpl = find_template(&wrap_edits);
    assert!(matches!(
        wtpl.ops.as_slice(),
        [
            TemplateOp::OpenNode { .. },
            TemplateOp::OpenNode { style: Some(_), .. },
            TemplateOp::Slot(0),
            TemplateOp::CloseNode,
            TemplateOp::Slot(1),
            TemplateOp::Keep(1),
            TemplateOp::CloseNode
        ]
    ));

    // 3. Unwrap outer `Node(class: "flex-col")`:
    let unwrapped = r#"fn page() -> impl View {
    view! {
        Counter(test_id: "a")
        Counter(test_id: "b")
        Text("Footer", class: "text-xs")
    }
}
"#;
    let unwrap_edits = live_edits(built, unwrapped).unwrap();
    let utpl = find_template(&unwrap_edits);
    assert_eq!(
        utpl.ops,
        vec![
            TemplateOp::Slot(0),
            TemplateOp::Slot(1),
            TemplateOp::Keep(1)
        ]
    );

    // 4. Insert `Text("Added", class: "p-2")` + `NewComponent` `Badge(label: "New", count: 3, active: true)` + remove `Counter("b")`:
    let edited = built
        .replace("            Counter(test_id: \"b\")\n", "")
        .replace(
            "            Text(\"Footer\", class: \"text-xs\")",
            "            Text(\"Footer\", class: \"text-xs\")\n            Text(\"Added\", class: \"p-2\")\n            Badge(label: \"New\", count: 3, active: true)",
        );
    let ins_edits = live_edits(built, &edited).unwrap();
    let itpl = find_template(&ins_edits);
    assert!(itpl.texts.contains(&"Added".to_owned()));
    assert!(itpl.ops.iter().any(|op| matches!(
        op,
        TemplateOp::NewComponent { name, props_len: 3, has_children: false, .. } if name == "Badge"
    )));
    assert!(!itpl.ops.contains(&TemplateOp::Slot(1)));

    // 5. Undo back to built emits empty edits!
    assert_eq!(live_edits(built, built).unwrap(), Vec::new());
}

#[test]
fn move_and_edit_class_or_value_simultaneously_emits_template_and_built_coord_value_edit() {
    let built = r#"fn page() -> impl View {
    view! {
        Node(opacity: 0.5, test_id: "root") {
            Text("First", class: "p-2")
            Text("Second", class: "p-4")
            Counter(class: "p-1")
        }
    }
}
"#;
    // Simultaneously:
    // - change root `OpenSlotNode`'s `opacity: 0.5` -> `0.9`
    // - swap `Text("First")` and `Text("Second")` AND change First's class `"p-2"` -> `"p-6"`
    // - move `Counter` to the top AND change its class `"p-1"` -> `"p-8"`!
    let now = r#"fn page() -> impl View {
    view! {
        Node(opacity: 0.9, test_id: "root") {
            Counter(class: "p-8")
            Text("Second", class: "p-4")
            Text("First", class: "p-6")
        }
    }
}
"#;
    let edits = live_edits(built, now).unwrap();
    let tpl = find_template(&edits);
    assert_eq!(
        tpl.ops,
        vec![
            TemplateOp::OpenSlotNode(0),
            TemplateOp::Slot(1),
            TemplateOp::Keep(1),
            TemplateOp::Keep(0),
            TemplateOp::CloseNode,
        ]
    );
    // Verify interior value edits are keyed at their BUILT `(line, col)` coordinates!
    assert!(
        edits
            .iter()
            .any(|e| e.line == 3 && e.code == Code::Value(Expr::Float(0.9))),
        "OpenSlotNode opacity edit must target built line 3: {edits:?}"
    );
    assert!(
        edits
            .iter()
            .any(|e| e.line == 4 && e.code == Code::Style(class_program("p-6").unwrap())),
        "moved Text(\"First\") class edit must target built line 4: {edits:?}"
    );
    assert!(
        edits
            .iter()
            .any(|e| e.line == 6 && e.code == Code::Style(class_program("p-8").unwrap())),
        "moved Counter class edit must target built line 6: {edits:?}"
    );
}

#[test]
fn nested_if_and_for_arm_structural_edit_emits_template_anchored_at_arm_block() {
    let built = r#"fn page(show: bool, items: Vec<i32>) -> impl View {
    view! {
        Node(class: "p-4") {
            if show {
                Text("Alpha")
                Text("Beta")
            }
            for item in items {
                Text("{item}")
                Text("Tag")
            }
        }
    }
}
"#;
    let now = r#"fn page(show: bool, items: Vec<i32>) -> impl View {
    view! {
        Node(class: "p-4") {
            if show {
                Text("Beta")
                Text("Alpha")
            }
            for item in items {
                Text("Tag")
                Text("{item}")
            }
        }
    }
}
"#;
    let edits = live_edits(built, now).unwrap();
    // Outer `Node(class: "p-4")` did NOT change structurally -> ONLY 2 inner `Code::Template`s!
    assert_eq!(
        edits.len(),
        2,
        "expected only the 2 nested arm templates: {edits:?}"
    );
    assert_eq!((edits[0].line, edits[0].column), (5, 17));
    assert_eq!((edits[1].line, edits[1].column), (9, 17));
    assert!(matches!(
        &edits[0].code,
        Code::Template(t) if t.ops == vec![TemplateOp::Keep(1), TemplateOp::Keep(0)]
    ));
    assert!(matches!(
        &edits[1].code,
        Code::Template(t) if t.ops == vec![TemplateOp::Keep(0), TemplateOp::Slot(0)]
    ));
}

#[test]
fn refuses_duplicate_slots_opus_f8_violations_new_exprs_and_extract_component() {
    let built = r#"fn page(show: bool, n: i32) -> impl View {
    view! {
        Node {
            Counter(count: n)
            if show {
                Text("Branch")
            }
        }
    }
}
"#;

    // 1. Duplicated slot -> NeedsBuild("slot duplicated")
    let dup = built.replace(
        "            Counter(count: n)",
        "            Counter(count: n)\n            Counter(count: n)",
    );
    let err_dup = live_edits(built, &dup).unwrap_err();
    assert!(err_dup.to_string().contains("slot duplicated"), "{err_dup}");

    // 2. Opus F8: wrapping existing compiled slot inside a non-primitive component `Card`!
    let wrap_comp = built.replace(
        "            Counter(count: n)",
        "            Card(title: \"Wrap\") {\n                Counter(count: n)\n            }",
    );
    let err_wrap = live_edits(built, &wrap_comp).unwrap_err();
    assert!(
        err_wrap
            .to_string()
            .contains("cannot wrap existing compiled slot"),
        "{err_wrap}"
    );

    // 3. Opus F8: moving a 0-prop compiled slot across different `ViewBlock`s (outer -> `if` arm)!
    let built_zero = r#"fn page(show: bool) -> impl View {
    view! {
        Node {
            Counter(test_id: "c1")
            if show {
                Text("InIf")
            }
        }
    }
}
"#;
    let moved_into_if = r#"fn page(show: bool) -> impl View {
    view! {
        Node {
            if show {
                Text("InIf")
                Counter(test_id: "c1")
            }
        }
    }
}
"#;
    let err_cross = live_edits(built_zero, moved_into_if).unwrap_err();
    assert!(
        err_cross
            .to_string()
            .contains("across different view blocks"),
        "{err_cross}"
    );

    // 4. New expression `{ n + 1 }` -> NeedsBuild
    let new_expr = built.replace(
        "            Counter(count: n)",
        "            Counter(count: n)\n            { n + 1 }",
    );
    assert!(live_edits(built, &new_expr).is_err());

    // 5. `ExtractComponent` adds a new `#[component]` outside `view!` -> NeedsBuild!
    let extracted = crate::plan_extract_component(
        built_zero,
        built_zero.find(r#"Text("InIf")"#).unwrap(),
        "BranchLabel",
    )
    .unwrap()
    .patch
    .apply(built_zero);
    assert!(live_edits(built_zero, &extracted).is_err());
}

#[test]
fn benign_use_import_for_new_component_stays_tier1_while_unrelated_use_needs_build() {
    let built = r#"use nativeview_ui::Button;

fn page() -> impl View {
    view! {
        Node {
            Button(label: "Save")
        }
    }
}
"#;
    // 1. Structural `Insert` of `Card(title: "Info")` extends `use nativeview_ui::{Button, Card};` -> Tier-1!
    let path = Path::new("src/page.rs");
    let mut project = Project::new();
    project.insert(path, built);
    project.built(1);
    project
        .insert_node(
            path,
            built.find("Button(").unwrap(),
            Placement::After,
            "Card",
            &[("title".into(), "\"Info\"".into())],
            None,
        )
        .unwrap();
    let now_ext = project.document(path).unwrap().text().to_owned();
    assert!(now_ext.contains("use nativeview_ui::{Button, Card};"));
    let edits = live_edits(built, &now_ext).unwrap();
    let tpl = find_template(&edits);
    assert!(tpl.ops.iter().any(|op| matches!(
        op,
        TemplateOp::NewComponent { name, .. } if name == "Card"
    )));

    // 2. Brand-new `use crate::widgets::Badge;` used solely as `NewComponent` -> Tier-1!
    let now_new_use = format!(
        "use crate::widgets::Badge;\n{}",
        built.replace(
            "            Button(label: \"Save\")",
            "            Button(label: \"Save\")\n            Badge(label: \"Hi\")"
        )
    );
    assert!(live_edits(built, &now_new_use).is_ok());

    // 3. Unrelated `use std::fmt::Debug;` -> NeedsBuild!
    let now_unrelated = format!("use std::fmt::Debug;\n{built}");
    assert!(live_edits(built, &now_unrelated).is_err());

    // 4. `use nativeview_ui::Card;` referenced outside `NewComponent` -> NeedsBuild!
    let now_used_outside = format!(
        "use nativeview_ui::Card;\nfn helper() {{ let _ = Card; }}\n{}",
        built.replace(
            "            Button(label: \"Save\")",
            "            Button(label: \"Save\")\n            Card(title: \"Info\")"
        )
    );
    assert!(live_edits(built, &now_used_outside).is_err());

    // 5. `Document::live_edits_since` swaps two byte-identical `Counter()` siblings with exact `Slot(1), Slot(0)`!
    let dup_built = "fn p() {\n    view! {\n        Node {\n            Counter()\n            Counter()\n        }\n    }\n}\n";
    let mut doc = Document::new(dup_built);
    doc.built(1);
    let c1 = dup_built.find("Counter()").unwrap();
    let c2 = dup_built.rfind("Counter()").unwrap();
    doc.move_node(c2, c1, Placement::Before).unwrap();
    let doc_edits = doc.live_edits_since(1).unwrap().unwrap();
    let dtpl = find_template(&doc_edits);
    assert!(matches!(
        dtpl.ops.as_slice(),
        [
            TemplateOp::OpenNode { .. },
            TemplateOp::Slot(1),
            TemplateOp::Slot(0),
            TemplateOp::CloseNode
        ]
    ));

    // 6. Glob `use`, aliased `use`, and `pub use` additions -> NeedsBuild!
    for bad_use in [
        "use nativeview_ui::*;\n",
        "use nativeview_ui::Card as C;\n",
        "pub use nativeview_ui::Card;\n",
    ] {
        let now_bad = format!(
            "{bad_use}{}",
            built.replace(
                "            Button(label: \"Save\")",
                "            Button(label: \"Save\")\n            Card(title: \"Info\")"
            )
        );
        assert!(
            live_edits(built, &now_bad).is_err(),
            "expected NeedsBuild for `{bad_use}`"
        );
    }
}

#[test]
fn wraps_zero_prop_slot_refused_and_new_component_with_static_children_plus_nested_match_and_component_children()
 {
    // 1. Wrapping a 0-prop stateful `Counter()` inside `Card { Counter() }` MUST return NeedsBuild
    //    both via `Document::wrap_node` and via raw text `live_edits`!
    let zero_built =
        "fn p() {\n    view! {\n        Node {\n            Counter()\n        }\n    }\n}\n";
    let mut doc = Document::new(zero_built);
    doc.built(1);
    doc.wrap_node(zero_built.find("Counter()").unwrap(), "Card", &[])
        .unwrap();
    let wrapped_src = doc.text().to_owned();
    assert!(
        doc.live_edits_since(1)
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("cannot wrap existing compiled slot")
    );
    assert!(
        live_edits(zero_built, &wrapped_src)
            .unwrap_err()
            .to_string()
            .contains("cannot wrap existing compiled slot")
    );

    // 2. Inserting a brand-new `Card(title: "New") { Text("Body") }` emits `NewComponent` + `CloseComponent`.
    let card_inserted = zero_built.replace(
        "            Counter()",
        "            Counter()\n            Card(title: \"New\") {\n                Text(\"Body\")\n            }",
    );
    let ins_edits = live_edits(zero_built, &card_inserted).unwrap();
    let itpl = find_template(&ins_edits);
    assert!(matches!(
        itpl.ops.as_slice(),
        [
            TemplateOp::OpenNode { .. },
            TemplateOp::Slot(0),
            TemplateOp::NewComponent { name, props_len: 1, has_children: true, .. },
            TemplateOp::Text { .. },
            TemplateOp::CloseComponent,
            TemplateOp::CloseNode
        ] if name == "Card"
    ));

    // 3. Nested `match` arm AND component `{ ... }` child `ViewBlock`s emit arm-anchored `Code::Template`!
    let nested_built = r#"fn p(mode: u8) {
    view! {
        Node {
            match mode {
                0 => {
                    Text("ZeroA")
                    Text("ZeroB")
                }
                _ => Text("Other"),
            }
            Card(title: "Box") {
                Text("Top")
                Text("Bot")
            }
        }
    }
}
"#;
    let nested_now = nested_built
        .replace(
            "                    Text(\"ZeroA\")\n                    Text(\"ZeroB\")",
            "                    Text(\"ZeroB\")\n                    Text(\"ZeroA\")",
        )
        .replace(
            "                Text(\"Top\")\n                Text(\"Bot\")",
            "                Text(\"Bot\")\n                Text(\"Top\")",
        );
    let nested_edits = live_edits(nested_built, &nested_now).unwrap();
    assert_eq!(nested_edits.len(), 2, "{nested_edits:?}");
    assert_eq!((nested_edits[0].line, nested_edits[0].column), (6, 21));
    assert_eq!((nested_edits[1].line, nested_edits[1].column), (12, 17));
}
