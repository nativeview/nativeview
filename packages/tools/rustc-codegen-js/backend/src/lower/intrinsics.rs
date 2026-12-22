//! Extended intrinsic lowering for the link-time hybrid lowerer (math, bit ops, atomics,
//! `size_of_val`/`align_of_val`, `typed_swap_nonoverlapping`, `catch_unwind`).

use crate::ir::body::IrPlace;
use crate::ir::types::{ScalarKind, TypeKind};
use crate::ir::TypeId;
use crate::jsast::{self, BinOp, Expr, Stmt};

use super::LowerCx;
use super::mem::{load_linear, store_linear};
use super::operand::mask_int;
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

        // Unary Math.* intrinsics.
        "fabs" | "fabsf32" | "fabsf64" => {
            Some(write_place(cx, dest, math_call("abs", vec![arg(0)])))
        }
        "copysign" | "copysignf32" | "copysignf64" => {
            Some(write_place(cx, dest, jsast::rt_call("copysign", vec![arg(0), arg(1)])))
        }
        "bitreverse" => {
            let ty = t0?;
            let bits = cx.type_size(ty).max(1) * 8;
            let expr =
                mask_int(cx.types, ty, jsast::rt_call("bitreverse", vec![arg(0), jsast::num(bits as f64)]));
            Some(write_place(cx, dest, expr))
        }
        "sin" | "sinf32" | "sinf64" => {
            Some(write_place(cx, dest, math_call("sin", vec![arg(0)])))
        }
        "cos" | "cosf32" | "cosf64" => {
            Some(write_place(cx, dest, math_call("cos", vec![arg(0)])))
        }
        "sqrt" | "sqrtf32" | "sqrtf64" => {
            Some(write_place(cx, dest, math_call("sqrt", vec![arg(0)])))
        }
        "floor" | "floorf32" | "floorf64" => {
            Some(write_place(cx, dest, math_call("floor", vec![arg(0)])))
        }
        "ceil" | "ceilf32" | "ceilf64" => {
            Some(write_place(cx, dest, math_call("ceil", vec![arg(0)])))
        }
        "round" | "roundf32" | "roundf64" => {
            Some(write_place(cx, dest, math_call("round", vec![arg(0)])))
        }
        "trunc" | "truncf32" | "truncf64" => {
            Some(write_place(cx, dest, math_call("trunc", vec![arg(0)])))
        }
        "exp" | "expf32" | "expf64" => {
            Some(write_place(cx, dest, math_call("exp", vec![arg(0)])))
        }
        "exp2" | "exp2f32" | "exp2f64" => {
            Some(write_place(cx, dest, math_call("pow", vec![jsast::num(2), arg(0)])))
        }
        "log" | "logf32" | "logf64" => {
            Some(write_place(cx, dest, math_call("log", vec![arg(0)])))
        }
        "log2" | "log2f32" | "log2f64" => {
            Some(write_place(cx, dest, math_call("log2", vec![arg(0)])))
        }
        "log10" | "log10f32" | "log10f64" => {
            Some(write_place(cx, dest, math_call("log10", vec![arg(0)])))
        }
        "powf" | "powf32" | "powf64" | "powi" | "powif32" | "powif64" => {
            Some(write_place(cx, dest, math_call("pow", vec![arg(0), arg(1)])))
        }
        "minimum_number_nsz" | "minnumf32" | "minnumf64" | "minimumf32" | "minimumf64" => {
            let expr = nan_preserving_minmax(arg(0), arg(1), "min");
            Some(write_place(cx, dest, expr))
        }
        "maximum_number_nsz" | "maxnumf32" | "maxnumf64" | "maximumf32" | "maximumf64" => {
            let expr = nan_preserving_minmax(arg(0), arg(1), "max");
            Some(write_place(cx, dest, expr))
        }

        "integer_min" => {
            let a = jsast::id("$a");
            let b = jsast::id("$b");
            let expr = jsast::call(
                jsast::arrow(
                    vec!["$a".to_owned(), "$b".to_owned()],
                    jsast::cond(jsast::binary(BinOp::Lt, a.clone(), b.clone()), a, b),
                ),
                vec![arg(0), arg(1)],
            );
            Some(write_place(cx, dest, expr))
        }
        "integer_max" => {
            let a = jsast::id("$a");
            let b = jsast::id("$b");
            let expr = jsast::call(
                jsast::arrow(
                    vec!["$a".to_owned(), "$b".to_owned()],
                    jsast::cond(jsast::binary(BinOp::Gt, a.clone(), b.clone()), a, b),
                ),
                vec![arg(0), arg(1)],
            );
            Some(write_place(cx, dest, expr))
        }

        "saturating_add" | "saturating_sub" => {
            let ty = t0?;
            let expr = saturating_arith(cx, ty, name == "saturating_add", arg(0), arg(1));
            Some(write_place(cx, dest, expr))
        }

        "carrying_mul_add" => {
            let ty = t0?;
            let (bits, signed) = match cx.types.get(ty).map(|i| &i.kind) {
                Some(TypeKind::Scalar(ScalarKind::Int { bits, signed })) => (*bits, *signed),
                _ => (32, false),
            };
            let call = jsast::rt_call(
                "carrying_mul_add",
                vec![
                    arg(0),
                    arg(1),
                    arg(2),
                    arg(3),
                    jsast::num(f64::from(bits)),
                    jsast::boolean(signed),
                ],
            );
            let (mut out, resolved, _) = super::place::resolve_place(cx, dest);
            match resolved {
                super::place::ResolvedPlace::Linear { addr, ty: dest_ty } => {
                    let (bind_r, res_id) = cx.temp(call);
                    let (bind_a, addr_id) = cx.temp(addr);
                    out.push(bind_r);
                    out.push(bind_a);
                    if let Some(TypeKind::Tuple { fields }) =
                        cx.types.get(dest_ty).map(|i| &i.kind)
                    {
                        for (i, f) in fields.iter().enumerate() {
                            out.extend(store_linear(
                                cx.types,
                                cx.byte_set,
                                f.ty,
                                super::mem::addr_offset(addr_id.clone(), f.offset),
                                jsast::index(res_id.clone(), jsast::num(i as f64)),
                            ));
                        }
                    }
                    Some(out)
                }
                _ => Some(write_place(cx, dest, call)),
            }
        }

        "rotate_left" | "rotate_right" => {
            let ty = t0?;
            let expr = rotate_int(cx, ty, name == "rotate_left", arg(0), arg(1));
            Some(write_place(cx, dest, expr))
        }

        "bswap" => {
            let ty = t0?;
            let expr = bswap_int(cx, ty, arg(0));
            Some(write_place(cx, dest, expr))
        }

        "size_of_val" => {
            let ty = t0?;
            let p = arg(0);
            let expr = match cx.types.get(ty).map(|i| &i.kind) {
                Some(TypeKind::Slice(elem)) => {
                    let stride = cx.type_size(*elem);
                    jsast::binary(
                        BinOp::UShr,
                        jsast::method_call(
                            jsast::id("Math"),
                            "imul",
                            vec![jsast::member(p, "len"), jsast::num(stride as f64)],
                        ),
                        jsast::num(0),
                    )
                }
                Some(TypeKind::Str) => jsast::rt_call("str_len", vec![p]),
                Some(TypeKind::DynTrait) => {
                    jsast::index(jsast::member(p, "meta"), jsast::num(1))
                }
                _ => jsast::num(cx.type_size(ty) as f64),
            };
            Some(write_place(cx, dest, expr))
        }
        "align_of_val" => {
            let ty = t0?;
            let p = arg(0);
            let expr = match cx.types.get(ty).map(|i| &i.kind) {
                Some(TypeKind::Slice(elem)) => jsast::num(cx.type_align(*elem) as f64),
                Some(TypeKind::Str) => jsast::num(1),
                Some(TypeKind::DynTrait) => {
                    jsast::index(jsast::member(p, "meta"), jsast::num(2))
                }
                _ => jsast::num(cx.type_align(ty) as f64),
            };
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
                let a_slot = jsast::index(jsast::member(a.clone(), "buf"), jsast::member(a.clone(), "off"));
                let b_slot = jsast::index(jsast::member(b.clone(), "buf"), jsast::member(b.clone(), "off"));
                let (bt, tmp) = cx.temp(a_slot.clone());
                stmts.push(bt);
                stmts.push(jsast::expr_stmt(jsast::assign(a_slot, b_slot.clone())));
                stmts.push(jsast::expr_stmt(jsast::assign(b_slot, tmp)));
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

        _ if name.starts_with("atomic_") => lower_atomic(cx, name, t0?, args, dest),

        _ => None,
    }
}

