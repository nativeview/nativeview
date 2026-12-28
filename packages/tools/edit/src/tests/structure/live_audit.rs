//! Adversarial regression tests for `live_edits` & `LiveTemplate` structural diffing:
//! C1, C2, C3, C4, H2, H3, H7, M2, L1, L3.

use nativeview_style_live::{Code, LiveTemplate, TemplateOp, class_program};

use crate::{Document, Placement, live_edits};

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
fn c1_moving_compiled_slot_out_of_nested_view_block_requires_build() {
    let built = r#"fn page(show: bool) -> impl View {
    view! {
        Node {
            Text("Header")
            if show {
                Counter(test_id: "nested")
            }
        }
    }
}
"#;
    // Move `Counter` OUT of `if show { ... }` into the outer `Node` (both via Document::move_node
    // with tracked ElementId AND raw live_edits).
    let mut doc = Document::new(built);
    doc.built(1);
    doc.move_node(
        built.find("Counter(").unwrap(),
        built.find("Text(\"Header\")").unwrap(),
        Placement::Before,
    )
    .unwrap();
    let err = doc.live_edits_since(1).unwrap().unwrap_err();
    assert!(
        err.to_string().contains("across different view blocks"),
        "expected Opus F8 cross-block refusal, got: {err}"
    );
}

#[test]
fn c2_new_component_class_prop_compiles_with_class_program_not_expr_str() {
    let built = "fn page() -> impl View {\n    view! {\n        Node {\n            Text(\"Hi\")\n        }\n    }\n}\n";
    let now = "fn page() -> impl View {\n    view! {\n        Node {\n            Text(\"Hi\")\n            Badge(label: \"New\", class: \"p-4\")\n        }\n    }\n}\n";
    let edits = live_edits(built, now).unwrap();
    let tpl = find_template(&edits);
    let (_, class_expr) = tpl
        .props
        .iter()
        .find(|(k, _)| k == "class")
        .expect("NewComponent must include compiled `class` prop");
    assert_eq!(
        *class_expr,
        class_program("p-4").unwrap(),
        "NewComponent `class` must compile via class_program, not Expr::Str: {class_expr:?}"
    );

    // Invalid Tailwind class inside NewComponent `class:` must return NeedsBuild.
    let bad = built.replace(
        "            Text(\"Hi\")",
        "            Text(\"Hi\")\n            Badge(class: \"not-a-real-utility-xyz\")",
    );
    assert!(live_edits(built, &bad).is_err());
}

#[test]
fn c3_empty_view_blocks_and_top_level_single_expr_require_build() {
    // 1. Empty `view! {}` -> adding a node must require build (Slice 4B mounts no template).
    let empty_built = "fn p() {\n    view! {}\n}\n";
    let empty_now = "fn p() {\n    view! { Text(\"Hi\") }\n}\n";
    assert!(live_edits(empty_built, empty_now).is_err());

    // 2. Whitespace-only `view! {   }` -> adding a node must require build.
    let ws_built = "fn p() {\n    view! {   }\n}\n";
    assert!(live_edits(ws_built, empty_now).is_err());

    // 3. Empty `if` arm -> adding a node inside it must require build.
    let empty_arm_built =
        "fn p(b: bool) {\n    view! {\n        Node {\n            if b {}\n        }\n    }\n}\n";
    let empty_arm_now = "fn p(b: bool) {\n    view! {\n        Node {\n            if b { Text(\"Hi\") }\n        }\n    }\n}\n";
    assert!(live_edits(empty_arm_built, empty_arm_now).is_err());

    // 4. Top-level single unattributed `view! { {expr} }` -> structural edit requires build.
    let expr_built = "fn p(v: AnyView) {\n    view! { {v} }\n}\n";
    let expr_now = "fn p(v: AnyView) {\n    view! { Node { {v} } }\n}\n";
    assert!(live_edits(expr_built, expr_now).is_err());
}

