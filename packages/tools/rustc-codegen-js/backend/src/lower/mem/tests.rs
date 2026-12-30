use super::*;
use crate::ir::types::{Int, ScalarKind};

fn render_stmt(stmt: Stmt) -> String {
    jsast::program_to_string_styled(&[stmt], jsast::Style::Compact).trim().to_owned()
}

#[test]
fn bigint_store_uses_nullish_skips_neg_literals_and_binds_compound_128bit_once() {
    let neg_lit = jsast::unary(jsast::UnOp::Neg, jsast::bigint(5u32));
    let s_neg = render_stmt(store_scalar(
        ScalarKind::Int(Int { bits: 64, signed: true }),
        jsast::id("p"),
        neg_lit,
    ));
    assert_eq!(s_neg, "__rt.DV.setBigInt64(p,-5n,!0);");

    let or_expr = jsast::binary(BinOp::Or, jsast::id("a"), jsast::id("b"));
    let s_or = render_stmt(store_scalar(
        ScalarKind::Int(Int { bits: 64, signed: false }),
        jsast::id("p"),
        or_expr,
    ));
    assert_eq!(s_or, "__rt.DV.setBigUint64(p,(a||b)??0n,!0);");

    let s_neg_128 = render_stmt(store_scalar(
        ScalarKind::Int(Int { bits: 128, signed: true }),
        jsast::id("p"),
        jsast::unary(jsast::UnOp::Neg, jsast::bigint(5u32)),
    ));
    assert!(
        !s_neg_128.contains("$b128"),
        "negative 128-bit literal should not bind temp: {s_neg_128}"
    );
    assert!(
        !s_neg_128.contains("??0n"),
        "negative 128-bit literal should skip ??0n: {s_neg_128}"
    );

    let call_expr = jsast::call(jsast::id("f"), vec![]);
    let s_128 = render_stmt(store_scalar(
        ScalarKind::Int(Int { bits: 128, signed: false }),
        jsast::id("p"),
        call_expr,
    ));
    assert_eq!(s_128.matches("f()").count(), 1, "compound 128-bit evaluated twice: {s_128}");
    assert!(s_128.contains("const $b128=f()??0n;"), "got: {s_128}");
}
