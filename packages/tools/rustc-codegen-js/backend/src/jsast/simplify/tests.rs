use std::collections::HashSet;
use std::process::Command;

use super::*;

fn compact_expr(mut e: Expr) -> String {
    simplify_expr(&mut e);
    expr_to_string_styled(&e, Style::Compact)
}

fn compact_stmts(mut stmts: Vec<Stmt>) -> String {
    let locals: HashSet<String> = ["_0", "r"].into_iter().map(String::from).collect();
    simplify_body(&mut stmts, &locals, false);
    render_stmts(&stmts)
}

fn compact_stmts_with(mut stmts: Vec<Stmt>, locals: &[&str]) -> String {
    let set: HashSet<String> = locals.iter().map(|s| (*s).to_owned()).collect();
    simplify_body(&mut stmts, &set, false);
    render_stmts(&stmts)
}

fn render_stmts(stmts: &[Stmt]) -> String {
    let mut p = Printer::new(Style::Compact);
    for s in stmts {
        p.stmt(s);
    }
    p.out
}

fn bigint_call(method: &str, bits: f64, arg: Expr) -> Expr {
    call(member(id("BigInt"), method), vec![num(bits), arg])
}

#[test]
fn folds_redundant_32bit_wraps_and_preserves_sign_semantics() {
    assert_eq!(compact_expr(i32_wrap(i32_wrap(id("x")))), "x|0");
    assert_eq!(compact_expr(u32_wrap(u32_wrap(id("x")))), "x>>>0");
    assert_eq!(compact_expr(i32_wrap(u32_wrap(id("x")))), "x|0");
    assert_eq!(compact_expr(u32_wrap(i32_wrap(id("x")))), "x>>>0");
    assert_eq!(
        compact_expr(i32_wrap(call(
            member(id("Math"), "imul"),
            vec![i32_wrap(id("a")), u32_wrap(id("b"))],
        ))),
        "Math.imul(a,b)"
    );
    assert_eq!(
        compact_expr(i32_wrap(call(member(id("Math"), "clz32"), vec![u32_wrap(id("x"))]))),
        "Math.clz32(x)"
    );
    assert_eq!(compact_expr(u32_wrap(binary(BinOp::BitAnd, id("x"), num(255.0)))), "x&255");
    // Bit 31 is set in 0xffffffff, so `>>> 0` MUST stay to convert negative i32 to u32.
    assert_eq!(
        compact_expr(u32_wrap(binary(BinOp::BitAnd, id("x"), num(f64::from(u32::MAX))))),
        "(x&4294967295)>>>0"
    );
    // Shift right >= 1 produces 0..=0x7fffffff, already a valid i32.
    assert_eq!(compact_expr(i32_wrap(binary(BinOp::UShr, id("x"), num(31.0)))), "x>>>31");
    assert_eq!(compact_expr(i32_wrap(num(-2_147_483_648.0))), "-2147483648");
    assert_eq!(
        compact_expr(i32_wrap(binary(BinOp::Add, num(2_147_483_647.0), num(1.0)))),
        "-2147483648"
    );
    assert_eq!(
        compact_expr(binary(
            BinOp::BitAnd,
            binary(BinOp::BitAnd, id("x"), num(65535.0)),
            num(255.0),
        )),
        "x&255"
    );
    assert_eq!(
        compact_expr(binary(
            BinOp::BitAnd,
            binary(BinOp::BitAnd, id("x"), num(-1.0)),
            num(-1.0),
        )),
        "x|0"
    );
    assert_eq!(
        compact_expr(call(
            member(id("Math"), "fround"),
            vec![call(member(id("Math"), "fround"), vec![id("x")])],
        )),
        "Math.fround(x)"
    );
    assert_eq!(compact_expr(binary(BinOp::Add, i32_wrap(id("a")), num(0.0))), "a|0");
    // Negative zero + 0 becomes +0 in JS, while `-0 - 0` stays `-0` (not wrongly folded to `0`).
    assert_eq!(compact_expr(binary(BinOp::Add, num(-0.0), num(0.0))), "0");
    assert_eq!(compact_expr(binary(BinOp::Sub, num(-0.0), num(0.0))), "-0-0");
}

