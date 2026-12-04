//! Unit tests for `nativeview-view-syntax`:
//! - Deterministic `AnchorKey` XXH64 hashing & cross-OS path normalization
//! - Full `view!` grammar (`Node`, `LeafNode`, `Text`, `Column`, `Button`, qualified paths,
//!   bare string literals, `{ expr }`, `if` / `if let` / `else if` / `else`, `match`,
//!   `for ... key ...` and static `for ...`)
//! - Nested static AST path numbering & collision freedom
//! - Tier-1 direct-root patchable allowlist classification
//! - String interpolation analyzer (static literals, reactive interpolations, local formatting).

use nativeview_view_syntax::{
    analyze_string_literal, compute_anchor_key, is_direct_root_patchable, parse_view_body,
    parse_view_with_anchors, scan_file_views, AnchorKey, IfCond, InterpClassification,
    InterpSlotKind, StringAnalysis, ViewArg, ViewNode,
};

#[test]
fn anchor_key_hashing_is_deterministic_normalized_and_non_zero() {
    let a = compute_anchor_key("examples/embed-card/src/lib.rs", 2, &[0, 1, 3]);
    let b = compute_anchor_key("./examples/embed-card/src/lib.rs", 2, &[0, 1, 3]);
    let c = compute_anchor_key(r".\examples\embed-card\src\lib.rs", 2, &[0, 1, 3]);
    let diff_ord = compute_anchor_key("examples/embed-card/src/lib.rs", 3, &[0, 1, 3]);
    let diff_path = compute_anchor_key("examples/embed-card/src/lib.rs", 2, &[0, 13]);
    let diff_file = compute_anchor_key("examples/embed-card/src/main.rs", 2, &[0, 1, 3]);

    assert_ne!(a, AnchorKey::NONE);
    assert_eq!(a, b);
    assert_eq!(a, c);
    assert_ne!(a, diff_ord);
    assert_ne!(a, diff_path, "[0, 1, 3] must never collide with [0, 13]");
    assert_ne!(a, diff_file);
}

#[test]
fn tier1_direct_root_patchable_allowlist_classifies_primitives_vs_composites() {
    for prim in ["Node", "LeafNode", "Text", "Pressable", "ScrollView", "Column", "Row"] {
        assert!(
            is_direct_root_patchable(prim),
            "{prim} must be Tier-1 direct-root patchable"
        );
    }
    for comp in ["Button", "Card", "Dialog", "Input", "Badge", "Tabs", "Modal"] {
        assert!(
            !is_direct_root_patchable(comp),
            "{comp} is a composite component and must fall back to Tier-2"
        );
    }

    let block = parse_view_with_anchors(
        r#"
            Column(style: s) {
                "bare literal"
                Text("Count: {count}")
                Button(label: "Save", on_press: move |_| save())
                ui::Column(style: s) { "qualified" }
            }
        "#,
        "src/app.rs",
        0,
    )
    .expect("valid view!");

    let ViewNode::Element(col) = &block.children[0] else {
        panic!("expected Column");
    };
    assert!(col.is_direct_root_patchable());
    let kids = &col.children.as_ref().expect("children").children;
    assert!(kids[0].is_direct_root_patchable(), "bare string literal is Tier-1 patchable");
    assert!(kids[1].is_direct_root_patchable(), "Text is Tier-1 patchable");
    assert!(!kids[2].is_direct_root_patchable(), "Button is Tier-2 composite");
    assert!(
        !kids[3].is_direct_root_patchable(),
        "path-qualified ui::Column must not be treated as unqualified primitive"
    );
}