#[test]
fn c4_node_with_attributed_children_cannot_steal_outer_slot_identities() {
    let built = r#"fn p() {
    view! {
        Node {
            Counter()
            Node {
                #[cfg(feature = "a")]
                Text("Cfg")
            }
        }
    }
}
"#;
    // If `push_now_node` descended into `Node { #[cfg(...)] Counter() }`, Pass 6 could match the
    // attributed inner `Counter()` to outer `Slot(0)` while dropping the outer slot.
    let now = r#"fn p() {
    view! {
        Node {
            Node {
                #[cfg(feature = "a")]
                Counter()
            }
        }
    }
}
"#;
    assert!(live_edits(built, now).is_err());
}

#[test]
fn h2_transform_and_is_group_match_slice_4b_template_validation() {
    let built =
        "fn p() {\n    view! {\n        Node {\n            Text(\"A\")\n        }\n    }\n}\n";

    // 1. `transform:` is unsupported in live templates -> NeedsBuild.
    let with_transform = built.replace(
        "Text(\"A\")",
        "Text(\"A\")\n            Node(transform: Transform2D::IDENTITY)",
    );
    assert!(live_edits(built, &with_transform).is_err());

    // 2. `is_group:` on `LeafNode` or `Text` -> NeedsBuild.
    let leaf_group = built.replace(
        "Text(\"A\")",
        "Text(\"A\")\n            LeafNode(is_group: true)",
    );
    assert!(live_edits(built, &leaf_group).is_err());
    let text_group = built.replace(
        "Text(\"A\")",
        "Text(\"A\")\n            Text(\"B\", is_group: true)",
    );
    assert!(live_edits(built, &text_group).is_err());

    // 3. Childless `Node(is_group: true)` emits `OpenNode` + `CloseNode` (NOT `Leaf`)!
    let node_group = built.replace(
        "Text(\"A\")",
        "Text(\"A\")\n            Node(is_group: true) {}",
    );
    let edits = live_edits(built, &node_group).unwrap();
    let tpl = find_template(&edits);
    assert!(
        matches!(
            tpl.ops.as_slice(),
            [
                TemplateOp::OpenNode { .. },
                TemplateOp::Keep(1),
                TemplateOp::OpenNode { props_len: 1, .. },
                TemplateOp::CloseNode,
                TemplateOp::CloseNode,
            ]
        ),
        "childless Node(is_group: true) must emit OpenNode+CloseNode, got: {:?}",
        tpl.ops
    );
}

#[test]
fn h3_benign_use_blocks_conflicts_fn_scoped_use_trailing_garbage_and_allows_rust2024_use_bound() {
    // 1. Duplicate conflicting import: `use other::Card;` already exists + adding `use nativeview_ui::Card;`.
    let built_conflict = "use other::Card;\nfn p() {\n    view! {\n        Node {\n            Text(\"A\")\n        }\n    }\n}\n";
    let now_conflict = "use other::Card;\nuse nativeview_ui::Card;\nfn p() {\n    view! {\n        Node {\n            Text(\"A\")\n            Card(title: \"X\")\n        }\n    }\n}\n";
    assert!(
        live_edits(built_conflict, now_conflict).is_err(),
        "conflicting duplicate import of `Card` must return NeedsBuild"
    );

    // 2. `use` added inside `fn` body -> NeedsBuild (only module-level `use` allowed).
    let built_fn =
        "fn p() {\n    view! {\n        Node {\n            Text(\"A\")\n        }\n    }\n}\n";
    let now_fn_use = "fn p() {\n    use nativeview_ui::Card;\n    view! {\n        Node {\n            Text(\"A\")\n            Card(title: \"X\")\n        }\n    }\n}\n";
    assert!(
        live_edits(built_fn, now_fn_use).is_err(),
        "fn-local `use` must return NeedsBuild"
    );

    // 3. Malformed `use` with trailing garbage tokens -> NeedsBuild.
    for bad in [
        "use nativeview_ui::Card bar;\n",
        "use nativeview_ui::Card as;\n",
        "use nativeview_ui::{Card} + 1;\n",
    ] {
        let now_bad = format!(
            "{bad}fn p() {{\n    view! {{\n        Node {{\n            Text(\"A\")\n            Card(title: \"X\")\n        }}\n    }}\n}}\n"
        );
        assert!(
            live_edits(built_fn, &now_bad).is_err(),
            "malformed use `{bad}` must return NeedsBuild"
        );
    }

    // 4. Rust 2024 `impl View + use<T>` must NOT be misparsed as a `use` item!
    let built_2024 = "fn p<T>() -> impl View + use<T> {\n    view! {\n        Node {\n            Text(\"A\")\n            Text(\"B\")\n        }\n    }\n}\n";
    let now_2024 = built_2024.replace(
        "            Text(\"A\")\n            Text(\"B\")",
        "            Text(\"B\")\n            Text(\"A\")",
    );
    let edits_2024 = live_edits(built_2024, &now_2024).unwrap();
    assert_eq!(edits_2024.len(), 1);
    assert!(matches!(edits_2024[0].code, Code::Template(_)));
}

