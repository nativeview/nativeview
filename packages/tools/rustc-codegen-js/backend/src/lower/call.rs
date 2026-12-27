//! Call and intrinsic lowering for the link-time hybrid lowerer.

use crate::ir::body::*;
use crate::ir::{TypeId, TypeKind};
use crate::jsast::{self, BinOp, Expr, Stmt};

use super::LowerCx;
use super::mem::{addr_offset, is_linear_aggregate};
use super::operand::lower_operand;
use super::place::write_place;
use super::transmute::lower_transmute;

pub(super) fn lower_call(
    cx: &LowerCx<'_>,
    callee: &IrCallee,
    is_rust_call: bool,
    args: &[IrOperand],
    dest: &IrPlace,
    diverges: bool,
    caller_loc: Option<&(String, u32, u32)>,
) -> Vec<Stmt> {
    let mut out = Vec::new();
    if let IrCallee::Marker { section, type_args } = callee
        && section == "rcgjs.transmute_copy"
        && type_args.len() == 2
    {
        let (src_ty, dst_ty) = (type_args[0], type_args[1]);
        let val = match args.first() {
            Some(IrOperand::Copy(p) | IrOperand::Move(p)) => {
                let mut deref = p.clone();
                deref.projections.push(IrPlaceElem::Deref);
                let (mut pre, v) = super::place::read_place(cx, &deref);
                out.append(&mut pre);
                v
            }
            Some(op) => {
                let (mut pre, raw) = lower_operand(cx, op);
                out.append(&mut pre);
                if cx.byte_set.contains(src_ty)
                    || cx.types.get(src_ty).is_some_and(|i| i.is_indirect_js)
                {
                    raw
                } else {
                    let (bind, tmp) = cx.temp(raw);
                    out.push(bind);
                    let is_num =
                        jsast::method_call(jsast::id("Number"), "isInteger", vec![tmp.clone()]);
                    jsast::cond(
                        is_num,
                        cx.load_linear(src_ty, tmp.clone()),
                        jsast::index(jsast::member(tmp.clone(), "buf"), jsast::member(tmp, "off")),
                    )
                }
            }
            None => jsast::undefined(),
        };
        let (mut pre, transmuted) = lower_transmute(cx, src_ty, dst_ty, val);
        out.append(&mut pre);
        out.extend(write_place(cx, dest, transmuted));
        return out;
    }
    let mut arg_exprs = Vec::with_capacity(args.len() + 1);
    let last_idx = args.len().saturating_sub(1);
    for (idx, arg) in args.iter().enumerate() {
        let (mut pre, e) = lower_operand(cx, arg);
        out.append(&mut pre);
        if is_rust_call && idx == last_idx {
            let tuple_ty = match arg {
                IrOperand::Copy(p) | IrOperand::Move(p) if p.projections.is_empty() => {
                    Some(cx.ir_fn.locals[p.local as usize].ty)
                }
                IrOperand::Const(IrConst::RawAlloc { ty, .. }) => Some(*ty),
                IrOperand::Const(IrConst::Zst) => continue,
                _ => None,
            };
            if let Some(tuple_ty) = tuple_ty
                && let Some(TypeKind::Tuple { fields }) = cx.types.get(tuple_ty).map(|i| &i.kind)
            {
                if is_linear_aggregate(cx.types, cx.byte_set, tuple_ty) {
                    let (bind, base) = cx.temp(e);
                    out.push(bind);
                    for f in fields {
                        arg_exprs.push(cx.load_linear(f.ty, addr_offset(base.clone(), f.offset)));
                    }
                } else {
                    let tup = if fields.len() > 1 && !matches!(e, Expr::Ident(_)) {
                        let (bind, id) = cx.temp(e);
                        out.push(bind);
                        id
                    } else {
                        e
                    };
                    for (fi, f) in fields.iter().enumerate() {
                        if cx.is_zst(f.ty) {
                            arg_exprs.push(jsast::undefined());
                        } else {
                            arg_exprs.push(jsast::index(tup.clone(), jsast::num(fi as f64)));
                        }
                    }
                }
                continue;
            }
        }
        if let IrOperand::Const(IrConst::RawAlloc { ty, .. }) = arg
            && is_linear_aggregate(cx.types, cx.byte_set, *ty)
        {
            let size = cx.type_size(*ty).max(1);
            let align = cx.type_align(*ty).max(1);
            let (bind, tmp) = cx.temp(jsast::rt_call(
                "sp_alloc",
                vec![jsast::num(size as f64), jsast::num(align as f64)],
            ));
            out.push(bind);
            out.push(jsast::expr_stmt(jsast::rt_call(
                "lin_copy",
                vec![tmp.clone(), e, jsast::num(size as f64)],
            )));
            arg_exprs.push(tmp);
        } else {
            arg_exprs.push(e);
        }
    }
    if let Some((file, line, col)) = caller_loc {
        if crate::opts::get().strip_locations {
            arg_exprs.push(cx.lin_statics.borrow_mut().intern_empty_loc());
        } else {
            arg_exprs.push(jsast::object(vec![
                (crate::naming::Namer::field_ident("filename"), jsast::string(file.clone())),
                (crate::naming::Namer::field_ident("line"), jsast::num(*line as f64)),
                (crate::naming::Namer::field_ident("col"), jsast::num(*col as f64)),
            ]));
        }
    }

    if let IrCallee::Marker { section, type_args } = callee {
        out.extend(super::marker::lower_marker(cx, section, type_args, arg_exprs, dest));
        return out;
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
        IrCallee::Direct(name) => {
            while matches!(arg_exprs.last(), Some(Expr::Undefined)) {
                arg_exprs.pop();
            }
            jsast::call(jsast::id(name.as_str()), arg_exprs)
        }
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
            while cargs.len() > 1 && matches!(cargs.last(), Some(Expr::Undefined)) {
                cargs.pop();
            }
            jsast::call(
                jsast::index(jsast::member(r_id, "meta"), jsast::num(*slot as f64)),
                cargs,
            )
        }
        IrCallee::Unsupported(msg) => cx.zombie(msg.clone()),
        IrCallee::Intrinsic { .. } | IrCallee::Marker { .. } => unreachable!(),
    };

    if diverges {
        out.push(jsast::expr_stmt(call));
        if !crate::opts::get().minify {
            out.push(jsast::throw_error("rustc_codegen_js: diverging call returned"));
        }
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
            let expr = cx.load_linear(ty, p);
            Some(write_place(cx, dest, expr))
        }
        "write_via_move" | "volatile_store" | "unaligned_volatile_store" => {
            let ty = t0?;
            let mut it = args.into_iter();
            let p = it.next()?;
            let v = it.next()?;
            Some(cx.store_linear(ty, p, v))
        }
        "copy" | "copy_nonoverlapping" => {
            let ty = t0?;
            let mut it = args.into_iter();
            let src = it.next()?;
            let dst = it.next()?;
            let count = it.next()?;
            let stride = cx.type_size(ty);
            if cx.byte_set.contains(ty) {
                let bytes = if stride <= 1 {
                    count
                } else {
                    jsast::binary(BinOp::Mul, count, jsast::num(stride as f64))
                };
                Some(vec![jsast::expr_stmt(jsast::rt_call("lin_copy", vec![dst, src, bytes]))])
            } else {
                let helper = if name == "copy" { "copy" } else { "copy_nonoverlapping" };
                let mut call_args = vec![dst, src, count];
                let clone_arg = if cx.types.get(ty).is_some_and(|i| i.is_indirect_js) {
                    Some(jsast::member(jsast::id("__rt"), "shallow_copy"))
                } else {
                    None
                };
                if stride > 1 {
                    if name == "copy" {
                        call_args.push(clone_arg.unwrap_or_else(jsast::undefined));
                        call_args.push(jsast::num(stride as f64));
                    } else if let Some(kind) = super::operand::scalar_slot_kind(cx.types, ty) {
                        call_args.push(clone_arg.unwrap_or_else(jsast::undefined));
                        call_args.push(jsast::string(kind));
                    } else if let Some(c) = clone_arg {
                        call_args.push(c);
                    }
                } else if let Some(c) = clone_arg {
                    call_args.push(c);
                }
                Some(vec![jsast::expr_stmt(jsast::rt_call(helper, call_args))])
            }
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
            let expr = if cx.byte_set.contains(ty) {
                let delta = if stride <= 1 {
                    count
                } else {
                    jsast::binary(BinOp::Mul, count, jsast::num(stride as f64))
                };
                jsast::binary(BinOp::UShr, jsast::binary(BinOp::Add, p, delta), jsast::num(0))
            } else {
                jsast::rt_call("offset", vec![p, count, jsast::num(stride as f64)])
            };
            Some(write_place(cx, dest, expr))
        }
        "ptr_offset_from" | "ptr_offset_from_unsigned" => {
            let ty = t0?;
            let mut it = args.into_iter();
            let a = it.next()?;
            let b = it.next()?;
            let stride = cx.type_size(ty).max(1);
            let expr = if cx.byte_set.contains(ty) {
                let diff = jsast::binary(BinOp::Sub, a, b);
                if stride == 1 {
                    diff
                } else {
                    jsast::binary(
                        BinOp::BitOr,
                        jsast::binary(BinOp::Div, diff, jsast::num(stride as f64)),
                        jsast::num(0),
                    )
                }
            } else {
                jsast::rt_call("offset_from", vec![a, b, jsast::num(stride as f64)])
            };
            let expr = if name == "ptr_offset_from_unsigned" {
                jsast::binary(BinOp::UShr, expr, jsast::num(0))
            } else {
                expr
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
        "ctlz" | "ctlz_nonzero" => {
            let v = args.into_iter().next()?;
            let bits = t0.map_or(32, |t| cx.type_size(t) * 8);
            let expr = if bits <= 32 {
                let clz = jsast::method_call(jsast::id("Math"), "clz32", vec![v]);
                if bits == 32 {
                    clz
                } else {
                    jsast::binary(BinOp::Sub, clz, jsast::num((32 - bits) as f64))
                }
            } else {
                // BigInt ctlz: count leading zeros in JS arrow.
                let x = jsast::id("$x");
                jsast::call(
                    jsast::arrow(
                        vec!["$x".to_owned()],
                        jsast::cond(
                            jsast::binary(BinOp::StrictEq, x.clone(), jsast::bigint(0u32)),
                            jsast::num(bits as f64),
                            jsast::binary(
                                BinOp::Sub,
                                jsast::num(bits as f64),
                                jsast::member(
                                    jsast::method_call(
                                        jsast::method_call(
                                            jsast::id("BigInt"),
                                            "asUintN",
                                            vec![jsast::num(bits as f64), x],
                                        ),
                                        "toString",
                                        vec![jsast::num(2)],
                                    ),
                                    "length",
                                ),
                            ),
                        ),
                    ),
                    vec![v],
                )
            };
            Some(write_place(cx, dest, expr))
        }
        "cttz" | "cttz_nonzero" => {
            let v = args.into_iter().next()?;
            let bits = t0.map_or(32, |t| cx.type_size(t) * 8);
            let x = jsast::id("$x");
            let lowbit = jsast::binary(
                BinOp::BitAnd,
                x.clone(),
                jsast::unary(jsast::UnOp::Neg, x.clone()),
            );
            let body = if bits <= 32 {
                jsast::cond(
                    jsast::binary(BinOp::StrictEq, x, jsast::num(0)),
                    jsast::num(bits as f64),
                    jsast::binary(
                        BinOp::Sub,
                        jsast::num(31),
                        jsast::method_call(jsast::id("Math"), "clz32", vec![lowbit]),
                    ),
                )
            } else {
                let u = jsast::method_call(
                    jsast::id("BigInt"),
                    "asUintN",
                    vec![jsast::num(bits as f64), x.clone()],
                );
                let lb = jsast::binary(
                    BinOp::BitAnd,
                    u.clone(),
                    jsast::unary(jsast::UnOp::Neg, u),
                );
                jsast::cond(
                    jsast::binary(BinOp::StrictEq, x, jsast::bigint(0u32)),
                    jsast::num(bits as f64),
                    jsast::binary(
                        BinOp::Sub,
                        jsast::member(
                            jsast::method_call(lb, "toString", vec![jsast::num(2)]),
                            "length",
                        ),
                        jsast::num(1),
                    ),
                )
            };
            let expr = jsast::call(jsast::arrow(vec!["$x".to_owned()], body), vec![v]);
            Some(write_place(cx, dest, expr))
        }
        "wrapping_add" | "unchecked_add" => {
            let mut it = args.into_iter();
            let a = it.next()?;
            let b = it.next()?;
            let expr = super::operand::mask_int(cx.types, t0?, jsast::binary(BinOp::Add, a, b));
            Some(write_place(cx, dest, expr))
        }
        "wrapping_sub" | "unchecked_sub" => {
            let mut it = args.into_iter();
            let a = it.next()?;
            let b = it.next()?;
            let expr = super::operand::mask_int(cx.types, t0?, jsast::binary(BinOp::Sub, a, b));
            Some(write_place(cx, dest, expr))
        }
        "disjoint_bitor" => {
            let mut it = args.into_iter();
            let a = it.next()?;
            let b = it.next()?;
            let ty = t0?;
            let raw = jsast::binary(BinOp::BitOr, a, b);
            let expr = if matches!(
                cx.types.get(ty).map(|i| &i.kind),
                Some(TypeKind::Scalar(crate::ir::types::ScalarKind::Bool))
            ) {
                jsast::binary(BinOp::StrictNe, raw, jsast::num(0))
            } else {
                super::operand::mask_int(cx.types, ty, raw)
            };
            Some(write_place(cx, dest, expr))
        }
        "exact_div" | "unchecked_div" => {
            let mut it = args.into_iter();
            let a = it.next()?;
            let b = it.next()?;
            let expr = super::operand::mask_int(cx.types, t0?, jsast::binary(BinOp::Div, a, b));
            Some(write_place(cx, dest, expr))
        }
        "is_val_statically_known" => Some(write_place(cx, dest, jsast::boolean(false))),
        "caller_location" => {
            let loc_expr = if cx.ir_fn.tracks_caller {
                jsast::id("$caller")
            } else if crate::opts::get().strip_locations {
                cx.lin_statics.borrow_mut().intern_empty_loc()
            } else {
                jsast::object(vec![
                    (crate::naming::Namer::field_ident("filename"), jsast::string("<inlined>")),
                    (crate::naming::Namer::field_ident("line"), jsast::num(0)),
                    (crate::naming::Namer::field_ident("col"), jsast::num(0)),
                ])
            };
            Some(write_place(cx, dest, loc_expr))
        }
        "ctpop" => {
            let v = args.into_iter().next()?;
            let bits = type_args.first().map_or(32.0, |&t| (cx.type_size(t).max(1) * 8) as f64);
            let expr = jsast::rt_call("ctpop", vec![v, jsast::num(bits)]);
            Some(write_place(cx, dest, expr))
        }
        "type_id_eq" => {
            let a_in = args.first().cloned().unwrap_or_else(jsast::undefined);
            let b_in = args.get(1).cloned().unwrap_or_else(jsast::undefined);
            let a = jsast::id("$a");
            let b = jsast::id("$b");
            let ad = jsast::member(a.clone(), "data");
            let bd = jsast::member(b.clone(), "data");
            let word_eq = |i: u32| {
                jsast::binary(
                    BinOp::StrictEq,
                    jsast::index(ad.clone(), jsast::num(i)),
                    jsast::index(bd.clone(), jsast::num(i)),
                )
            };
            let words_eq = jsast::binary(
                BinOp::And,
                jsast::binary(BinOp::And, word_eq(0), word_eq(1)),
                jsast::binary(BinOp::And, word_eq(2), word_eq(3)),
            );
            let obj_eq = jsast::binary(
                BinOp::Or,
                jsast::binary(BinOp::StrictEq, a.clone(), b.clone()),
                jsast::binary(BinOp::And, jsast::binary(BinOp::And, ad, bd), words_eq),
            );
            let body = jsast::cond(
                jsast::method_call(jsast::id("Number"), "isInteger", vec![a.clone()]),
                jsast::rt_call("lin_eq", vec![a, b, jsast::num(16)]),
                obj_eq,
            );
            let expr = jsast::call(
                jsast::arrow(vec!["$a".to_owned(), "$b".to_owned()], body),
                vec![a_in, b_in],
            );
            Some(write_place(cx, dest, expr))
        }
        "abort" | "abort_immediate" => Some(vec![jsast::expr_stmt(jsast::rt_call(
            "js_abort",
            vec![jsast::string("abort")],
        ))]),
        _ => super::intrinsics::lower_ext_intrinsic(cx, name, type_args, args, dest),
    }
}
