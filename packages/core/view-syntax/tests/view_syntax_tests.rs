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
    parse_view_with_anchors, scan_file_views, scan_lex_views, unescape_rust_string,
    workspace_rel_file, AnchorKey, IfCond, InterpClassification, InterpSlotKind, LexTables, LineCol,
    StringAnalysis, Tok, ViewArg, ViewNode,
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
    for prim in ["Node", "LeafNode", "Text"] {
        assert!(
            is_direct_root_patchable(prim),
            "{prim} must be Tier-1 direct-root patchable"
        );
    }
    for comp in [
        "Button", "Card", "Dialog", "Input", "Badge", "Tabs", "Modal", "Row", "Col", "Column",
        "Pressable", "ScrollView",
    ] {
        assert!(
            !is_direct_root_patchable(comp),
            "{comp} is a composite component and must fall back to Tier-2"
        );
    }

    let block = parse_view_with_anchors(
        r#"
            Node(style: s) {
                "bare literal"
                Text("Count: {count}")
                Button(label: "Save", on_press: move |_| save())
                ui::Node(style: s) { "qualified" }
            }
        "#,
        "src/app.rs",
        0,
    )
    .expect("valid view!");

    let ViewNode::Element(col) = &block.children[0] else {
        panic!("expected Node");
    };
    assert!(col.is_direct_root_patchable());
    let kids = &col.children.as_ref().expect("children").children;
    assert!(kids[0].is_direct_root_patchable(), "bare string literal is Tier-1 patchable");
    assert!(kids[1].is_direct_root_patchable(), "Text is Tier-1 patchable");
    assert!(!kids[2].is_direct_root_patchable(), "Button is Tier-2 composite");
    assert!(
        !kids[3].is_direct_root_patchable(),
        "path-qualified ui::Node must not be treated as unqualified primitive"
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
    assert!(matches!(&txt_args[0], ViewArg::Positional { value, .. } if value.raw == "\"Count: {count}\""));
    assert!(txt.text_literal().is_some_and(|a| !a.is_static()));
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

    let r0 = calls[0].body.as_ref().expect("call 0 ok");
    let r1 = calls[1].body.as_ref().expect("call 1 ok");
    let r2 = calls[2].body.as_ref().expect("call 2 ok");
    let a0 = r0.children[0].anchor();
    let a1 = r1.children[0].anchor();
    let a2 = r2.children[0].anchor();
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

#[test]
fn element_args_preserve_multi_param_closures_and_turbofish_generics() {
    let block = parse_view_body(
        r#"
            Button(
                on_press: move |x, y| handle(x, y),
                on_hover: |a: i32, b: Result<i32, String>| check(a, b),
                empty_cb: || ping(),
                flags: A | B,
                sig: Signal::<i32, SyncStorage>::new(0),
                complex: make::<Vec<Result<A, B>>, fn(X) -> Y>(),
                label: "Save",
            )
        "#,
    )
    .expect("valid element args");

    let ViewNode::Element(btn) = &block.children[0] else {
        panic!("expected Button");
    };
    let args = btn.args.as_ref().expect("args");
    assert_eq!(args.len(), 7);
    assert!(matches!(&args[0], ViewArg::Named { name, value, .. } if name == "on_press" && value.raw == "move |x, y| handle(x, y)"));
    assert!(matches!(&args[1], ViewArg::Named { name, value, .. } if name == "on_hover" && value.raw == "|a: i32, b: Result<i32, String>| check(a, b)"));
    assert!(matches!(&args[2], ViewArg::Named { name, value, .. } if name == "empty_cb" && value.raw == "|| ping()"));
    assert!(matches!(&args[3], ViewArg::Named { name, value, .. } if name == "flags" && value.raw == "A | B"));
    assert!(matches!(&args[4], ViewArg::Named { name, value, .. } if name == "sig" && value.raw == "Signal::<i32, SyncStorage>::new(0)"));
    assert!(matches!(&args[5], ViewArg::Named { name, value, .. } if name == "complex" && value.raw == "make::<Vec<Result<A, B>>, fn(X) -> Y>()"));
    assert!(matches!(&args[6], ViewArg::Named { name, value, .. } if name == "label" && value.raw == "\"Save\""));
    assert_eq!(
        args[6].analyze_string_literal().expect("ok"),
        Some(StringAnalysis::Static("Save".into()))
    );
}

#[test]
fn classify_with_reactive_detects_compound_expressions_and_ignores_literals() {
    let is_reactive = |id: &str| matches!(id, "count" | "ready" | "delta" | "active");

    for reactive_case in [
        r#""{1 + count}""#,
        r#""{(count * 2)}""#,
        r#""{!ready}""#,
        r#""{-delta}""#,
        r#""{fmt_val(count)}""#,
        r#""{if active { \"On\" } else { \"Off\" }}""#,
        r#""{sig.borrow()}""#,
        r#""{sig.try_read()}""#,
        r#""{sig.with(|v| *v)}""#,
        r#""{sig.with_view(|v| v.len())}""#,
    ] {
        let analysis = analyze_string_literal(reactive_case, false)
            .unwrap_or_else(|e| panic!("failed to analyze {reactive_case}: {e}"));
        assert_eq!(
            analysis.classify_with_reactive(is_reactive),
            InterpClassification::Reactive,
            "expected Reactive for {reactive_case}"
        );
    }

    // String literal `"a.get()"` and field `.count` on non-reactive object must NOT be Reactive.
    for local_case in [r#""{\"a.get()\"}""#, r#""{obj.count}""#, r#""{Mod::count}""#] {
        let analysis = analyze_string_literal(local_case, false)
            .unwrap_or_else(|e| panic!("failed to analyze {local_case}: {e}"));
        assert_eq!(
            analysis.classify_with_reactive(is_reactive),
            InterpClassification::LocalFormat,
            "expected LocalFormat for {local_case}"
        );
    }
}

#[test]
fn head_body_brace_handles_nested_if_else_closure_return_type_and_open_range() {
    let block = parse_view_body(
        r#"
            if if a { true } else { false } {
                Text("NestedIf")
            } else {
                Text("OuterElse")
            }
            if { make_fn() }(1) && Foo { x: 1 }[0] {
                Text("ContExpr")
            }
            for item in items key |x| -> Option<u64> { x.id } {
                Text("{item}")
            }
            for item in items key || -> u64 { 42 } {
                Text("{item}")
            }
            for i in 0.. {
                Text("{i}")
            }
            for _ in .. {
                "Forever"
            }
        "#,
    )
    .expect("all head-body brace edge cases must parse");

    assert_eq!(block.children.len(), 6);
    let ViewNode::If(i0) = &block.children[0] else {
        panic!("expected If");
    };
    assert!(matches!(&i0.branches[0].cond, IfCond::Expr(e) if e.raw == "if a { true } else { false }"));
    assert!(i0.else_branch.is_some());

    let ViewNode::If(i1) = &block.children[1] else {
        panic!("expected If");
    };
    assert!(matches!(&i1.branches[0].cond, IfCond::Expr(e) if e.raw == "{ make_fn() }(1) && Foo { x: 1 }[0]"));

    let ViewNode::For(f2) = &block.children[2] else {
        panic!("expected For");
    };
    assert_eq!(f2.iter.raw, "items");
    assert_eq!(f2.key.as_ref().expect("key").raw, "|x| -> Option<u64> { x.id }");

    let ViewNode::For(f3) = &block.children[3] else {
        panic!("expected For");
    };
    assert_eq!(f3.key.as_ref().expect("key").raw, "|| -> u64 { 42 }");

    let ViewNode::For(f4) = &block.children[4] else {
        panic!("expected For");
    };
    assert_eq!(f4.iter.raw, "0..");
    assert!(f4.key.is_none());

    let ViewNode::For(f5) = &block.children[5] else {
        panic!("expected For");
    };
    assert_eq!(f5.iter.raw, "..");
    assert!(f5.key.is_none());
}

#[test]
fn parse_for_handles_iterators_referencing_key_identifier() {
    let block = parse_view_body(
        r#"
            for ch in key.chars() { Text("{ch}") }
            for x in &key { Text("{x}") }
            for x in *key { Text("{x}") }
            for i in 0..=key { Text("{i}") }
            for x in &key key |v| *v { Text("{x}") }
        "#,
    )
    .expect("iterators referencing `key` must parse");

    let expected = [
        ("key.chars()", None),
        ("&key", None),
        ("*key", None),
        ("0..=key", None),
        ("&key", Some("|v| *v")),
    ];
    assert_eq!(block.children.len(), expected.len());
    for (node, (iter_exp, key_exp)) in block.children.iter().zip(expected) {
        let ViewNode::For(f) = node else {
            panic!("expected For");
        };
        assert_eq!(f.iter.raw, iter_exp);
        assert_eq!(f.key.as_ref().map(|k| k.raw.as_str()), key_exp);
    }
}

#[test]
fn scan_file_views_skips_macro_rules_isolates_errors_supports_delims_and_records_line_col() {
    let src = "\
macro_rules! view {
    ($($t:tt)*) => { () };
}
macro_rules! helper {
    () => { view! { \"ignored\" } };
}
fn a() { view! { Text(\"Braces\") } }
fn b() { view!(Text(\"Parens\")) }
fn c() { view![123] }
fn d() { view![Text(\"Brackets\")] }
";
    let tables = LexTables::tokenize(src).expect("lex");
    let lex = tables.lex(src);
    let calls = scan_lex_views(&lex, "src/lib.rs");
    assert_eq!(calls.len(), 4, "macro_rules! definitions must be skipped");

    assert_eq!(calls[0].ordinal, 0);
    assert_eq!(calls[0].macro_start, LineCol::new(7, 10));
    assert_eq!(calls[0].macro_end, LineCol::new(7, 34));
    assert!(calls[0].body.is_ok());

    assert_eq!(calls[1].ordinal, 1);
    assert_eq!(calls[1].macro_start, LineCol::new(8, 10));
    assert!(calls[1].body.is_ok());

    // Per-call error isolation: invalid `view![123]` returns Err without aborting `d()`.
    assert_eq!(calls[2].ordinal, 2);
    assert!(calls[2].body.is_err());

    assert_eq!(calls[3].ordinal, 3);
    let d_root = calls[3].body.as_ref().expect("call 3 must still parse");
    assert_eq!(d_root.children.len(), 1);
    assert_eq!(
        d_root.children[0].anchor(),
        compute_anchor_key("src/lib.rs", 3, &[0])
    );

    // Canonical workspace relative path normalizer.
    assert_eq!(
        workspace_rel_file(r"\\?\C:\Repo\examples\app\src\lib.rs", r"c:\Repo\"),
        "examples/app/src/lib.rs"
    );
    assert_eq!(
        workspace_rel_file("/workspace/nv/packages/core/src/lib.rs", "/workspace/nv"),
        "packages/core/src/lib.rs"
    );
    assert_eq!(
        workspace_rel_file(r".\src\main.rs", "/workspace/nv"),
        "src/main.rs"
    );
}

#[test]
fn parser_supports_cfg_attrs_turbofish_leading_colon_empty_match_arms_and_element_spans() {
    let src = r#"
        #[cfg(feature = "a")]
        ::my_crate::Comp::<Vec<T>, U>(
            #[cfg(debug_assertions)]
            debug: true,
            label: "Ok",
        ) {
            #[cfg(test)]
            Text("Hello {name}")
            match state {
                State::Empty => (),
                State::BlockEmpty => { () },
                #[cfg(feature = "extra")]
                State::Full => "Full",
            }
        }
    "#;
    let block = parse_view_body(src).expect("parse extended syntax");
    let ViewNode::Element(comp) = &block.children[0] else {
        panic!("expected Element");
    };
    assert_eq!(comp.attrs.len(), 1);
    assert_eq!(comp.attrs[0].slice(src), r#"#[cfg(feature = "a")]"#);
    assert!(comp.leading_colon);
    assert!(comp.is_path_qualified());
    assert!(!comp.is_direct_root_patchable());
    assert_eq!(comp.path_segments, vec!["my_crate", "Comp"]);
    assert_eq!(comp.generics.as_ref().expect("generics").raw, "<Vec<T>, U>");
    assert_eq!(comp.tag_span.slice(src), "::my_crate::Comp::<Vec<T>, U>");
    assert!(comp.args_span.expect("args_span").slice(src).starts_with('('));
    assert!(comp.args_span.expect("args_span").slice(src).ends_with(')'));

    let args = comp.args.as_ref().expect("args");
    assert_eq!(args.len(), 2);
    assert_eq!(args[0].attrs().len(), 1);
    assert_eq!(args[0].attrs()[0].slice(src), "#[cfg(debug_assertions)]");

    let kids = &comp.children.as_ref().expect("children").children;
    assert_eq!(kids.len(), 2);
    let ViewNode::Element(txt) = &kids[0] else {
        panic!("expected Text");
    };
    assert_eq!(txt.attrs.len(), 1);
    assert_eq!(txt.tag_span.slice(src), "Text");
    let txt_dyn = txt
        .text_literal()
        .expect("precomputed Text literal")
        .as_dynamic()
        .expect("interpolated");
    assert_eq!(txt_dyn.slots().count(), 1);

    let ViewNode::Match(m) = &kids[1] else {
        panic!("expected Match");
    };
    assert_eq!(m.arms.len(), 3);
    assert!(m.arms[0].body.children.is_empty());
    assert!(m.arms[1].body.children.is_empty());
    assert_eq!(m.arms[2].attrs.len(), 1);
    assert_eq!(m.arms[2].body.children.len(), 1);
}

#[test]
fn interp_handles_char_literals_raw_strings_and_crlf_normalization() {
    // Char literals `'}'`, `'"'`, `':'` and raw strings inside `{...}`.
    let a = analyze_string_literal(
        r###""{if c == '}' { 1 } else { 0 }}-{if c == '"' { 1 } else { 0 }}-{if c == ':' { 1 } else { 0 }:.2}-{r#"}"#.len()}-{r#":"#.len():?}""###,
        false,
    )
    .expect("char literals and raw strings inside interp");
    let dyn_a = a.as_dynamic().expect("dynamic");
    let slots: Vec<_> = dyn_a.slots().collect();
    assert_eq!(slots.len(), 5);
    assert_eq!(slots[0].expr, "if c == '}' { 1 } else { 0 }");
    assert_eq!(slots[1].expr, "if c == '\"' { 1 } else { 0 }");
    assert_eq!(slots[2].expr, "if c == ':' { 1 } else { 0 }");
    assert_eq!(slots[2].format_spec.as_deref(), Some(".2"));
    assert_eq!(slots[3].expr, r##"r#"}"#.len()"##);
    assert_eq!(slots[4].expr, r##"r#":"#.len()"##);
    assert_eq!(slots[4].format_spec.as_deref(), Some("?"));

    // CRLF normalization in normal & raw strings, while explicit `\r\n` escape stays `\r\n`.
    assert_eq!(
        unescape_rust_string("\"a\r\nb\"", false).expect("normal crlf"),
        "a\nb"
    );
    assert_eq!(
        unescape_rust_string("\"a\r\n\\tb\"", false).expect("normal crlf with escape"),
        "a\n\tb"
    );
    assert!(unescape_rust_string(r###"r#"a"###, true).is_err());
    assert_eq!(
        unescape_rust_string("r#\"a\r\nb\"#", true).expect("raw crlf"),
        "a\nb"
    );
    assert_eq!(
        unescape_rust_string(r#""a\r\nb""#, false).expect("explicit escape"),
        "a\r\nb"
    );
}

#[test]
fn lexer_handles_hex_e_signs_long_unicode_char_bom_and_non_ascii_ident_continuation() {
    let src = "\u{FEFF}let café = 0x1e-1 + 0xFE+1 + 1e-5 + '\\u{0000_0000_0001}';";
    let tables = LexTables::tokenize(src).expect("lex edge cases");
    let lex = tables.lex(src);
    let texts: Vec<(Tok, &str)> = (0..lex.len()).map(|i| (lex.kind(i), lex.text(i))).collect();
    assert_eq!(
        texts,
        vec![
            (Tok::Ident, "let"),
            (Tok::Ident, "café"),
            (Tok::Punct, "="),
            (Tok::Number, "0x1e"),
            (Tok::Punct, "-"),
            (Tok::Number, "1"),
            (Tok::Punct, "+"),
            (Tok::Number, "0xFE"),
            (Tok::Punct, "+"),
            (Tok::Number, "1"),
            (Tok::Punct, "+"),
            (Tok::Number, "1e-5"),
            (Tok::Punct, "+"),
            (Tok::OtherLit, "'\\u{0000_0000_0001}'"),
            (Tok::Punct, ";"),
        ]
    );
    // Line/col after BOM starts at (1, 1).
    assert_eq!(lex.line_col(lex.tokens[0].start), LineCol::new(1, 1));
}
