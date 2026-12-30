//! Extended intrinsic lowering for the link-time hybrid lowerer (atomics, `size_of_val` and
//! `align_of_val`, `typed_swap_nonoverlapping`, `catch_unwind`). Those on numbers are in
//! [`numeric`], which the compile-time lowering shares.

use std::cell::RefCell;

use crate::ir::body::IrPlace;
use crate::ir::types::{ScalarKind, TypeKind};
use crate::ir::TypeId;
use crate::jsast::{self, BinOp, Expr, Stmt};
use crate::numeric;

use super::LowerCx;
use super::expr::lower_pair;
use super::mem::is_linear_aggregate;
use super::operand::peel_scalar_kind;
use super::place::write_place;

pub(super) fn lower_ext_intrinsic(
    cx: &LowerCx<'_>,
    name: &str,
    type_args: &[TypeId],
    args: Vec<Expr>,
    dest: &IrPlace,
) -> Option<Vec<Stmt>> {
    let t0 = type_args.first().copied();
    let arg = |i: usize| args.get(i).cloned().unwrap_or_else(jsast::undefined);

    match name {
        "cold_path"
        | "assert_inhabited"
        | "assert_zero_valid"
        | "assert_mem_uninitialized_valid"
        | "atomic_fence"
        | "atomic_singlethreadfence" => Some(Vec::new()),

        "black_box" => Some(write_place(cx, dest, arg(0))),

        "select_unpredictable" => {
            let expr = jsast::cond(arg(0), arg(1), arg(2));
            Some(write_place(cx, dest, expr))
        }

        "size_of_val" | "align_of_val" => {
            let ty = t0?;
            let size = name == "size_of_val";
            let expr = if let Some(layout) = crate::ptr::DstLayout::get(cx.types, ty) {
                layout.measure(arg(0), size)
            } else if size {
                jsast::num(cx.type_size(ty))
            } else {
                jsast::num(cx.type_align(ty))
            };
            Some(write_place(cx, dest, expr))
        }

        "vtable_size" | "vtable_align" => {
            let expr = crate::ptr::vtable_layout(arg(0), name == "vtable_size");
            Some(write_place(cx, dest, expr))
        }

        "typed_swap_nonoverlapping" => {
            let ty = t0?;
            let size = cx.type_size(ty);
            if size == 0 {
                return Some(Vec::new());
            }
            let (ba, a) = cx.temp(arg(0));
            let (bb, b) = cx.temp(arg(1));
            let mut stmts = vec![ba, bb];
            if cx.byte_set.contains(ty) {
                let (bt, tmp) = cx.temp(jsast::rt_call(
                    "sp_alloc",
                    vec![jsast::num(size as f64), jsast::num(cx.type_align(ty) as f64)],
                ));
                stmts.push(bt);
                let sz = jsast::num(size as f64);
                stmts.push(jsast::expr_stmt(jsast::rt_call(
                    "lin_copy",
                    vec![tmp.clone(), a.clone(), sz.clone()],
                )));
                stmts.push(jsast::expr_stmt(jsast::rt_call(
                    "lin_copy",
                    vec![a, b.clone(), sz.clone()],
                )));
                stmts.push(jsast::expr_stmt(jsast::rt_call("lin_copy", vec![b, tmp, sz])));
            } else {
                let mut args = vec![a, b];
                args.extend(cx.copy_fn(ty));
                stmts.push(jsast::expr_stmt(jsast::rt_call("swap", args)));
            }
            Some(stmts)
        }

        "catch_unwind" => {
            let try_fn = arg(0);
            let data = arg(1);
            let mut stmts = vec![jsast::expr_stmt(jsast::call(try_fn, vec![data]))];
            let dest_ty = cx.local_info(dest.local).ty;
            let ok_val = if matches!(
                cx.types.get(dest_ty).map(|i| &i.kind),
                Some(TypeKind::Scalar(ScalarKind::Bool))
            ) {
                jsast::boolean(false)
            } else {
                jsast::num(0)
            };
            stmts.extend(write_place(cx, dest, ok_val));
            Some(stmts)
        }

        _ => match name.strip_prefix("atomic_") {
            Some(name) => lower_atomic(cx, name, t0?, args, dest),
            None => lower_numeric(cx, name, type_args, &args, dest),
        },
    }
}