fn math_call(method: &str, args: Vec<Expr>) -> Expr {
    jsast::method_call(jsast::id("Math"), method, args)
}

fn nan_preserving_minmax(a_val: Expr, b_val: Expr, op: &str) -> Expr {
    let a = jsast::id("$a");
    let b = jsast::id("$b");
    let is_nan = |e: Expr| jsast::method_call(jsast::id("Number"), "isNaN", vec![e]);
    let body = jsast::cond(
        is_nan(a.clone()),
        b.clone(),
        jsast::cond(is_nan(b.clone()), a.clone(), math_call(op, vec![a, b])),
    );
    jsast::call(jsast::arrow(vec!["$a".to_owned(), "$b".to_owned()], body), vec![a_val, b_val])
}

fn int_bounds(bits: u16, signed: bool) -> (Expr, Expr) {
    if bits <= 32 {
        if signed {
            let min = -(1i64 << (bits - 1));
            let max = (1i64 << (bits - 1)) - 1;
            (jsast::num(min as f64), jsast::num(max as f64))
        } else {
            let max = (1u64 << bits) - 1;
            (jsast::num(0), jsast::num(max as f64))
        }
    } else if signed {
        let max = (1u128 << (bits - 1)) - 1;
        let min = jsast::unary(jsast::UnOp::Neg, jsast::bigint(1u128 << (bits - 1)));
        (min, jsast::bigint(max))
    } else {
        let max = if bits == 128 { u128::MAX } else { (1u128 << bits) - 1 };
        (jsast::bigint(0u32), jsast::bigint(max))
    }
}

