//! Call and intrinsic lowering for the link-time hybrid lowerer.

use crate::ir::body::*;
use crate::ir::TypeId;
use crate::jsast::{self, BinOp, Expr, Stmt};

use super::LowerCx;
use super::expr::lower_transmute;
use super::mem::{load_linear, store_linear};
use super::place::{lower_operand, write_place};

pub(super) fn lower_call(
    cx: &LowerCx<'_>,
    callee: &IrCallee,
    _is_rust_call: bool,
    args: &[IrOperand],
    dest: &IrPlace,
    diverges: bool,
    caller_loc: Option<&(String, u32, u32)>,
) -> Vec<Stmt> {
    let mut out = Vec::new();
    let mut arg_exprs = Vec::with_capacity(args.len() + 1);
    for arg in args {
        let (mut pre, e) = lower_operand(cx, arg);
        out.append(&mut pre);
        arg_exprs.push(e);
    }
    if let Some((file, line, col)) = caller_loc {
        arg_exprs.push(jsast::object_of(vec![
            ("file", jsast::string(file.clone())),
            ("line", jsast::num(*line as f64)),
            ("col", jsast::num(*col as f64)),
        ]));
    }

    if let IrCallee::Intrinsic { name, type_args } = callee {
        if let Some(stmts) = lower_intrinsic(cx, name, type_args, arg_exprs, dest) {
            out.extend(stmts);
            return out;
        }
        out.push(jsast::expr_stmt(
            cx.zombie(format!("unsupported intrinsic `{name}` in hybrid lowerer")),
        ));
        return out;
    }

    let call = match callee {
        IrCallee::Nop => return out,
        IrCallee::Direct(name) => jsast::call(jsast::id(name.as_str()), arg_exprs),
        IrCallee::Runtime(name) => jsast::rt_call(name.clone(), arg_exprs),
        IrCallee::Indirect(op) => {
            let (mut pre, target) = lower_operand(cx, op);
            out.append(&mut pre);
            jsast::call(target, arg_exprs)
        }
        IrCallee::Virtual { slot } => {
            let Some((recv, rest)) = arg_exprs.split_first() else {
                out.push(jsast::expr_stmt(cx.zombie("virtual call missing receiver".to_owned())));
                return out;
            };
            let (bind, r_id) = cx.temp(recv.clone());
            out.push(bind);
            let mut cargs = vec![jsast::member(r_id.clone(), "ptr")];
            cargs.extend(rest.iter().cloned());
            jsast::call(
                jsast::index(jsast::member(r_id, "meta"), jsast::num(*slot as f64)),
                cargs,
            )
        }
        IrCallee::Unsupported(msg) => cx.zombie(msg.clone()),
        IrCallee::Intrinsic { .. } => unreachable!(),
    };

    if diverges {
        out.push(jsast::expr_stmt(call));
        out.push(jsast::throw_error("rustc_codegen_js: diverging call returned"));
    } else if cx.is_zst(cx.local_info(dest.local).ty) && dest.projections.is_empty() {
        out.push(jsast::expr_stmt(call));
    } else {
        out.extend(write_place(cx, dest, call));
    }
    out
}

