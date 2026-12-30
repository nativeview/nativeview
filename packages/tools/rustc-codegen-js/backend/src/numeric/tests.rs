use std::cell::RefCell;

use super::*;
use crate::ir::body::{IrBinOp, IrUnOp};
use crate::jsast::Style;

const fn int(bits: u16, signed: bool) -> ScalarKind {
    ScalarKind::Int(Int { bits, signed })
}

const I8: ScalarKind = int(8, true);
const U8: ScalarKind = int(8, false);
const U16: ScalarKind = int(16, false);
const I32: ScalarKind = int(32, true);
const U32: ScalarKind = int(32, false);
const I64: ScalarKind = int(64, true);
const U64: ScalarKind = int(64, false);
const I128: ScalarKind = int(128, true);
const U128: ScalarKind = int(128, false);
const F32: ScalarKind = ScalarKind::Float { bits: 32 };
const F64: ScalarKind = ScalarKind::Float { bits: 64 };

fn render(stmts: &[Stmt]) -> String {
    let js = jsast::program_to_string_styled(stmts, Style::Compact);
    js.trim().trim_end_matches(';').replace('\n', "")
}

fn js(expr: Option<Expr>) -> String {
    expr.map_or("none".to_owned(), |expr| render(&[jsast::expr_stmt(expr)]))
}

fn operands() -> (Expr, Expr) {
    (jsast::id("a"), jsast::id("b"))
}

#[track_caller]
fn assert_all<const N: usize>(cases: [(String, &str); N]) {
    for (actual, expected) in cases {
        assert_eq!(actual, expected);
    }
}

#[test]
fn a_pattern_is_the_value_of_its_type() {
    let value = |bits, signed, raw| Int { bits, signed }.value(raw);
    assert_eq!(value(8, true, 0xff), -1);
    // What is above the width does not count.
    assert_eq!(value(8, true, 0xffff_ff80), -128);
    assert_eq!(value(8, false, 0x1ff), 255);
    assert_eq!(value(64, true, u128::from(u64::MAX)), -1);
    assert_eq!(value(128, true, u128::MAX), -1);
    assert_eq!(value(128, false, 7), 7);

    let literal = |kind: ScalarKind, raw| js(kind.literal(raw));
    assert_all([
        (literal(I32, 0xffff_ffff), "-1"),
        (literal(U32, 0xffff_ffff), "4294967295"),
        (literal(I64, 1 << 63), "-0x8000000000000000n"),
        (literal(U64, 1 << 63), "0x8000000000000000n"),
        (literal(I128, 1 << 127), "-0x80000000000000000000000000000000n"),
        (literal(U128, u128::MAX), "0xffffffffffffffffffffffffffffffffn"),
        (literal(ScalarKind::Bool, 1), "!0"),
        (literal(ScalarKind::Char, 0x1f600), "128512"),
        (literal(F32, 0x3fc0_0000), "1.5"),
        (literal(F64, 0x3ff8 << 48), "1.5"),
        (literal(ScalarKind::Float { bits: 16 }, 0), "none"),
        (literal(ScalarKind::FnPtr, 0), "none"),
    ]);
}

#[test]
fn the_bias_puts_patterns_in_the_order_of_their_values() {
    let int = Int { bits: 8, signed: true };
    let mut patterns = [0u128, 1, 0x7f, 0x80, 0xff];
    patterns.sort_by_key(|raw| raw ^ int.bias());
    assert_eq!(patterns.map(|raw| int.value(raw)), [-128, -1, 0, 1, 127]);
    assert_eq!(int.unsigned().bias(), 0);
}

#[test]
fn an_integer_operator_wraps_and_only_where_it_can_leave_the_range() {
    let op = |op, kind| {
        let (a, b) = operands();
        js(binary(op, kind, a, b, kind))
    };
    assert_all([
        (op(IrBinOp::Add, I32), "a+b|0"),
        (op(IrBinOp::Add, U32), "a+b>>>0"),
        (op(IrBinOp::Add, I8), "a+b<<24>>24"),
        (op(IrBinOp::Add, U16), "a+b&65535"),
        (op(IrBinOp::Add, U64), "BigInt.asUintN(64,a+b)"),
        (op(IrBinOp::Sub, I128), "BigInt.asIntN(128,a-b)"),
        // A double does not hold the product of two 32 bit integers.
        (op(IrBinOp::Mul, I32), "Math.imul(a,b)"),
        (op(IrBinOp::Mul, U32), "Math.imul(a,b)>>>0"),
        (op(IrBinOp::Mul, U16), "a*b&65535"),
        (op(IrBinOp::Mul, I64), "BigInt.asIntN(64,a*b)"),
        (op(IrBinOp::Div, I32), "a/b|0"),
        (op(IrBinOp::Rem, U8), "a%b&255"),
        (op(IrBinOp::BitXor, U32), "(a^b)>>>0"),
        (op(IrBinOp::BitXor, I32), "a^b"),
        (op(IrBinOp::BitAnd, U64), "a&b"),
        (op(IrBinOp::Cmp, U32), "a<b?-1:a===b?0:1"),
        (op(IrBinOp::Le, I64), "a<=b"),
        (op(IrBinOp::Offset, U32), "none"),
    ]);
}

