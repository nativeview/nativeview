//! Region-tree emission for the link-time hybrid lowerer.

use std::collections::{BTreeMap, HashMap};

use nativeview_structurizer::{Scrut, Test, TmpId};

use crate::body::emit::{FlowEmitOps, compare, emit_flow_region, tmp_name};
use crate::classify::peel_transparent_id;
use crate::ir::TypeKind;
use crate::ir::types::{Int, ScalarKind};
use crate::jsast::{self, Expr, Stmt};

use super::super::LowerCx;
use super::{IrFlow, IrScrutinee};

/// Whether `ty` is an owned object-model aggregate (struct/tuple/array/enum/closure/union)
/// whose stack local may be promoted to linear memory and reclaimed via `__rt._free_locals`.
pub(in crate::lower) fn is_owned_stack_agg(types: &crate::ir::TypeTable, ty: crate::ir::TypeId) -> bool {
    let peeled = peel_transparent_id(types, ty);
    types.get(peeled).is_some_and(|info| {
        !info.is_zst
            && info.is_indirect_js
            && matches!(
                info.kind,
                TypeKind::Struct { .. }
                    | TypeKind::Tuple { .. }
                    | TypeKind::Array { .. }
                    | TypeKind::Enum { .. }
                    | TypeKind::Closure { .. }
                    | TypeKind::Union { .. }
            )
    })
}

/// Collects owned object-model stack locals (including by-value parameters) that were borrowed in
/// a hybrid function so `emit_return` can reclaim any promoted linear memory deterministically (`P1-1`).
pub(super) fn promoted_stack_locals(
    cx: &LowerCx<'_>,
    total_writes: &HashMap<String, usize>,
) -> (Vec<String>, bool) {
    if cx.byte_set.is_empty() || !cx.reclaim_locals {
        return (Vec::new(), false);
    }
    let mut locals = Vec::new();
    let mut free_ret = false;
    for (idx, local) in cx.ir_fn.locals.iter().enumerate() {
        let idx = idx as u32;
        if cx.is_linear_local(idx) || !cx.is_borrowed(idx) {
            continue;
        }
        let writes = total_writes.get(&local.name).copied().unwrap_or(0);
        if writes == 0 && (!local.is_param || local.spread_arity.is_some()) {
            continue;
        }
        if !(cx.is_js_boxed(idx) || is_owned_stack_agg(cx.types, local.ty)) {
            continue;
        }
        if idx == 0 {
            free_ret = true;
        } else {
            locals.push(local.name.clone());
        }
    }
    (locals, free_ret)
}

pub(super) fn emit_flow(
    cx: &LowerCx<'_>,
    has_sp_frame: bool,
    free_locals: Vec<String>,
    free_ret: bool,
    region: IrFlow,
) -> (Vec<Stmt>, Vec<String>) {
    let mut emitter = IrEmitter { cx, has_sp_frame, free_locals, free_ret, tmps: BTreeMap::new() };
    let body = emitter.region(region);
    let temps = emitter.tmps.keys().map(|tmp| tmp_name(TmpId(*tmp))).collect();
    (body, temps)
}

struct IrEmitter<'a, 'b> {
    cx: &'a LowerCx<'b>,
    has_sp_frame: bool,
    free_locals: Vec<String>,
    free_ret: bool,
    tmps: BTreeMap<u32, Option<Option<ScalarKind>>>,
}

impl FlowEmitOps<IrScrutinee> for IrEmitter<'_, '_> {
    type ScrutTy = Option<ScalarKind>;

    fn emit_let_tmp(&mut self, tmp: TmpId, value: IrScrutinee) -> Vec<Stmt> {
        self.tmps.insert(tmp.0, Some(value.scalar));
        vec![jsast::assign_stmt(jsast::id(tmp_name(tmp)), value.value)]
    }
    fn try_eval_const_test(&self, scrut: &IrScrutinee, test: Test) -> Option<bool> {
        match (&scrut.value, test) {
            (Expr::Bool(b), Test::IsTrue) => Some(*b),
            _ => None,
        }
    }
    fn resolve_scrut(&mut self, scrut: Scrut<IrScrutinee>) -> (Expr, Option<ScalarKind>) {
        self.scrutinee(scrut)
    }
    fn scrut_ty(&self, scrut: &Scrut<IrScrutinee>) -> Option<ScalarKind> {
        match scrut {
            Scrut::Payload(s) => s.scalar,
            Scrut::Tmp(t) => self.tmp_scalar(*t),
        }
    }
    fn emit_test(
        &self,
        value: Expr,
        scalar: Option<ScalarKind>,
        test: Test,
        negated: bool,
    ) -> Expr {
        let is_wide = scalar.and_then(ScalarKind::int).is_some_and(Int::is_wide);
        let literal = |encoded| case_literal(scalar, encoded);
        compare(value, test, negated, is_wide, literal, || self.cx.fresh_temp_name())
    }
    fn case_literal(&self, scalar: Option<ScalarKind>, encoded: u128) -> Expr {
        case_literal(scalar, encoded)
    }
    fn record_sel_tmp(&mut self, tmp: TmpId) {
        self.tmps.entry(tmp.0).or_insert(None);
    }
    fn emit_return(&mut self) -> Vec<Stmt> {
        IrEmitter::emit_return(self)
    }
}

impl IrEmitter<'_, '_> {
    fn region(&mut self, region: IrFlow) -> Vec<Stmt> {
        emit_flow_region(self, region)
    }

