//! Regression tests for `nativeview-view-syntax` covering single-sourced workspace/crate-root
//! resolution (#6), Rust 2024 `if` let-chains (#10), expanded reactive read heuristics (#12),
//! and closure generic return types / `as` type casts in element args (#15).

use nativeview_view_syntax::{
    analyze_string_literal, expr_has_reactive_read_call, parse_view_body,
    resolve_workspace_rel_file, IfCond, InterpClassification, ViewArg, ViewNode,
};

#[test]
fn finding6_resolve_workspace_rel_file_handles_members_exclude_comments_and_explicit_ws() {
    let base = std::env::temp_dir().join(format!(
        "nv-view-syntax-ws-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&base);

    let member_src = base.join("crates/app/src");
    let excluded_src = base.join("examples/standalone/src");
    let comment_src = base.join("examples/comment_fake/src");
    let linked_src = base.join("external/linked/src");
    std::fs::create_dir_all(&member_src).unwrap();
    std::fs::create_dir_all(&excluded_src).unwrap();
    std::fs::create_dir_all(&comment_src).unwrap();
    std::fs::create_dir_all(&linked_src).unwrap();

    std::fs::write(
        base.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/*\"]\nexclude = [\"examples/standalone\"]\n",
    )
    .unwrap();
    std::fs::write(
        base.join("crates/app/Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::write(
        base.join("examples/standalone/Cargo.toml"),
        "[package]\nname = \"standalone\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::write(
        base.join("examples/comment_fake/Cargo.toml"),
        "# [workspace]\n[package]\nname = \"comment_fake\"\ndescription = \"\"\"\n[workspace]\n\"\"\"\n",
    )
    .unwrap();
    std::fs::write(
        base.join("external/linked/Cargo.toml"),
        "[package]\nname = \"linked\"\nworkspace = \"../..\"\n",
    )
    .unwrap();

    let member_file = member_src.join("lib.rs");
    let excluded_file = excluded_src.join("main.rs");
    let comment_file = comment_src.join("main.rs");
    let linked_file = linked_src.join("lib.rs");
    std::fs::write(&member_file, "").unwrap();
    std::fs::write(&excluded_file, "").unwrap();
    std::fs::write(&comment_file, "").unwrap();
    std::fs::write(&linked_file, "").unwrap();

    assert_eq!(
        resolve_workspace_rel_file(&member_file, None),
        "crates/app/src/lib.rs"
    );
    assert_eq!(
        resolve_workspace_rel_file(&excluded_file, None),
        "src/main.rs"
    );
    assert_eq!(
        resolve_workspace_rel_file(&comment_file, None),
        "src/main.rs"
    );
    assert_eq!(
        resolve_workspace_rel_file(&linked_file, None),
        "external/linked/src/lib.rs"
    );
    assert_eq!(
        resolve_workspace_rel_file(&excluded_file, Some(&base)),
        "examples/standalone/src/main.rs"
    );

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn finding10_if_let_chains_parse_as_let_chain_without_false_positives() {
    let block = parse_view_body(
        r#"
        if ready.get() && let Some(x) = opt.get() {
            Text("{x}")
        } else if let Some(a) = opt_a.get() && let Some(b) = opt_b.get() {
            Text("{a}:{b}")
        } else if let Some(single) = opt_c.get() {
            Text("{single}")
        } else if (if let Some(n) = inner { n > 0 } else { false }) && ready.get() {
            Text("nested")
        }
        "#,
    )
    .expect("parse let chains");

    let ViewNode::If(if_node) = &block.children[0] else {
        panic!("expected If node");
    };
    assert_eq!(if_node.branches.len(), 4);
    assert!(matches!(
        &if_node.branches[0].cond,
        IfCond::LetChain(e) if e.raw == "ready.get() && let Some(x) = opt.get()"
    ));
    assert!(matches!(
        &if_node.branches[1].cond,
        IfCond::LetChain(e) if e.raw == "let Some(a) = opt_a.get() && let Some(b) = opt_b.get()"
    ));
    assert!(matches!(
        &if_node.branches[2].cond,
        IfCond::Let { pat, expr } if pat.raw == "Some(single)" && expr.raw == "opt_c.get()"
    ));
    assert!(matches!(&if_node.branches[3].cond, IfCond::Expr(_)));
}

#[test]
fn finding12_reactive_read_heuristics_cover_try_get_len_is_empty_and_generation() {
    for expr in [
        "sig.try_get()",
        "items.len()",
        "items.is_empty()",
        "atom.generation()",
        "sig.get()",
        "sig.read()",
        "sig.try_read()",
        "sig.with(|v| v + 1)",
        "sig.with_view(|v| v.len())",
    ] {
        assert!(
            expr_has_reactive_read_call(expr),
            "expected `{expr}` to be classified as reactive read call"
        );
    }

    assert!(!expr_has_reactive_read_call("name"));
    assert!(!expr_has_reactive_read_call("\"items.len()\""));

    let analysis = analyze_string_literal(
        "\"{items.len()} {items.is_empty()} {atom.generation()} {sig.try_get().unwrap_or(0)}\"",
        false,
    )
    .expect("analyze string");
    assert_eq!(
        analysis.classify_with_reactive(|_| false),
        InterpClassification::Reactive
    );
}

#[test]
fn finding15_closure_generic_return_types_and_as_casts_parse_cleanly_in_args() {
    let block = parse_view_body(
        r#"
        Node(
            on_click: move |a, b| -> Result<(), ()> { Ok(()) },
            on_empty: || -> Option<(i32, i32)> { None },
            casted: ptr as *const HashMap<String, Vec<u8>>,
            cmp_a: x as i32 < y,
            cmp_b: z > 0,
            test_id: "x",
        )
        "#,
    )
    .expect("parse generic closure return types and casts");

    let ViewNode::Element(el) = &block.children[0] else {
        panic!("expected Element");
    };
    let args = el.args.as_ref().expect("args");
    assert_eq!(args.len(), 6);
    let names: Vec<&str> = args
        .iter()
        .map(|a| match a {
            ViewArg::Named { name, .. } => name.as_str(),
            ViewArg::Positional { .. } => "<pos>",
        })
        .collect();
    assert_eq!(
        names,
        vec!["on_click", "on_empty", "casted", "cmp_a", "cmp_b", "test_id"]
    );
    assert_eq!(
        args[0].value().raw,
        "move |a, b| -> Result<(), ()> { Ok(()) }"
    );
    assert_eq!(args[1].value().raw, "|| -> Option<(i32, i32)> { None }");
    assert_eq!(args[2].value().raw, "ptr as *const HashMap<String, Vec<u8>>");
    assert_eq!(args[3].value().raw, "x as i32 < y");
    assert_eq!(args[4].value().raw, "z > 0");
    assert_eq!(args[5].value().raw, "\"x\"");
}