#[test]
fn folds_bigint_masks_and_shifts_without_dropping_non_call_args() {
    // Regression: non-Call 2nd arg (`b + 1n`) must NEVER be dropped from `BigInt.asIntN`.
    assert_eq!(
        compact_expr(bigint_call("asIntN", 64.0, binary(BinOp::Add, id("b"), bigint("1")))),
        "BigInt.asIntN(64,b+1n)"
    );
    // Narrower outer mask subsumes wider inner mask (`32 <= 64`).
    assert_eq!(
        compact_expr(bigint_call("asIntN", 32.0, bigint_call("asUintN", 64.0, id("x")))),
        "BigInt.asIntN(32,x)"
    );
    // Wider outer mask MUST NOT drop narrower inner mask (`64 > 32`).
    assert_eq!(
        compact_expr(bigint_call("asUintN", 64.0, bigint_call("asIntN", 32.0, id("x")))),
        "BigInt.asUintN(64,BigInt.asIntN(32,x))"
    );
    // P2 #1: Huge inner width (`> 128`) can throw RangeError in V8, so it MUST NOT be dropped.
    assert_eq!(
        compact_expr(bigint_call("asIntN", 64.0, bigint_call("asUintN", 1e12, id("x")))),
        "BigInt.asIntN(64,BigInt.asUintN(1e12,x))"
    );
    // 64-bit signed & unsigned wrap + compact hex literal encoding.
    assert_eq!(compact_expr(bigint_call("asIntN", 64.0, bigint("18446744073709551615"))), "-1n");
    assert_eq!(
        compact_expr(bigint_call("asUintN", 64.0, bigint("-1"))),
        "0xffffffffffffffffn"
    );
    // Negative BigInt right shift rounds toward -infinity (`-7n >> 1n === -4n`).
    assert_eq!(compact_expr(binary(BinOp::Shr, bigint("-7"), bigint("1"))), "-4n");
    assert_eq!(compact_expr(binary(BinOp::Shr, bigint("-1"), bigint("1"))), "-1n");
    assert_eq!(compact_expr(binary(BinOp::Shr, bigint("-1024"), bigint("4"))), "-64n");
    // BigInt/Number literal roundtrips (only exact below 2^53).
    assert_eq!(compact_expr(call(id("BigInt"), vec![num(42.0)])), "42n");
    assert_eq!(compact_expr(call(id("Number"), vec![bigint("42")])), "42");
    assert_eq!(
        compact_expr(call(id("Number"), vec![bigint("18446744073709551615")])),
        "Number(0xffffffffffffffffn)"
    );
}

#[test]
fn preserves_nan_ordering_and_simplifies_safe_conditions() {
    // Unknown `x` may be NaN: `!(NaN < 5)` is `true`, whereas `NaN >= 5` is `false`.
    assert_eq!(compact_expr(not(binary(BinOp::Lt, id("x"), num(5.0)))), "!(x<5)");
    // `x | 0` is provably an i32 (never NaN), so inverting `<` -> `>=` is sound.
    assert_eq!(compact_expr(not(binary(BinOp::Lt, i32_wrap(id("x")), num(5.0)))), "(x|0)>=5");
    // `!(x === y)` -> `x !== y` is sound for all JS values including NaN.
    assert_eq!(compact_expr(not(binary(BinOp::StrictEq, id("x"), id("y")))), "x!==y");
    assert_eq!(
        compact_stmts(vec![if_(
            call(id("Boolean"), vec![binary(BinOp::Lt, id("a"), id("b"))]),
            vec![ret(num(1.0))],
        )]),
        "if(a<b)return 1;"
    );
    assert_eq!(
        compact_stmts(vec![if_(not(not(id("x"))), vec![ret(num(1.0))])]),
        "if(x)return 1;"
    );
    assert_eq!(
        compact_expr(binary(BinOp::And, Expr::Bool(false), call(id("side"), vec![]))),
        "!1"
    );
    assert_eq!(
        compact_expr(binary(BinOp::Or, Expr::Bool(true), call(id("side"), vec![]))),
        "!0"
    );
}