    fn emit_return(&self) -> Vec<Stmt> {
        let mut out = Vec::new();
        let ret_val =
            if self.cx.ir_fn.locals.is_empty() || self.cx.is_zst(self.cx.ir_fn.locals[0].ty) {
                None
            } else if self.cx.is_linear_local(0) {
                let ty = self.cx.ir_fn.locals[0].ty;
                Some(self.cx.load_linear(ty, jsast::id(self.cx.local_name(0))))
            } else if self.cx.is_js_boxed(0) {
                Some(jsast::index(jsast::id(self.cx.local_name(0)), jsast::num(0)))
            } else if self.free_ret {
                Some(jsast::rt_call("_own", vec![jsast::id(self.cx.local_name(0))]))
            } else {
                Some(jsast::id(self.cx.local_name(0)))
            };
        let has_cleanup = self.has_sp_frame || !self.free_locals.is_empty() || self.free_ret;
        let push_cleanup = |out: &mut Vec<Stmt>| {
            if !self.free_locals.is_empty() || self.free_ret {
                let mut args: Vec<Expr> = self.free_locals.iter().cloned().map(jsast::id).collect();
                if self.free_ret {
                    args.push(jsast::id(self.cx.local_name(0)));
                }
                out.push(jsast::expr_stmt(jsast::rt_call("_free_locals", args)));
            }
            if self.has_sp_frame {
                out.push(jsast::expr_stmt(jsast::rt_call("sp_restore", vec![jsast::id("$sp")])));
            }
        };
        if has_cleanup {
            if let Some(val) = ret_val {
                if matches!(val, Expr::Ident(_)) && !self.free_ret {
                    push_cleanup(&mut out);
                    out.push(jsast::ret(val));
                } else {
                    let (bind, tmp) = self.cx.temp(val);
                    out.push(bind);
                    push_cleanup(&mut out);
                    out.push(jsast::ret(tmp));
                }
            } else {
                push_cleanup(&mut out);
                out.push(Stmt::Return(None));
            }
        } else if let Some(val) = ret_val {
            out.push(jsast::ret(val));
        } else {
            out.push(Stmt::Return(None));
        }
        out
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

/// A case value, which the structurizer has in the order of the values (`body::cfg`), as a literal.
fn case_literal(scalar: Option<ScalarKind>, encoded: u128) -> Expr {
    let scalar = scalar.unwrap_or(ScalarKind::Int(Int::U32));
    let raw = encoded ^ scalar.int().map_or(0, Int::bias);
    scalar.literal(raw).unwrap_or_else(|| Int::U32.literal(raw))
}

#[cfg(test)]
mod tests {
    use crate::classify::classify_program;
    use crate::ir::body::*;
    use crate::ir::types::{FieldLayout, Int, ScalarKind};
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
        types.insert(i32_ty, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Scalar(ScalarKind::Int(Int { bits: 32, signed: true })) });
        let bs = crate::classify::ByteSet::default();

        let ir_fn = IrFn {
            arg_count: 1,
            tracks_caller: false,
            locals: vec![
                IrLocal { name: "_0".into(), ty: i32_ty, is_param: false, bare_borrowed: false, keeps_object: false, spread_arity: None },
                IrLocal { name: "flag".into(), ty: bool_ty, is_param: true, bare_borrowed: false, keeps_object: false, spread_arity: None },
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
        assert_eq!(js, "function f$h0(a){return a?10:20}");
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
        types.insert(u32_ty, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Scalar(ScalarKind::Int(Int { bits: 32, signed: false })) });
        types.insert(i32_ty, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Scalar(ScalarKind::Int(Int { bits: 32, signed: true })) });
        types.insert(u8_ty, TypeInfo { size: 1, align: 1, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Scalar(ScalarKind::Int(Int { bits: 8, signed: false })) });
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
                is_rc_inner: false,
            },
        });
        let bs = classify_program(&types, &[ByteSeed::ByteIntrinsic { ty: pair_ty }]);

        // Transmute `*mut u8` -> `*mut u32` and `u32` -> `i32`: zero `sp_alloc` and zero `$sp` frame.
        let ir_trans = IrFn {
            arg_count: 2,
            tracks_caller: false,
            locals: vec![
                IrLocal { name: "_0".into(), ty: i32_ty, is_param: false, bare_borrowed: false, keeps_object: false, spread_arity: None },
                IrLocal { name: "p".into(), ty: ptr_u8, is_param: true, bare_borrowed: false, keeps_object: false, spread_arity: None },
                IrLocal { name: "n".into(), ty: u32_ty, is_param: true, bare_borrowed: false, keeps_object: false, spread_arity: None },
                IrLocal { name: "q".into(), ty: ptr_u32, is_param: false, bare_borrowed: false, keeps_object: false, spread_arity: None },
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
                IrLocal { name: "_0".into(), ty: pair_ty, is_param: false, bare_borrowed: false, keeps_object: false, spread_arity: None },
                IrLocal { name: "x".into(), ty: u32_ty, is_param: true, bare_borrowed: false, keeps_object: false, spread_arity: None },
                IrLocal { name: "y".into(), ty: i32_ty, is_param: true, bare_borrowed: false, keeps_object: false, spread_arity: None },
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
            borrowed: Vec::new(),
            proj_written: Vec::new(),
            may_overwrite: Vec::new(),
            reclaim_locals: true,
            lin_statics: std::cell::RefCell::new(&mut pool),
            zombies: std::cell::RefCell::new(Vec::new()),
            temps: std::cell::RefCell::new(Vec::new()),
        };
        let region = Flow::Dispatch {
            sel: TmpId(0),
            label: None,
            cases: vec![(0, Flow::Block(vec![jsast::expr_stmt(jsast::num(1))]))],
            trailing_break: true,
        };
        let (stmts, _) = super::emit_flow(&cx, false, Vec::new(), false, region);
        let js = jsast::program_to_string_styled(&stmts, Style::Compact);
        assert!(
            js.contains("case 0:1;break;default:throw"),
            "last dispatch case must break before default guard: {js}"
        );
    }
}
