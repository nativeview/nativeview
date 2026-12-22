//! Region-tree emission for the link-time hybrid lowerer.

use std::collections::BTreeMap;

use nativeview_structurizer::{Flow, Label, Scrut, Test, TmpId};

use crate::body::emit::tmp_name;
use crate::ir::types::ScalarKind;
use crate::jsast::{self, BinOp, Expr, Stmt};

use super::super::LowerCx;
use super::super::mem::load_linear;
use super::{IrFlow, IrScrutinee};

pub(super) fn emit_flow(
    cx: &LowerCx<'_>,
    has_sp_frame: bool,
    region: IrFlow,
) -> (Vec<Stmt>, Vec<String>) {
    let mut emitter = IrEmitter { cx, has_sp_frame, tmps: BTreeMap::new() };
    let body = emitter.region(region);
    let temps = emitter.tmps.keys().map(|tmp| tmp_name(TmpId(*tmp))).collect();
    (body, temps)
}

pub(super) fn bias(scalar: Option<ScalarKind>) -> u128 {
    match scalar {
        Some(ScalarKind::Int { bits, signed: true }) => 1u128 << (bits - 1),
        _ => 0,
    }
}

struct IrEmitter<'a, 'b> {
    cx: &'a LowerCx<'b>,
    has_sp_frame: bool,
    tmps: BTreeMap<u32, Option<Option<ScalarKind>>>,
}

impl IrEmitter<'_, '_> {
    fn region(&mut self, region: IrFlow) -> Vec<Stmt> {
        match region {
            Flow::Seq(regions) => {
                let mut out = Vec::new();
                for r in regions {
                    let emitted = self.region(r);
                    if out.last().is_some_and(|s| matches!(s, Stmt::Throw(_)))
                        && emitted.iter().all(|s| matches!(s, Stmt::Throw(_)))
                    {
                        continue;
                    }
                    out.extend(emitted);
                }
                out
            }
            Flow::Block(stmts) => stmts,
            Flow::Labeled { label, body } => {
                let body = self.region(*body);
                vec![jsast::labeled(label_name(label), Stmt::Block(body))]
            }
            Flow::Loop { label, body } => vec![self.loop_(label, *body)],
            Flow::LetTmp { tmp, value } => {
                self.tmps.insert(tmp.0, Some(value.scalar));
                vec![jsast::assign_stmt(jsast::id(tmp_name(tmp)), value.value)]
            }
            Flow::If { scrut, test, then_, else_ } => self.if_(scrut, test, *then_, *else_),
            Flow::Switch { scrut, arms, default, label } => {
                self.switch(scrut, arms, *default, label)
            }
            Flow::Dispatch { sel, label, cases, trailing_break } => {
                vec![self.dispatch(sel, label, cases, trailing_break)]
            }
            Flow::SetSel(tmp, value) => {
                self.tmps.entry(tmp.0).or_insert(None);
                vec![jsast::assign_stmt(jsast::id(tmp_name(tmp)), jsast::num(value))]
            }
            Flow::Break(label) => vec![Stmt::Break(label.map(label_name))],
            Flow::Continue(label) => vec![Stmt::Continue(label.map(label_name))],
            Flow::Return => self.emit_return(),
            Flow::Unreachable => {
                vec![jsast::throw_error("rustc_codegen_js: entered unreachable code")]
            }
            Flow::Throw => {
                vec![jsast::throw_error("rustc_codegen_js: unwinding is not supported")]
            }
        }
    }

    fn emit_return(&self) -> Vec<Stmt> {
        let mut out = Vec::new();
        let ret_val =
            if self.cx.ir_fn.locals.is_empty() || self.cx.is_zst(self.cx.ir_fn.locals[0].ty) {
                None
            } else if self.cx.is_linear_local(0) {
                let ty = self.cx.ir_fn.locals[0].ty;
                Some(load_linear(
                    self.cx.types,
                    self.cx.byte_set,
                    ty,
                    jsast::id(self.cx.local_name(0)),
                ))
            } else if self.cx.is_js_boxed(0) {
                Some(jsast::index(jsast::id(self.cx.local_name(0)), jsast::num(0)))
            } else {
                Some(jsast::id(self.cx.local_name(0)))
            };
        if self.has_sp_frame {
            if let Some(val) = ret_val {
                if matches!(val, Expr::Ident(_)) {
                    out.push(jsast::expr_stmt(jsast::rt_call(
                        "sp_restore",
                        vec![jsast::id("$sp")],
                    )));
                    out.push(jsast::ret(val));
                } else {
                    let (bind, tmp) = self.cx.temp(val);
                    out.push(bind);
                    out.push(jsast::expr_stmt(jsast::rt_call(
                        "sp_restore",
                        vec![jsast::id("$sp")],
                    )));
                    out.push(jsast::ret(tmp));
                }
            } else {
                out.push(jsast::expr_stmt(jsast::rt_call("sp_restore", vec![jsast::id("$sp")])));
                out.push(Stmt::Return(None));
            }
        } else if let Some(val) = ret_val {
            out.push(jsast::ret(val));
        } else {
            out.push(Stmt::Return(None));
        }
        out
    }