#[test]
fn compact_numbers_and_immutable_array_fill_without_object_aliasing() {
    assert_eq!(compact_expr(num(1_000_000.0)), "1e6");
    assert_eq!(compact_expr(num(250_000.0)), "25e4");
    assert_eq!(compact_expr(num(0.0001)), "1e-4");
    assert_eq!(compact_expr(num(-0.0)), "-0");
    assert_eq!(compact_expr(array(vec![Expr::Undefined; 4])), "Array(4).fill()");
    assert_eq!(compact_expr(array(vec![num(0.0); 9])), "Array(9).fill(0)");
    // Mutable object literals MUST NOT collapse to `Array(N).fill({})` (would alias one object).
    let objs = compact_expr(array(vec![object(vec![]); 8]));
    assert!(!objs.contains(".fill("), "mutable object array must not use .fill(): {objs}");
}

#[test]
fn control_flow_return_push_profitability_and_loop_simplifications() {
    // Collapses `if/else` return into ternary.
    assert_eq!(
        compact_stmts(vec![
            if_else(
                id("c"),
                vec![assign_stmt(id("_0"), num(1.0))],
                vec![assign_stmt(id("_0"), num(2.0))],
            ),
            ret(id("_0")),
        ]),
        "return c?1:2;"
    );
    // Drop-tail `if/else` (neither branch ends with `r = ...`) MUST NOT duplicate `return r`.
    assert_eq!(
        compact_stmts(vec![
            if_else(
                binary(BinOp::Gt, id("a"), num(0.0)),
                vec![assign_stmt(id("r"), num(1.0)), expr_stmt(call(id("drop"), vec![id("c")]))],
                vec![assign_stmt(id("r"), num(0.0)), expr_stmt(call(id("drop"), vec![id("c")]))],
            ),
            ret(id("r")),
        ]),
        "if(a>0){r=1;drop(c)}else{r=0;drop(c)}return r;"
    );
    // Profitable switch pushes returns & preserves inner loop `break;`.
    let sw = compact_stmts(vec![
        Stmt::Switch(
            id("x"),
            vec![
                SwitchCase {
                    tests: vec![num(0.0)],
                    body: vec![
                        Stmt::While(id("k"), vec![Stmt::Break(None)]),
                        assign_stmt(id("r"), num(10.0)),
                        Stmt::Break(None),
                    ],
                },
                SwitchCase {
                    tests: vec![],
                    body: vec![assign_stmt(id("r"), num(20.0))],
                },
            ],
        ),
        ret(id("r")),
    ]);
    assert_eq!(sw, "switch(x){case 0:while(k)break;return 10;default:return 20}");
    // Unprofitable drop-heavy switch MUST NOT bloat by replacing `break` with `return r`.
    let drop_sw = compact_stmts(vec![
        Stmt::Switch(
            id("x"),
            vec![
                SwitchCase {
                    tests: vec![num(0.0)],
                    body: vec![
                        assign_stmt(id("r"), num(1.0)),
                        expr_stmt(call(id("drop"), vec![id("c")])),
                        Stmt::Break(None),
                    ],
                },
                SwitchCase {
                    tests: vec![num(1.0)],
                    body: vec![
                        assign_stmt(id("r"), num(2.0)),
                        expr_stmt(call(id("drop"), vec![id("c")])),
                        Stmt::Break(None),
                    ],
                },
                SwitchCase {
                    tests: vec![],
                    body: vec![
                        assign_stmt(id("r"), num(3.0)),
                        expr_stmt(call(id("drop"), vec![id("c")])),
                    ],
                },
            ],
        ),
        ret(id("r")),
    ]);
    assert!(drop_sw.ends_with("return r;"), "unprofitable switch bloated: {drop_sw}");
    // `for(;;){if(c)break; ...; continue;}` -> `while(!c){...}`.
    assert_eq!(
        compact_stmts(vec![Stmt::LoopForever(
            Some("L0".into()),
            vec![
                if_(binary(BinOp::Ge, i32_wrap(id("i")), num(10.0)), vec![Stmt::Break(None)]),
                expr_stmt(call(id("work"), vec![id("i")])),
                Stmt::Continue(Some("L0".into())),
            ],
        )]),
        "while((i|0)<10)work(i);"
    );
    // `for(;;){if(c){...}else return acc}` -> `while(c){...}return acc` when no inner `break`.
    assert_eq!(
        compact_stmts(vec![Stmt::LoopForever(
            None,
            vec![if_else(
                binary(BinOp::Lt, id("i"), id("n")),
                vec![expr_stmt(call(id("step"), vec![id("i")]))],
                vec![ret(id("acc"))],
            )],
        )]),
        "while(i<n)step(i);return acc;"
    );
    // Inner `break` targeting the loop MUST block hoisting `else { return acc; }` after `while`.
    let with_break = compact_stmts(vec![Stmt::LoopForever(
        None,
        vec![if_else(
            binary(BinOp::Lt, id("i"), id("n")),
            vec![if_(id("done"), vec![Stmt::Break(None)])],
            vec![ret(id("acc"))],
        )],
    )]);
    assert!(with_break.starts_with("for(;;)"), "inner break must stay in for(;;): {with_break}");
    // Trailing bare `return;` exposed by unwrapping `if/else` is trimmed.
    assert_eq!(
        compact_stmts(vec![if_else(
            id("bad"),
            vec![throw_error("boom")],
            vec![expr_stmt(call(id("ok"), vec![])), Stmt::Return(None)],
        )]),
        "if(bad)throw new Error(\"boom\");ok();"
    );
    // P0 #1: `continue;` inside a `switch` in `for(;;)`'s `else` targets the outer loop (NOT the
    // `switch`), so `else` MUST NOT be hoisted outside a `while` loop.
    let sw_cont = compact_stmts(vec![Stmt::LoopForever(
        None,
        vec![if_else(
            id("c"),
            vec![expr_stmt(call(id("step"), vec![]))],
            vec![
                Stmt::Switch(
                    id("k"),
                    vec![
                        SwitchCase { tests: vec![num(0.0)], body: vec![Stmt::Continue(None)] },
                        SwitchCase { tests: vec![], body: vec![Stmt::Break(None)] },
                    ],
                ),
                ret(id("acc")),
            ],
        )],
    )]);
    assert!(sw_cont.starts_with("for(;;)"), "switch continue hoisted out of loop: {sw_cont}");
    // P1 #1: `for(;;){ if(done) break; else { let x = 1; ... } let x = 2; }` MUST NOT unwrap
    // `else` containing a lexical declaration into the same loop block scope.
    let lex_else = compact_stmts(vec![Stmt::LoopForever(
        None,
        vec![
            if_else(
                id("done"),
                vec![Stmt::Break(None)],
                vec![let_("x", num(1.0)), expr_stmt(call(id("u"), vec![id("x")]))],
            ),
            let_("x", num(2.0)),
            expr_stmt(call(id("u"), vec![id("x")])),
        ],
    )]);
    assert!(lex_else.starts_with("for(;;)"), "lexical decl unwrapped into loop scope: {lex_else}");
    // P2 #2: `G = 42; return G;` where `G` is NOT a function-local MUST preserve the store to `G`.
    assert_eq!(
        compact_stmts_with(vec![assign_stmt(id("G"), num(42.0)), ret(id("G"))], &["_0"]),
        "G=42;return G;"
    );
    // P2 #2: Local captured by a nested arrow MUST NOT have `r = 42; return r;` drop the store.
    let captured = compact_stmts_with(
        vec![
            assign_stmt(id("cb"), Expr::Arrow(vec![], ArrowBody::Expr(Box::new(id("r"))))),
            assign_stmt(id("r"), num(42.0)),
            ret(id("r")),
        ],
        &["r"],
    );
    assert!(captured.contains("r=42;return r;"), "captured local store dropped: {captured}");
}