fn lower_intrinsic(
    cx: &LowerCx<'_>,
    name: &str,
    type_args: &[TypeId],
    args: Vec<Expr>,
    dest: &IrPlace,
) -> Option<Vec<Stmt>> {
    let t0 = type_args.first().copied();
    match name {
        "transmute" | "transmute_unchecked" => {
            let from_ty = type_args.first().copied()?;
            let to_ty = type_args.get(1).copied()?;
            let val = args.into_iter().next()?;
            let (mut pre, expr) = lower_transmute(cx, from_ty, to_ty, val);
            pre.extend(write_place(cx, dest, expr));
            Some(pre)
        }
        "raw_eq" => {
            let ty = t0?;
            let mut it = args.into_iter();
            let a = it.next()?;
            let b = it.next()?;
            let expr = if cx.byte_set.contains(ty) {
                jsast::rt_call("lin_eq", vec![a, b, jsast::num(cx.type_size(ty) as f64)])
            } else {
                jsast::binary(BinOp::StrictEq, a, b)
            };
            Some(write_place(cx, dest, expr))
        }
        "ptr_mask" => {
            let mut it = args.into_iter();
            let p = it.next()?;
            let mask = it.next()?;
            let expr = jsast::binary(
                BinOp::UShr,
                jsast::binary(BinOp::BitAnd, p, mask),
                jsast::num(0),
            );
            Some(write_place(cx, dest, expr))
        }
        "read_via_copy" | "volatile_load" | "unaligned_volatile_load" => {
            let ty = t0?;
            let p = args.into_iter().next()?;
            let expr = load_linear(cx.types, cx.byte_set, ty, p);
            Some(write_place(cx, dest, expr))
        }
        "write_via_move" | "volatile_store" | "unaligned_volatile_store" => {
            let ty = t0?;
            let mut it = args.into_iter();
            let p = it.next()?;
            let v = it.next()?;
            Some(store_linear(cx.types, cx.byte_set, ty, p, v))
        }
        "copy" | "copy_nonoverlapping" => {
            let ty = t0?;
            let mut it = args.into_iter();
            let src = it.next()?;
            let dst = it.next()?;
            let count = it.next()?;
            let stride = cx.type_size(ty);
            let bytes = if stride <= 1 {
                count
            } else {
                jsast::binary(BinOp::Mul, count, jsast::num(stride as f64))
            };
            Some(vec![jsast::expr_stmt(jsast::rt_call("lin_copy", vec![dst, src, bytes]))])
        }
        "write_bytes" | "volatile_set_memory" => {
            let ty = t0?;
            let mut it = args.into_iter();
            let dst = it.next()?;
            let byte = it.next()?;
            let count = it.next()?;
            let stride = cx.type_size(ty);
            let bytes = if stride <= 1 {
                count
            } else {
                jsast::binary(BinOp::Mul, count, jsast::num(stride as f64))
            };
            Some(vec![jsast::expr_stmt(jsast::rt_call(
                "lin_write_bytes",
                vec![dst, byte, bytes],
            ))])
        }
        "compare_bytes" => {
            let mut it = args.into_iter();
            let a = it.next()?;
            let b = it.next()?;
            let count = it.next()?;
            let expr = jsast::rt_call("lin_compare_bytes", vec![a, b, count]);
            Some(write_place(cx, dest, expr))
        }
        "offset" | "arith_offset" => {
            let ty = t0?;
            let mut it = args.into_iter();
            let p = it.next()?;
            let count = it.next()?;
            let stride = cx.type_size(ty);
            let delta = if stride <= 1 {
                count
            } else {
                jsast::binary(BinOp::Mul, count, jsast::num(stride as f64))
            };
            let expr =
                jsast::binary(BinOp::UShr, jsast::binary(BinOp::Add, p, delta), jsast::num(0));
            Some(write_place(cx, dest, expr))
        }
        "ptr_offset_from" | "ptr_offset_from_unsigned" => {
            let ty = t0?;
            let mut it = args.into_iter();
            let a = it.next()?;
            let b = it.next()?;
            let stride = cx.type_size(ty).max(1);
            let diff = jsast::binary(BinOp::Sub, a, b);
            let expr = if stride == 1 {
                diff
            } else {
                jsast::binary(
                    BinOp::BitOr,
                    jsast::binary(BinOp::Div, diff, jsast::num(stride as f64)),
                    jsast::num(0),
                )
            };
            Some(write_place(cx, dest, expr))
        }
        "size_of" => {
            let sz = t0.map_or(0, |t| cx.type_size(t));
            Some(write_place(cx, dest, jsast::num(sz as f64)))
        }
        "align_of" => {
            let al = t0.map_or(1, |t| cx.type_align(t));
            Some(write_place(cx, dest, jsast::num(al as f64)))
        }
        _ => None,
    }
}