    fn loop_(&mut self, label: Option<Label>, body: IrFlow) -> Stmt {
        let mut body = self.region(body);
        match as_while(&mut body) {
            Some((test, inner)) => match label {
                Some(label) => jsast::labeled(label_name(label), jsast::while_(test, inner)),
                None => jsast::while_(test, inner),
            },
            None => Stmt::LoopForever(label.map(label_name), body),
        }
    }

    fn if_(
        &mut self,
        scrut: Scrut<IrScrutinee>,
        test: Test,
        then_: IrFlow,
        else_: IrFlow,
    ) -> Vec<Stmt> {
        let then_ = self.region(then_);
        let else_ = self.region(else_);
        let inline = matches!(scrut, Scrut::Payload(_));
        let (value, scalar) = self.scrutinee(scrut);
        match (then_.is_empty(), else_.is_empty()) {
            (false, true) => vec![jsast::if_(emit_test(value, scalar, test, false), then_)],
            (true, false) => vec![jsast::if_(emit_test(value, scalar, test, true), else_)],
            (false, false) => {
                vec![jsast::if_else(emit_test(value, scalar, test, false), then_, else_)]
            }
            (true, true) if inline => vec![jsast::expr_stmt(value)],
            (true, true) => Vec::new(),
        }
    }

    fn switch(
        &mut self,
        scrut: Scrut<IrScrutinee>,
        arms: Vec<(Vec<u128>, IrFlow)>,
        default: IrFlow,
        label: Option<Label>,
    ) -> Vec<Stmt> {
        let scalar = match &scrut {
            Scrut::Payload(s) => s.scalar,
            Scrut::Tmp(t) => self.tmp_scalar(*t),
        };
        let mut cases: Vec<_> = arms
            .into_iter()
            .map(|(values, body)| {
                let body = self.region(body);
                let tests = values.into_iter().map(|v| case_literal(scalar, v)).collect();
                jsast::case(tests, body)
            })
            .collect();
        cases.push(jsast::default_case(self.region(default)));
        let (value, _) = self.scrutinee(scrut);
        let switch = jsast::switch(value, cases);
        match label {
            Some(label) => vec![jsast::labeled(label_name(label), switch)],
            None => vec![switch],
        }
    }

    fn dispatch(
        &mut self,
        sel: TmpId,
        label: Option<Label>,
        cases: Vec<(u32, IrFlow)>,
        trailing_break: bool,
    ) -> Stmt {
        self.tmps.entry(sel.0).or_insert(None);
        let selector = jsast::id(tmp_name(sel));
        let mut cases: Vec<_> = cases
            .into_iter()
            .map(|(value, body)| jsast::case(vec![jsast::num(value)], self.region(body)))
            .collect();
        if trailing_break && let Some(last) = cases.last_mut() {
            last.body.push(Stmt::Break(None));
        }
        cases.push(jsast::default_case(vec![jsast::throw(jsast::new(
            jsast::id("Error"),
            vec![jsast::binary(
                BinOp::Add,
                jsast::string("rustc_codegen_js: bad block "),
                selector.clone(),
            )],
        ))]));
        let mut body = vec![jsast::switch(selector, cases)];
        if trailing_break {
            body.push(Stmt::Break(None));
        }
        Stmt::LoopForever(label.map(label_name), body)
    }

    fn scrutinee(&self, scrut: Scrut<IrScrutinee>) -> (Expr, Option<ScalarKind>) {
        match scrut {
            Scrut::Payload(s) => (s.value, s.scalar),
            Scrut::Tmp(t) => (jsast::id(tmp_name(t)), self.tmp_scalar(t)),
        }
    }

    fn tmp_scalar(&self, tmp: TmpId) -> Option<ScalarKind> {
        self.tmps.get(&tmp.0).copied().flatten().flatten()
    }
}