/// A call of an intrinsic on scalars.
struct NumericCall<'a, 'b> {
    cx: &'a LowerCx<'b>,
    type_args: &'a [TypeId],
    args: &'a [Expr],
    /// What runs before it.
    before: RefCell<Vec<Stmt>>,
}

impl numeric::Call for NumericCall<'_, '_> {
    fn arg(&self, index: usize) -> Expr {
        self.args.get(index).cloned().unwrap_or_else(jsast::undefined)
    }

    fn generic(&self, index: usize) -> Option<ScalarKind> {
        peel_scalar_kind(self.cx.types, *self.type_args.get(index)?)
    }

    fn temp(&self, value: Expr) -> Expr {
        let (bind, name) = self.cx.temp(value);
        self.run(bind);
        name
    }

    fn run(&self, stmt: Stmt) {
        self.before.borrow_mut().push(stmt);
    }
}

fn lower_numeric(
    cx: &LowerCx<'_>,
    name: &str,
    type_args: &[TypeId],
    args: &[Expr],
    dest: &IrPlace,
) -> Option<Vec<Stmt>> {
    let call = NumericCall { cx, type_args, args, before: RefCell::default() };
    let mut value = numeric::intrinsic(&call, name)?;
    let mut out = call.before.into_inner();
    let ty = super::cfg::place_ty(cx, dest);
    if is_linear_aggregate(cx.types, cx.byte_set, ty) {
        // Two words of a product.
        let (bind, pair) = cx.temp(value);
        out.push(bind);
        let parts = [0, 1].map(|index| jsast::index(pair.clone(), jsast::num(index)));
        let (more, address) = lower_pair(cx, ty, parts);
        out.extend(more);
        value = address;
    }
    out.extend(write_place(cx, dest, value));
    Some(out)
}

fn lower_atomic(
    cx: &LowerCx<'_>,
    name: &str,
    ty: TypeId,
    args: Vec<Expr>,
    dest: &IrPlace,
) -> Option<Vec<Stmt>> {
    let arg = |i: usize| args.get(i).cloned().unwrap_or_else(jsast::undefined);
    let (bp, p) = cx.temp(arg(0));
    let is_lin = jsast::method_call(jsast::id("Number"), "isInteger", vec![p.clone()]);
    let read_cur = jsast::cond(
        is_lin.clone(),
        cx.load_linear(ty, p.clone()),
        jsast::index(jsast::member(p.clone(), "buf"), jsast::member(p.clone(), "off")),
    );
    let write_val = |val: Expr| -> Stmt {
        jsast::if_else(
            is_lin.clone(),
            cx.store_linear(ty, p.clone(), val.clone()),
            vec![jsast::expr_stmt(jsast::assign(
                jsast::index(jsast::member(p.clone(), "buf"), jsast::member(p.clone(), "off")),
                val,
            ))],
        )
    };

    let mut stmts = vec![bp];
    let result = match name {
        "load" => read_cur,
        "store" => {
            stmts.push(write_val(arg(1)));
            return Some(stmts);
        }
        "xchg" => {
            let (bind, old) = cx.temp(read_cur);
            stmts.extend([bind, write_val(arg(1))]);
            old
        }
        "cxchg" | "cxchgweak" => {
            let (bind, old) = cx.temp(read_cur);
            let (compare, is_same) =
                cx.temp(jsast::binary(BinOp::StrictEq, old.clone(), arg(1)));
            let replace = jsast::if_(is_same.clone(), vec![write_val(arg(2))]);
            stmts.extend([bind, compare, replace]);
            let (more, pair) = lower_pair(cx, super::cfg::place_ty(cx, dest), [old, is_same]);
            stmts.extend(more);
            pair
        }
        _ => {
            let int = peel_scalar_kind(cx.types, ty)?.int()?;
            let (bind, old) = cx.temp(read_cur);
            let updated = numeric::update(name, int, old.clone(), arg(1))?;
            stmts.extend([bind, write_val(updated)]);
            old
        }
    };
    stmts.extend(write_place(cx, dest, result));
    Some(stmts)
}