#[test]
fn a_shift_takes_its_amount_modulo_the_width_and_in_the_type_it_has() {
    let shift = |op, kind, amount| {
        let (a, b) = operands();
        js(binary(op, kind, a, b, amount))
    };
    assert_all([
        (shift(IrBinOp::Shl, I32, U32), "a<<b"),
        (shift(IrBinOp::Shl, U32, U32), "a<<b>>>0"),
        (shift(IrBinOp::Shl, U8, U32), "a<<(b&7)&255"),
        (shift(IrBinOp::Shr, I8, U32), "a>>(b&7)"),
        (shift(IrBinOp::Shr, U32, U32), "a>>>b"),
        (shift(IrBinOp::Shr, U64, U32), "a>>(BigInt(b)&63n)"),
        (shift(IrBinOp::Shl, U64, U64), "BigInt.asUintN(64,a<<(b&63n))"),
        (shift(IrBinOp::Shr, U32, U64), "a>>>Number(BigInt.asUintN(32,b))"),
        (shift(IrBinOp::Shl, U32, F64), "none"),
    ]);
}

#[test]
fn bools_and_floats_have_operators_of_their_own() {
    let op = |op, kind| {
        let (a, b) = operands();
        js(binary(op, kind, a, b, kind))
    };
    assert_all([
        (op(IrBinOp::BitAnd, ScalarKind::Bool), "a&&b"),
        (op(IrBinOp::BitOr, ScalarKind::Bool), "a||b"),
        (op(IrBinOp::BitXor, ScalarKind::Bool), "a!==b"),
        (op(IrBinOp::Add, ScalarKind::Bool), "none"),
        (op(IrBinOp::Add, ScalarKind::Char), "none"),
        (op(IrBinOp::Lt, ScalarKind::Char), "a<b"),
        (op(IrBinOp::Eq, ScalarKind::FnPtr), "a===b"),
        (op(IrBinOp::Mul, F64), "a*b"),
        (op(IrBinOp::Mul, F32), "Math.fround(a*b)"),
        (op(IrBinOp::Rem, F32), "Math.fround(a%b)"),
        (op(IrBinOp::BitAnd, F64), "none"),
        // Two floats may have no order at all.
        (op(IrBinOp::Cmp, F64), "none"),
        (op(IrBinOp::Add, ScalarKind::Float { bits: 16 }), "none"),
    ]);
    let unary = |op, kind| js(unary(op, kind, jsast::id("a")));
    assert_all([
        (unary(IrUnOp::Not, ScalarKind::Bool), "!a"),
        (unary(IrUnOp::Not, I8), "~a"),
        (unary(IrUnOp::Not, U32), "~a>>>0"),
        (unary(IrUnOp::Not, U64), "BigInt.asUintN(64,~a)"),
        (unary(IrUnOp::Not, F64), "none"),
        // Not `-a`, which is `-0` for zero.
        (unary(IrUnOp::Neg, I32), "-a|0"),
        (unary(IrUnOp::Neg, F32), "-a"),
        (unary(IrUnOp::Neg, ScalarKind::Bool), "none"),
        (unary(IrUnOp::PtrMetadata, U32), "none"),
    ]);
}

#[test]
fn an_overflow_is_a_result_that_wrapping_changes() {
    let parts = |op, int: ScalarKind| {
        let (a, b) = operands();
        let parts = overflowing(op, int.int().expect("an integer"), a, b, jsast::id("t"))?;
        Some(jsast::seq(vec![parts.exact, parts.wrapped, parts.overflowed]))
    };
    assert_all([
        (js(parts(IrBinOp::AddWithOverflow, U8)), "t=a+b,t&255,(t&255)!==t"),
        (js(parts(IrBinOp::MulWithOverflow, I32)), "t=a*b,Math.imul(a,b),(t|0)!==t"),
        (js(parts(IrBinOp::MulWithOverflow, U32)), "t=a*b,Math.imul(a,b)>>>0,t>>>0!==t"),
        (js(parts(IrBinOp::MulWithOverflow, U16)), "t=a*b,t&65535,(t&65535)!==t"),
        (
            js(parts(IrBinOp::SubWithOverflow, U64)),
            "t=a-b,BigInt.asUintN(64,t),BigInt.asUintN(64,t)!==t",
        ),
        (js(parts(IrBinOp::Add, U8)), "none"),
    ]);
}