fn label_name(label: Label) -> String {
    format!("L{}", label.0)
}

fn case_signed_val(scalar: Option<ScalarKind>, encoded: u128) -> i128 {
    let raw = encoded ^ bias(scalar);
    match scalar {
        Some(ScalarKind::Int { bits, signed: true }) => {
            let shift = 128 - u32::from(bits);
            ((raw as i128) << shift) >> shift
        }
        _ => raw as i128,
    }
}

fn case_literal(scalar: Option<ScalarKind>, encoded: u128) -> Expr {
    let raw = encoded ^ bias(scalar);
    match scalar {
        Some(ScalarKind::Bool) => jsast::boolean(raw != 0),
        Some(ScalarKind::Int { bits, signed: true }) if bits <= 32 => {
            let shift = 32 - u32::from(bits);
            let sv = ((raw as i32) << shift) >> shift;
            jsast::num(f64::from(sv))
        }
        Some(ScalarKind::Int { bits: 64, signed: true }) => {
            let sv = raw as i64;
            if sv < 0 {
                jsast::unary(jsast::UnOp::Neg, jsast::bigint(sv.unsigned_abs()))
            } else {
                jsast::bigint(sv as u64)
            }
        }
        Some(ScalarKind::Int { bits: 128, signed: true }) => {
            let sv = raw as i128;
            if sv < 0 {
                jsast::unary(jsast::UnOp::Neg, jsast::bigint(sv.unsigned_abs()))
            } else {
                jsast::bigint(sv as u128)
            }
        }
        Some(ScalarKind::Int { bits, signed: false }) if bits > 32 => jsast::bigint(raw),
        _ => jsast::num(f64::from(raw as u32)),
    }
}

fn emit_test(value: Expr, scalar: Option<ScalarKind>, test: Test, negated: bool) -> Expr {
    match test {
        Test::IsTrue => {
            if negated { jsast::not(value) } else { value }
        }
        Test::Eq(v) => {
            let op = if negated { BinOp::StrictNe } else { BinOp::StrictEq };
            jsast::binary(op, value, case_literal(scalar, v))
        }
        Test::Lt(v) => {
            let op = if negated { BinOp::Le } else { BinOp::Gt };
            jsast::binary(op, value, case_literal(scalar, v))
        }
        Test::Le(v) => {
            let op = if negated { BinOp::Lt } else { BinOp::Ge };
            jsast::binary(op, value, case_literal(scalar, v))
        }
        Test::InRange { lo, len } => {
            let is_big = matches!(scalar, Some(ScalarKind::Int { bits, .. }) if bits > 32);
            if is_big {
                let (low, high, join) = if negated {
                    (BinOp::Lt, BinOp::Gt, BinOp::Or)
                } else {
                    (BinOp::Ge, BinOp::Le, BinOp::And)
                };
                let above = jsast::binary(low, value.clone(), case_literal(scalar, lo));
                let below = jsast::binary(high, value, case_literal(scalar, lo + len - 1));
                jsast::binary(join, above, below)
            } else {
                let offset = if case_signed_val(scalar, lo) == 0 {
                    value
                } else {
                    jsast::binary(BinOp::Sub, value, case_literal(scalar, lo))
                };
                let op = if negated { BinOp::Ge } else { BinOp::Lt };
                jsast::binary(op, jsast::u32_wrap(offset), jsast::num(len as f64))
            }
        }
    }
}