fn saturating_arith(cx: &LowerCx<'_>, ty: TypeId, is_add: bool, lhs: Expr, rhs: Expr) -> Expr {
    let (bits, signed) = match cx.types.get(ty).map(|i| &i.kind) {
        Some(TypeKind::Scalar(ScalarKind::Int { bits, signed })) => (*bits, *signed),
        _ => (32, false),
    };
    let (min_e, max_e) = int_bounds(bits, signed);
    let r = jsast::id("$r");
    let sum = jsast::binary(if is_add { BinOp::Add } else { BinOp::Sub }, lhs, rhs);
    let clamped = jsast::cond(
        jsast::binary(BinOp::Lt, r.clone(), min_e.clone()),
        min_e,
        jsast::cond(jsast::binary(BinOp::Gt, r.clone(), max_e.clone()), max_e, r),
    );
    jsast::call(jsast::arrow(vec!["$r".to_owned()], clamped), vec![sum])
}

fn rotate_int(cx: &LowerCx<'_>, ty: TypeId, is_left: bool, v: Expr, n: Expr) -> Expr {
    let bits = match cx.types.get(ty).map(|i| &i.kind) {
        Some(TypeKind::Scalar(ScalarKind::Int { bits, .. })) => *bits,
        _ => 32,
    };
    let x = jsast::id("$x");
    let k = jsast::id("$k");
    let body = if bits <= 32 {
        let mask_shift = jsast::binary(BinOp::BitAnd, k.clone(), jsast::num((bits - 1) as f64));
        let inv = jsast::binary(
            BinOp::BitAnd,
            jsast::binary(BinOp::Sub, jsast::num(bits as f64), mask_shift.clone()),
            jsast::num((bits - 1) as f64),
        );
        let u = if bits == 32 {
            jsast::binary(BinOp::UShr, x, jsast::num(0))
        } else {
            jsast::binary(BinOp::BitAnd, x, jsast::num(((1u32 << bits) - 1) as f64))
        };
        let (a, b) = if is_left {
            (jsast::binary(BinOp::Shl, u.clone(), mask_shift), jsast::binary(BinOp::UShr, u, inv))
        } else {
            (jsast::binary(BinOp::UShr, u.clone(), mask_shift), jsast::binary(BinOp::Shl, u, inv))
        };
        mask_int(cx.types, ty, jsast::binary(BinOp::BitOr, a, b))
    } else {
        let k_big = jsast::call(jsast::id("BigInt"), vec![k]);
        let m = jsast::binary(BinOp::BitAnd, k_big, jsast::bigint((bits - 1) as u32));
        let inv = jsast::binary(
            BinOp::BitAnd,
            jsast::binary(BinOp::Sub, jsast::bigint(bits as u32), m.clone()),
            jsast::bigint((bits - 1) as u32),
        );
        let u = jsast::method_call(jsast::id("BigInt"), "asUintN", vec![jsast::num(bits as f64), x]);
        let (a, b) = if is_left {
            (jsast::binary(BinOp::Shl, u.clone(), m), jsast::binary(BinOp::Shr, u, inv))
        } else {
            (jsast::binary(BinOp::Shr, u.clone(), m), jsast::binary(BinOp::Shl, u, inv))
        };
        mask_int(cx.types, ty, jsast::binary(BinOp::BitOr, a, b))
    };
    jsast::call(jsast::arrow(vec!["$x".to_owned(), "$k".to_owned()], body), vec![v, n])
}