#[test]
fn parses_elements_args_text_expr_and_all_control_flow_constructs() {
    let src = r#"
        Node(style: root_style, with: mod_a) {
            LeafNode(style: icon_style)
            Text("Count: {count}")
            "Static title"
            { dynamic_badge() }

            if ready {
                Row(style: row_s) {
                    Button(label: "Save", on_press: move |_| count.set(count.get() + 1))
                }
            } else if let Some(User { name, .. }) = current_user {
                Text("Hi {name}")
            } else {
                "Guest"
            }

            match status {
                Status::Idle => Text("Idle"),
                Status::Active(n) if n > 0 => {
                    Column {
                        Text("Active {n}")
                        "ok"
                    }
                }
                _ => LeafNode(style: empty_s),
            }

            for item in items.get() key |x| x.id {
                Row(style: item_s) {
                    Text("{item.title}")
                }
            }

            for step in 0..3 {
                "Step"
            }
        }
    "#;

    let block = parse_view_with_anchors(src, "src/panel.rs", 1).expect("parse complex view!");
    assert_eq!(block.children.len(), 1);
    let ViewNode::Element(root) = &block.children[0] else {
        panic!("expected Node");
    };
    assert_eq!(root.tag_name(), "Node");
    assert_eq!(root.path, vec![0]);
    assert_eq!(
        root.anchor,
        compute_anchor_key("src/panel.rs", 1, &[0])
    );

    let root_args = root.args.as_ref().expect("root args");
    assert_eq!(root_args.len(), 2);
    assert!(matches!(&root_args[0], ViewArg::Named { name, value, .. } if name == "style" && value.raw == "root_style"));
    assert!(matches!(&root_args[1], ViewArg::Named { name, value, .. } if name == "with" && value.raw == "mod_a"));

    let kids = &root.children.as_ref().expect("children").children;
    assert_eq!(kids.len(), 8);

    // 0: LeafNode
    assert_eq!(kids[0].path(), &[0, 0]);
    // 1: Text("Count: {count}")
    let ViewNode::Element(txt) = &kids[1] else {
        panic!("expected Text");
    };
    assert_eq!(txt.path, vec![0, 1]);
    let txt_args = txt.args.as_ref().expect("text args");
    assert!(matches!(&txt_args[0], ViewArg::Positional(e) if e.raw == "\"Count: {count}\""));
    // 2: "Static title"
    let ViewNode::TextLit(lit) = &kids[2] else {
        panic!("expected TextLit");
    };
    assert_eq!(lit.analysis.as_static(), Some("Static title"));
    assert_eq!(lit.path, vec![0, 2]);
    // 3: { dynamic_badge() }
    let ViewNode::Expr(expr) = &kids[3] else {
        panic!("expected Expr");
    };
    assert_eq!(expr.expr.raw, "dynamic_badge()");
    assert_eq!(expr.path, vec![0, 3]);

    // 4: if / else if let / else
    let ViewNode::If(if_node) = &kids[4] else {
        panic!("expected IfNode");
    };
    assert_eq!(if_node.path, vec![0, 4]);
    assert_eq!(if_node.branches.len(), 2);
    assert!(matches!(&if_node.branches[0].cond, IfCond::Expr(e) if e.raw == "ready"));
    assert_eq!(if_node.branches[0].body.children[0].path(), &[0, 4, 0, 0]);
    assert!(
        matches!(
            &if_node.branches[1].cond,
            IfCond::Let { pat, expr } if pat.raw == "Some(User { name, .. })" && expr.raw == "current_user"
        ),
        "got {:?}",
        if_node.branches[1].cond
    );
    assert_eq!(if_node.branches[1].body.children[0].path(), &[0, 4, 1, 0]);
    let else_body = if_node.else_branch.as_ref().expect("else branch");
    assert_eq!(else_body.children[0].path(), &[0, 4, 2, 0]);

    // 5: match with single-node arms, guarded braced arm, and wildcard
    let ViewNode::Match(m) = &kids[5] else {
        panic!("expected MatchNode");
    };
    assert_eq!(m.scrutinee.raw, "status");
    assert_eq!(m.arms.len(), 3);
    assert_eq!(m.arms[0].pat.raw, "Status::Idle");
    assert!(m.arms[0].guard.is_none());
    assert_eq!(m.arms[0].body.children[0].path(), &[0, 5, 0, 0]);
    assert_eq!(m.arms[1].pat.raw, "Status::Active(n)");
    assert_eq!(m.arms[1].guard.as_ref().expect("guard").raw, "n > 0");
    assert_eq!(m.arms[1].body.children[0].path(), &[0, 5, 1, 0]);
    assert_eq!(m.arms[2].pat.raw, "_");
    assert_eq!(m.arms[2].body.children[0].path(), &[0, 5, 2, 0]);

    // 6: keyed `for ... key |x| x.id`
    let ViewNode::For(f_keyed) = &kids[6] else {
        panic!("expected keyed ForNode");
    };
    assert_eq!(f_keyed.pat.raw, "item");
    assert_eq!(f_keyed.iter.raw, "items.get()");
    assert_eq!(f_keyed.key.as_ref().expect("key").raw, "|x| x.id");
    assert_eq!(f_keyed.body.children[0].path(), &[0, 6, 0, 0]);
    let ViewNode::Element(item_row) = &f_keyed.body.children[0] else {
        panic!("expected item Row");
    };
    assert_eq!(
        item_row.children.as_ref().expect("kids").children[0].path(),
        &[0, 6, 0, 0, 0]
    );

    // 7: unkeyed static `for`
    let ViewNode::For(f_static) = &kids[7] else {
        panic!("expected static ForNode");
    };
    assert_eq!(f_static.pat.raw, "step");
    assert_eq!(f_static.iter.raw, "0..3");
    assert!(f_static.key.is_none());
    assert_eq!(f_static.body.children[0].path(), &[0, 7, 0, 0]);
}