fn as_while(body: &mut Vec<Stmt>) -> Option<(Expr, Vec<Stmt>)> {
    if body.iter().filter(|stmt| !matches!(stmt, Stmt::Loc(_))).count() != 1 {
        return None;
    }
    match body.pop()? {
        Stmt::If(test, then, Some(els))
            if matches!(els.as_slice(), [Stmt::Break(None)]) && !then.is_empty() =>
        {
            Some((test, then))
        }
        other => {
            body.push(other);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::classify::classify_program;
    use crate::ir::body::*;
    use crate::ir::types::{FieldLayout, ScalarKind};
    use crate::ir::{ByteSeed, TypeId, TypeInfo, TypeKind, TypeTable};
    use crate::jsast::{self, Style};
    use crate::lower::{LinStaticPool, lower_fn};

    fn render_fn(ir_fn: &IrFn, types: &TypeTable, bs: &crate::classify::ByteSet) -> String {
        let mut pool = LinStaticPool::default();
        let mut zombies = Vec::new();
        let mut stmt = lower_fn("f$h0", ir_fn, types, bs, &mut pool, &mut zombies);
        crate::minify::shorten_locals_in(&mut stmt);
        jsast::program_to_string_styled(std::slice::from_ref(&stmt), Style::Compact)
            .trim()
            .to_owned()
    }

    #[test]
    fn multi_block_if_else_structures_without_trampoline_or_sp_frame() {
        let mut types = TypeTable::default();
        let bool_ty = TypeId(1);
        let i32_ty = TypeId(2);
        types.insert(bool_ty, TypeInfo { size: 1, align: 1, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Scalar(ScalarKind::Bool) });
        types.insert(i32_ty, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Scalar(ScalarKind::Int { bits: 32, signed: true }) });
        let bs = crate::classify::ByteSet::default();

        let ir_fn = IrFn {
            arg_count: 1,
            tracks_caller: false,
            locals: vec![
                IrLocal { name: "_0".into(), ty: i32_ty, is_param: false, bare_borrowed: false, spread_arity: None },
                IrLocal { name: "flag".into(), ty: bool_ty, is_param: true, bare_borrowed: false, spread_arity: None },
            ],
            blocks: vec![
                IrBlock {
                    stmts: vec![],
                    term: IrTerm::SwitchInt {
                        discr: IrOperand::Copy(IrPlace { local: 1, projections: vec![] }),
                        discr_ty: bool_ty,
                        targets: vec![(0, 2)],
                        otherwise: 1,
                    },
                },
                IrBlock {
                    stmts: vec![IrStmt::Assign {
                        place: IrPlace { local: 0, projections: vec![] },
                        rvalue: IrRvalue::Use(IrOperand::Const(IrConst::Int { bits: 32, signed: true, value: 10 })),
                    }],
                    term: IrTerm::Goto(3),
                },
                IrBlock {
                    stmts: vec![IrStmt::Assign {
                        place: IrPlace { local: 0, projections: vec![] },
                        rvalue: IrRvalue::Use(IrOperand::Const(IrConst::Int { bits: 32, signed: true, value: 20 })),
                    }],
                    term: IrTerm::Goto(3),
                },
                IrBlock { stmts: vec![], term: IrTerm::Return },
            ],
        };
        let js = render_fn(&ir_fn, &types, &bs);
        assert!(!js.contains("switch"), "expected structured if/else, got: {js}");
        assert!(!js.contains("sp_restore") && !js.contains("__rt.sp"), "unexpected $sp frame: {js}");
        assert_eq!(js, "function f$h0(a){let b;if(a){b=10}else b=20;return b}");
    }

    #[test]
    fn transmute_elides_noop_ptr_and_scalar_sp_alloc_and_in_place_agg_skips_lin_copy() {
        let mut types = TypeTable::default();
        let u32_ty = TypeId(1);
        let i32_ty = TypeId(2);
        let ptr_u8 = TypeId(3);
        let ptr_u32 = TypeId(4);
        let u8_ty = TypeId(5);
        let pair_ty = TypeId(6);
        types.insert(u32_ty, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Scalar(ScalarKind::Int { bits: 32, signed: false }) });
        types.insert(i32_ty, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Scalar(ScalarKind::Int { bits: 32, signed: true }) });
        types.insert(u8_ty, TypeInfo { size: 1, align: 1, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Scalar(ScalarKind::Int { bits: 8, signed: false }) });
        types.insert(ptr_u8, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: u8_ty, is_mut: true, is_raw: true } });
        types.insert(ptr_u32, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: u32_ty, is_mut: true, is_raw: true } });
        types.insert(pair_ty, TypeInfo {
            size: 8,
            align: 4,
            is_sized: true,
            is_zst: false,
            is_indirect_js: true,
            kind: TypeKind::Struct {
                fields: vec![
                    FieldLayout { name: "a".into(), ty: u32_ty, offset: 0 },
                    FieldLayout { name: "b".into(), ty: i32_ty, offset: 4 },
                ],
                transparent_field: None,
                unsized_tail: None,
            },
        });
        let bs = classify_program(&types, &[ByteSeed::ByteIntrinsic { ty: pair_ty }]);

        // Transmute `*mut u8` -> `*mut u32` and `u32` -> `i32`: zero `sp_alloc` and zero `$sp` frame.
        let ir_trans = IrFn {
            arg_count: 2,
            tracks_caller: false,
            locals: vec![
                IrLocal { name: "_0".into(), ty: i32_ty, is_param: false, bare_borrowed: false, spread_arity: None },
                IrLocal { name: "p".into(), ty: ptr_u8, is_param: true, bare_borrowed: false, spread_arity: None },
                IrLocal { name: "n".into(), ty: u32_ty, is_param: true, bare_borrowed: false, spread_arity: None },
                IrLocal { name: "q".into(), ty: ptr_u32, is_param: false, bare_borrowed: false, spread_arity: None },
            ],
            blocks: vec![IrBlock {
                stmts: vec![
                    IrStmt::Assign {
                        place: IrPlace { local: 3, projections: vec![] },
                        rvalue: IrRvalue::Cast {
                            kind: IrCastKind::Transmute,
                            operand: IrOperand::Copy(IrPlace { local: 1, projections: vec![] }),
                            from_ty: ptr_u8,
                            to_ty: ptr_u32,
                        },
                    },
                    IrStmt::Assign {
                        place: IrPlace { local: 0, projections: vec![] },
                        rvalue: IrRvalue::Cast {
                            kind: IrCastKind::Transmute,
                            operand: IrOperand::Copy(IrPlace { local: 2, projections: vec![] }),
                            from_ty: u32_ty,
                            to_ty: i32_ty,
                        },
                    },
                ],
                term: IrTerm::Return,
            }],
        };
        let js_trans = render_fn(&ir_trans, &types, &bs);
        assert!(!js_trans.contains("sp_alloc"), "unexpected sp_alloc: {js_trans}");
        assert!(!js_trans.contains("sp_restore"), "unexpected sp_restore: {js_trans}");
        assert_eq!(js_trans, "function f$h0(a,b){return b|0}");

        // Returning linear aggregate initialized in-place: allocates `_0` once before return,
        // zero temporary `sp_alloc`, zero `lin_copy`, and zero `$sp` save/restore!
        let ir_agg = IrFn {
            arg_count: 2,
            tracks_caller: false,
            locals: vec![
                IrLocal { name: "_0".into(), ty: pair_ty, is_param: false, bare_borrowed: false, spread_arity: None },
                IrLocal { name: "x".into(), ty: u32_ty, is_param: true, bare_borrowed: false, spread_arity: None },
                IrLocal { name: "y".into(), ty: i32_ty, is_param: true, bare_borrowed: false, spread_arity: None },
            ],
            blocks: vec![IrBlock {
                stmts: vec![IrStmt::Assign {
                    place: IrPlace { local: 0, projections: vec![] },
                    rvalue: IrRvalue::Aggregate {
                        kind: IrAggregateKind::Struct,
                        operands: vec![
                            IrOperand::Copy(IrPlace { local: 1, projections: vec![] }),
                            IrOperand::Copy(IrPlace { local: 2, projections: vec![] }),
                        ],
                        ty: pair_ty,
                    },
                }],
                term: IrTerm::Return,
            }],
        };
        let js_agg = render_fn(&ir_agg, &types, &bs);
        assert!(!js_agg.contains("lin_copy"), "expected in-place init without lin_copy: {js_agg}");
        assert!(!js_agg.contains("sp_restore"), "expected no $sp frame for ret-only alloc: {js_agg}");
        assert_eq!(js_agg.matches("sp_alloc").count(), 1, "expected single _0 sp_alloc: {js_agg}");
    }

    #[test]
    fn dispatch_with_trailing_break_does_not_fall_through_into_default_guard() {
        use nativeview_structurizer::{Flow, TmpId};

        let types = TypeTable::default();
        let bs = crate::classify::ByteSet::default();
        let mut pool = LinStaticPool::default();
        let ir_fn = IrFn { arg_count: 0, tracks_caller: false, locals: vec![], blocks: vec![] };
        let cx = crate::lower::LowerCx {
            types: &types,
            byte_set: &bs,
            ir_fn: &ir_fn,
            lin_statics: std::cell::RefCell::new(&mut pool),
            zombies: std::cell::RefCell::new(Vec::new()),
            temps: std::cell::RefCell::new(Vec::new()),
            calls_lin_agg_ret: std::cell::Cell::new(false),
        };
        let region = Flow::Dispatch {
            sel: TmpId(0),
            label: None,
            cases: vec![(0, Flow::Block(vec![jsast::expr_stmt(jsast::num(1))]))],
            trailing_break: true,
        };
        let (stmts, _) = super::emit_flow(&cx, false, region);
        let js = jsast::program_to_string_styled(&stmts, Style::Compact);
        assert!(
            js.contains("case 0:1;break;default:throw"),
            "last dispatch case must break before default guard: {js}"
        );
    }
}