#[test]
fn h7_non_kept_static_container_emits_no_phantom_style_edits_and_allows_adding_class() {
    let built = r#"fn p() {
    view! {
        Node(class: "") {
            Counter()
            Text("B")
        }
    }
}
"#;
    // Simultaneously swap children AND change static container header `class: ""` -> `class: "p-8"`.
    // The static container is emitted as a fresh synthetic `OpenNode`, so ZERO phantom `Code::Style`
    // edits should be emitted for its parked built header!
    let now = r#"fn p() {
    view! {
        Node(class: "p-8") {
            Text("B")
            Counter()
        }
    }
}
"#;
    let edits = live_edits(built, now).unwrap();
    assert_eq!(
        edits.len(),
        1,
        "expected ONLY Code::Template with zero phantom Code::Style edits: {edits:?}"
    );
    let tpl = find_template(&edits);
    assert!(
        tpl.styles.contains(&class_program("p-8").unwrap()),
        "synthetic OpenNode must compile class `p-8` into tpl.styles: {:?}",
        tpl.styles
    );
}

#[test]
fn m2_raw_wrap_of_slot_with_simultaneous_class_edit_refused_and_l1_l3_stay_clean() {
    // M2: Raw-text `live_edits` wrapping `Counter(class: "p-1")` in `Card { Counter(class: "p-8") }`
    // must still be caught as Opus F8 via `value_erased` matching!
    let built_m2 = "fn p() {\n    view! {\n        Node {\n            Counter(class: \"p-1\")\n        }\n    }\n}\n";
    let now_m2 = "fn p() {\n    view! {\n        Node {\n            Card {\n                Counter(class: \"p-8\")\n            }\n        }\n    }\n}\n";
    let err = live_edits(built_m2, now_m2).unwrap_err();
    assert!(
        err.to_string()
            .contains("cannot wrap existing compiled slot"),
        "expected Opus F8 refusal, got: {err}"
    );

    // L1: Two identical static siblings + unrelated sibling added -> both kept via `Keep(k)`,
    // NOT recreated as fresh `TemplateOp::Text`!
    let built_l1 = "fn p() {\n    view! {\n        Node {\n            Text(\"dup\")\n            Text(\"dup\")\n        }\n    }\n}\n";
    let now_l1 = "fn p() {\n    view! {\n        Node {\n            Text(\"dup\")\n            Text(\"dup\")\n            Text(\"new\")\n        }\n    }\n}\n";
    let edits_l1 = live_edits(built_l1, now_l1).unwrap();
    let tpl_l1 = find_template(&edits_l1);
    assert!(
        matches!(
            tpl_l1.ops.as_slice(),
            [
                TemplateOp::OpenNode { .. },
                TemplateOp::Keep(1),
                TemplateOp::Keep(2),
                TemplateOp::Text { .. },
                TemplateOp::CloseNode
            ]
        ),
        "identical static siblings should emit Keep(1), Keep(2): {:?}",
        tpl_l1.ops
    );

    // L3: Component generic whitespace difference (`::< i32 >` vs `::<i32>`) on a moved slot
    // stays Tier-1!
    let built_l3 = "fn p() {\n    view! {\n        Node {\n            List::<i32>(class: \"p-2\")\n            Text(\"A\")\n        }\n    }\n}\n";
    let now_l3 = "fn p() {\n    view! {\n        Node {\n            Text(\"A\")\n            List::< i32 >(class: \"p-4\")\n        }\n    }\n}\n";
    let edits_l3 = live_edits(built_l3, now_l3).unwrap();
    assert!(edits_l3.iter().any(|e| matches!(e.code, Code::Template(_))));
    assert!(
        edits_l3
            .iter()
            .any(|e| e.code == Code::Style(class_program("p-4").unwrap())),
        "expected updated class style inside moved generic component: {edits_l3:?}"
    );
}