#[test]
fn dead_local_write_pruning_tdz_let_folding_and_source_map_preservation() {
    let locals: HashSet<String> = ["p", "q", "live"].into_iter().map(String::from).collect();
    let mut body = vec![
        assign_stmt(id("p"), binary(BinOp::StrictEq, id("c"), num(-2_147_483_648.0))),
        assign_stmt(id("q"), binary(BinOp::BitAnd, id("p"), num(1.0))),
        assign_stmt(id("p"), call(id("side"), vec![])), // side-effecting -> kept
        assign_stmt(index(id("live"), num(0.0)), num(1.0)), // property/index -> kept
        assign_stmt(id("global_var"), num(5.0)), // not in locals -> kept
        ret(id("c")),
    ];
    prune_dead_local_writes(&mut body, &locals, false);
    assert_eq!(render_stmts(&body), "p=side();live[0]=1;global_var=5;return c;");

    // TDZ-safe `fold_leading_let_inits`: folds `a, b`, stops before forward ref `c = () => d`.
    let mut decls = vec![
        ("a".into(), None),
        ("b".into(), None),
        ("c".into(), None),
        ("d".into(), None),
    ];
    let mut init_body = vec![
        assign_stmt(id("a"), num(1.0)),
        assign_stmt(id("b"), binary(BinOp::Add, id("a"), num(2.0))),
        assign_stmt(id("c"), Expr::Arrow(vec![], ArrowBody::Expr(Box::new(id("d"))))),
        assign_stmt(id("d"), num(4.0)),
    ];
    fold_leading_let_inits(&mut decls, &mut init_body, false);
    assert_eq!(decls.len(), 4);
    assert!(decls[0].1.is_some() && decls[1].1.is_some());
    assert!(decls[2].1.is_none() && decls[3].1.is_none());
    assert_eq!(init_body.len(), 2);

    // `preserve_locs = true` preserves `Stmt::Loc` markers and control-flow structure.
    let mut loc_body = vec![
        Stmt::Loc(Loc { file: "test.rs".into(), line: 10, col: 2 }),
        if_else(
            id("c"),
            vec![assign_stmt(id("r"), i32_wrap(i32_wrap(id("x"))))],
            vec![assign_stmt(id("r"), num(0.0))],
        ),
        ret(id("r")),
    ];
    simplify_body(&mut loc_body, &locals, true);
    assert!(matches!(loc_body[0], Stmt::Loc(_)));
    assert_eq!(loc_body.len(), 3);
    assert_eq!(render_stmts(&loc_body), "if(c){r=x|0}else r=0;return r;");
}