#[test]
fn a_cast_converts_only_what_the_destination_does_not_hold() {
    let cast = |from, to| js(cast(from, to, jsast::id("a")));
    assert_all([
        (cast(U8, I32), "a"),
        (cast(U8, I8), "a<<24>>24"),
        (cast(I8, U32), "a>>>0"),
        (cast(U32, I32), "a|0"),
        (cast(U32, I64), "BigInt(a)"),
        (cast(I32, U64), "BigInt.asUintN(64,BigInt(a))"),
        (cast(I64, U128), "BigInt.asUintN(128,a)"),
        (cast(U64, I128), "a"),
        // Rounding first would lose the lowest bits.
        (cast(U64, U32), "Number(BigInt.asUintN(32,a))"),
        (cast(ScalarKind::Bool, U8), "a?1:0"),
        (cast(ScalarKind::Bool, U64), "a?1n:0n"),
        (cast(ScalarKind::Char, U32), "a"),
        (cast(ScalarKind::Char, I32), "a"),
        (cast(ScalarKind::Char, U8), "a&255"),
        (cast(ScalarKind::Char, U64), "BigInt(a)"),
        (cast(U8, ScalarKind::Char), "a"),
        (cast(I32, F64), "a"),
        (cast(I32, F32), "Math.fround(a)"),
        (cast(U64, F64), "Number(a)"),
        // By way of a double it would be rounded twice.
        (cast(U64, F32), "__rt.big_f32(a)"),
        (cast(F64, F32), "Math.fround(a)"),
        (cast(F32, F64), "a"),
        (cast(F64, I8), "__rt.f2i(a,-128,127)"),
        (cast(F32, U32), "__rt.f2i(a,0,4294967295)"),
        (cast(F64, I64), "__rt.f2i_big(a,64,!0)"),
        (cast(ScalarKind::Bool, F64), "none"),
        (cast(F64, ScalarKind::Char), "none"),
        (cast(ScalarKind::FnPtr, U32), "none"),
    ]);
}

#[test]
fn a_transmute_keeps_the_bits_and_needs_the_same_size() {
    let transmute = |from, to| js(transmute(from, to, jsast::id("a")));
    assert_all([
        (transmute(U32, U32), "a"),
        (transmute(U32, I32), "a|0"),
        (transmute(I64, U64), "BigInt.asUintN(64,a)"),
        (transmute(ScalarKind::Char, U32), "a"),
        (transmute(I32, ScalarKind::Char), "a"),
        (transmute(ScalarKind::Bool, U8), "a?1:0"),
        (transmute(I8, ScalarKind::Bool), "a!==0"),
        (transmute(F32, U32), "__rt.f32_u32(a)"),
        (transmute(F64, I64), "__rt.f64_i64(a)"),
        (transmute(I32, F32), "__rt.u32_f32(a)"),
        (transmute(U64, F64), "__rt.u64_f64(a)"),
        (transmute(U64, U32), "none"),
        (transmute(F32, U64), "none"),
        (transmute(ScalarKind::Bool, U32), "none"),
    ]);
}

/// A call with the arguments `a`, `b`, …, of a function that is generic over `kinds`.
struct Named {
    kinds: Vec<ScalarKind>,
    amount: Option<f64>,
    before: RefCell<Vec<Stmt>>,
}

impl Call for Named {
    fn arg(&self, index: usize) -> Expr {
        match self.amount.filter(|_| index == 1) {
            Some(amount) => jsast::num(amount),
            None => jsast::id(["a", "b", "c", "d"][index]),
        }
    }
    fn generic(&self, index: usize) -> Option<ScalarKind> {
        self.kinds.get(index).copied()
    }
    fn temp(&self, value: Expr) -> Expr {
        let name = jsast::id(format!("t{}", self.before.borrow().len()));
        self.run(jsast::assign_stmt(name.clone(), value));
        name
    }
    fn run(&self, stmt: Stmt) {
        self.before.borrow_mut().push(stmt);
    }
}

fn call_with(name: &str, kinds: &[ScalarKind], amount: Option<f64>) -> String {
    let call = Named { kinds: kinds.to_vec(), amount, before: RefCell::default() };
    let Some(value) = intrinsic(&call, name) else { return "none".to_owned() };
    let mut stmts = call.before.into_inner();
    stmts.push(jsast::expr_stmt(value));
    render(&stmts)
}