#[test]
fn c4_adding_attrs_to_static_container_or_open_slot_node_or_children_requires_build() {
    // (a) Adding `#[cfg(test)]` to a child of a StaticContainer must return NeedsBuild
    //     (never silently drop children!).
    let built_static = "fn p() {\n    view! {\n        Node(class: \"p-2\") {\n            Text(\"A\")\n        }\n    }\n}\n";
    let now_static_child_attr = "fn p() {\n    view! {\n        Node(class: \"p-2\") {\n            #[cfg(test)]\n            Text(\"A\")\n        }\n    }\n}\n";
    assert!(
        live_edits(built_static, now_static_child_attr).is_err(),
        "adding #[cfg(test)] to StaticContainer child must require build"
    );

    // (b) Adding `#[cfg(test)]` onto the StaticContainer itself must return NeedsBuild!
    let now_static_self_attr = "fn p() {\n    view! {\n        #[cfg(test)]\n        Node(class: \"p-2\") {\n            Text(\"A\")\n        }\n    }\n}\n";
    assert!(
        live_edits(built_static, now_static_self_attr).is_err(),
        "adding #[cfg(test)] onto StaticContainer itself must require build"
    );

    // (c) Adding `#[cfg(test)]` to a child of an OpenSlotNode must return NeedsBuild!
    let built_open = "fn p() {\n    view! {\n        Node(test_id: \"box\") {\n            Text(\"A\")\n        }\n    }\n}\n";
    let now_open_child_attr = "fn p() {\n    view! {\n        Node(test_id: \"box\") {\n            #[cfg(test)]\n            Text(\"A\")\n        }\n    }\n}\n";
    assert!(
        live_edits(built_open, now_open_child_attr).is_err(),
        "adding #[cfg(test)] to OpenSlotNode child must require build"
    );

    // C1 polish: moving an attributed `#[cfg(test)] "bare"` TextLit out of an `if` arm directly
    // into the outer `view!` block exercises Pass 0's `span_was_compiled_slot` on `TextLit`!
    let built_attr_lit = "fn p(show: bool) {\n    view! {\n        Text(\"Top\")\n        if show {\n            #[cfg(test)]\n            \"bare\"\n        }\n    }\n}\n";
    let mut doc = Document::new(built_attr_lit);
    doc.built(1);
    doc.move_node(
        built_attr_lit.find("#[cfg(test)]").unwrap(),
        built_attr_lit.find("Text(\"Top\")").unwrap(),
        Placement::Before,
    )
    .unwrap();
    let err = doc.live_edits_since(1).unwrap().unwrap_err();
    assert!(
        err.to_string().contains("across different view blocks"),
        "expected cross-block refusal for attributed TextLit, got: {err}"
    );
}

#[test]
fn h3_duplicate_added_uses_double_comma_and_top_level_trailing_comma_require_build() {
    let built =
        "fn p() {\n    view! {\n        Node {\n            Text(\"A\")\n        }\n    }\n}\n";
    for bad_use in [
        "use a::Card;\nuse b::Card;\n",
        "use a::{Card, Card};\n",
        "use a::{Card,,};\n",
        "use a::Card,;\n",
    ] {
        let now = format!(
            "{bad_use}fn p() {{\n    view! {{\n        Node {{\n            Text(\"A\")\n            Card(title: \"X\")\n        }}\n    }}\n}}\n"
        );
        assert!(
            live_edits(built, &now).is_err(),
            "expected NeedsBuild for `{bad_use}`"
        );
    }

    // Valid single trailing comma inside braces `use nativeview_ui::{Card,};` stays Tier-1!
    let valid_trailing = "use nativeview_ui::{Card,};\nfn p() {\n    view! {\n        Node {\n            Text(\"A\")\n            Card(title: \"X\")\n        }\n    }\n}\n";
    assert!(live_edits(built, valid_trailing).is_ok());
}