#[test]
fn for_loop_handles_braced_key_closure_and_method_named_key() {
    let block = parse_view_body(
        r#"
            for row in rows.key() {
                "A"
            }
            for row in rows key |r| { r.id } {
                "B"
            }
        "#,
    )
    .expect("valid for loops");

    let ViewNode::For(f0) = &block.children[0] else {
        panic!("expected For");
    };
    assert_eq!(f0.iter.raw, "rows.key()");
    assert!(f0.key.is_none(), "`.key()` method call must not be split as `key` clause");

    let ViewNode::For(f1) = &block.children[1] else {
        panic!("expected For");
    };
    assert_eq!(f1.iter.raw, "rows");
    assert_eq!(f1.key.as_ref().expect("key").raw, "|r| { r.id }");
    assert_eq!(f1.body.children.len(), 1);
}

#[test]
fn scan_file_views_assigns_monotonic_ordinals_including_nested_views() {
    let file_src = r#"
        fn header() -> impl View {
            // view! { "comment ignored" }
            let _s = "view! { \"string ignored\" }";
            view! {
                Row {
                    "Header"
                }
            }
        }

        fn body() -> impl View {
            view! {
                Dialog(content: move || view! { Text("Inside dialog") }) {
                    "Trigger"
                }
            }
        }
    "#;

    let calls = scan_file_views(file_src, "src/ui/page.rs").expect("scan file");
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0].ordinal, 0);
    assert_eq!(calls[1].ordinal, 1);
    assert_eq!(calls[2].ordinal, 2);

    let a0 = calls[0].root.children[0].anchor();
    let a1 = calls[1].root.children[0].anchor();
    let a2 = calls[2].root.children[0].anchor();
    assert_eq!(a0, compute_anchor_key("src/ui/page.rs", 0, &[0]));
    assert_eq!(a1, compute_anchor_key("src/ui/page.rs", 1, &[0]));
    assert_eq!(a2, compute_anchor_key("src/ui/page.rs", 2, &[0]));
    assert_ne!(a0, a1);
    assert_ne!(a1, a2);
}

#[test]
fn string_interpolation_analyzer_distinguishes_static_reactive_and_local_format() {
    // 1. Static literal (including escaped `{{` / `}}` and Rust escapes).
    let s1 = analyze_string_literal(r#""Hello\n{{world}}""#, false).expect("static");
    assert_eq!(s1, StringAnalysis::Static("Hello\n{world}".into()));
    assert_eq!(s1.classify_with_reactive(|_| true), InterpClassification::Static);

    // 2. Raw static literal.
    let s_raw = analyze_string_literal(r###"r#"Path: C:\nv"#"###, true).expect("raw static");
    assert_eq!(s_raw, StringAnalysis::Static(r"Path: C:\nv".into()));

    // 3. Reactive interpolation via known reactive handle identifier.
    let s2 = analyze_string_literal(r#""Count: {count:.2}""#, false).expect("interp");
    assert_eq!(
        s2.classify_with_reactive(|id| id == "count"),
        InterpClassification::Reactive
    );
    let dyn2 = s2.as_dynamic().expect("dynamic");
    let slots2: Vec<_> = dyn2.slots().collect();
    assert_eq!(slots2.len(), 1);
    assert_eq!(slots2[0].expr, "count");
    assert_eq!(slots2[0].format_spec.as_deref(), Some(".2"));
    assert_eq!(slots2[0].ident_root.as_deref(), Some("count"));
    assert_eq!(slots2[0].kind, InterpSlotKind::SimpleIdent);
    let (fmt2, args2) = dyn2.format_args_template();
    assert_eq!(fmt2, "Count: {:.2}");
    assert_eq!(args2, vec!["count"]);

    // 4. Reactive interpolation detected syntactically via `.get()` even without identifier table.
    let s3 = analyze_string_literal(r#""Items: {items.get().len()}""#, false).expect("get call");
    assert_eq!(
        s3.classify_with_reactive(|_| false),
        InterpClassification::Reactive
    );

    // 5. Local formatting (plain local `String` `base_id`, non-reactive).
    let s4 = analyze_string_literal(r#""{base_id}-panel-{Foo::BAR:?}""#, false).expect("local fmt");
    assert_eq!(
        s4.classify_with_reactive(|id| id == "count"),
        InterpClassification::LocalFormat
    );
    let dyn4 = s4.as_dynamic().expect("dynamic");
    let (fmt4, args4) = dyn4.format_args_template();
    assert_eq!(fmt4, "{}-panel-{:?}");
    assert_eq!(args4, vec!["base_id", "Foo::BAR"]);

    // 6. Malformed interpolation & invalid escapes fail cleanly.
    assert!(analyze_string_literal(r#""Unclosed {count""#, false).is_err());
    assert!(analyze_string_literal(r#""Stray } brace""#, false).is_err());
    assert!(analyze_string_literal(r#""Bad \q escape""#, false).is_err());
}