fn call(name: &str, kind: ScalarKind) -> String {
    call_with(name, &[kind], None)
}

#[test]
fn an_integer_intrinsic_is_inline_for_numbers_and_a_function_for_bigints() {
    assert_all([
        (call("ctlz", U32), "Math.clz32(a)"),
        (call("ctlz", I8), "Math.clz32(a&255)-24"),
        (call("ctlz", U64), "__rt.ctlz(a,64)"),
        (call("cttz", U16), "t0=a;t0===0?16:31-Math.clz32(t0&-t0)"),
        (call("cttz_nonzero", U32), "t0=a;31-Math.clz32(t0&-t0)"),
        (call("cttz", I128), "__rt.cttz(a,128)"),
        (call("ctpop", U128), "__rt.ctpop(a,128)"),
        (call("bswap", U8), "a"),
        (call("bswap", U16), "t0=a;(t0>>>8|t0<<8)&65535"),
        (call("bswap", I64), "BigInt.asIntN(64,__rt.bswap(a,64))"),
        (call("bitreverse", U64), "BigInt.asUintN(64,__rt.bitreverse(a,64))"),
        (call("exact_div", U32), "a/b>>>0"),
        (call("disjoint_bitor", I32), "a|b"),
        (call("disjoint_bitor", ScalarKind::Bool), "a||b"),
        (call("integer_min", U64), "a<b?a:b"),
        (call("saturating_sub", U8), "t0=a-b;t0>255?255:t0<0?0:t0"),
        (call("carrying_mul_add", I32), "__rt.carrying_mul_add(a,b,c,d,32,!0)"),
        (call("no_such_intrinsic", U32), "none"),
        (call("ctpop", F64), "none"),
    ]);
}

#[test]
fn a_rotation_by_a_constant_is_two_shifts() {
    let left = |kind, amount| call_with("rotate_left", &[kind], Some(amount));
    assert_all([
        (left(U32, 7.0), "t0=a;(t0<<7|t0>>>25)>>>0"),
        (left(I32, 39.0), "t0=a>>>0;t0<<7|t0>>>25|0"),
        (left(U64, 7.0), "t0=a;BigInt.asUintN(64,t0<<7n|t0>>57n)"),
        (call("rotate_right", U8), "t0=a;t1=b&7;(t0<<8-t1|t0>>>t1)&255"),
        (call("rotate_left", U64), "t0=a;t1=BigInt(b&63);BigInt.asUintN(64,t0<<t1|t0>>64n-t1)"),
    ]);
}

#[test]
fn a_float_intrinsic_rounds_unless_its_result_is_exact() {
    assert_all([
        (call("floor", F32), "Math.floor(a)"),
        (call("fabs", F64), "Math.abs(a)"),
        (call("sqrt", F32), "Math.fround(Math.sqrt(a))"),
        (call("powi", F64), "Math.pow(a,b)"),
        (call("powf", F32), "Math.fround(__rt.pow(a,b))"),
        (call("minimum", F32), "Math.min(a,b)"),
        (call("maximum_number_nsz", F64), "a>b||b!==b?a:b"),
        (call("copysign", F32), "__rt.copysign(a,b)"),
        (call("fma", F64), "__rt.fma(a,b,c)"),
        (call("fma", F32), "__rt.fmaf(a,b,c)"),
        (call("fmuladd", F64), "a*b+c"),
        (call("fmuladd", F32), "Math.fround(a*b+c)"),
        (call("fadd_fast", F32), "Math.fround(a+b)"),
        (call("round", F64), "t0=a;t0<0?-Math.round(-t0):Math.round(t0)"),
        (call("floor", ScalarKind::Float { bits: 128 }), "none"),
        (call_with("float_to_int_unchecked", &[F32, U8], None), "a&255"),
        (call_with("float_to_int_unchecked", &[F64, I64], None), "BigInt(Math.trunc(a))"),
        (call_with("float_to_int_unchecked", &[U32, U8], None), "none"),
    ]);
}

#[test]
fn an_atomic_update_is_the_operator_it_is_named_after() {
    let update = |name, kind: ScalarKind| {
        let (old, operand) = operands();
        js(update(name, kind.int().expect("an integer"), old, operand))
    };
    assert_all([
        (update("xadd", U32), "a+b>>>0"),
        (update("nand", U8), "~(a&b)&255"),
        (update("nand", I64), "~(a&b)"),
        (update("max", I32), "b>a?b:a"),
        (update("umin", U64), "b<a?b:a"),
        (update("load", U32), "none"),
    ]);
}