#[test]
fn node_jitless_equivalence_across_edge_cases() {
    let check_node = Command::new("node").arg("--jitless").arg("-e").arg("1").output();
    if !matches!(check_node, Ok(out) if out.status.success()) {
        return;
    }

    type Case = (&'static str, Vec<String>, Vec<&'static str>, Vec<Stmt>);
    let cases: Vec<Case> = vec![
        (
            "i32_edge",
            vec!["a".into(), "b".into()],
            vec!["_0"],
            vec![ret(i32_wrap(binary(
                BinOp::Add,
                i32_wrap(call(
                    member(id("Math"), "imul"),
                    vec![i32_wrap(id("a")), u32_wrap(id("b"))],
                )),
                num(0.0),
            )))],
        ),
        (
            "u32_edge",
            vec!["x".into()],
            vec!["_0"],
            vec![ret(binary(
                BinOp::BitXor,
                u32_wrap(binary(BinOp::BitAnd, id("x"), num(f64::from(u32::MAX)))),
                u32_wrap(binary(BinOp::BitAnd, id("x"), num(255.0))),
            ))],
        ),
        (
            "bi_edge",
            vec!["b".into()],
            vec!["_0"],
            vec![ret(binary(
                BinOp::Add,
                bigint_call("asIntN", 64.0, binary(BinOp::Add, id("b"), bigint("1"))),
                bigint_call("asUintN", 64.0, bigint_call("asIntN", 32.0, id("b"))),
            ))],
        ),
        (
            "nan_edge",
            vec!["x".into()],
            vec!["_0"],
            vec![
                if_else(
                    not(binary(BinOp::Lt, id("x"), num(5.0))),
                    vec![assign_stmt(id("_0"), num(1.0))],
                    vec![assign_stmt(id("_0"), num(2.0))],
                ),
                ret(id("_0")),
            ],
        ),
        (
            "sw_cont_edge",
            vec!["n".into()],
            vec!["i", "acc"],
            vec![
                let_("i", num(0.0)),
                let_("acc", num(0.0)),
                Stmt::LoopForever(
                    None,
                    vec![if_else(
                        binary(BinOp::Lt, id("i"), id("n")),
                        vec![
                            assign_stmt(id("acc"), binary(BinOp::Add, id("acc"), id("i"))),
                            assign_stmt(id("i"), binary(BinOp::Add, id("i"), num(1.0))),
                        ],
                        vec![
                            Stmt::Switch(
                                id("i"),
                                vec![
                                    SwitchCase {
                                        tests: vec![num(0.0)],
                                        body: vec![
                                            assign_stmt(id("i"), num(1.0)),
                                            assign_stmt(id("acc"), num(100.0)),
                                            Stmt::Continue(None),
                                        ],
                                    },
                                    SwitchCase { tests: vec![], body: vec![Stmt::Break(None)] },
                                ],
                            ),
                            ret(id("acc")),
                        ],
                    )],
                ),
            ],
        ),
        (
            "lex_else_edge",
            vec!["n".into()],
            vec!["i", "acc"],
            vec![
                let_("i", num(0.0)),
                let_("acc", num(0.0)),
                Stmt::LoopForever(
                    None,
                    vec![
                        if_else(
                            binary(BinOp::Ge, id("i"), id("n")),
                            vec![Stmt::Break(None)],
                            vec![
                                let_("x", num(1.0)),
                                assign_stmt(id("acc"), binary(BinOp::Add, id("acc"), id("x"))),
                            ],
                        ),
                        let_("x", num(2.0)),
                        assign_stmt(id("acc"), binary(BinOp::Add, id("acc"), id("x"))),
                        assign_stmt(id("i"), binary(BinOp::Add, id("i"), num(1.0))),
                    ],
                ),
                ret(id("acc")),
            ],
        ),
        (
            "global_ret_edge",
            vec!["v".into()],
            vec![],
            vec![assign_stmt(id("G"), id("v")), ret(id("G"))],
        ),
        (
            "captured_ret_edge",
            vec!["v".into()],
            vec!["r"],
            vec![
                let_("r", num(0.0)),
                assign_stmt(id("CB"), Expr::Arrow(vec![], ArrowBody::Expr(Box::new(id("r"))))),
                assign_stmt(id("r"), id("v")),
                ret(id("r")),
            ],
        ),
    ];

    let mut script = String::from("let _0,G=0,CB=()=>0;\n");
    for (name, params, local_list, orig_body) in cases {
        let mut simp_body = orig_body.clone();
        let local_set: HashSet<String> = local_list.into_iter().map(String::from).collect();
        simplify_body(&mut simp_body, &local_set, false);
        let orig_fn = function(format!("{name}_orig"), params.clone(), orig_body);
        let simp_fn = function(format!("{name}_simp"), params, simp_body);
        script.push_str(&stmt_to_string_styled(&orig_fn, Style::Compact));
        script.push('\n');
        script.push_str(&stmt_to_string_styled(&simp_fn, Style::Compact));
        script.push('\n');
    }
    script.push_str(concat!(
        "const eq=(a,b)=>Object.is(a,b)||a===b;\n",
        "for(const a of [-2147483648,-1,0,1,2147483647,0xffffffff]){\n",
        "  for(const b of [-2147483648,-1,0,1,2147483647])\n",
        "    if(!eq(i32_edge_orig(a,b),i32_edge_simp(a,b)))throw new Error('i32:'+a+','+b);\n",
        "  if(!eq(u32_edge_orig(a),u32_edge_simp(a)))throw new Error('u32:'+a);\n",
        "}\n",
        "for(const b of [-1n,0n,1n,-2147483648n,2147483647n,0x7fffffffffffffffn,-0x8000000000000000n])\n",
        "  if(bi_edge_orig(b)!==bi_edge_simp(b))throw new Error('bi:'+b);\n",
        "for(const x of [NaN,-Infinity,-0,0,4,5,6,Infinity])\n",
        "  if(nan_edge_orig(x)!==nan_edge_simp(x))throw new Error('nan:'+x);\n",
        "for(const n of [0,1,3]){\n",
        "  if(sw_cont_edge_orig(n)!==sw_cont_edge_simp(n))throw new Error('sw_cont:'+n);\n",
        "  if(lex_else_edge_orig(n)!==lex_else_edge_simp(n))throw new Error('lex_else:'+n);\n",
        "}\n",
        "G=0;global_ret_edge_simp(77);if(G!==77)throw new Error('global:'+G);\n",
        "CB=()=>0;captured_ret_edge_simp(99);if(CB()!==99)throw new Error('captured:'+CB());\n",
        "console.log('OK');\n",
    ));

    let out = Command::new("node")
        .arg("--jitless")
        .arg("-e")
        .arg(&script)
        .output()
        .expect("spawn node --jitless");
    assert!(
        out.status.success(),
        "node --jitless failed:\nstdout: {}\nstderr: {}\nscript:\n{script}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "OK");
}

#[test]
fn compact_switch_reuses_identifiers_only_across_literal_tests() {
    for value in [num(1), bigint("1"), string("one"), boolean(true), undefined(), null()] {
        let mut stmt = switch(id("n"), vec![
            case(vec![num(0)], vec![ret(num(0))]),
            case(vec![value], vec![ret(num(1))]),
            default_case(vec![ret(num(2))]),
        ]);
        compact_switch(&mut stmt, "tmp", true);
        let text = render_stmts(&[stmt]);
        assert!(!text.contains("tmp") && !text.contains("switch"), "{text}");
    }
}

#[test]
fn compact_switch_declines_middle_default_and_preserves_a_mutating_case() {
    let first = case(vec![assign(id("n"), num(0))], vec![ret(num(0))]);
    let second = case(vec![num(1)], vec![ret(num(1))]);
    let default = default_case(vec![ret(num(2))]);
    let mut middle = switch(id("n"), vec![first.clone(), default.clone(), second.clone()]);
    let original = middle.clone();
    compact_switch(&mut middle, "v", true);
    assert_eq!(middle, original);
    let mut mutated = switch(id("n"), vec![first, second, default]);
    compact_switch(&mut mutated, "v", true);
    let text = render_stmts(&[mutated]);
    assert!(text.contains("let v=n") || text.contains("switch"), "{text}");
}
