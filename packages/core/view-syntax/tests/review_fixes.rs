//! Regression tests for `nativeview-view-syntax` covering Rust 2024 `if` let-chains (#10), expanded reactive read heuristics (#12),
//! and closure generic return types / `as` type casts in element args (#15).

use nativeview_view_syntax::{
    analyze_string_literal, expr_has_reactive_read_call, parse_view_body,
    IfCond, InterpClassification, ViewArg, ViewNode,
};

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

#[test]
fn logical_or_in_args_and_if_heads_is_never_confused_with_closure_start() {
    let block = parse_view_body(
        r#"
        LiveCollabBar(
            compact: move || is_mobile.get() || compact_header.get(),
            variant: LiveCollabBarVariant::Preview,
            zero_arg: || true,
            or_closure: a || |b, c| b + c,
            bit_or_closure: a | |b, c| b + c,
            chained: x.get() || y.get() || z.get(),
        )
        if is_mobile.get() || compact_header.get() {
            Text("mobile or compact")
        }
        "#,
    )
    .expect("parse logical-or alongside closures and following named args");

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
        vec![
            "compact",
            "variant",
            "zero_arg",
            "or_closure",
            "bit_or_closure",
            "chained"
        ]
    );
    assert_eq!(
        args[0].value().raw,
        "move || is_mobile.get() || compact_header.get()"
    );
    assert_eq!(args[1].value().raw, "LiveCollabBarVariant::Preview");
    assert_eq!(args[2].value().raw, "|| true");
    assert_eq!(args[3].value().raw, "a || |b, c| b + c");
    assert_eq!(args[4].value().raw, "a | |b, c| b + c");
    assert_eq!(args[5].value().raw, "x.get() || y.get() || z.get()");

    let ViewNode::If(if_node) = &block.children[1] else {
        panic!("expected If node");
    };
    assert_eq!(if_node.branches.len(), 1);
    assert!(matches!(
        &if_node.branches[0].cond,
        IfCond::Expr(e) if e.raw == "is_mobile.get() || compact_header.get()"
    ));
}