fn bswap_int(cx: &LowerCx<'_>, ty: TypeId, v: Expr) -> Expr {
    let bits = match cx.types.get(ty).map(|i| &i.kind) {
        Some(TypeKind::Scalar(ScalarKind::Int { bits, .. })) => *bits,
        _ => 32,
    };
    let x = jsast::id("$x");
    let body = match bits {
        8 => x,
        16 => mask_int(
            cx.types,
            ty,
            jsast::binary(
                BinOp::BitOr,
                jsast::binary(
                    BinOp::Shl,
                    jsast::binary(BinOp::BitAnd, x.clone(), jsast::num(0xff)),
                    jsast::num(8),
                ),
                jsast::binary(
                    BinOp::BitAnd,
                    jsast::binary(BinOp::UShr, x, jsast::num(8)),
                    jsast::num(0xff),
                ),
            ),
        ),
        32 => {
            let b0 = jsast::binary(BinOp::Shl, jsast::binary(BinOp::BitAnd, x.clone(), jsast::num(0xff)), jsast::num(24));
            let b1 = jsast::binary(BinOp::Shl, jsast::binary(BinOp::BitAnd, x.clone(), jsast::num(0xff00)), jsast::num(8));
            let b2 = jsast::binary(BinOp::BitAnd, jsast::binary(BinOp::UShr, x.clone(), jsast::num(8)), jsast::num(0xff00));
            let b3 = jsast::binary(BinOp::UShr, x, jsast::num(24));
            mask_int(
                cx.types,
                ty,
                jsast::binary(BinOp::BitOr, jsast::binary(BinOp::BitOr, b0, b1), jsast::binary(BinOp::BitOr, b2, b3)),
            )
        }
        _ => {
            // 64/128-bit BigInt byte swap via loop in IIFE is uncommon; handle 64-bit inline.
            let mut acc = jsast::bigint(0u32);
            let bytes = bits / 8;
            for i in 0..bytes {
                let shift_r = jsast::bigint((i * 8) as u32);
                let shift_l = jsast::bigint(((bytes - 1 - i) * 8) as u32);
                let byte = jsast::binary(
                    BinOp::BitAnd,
                    jsast::binary(BinOp::Shr, x.clone(), shift_r),
                    jsast::bigint(0xffu32),
                );
                let shifted = jsast::binary(BinOp::Shl, byte, shift_l);
                acc = if i == 0 { shifted } else { jsast::binary(BinOp::BitOr, acc, shifted) };
            }
            mask_int(cx.types, ty, acc)
        }
    };
    jsast::call(jsast::arrow(vec!["$x".to_owned()], body), vec![v])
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
        load_linear(cx.types, cx.byte_set, ty, p.clone()),
        jsast::index(jsast::member(p.clone(), "buf"), jsast::member(p.clone(), "off")),
    );
    let write_val = |val: Expr| -> Stmt {
        jsast::if_else(
            is_lin.clone(),
            store_linear(cx.types, cx.byte_set, ty, p.clone(), val.clone()),
            vec![jsast::expr_stmt(jsast::assign(
                jsast::index(jsast::member(p.clone(), "buf"), jsast::member(p.clone(), "off")),
                val,
            ))],
        )
    };

    match name {
        "atomic_load" => {
            let mut stmts = vec![bp];
            stmts.extend(write_place(cx, dest, read_cur));
            Some(stmts)
        }
        "atomic_store" => Some(vec![bp, write_val(arg(1))]),
        "atomic_xchg" => {
            let (bo, old) = cx.temp(read_cur);
            let mut stmts = vec![bp, bo, write_val(arg(1))];
            stmts.extend(write_place(cx, dest, old));
            Some(stmts)
        }
        "atomic_xadd" | "atomic_xsub" | "atomic_and" | "atomic_or" | "atomic_xor" => {
            let op = match name {
                "atomic_xadd" => BinOp::Add,
                "atomic_xsub" => BinOp::Sub,
                "atomic_and" => BinOp::BitAnd,
                "atomic_or" => BinOp::BitOr,
                _ => BinOp::BitXor,
            };
            let (bo, old) = cx.temp(read_cur);
            let next = mask_int(cx.types, ty, jsast::binary(op, old.clone(), arg(1)));
            let mut stmts = vec![bp, bo, write_val(next)];
            stmts.extend(write_place(cx, dest, old));
            Some(stmts)
        }
        "atomic_max" | "atomic_umax" | "atomic_min" | "atomic_umin" => {
            let cmp = if matches!(name, "atomic_max" | "atomic_umax") {
                BinOp::Gt
            } else {
                BinOp::Lt
            };
            let (bo, old) = cx.temp(read_cur);
            let (bv, rhs) = cx.temp(arg(1));
            let next = jsast::cond(jsast::binary(cmp, old.clone(), rhs.clone()), old.clone(), rhs);
            let mut stmts = vec![bp, bo, bv, write_val(next)];
            stmts.extend(write_place(cx, dest, old));
            Some(stmts)
        }
        "atomic_cxchg" | "atomic_cxchgweak" => {
            let (bo, cur) = cx.temp(read_cur);
            let eq = jsast::binary(BinOp::StrictEq, cur.clone(), arg(1));
            let (beq, ok) = cx.temp(eq);
            let mut stmts = vec![bp, bo, beq, jsast::if_(ok.clone(), vec![write_val(arg(2))])];
            let dest_ty = cx.local_info(dest.local).ty;
            if dest.projections.is_empty()
                && super::mem::is_linear_aggregate(cx.types, cx.byte_set, dest_ty)
                && let Some(TypeKind::Tuple { fields }) = cx.types.get(dest_ty).map(|i| &i.kind)
                && fields.len() == 2
            {
                let size = cx.type_size(dest_ty).max(1);
                let align = cx.type_align(dest_ty).max(1);
                let (bt, tmp) = cx.temp(jsast::rt_call(
                    "sp_alloc",
                    vec![jsast::num(size as f64), jsast::num(align as f64)],
                ));
                stmts.push(bt);
                for (f, val) in fields.iter().zip([cur, ok]) {
                    stmts.extend(store_linear(
                        cx.types,
                        cx.byte_set,
                        f.ty,
                        super::mem::addr_offset(tmp.clone(), f.offset),
                        val,
                    ));
                }
                stmts.extend(write_place(cx, dest, tmp));
            } else {
                stmts.extend(write_place(cx, dest, jsast::array(vec![cur, ok])));
            }
            Some(stmts)
        }
        _ => None,
    }
}
