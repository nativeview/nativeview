//! Link-time hybrid lowerer: turns serialized [`IrItem`]s into JavaScript using the
//! whole-program [`ByteSet`] computed by [`crate::classify::classify_program`].
//!
//! Only reachable items that touch at least one type in `ByteSet` are re-lowered here; pure
//! Object-model items keep the JS emitted during `codegen_crate` unchanged.

use std::cell::RefCell;

use crate::classify::ByteSet;
use crate::ir::body::*;
use crate::ir::{TypeId, TypeKind, TypeTable};
use crate::item::{FlatZombie, LinkItem};
use crate::jsast::{self, BinOp, Expr, Stmt};

mod call;
mod cast;
mod const_decode;
mod expr;
mod intrinsics;
mod lin_static;
mod mem;
mod operand;
mod place;
#[cfg(test)]
mod tests;
mod touch;

pub(crate) use lin_static::LinStaticPool;
pub(crate) use touch::{collect_chunk_cast_seeds, touches_byte_set};
use mem::{is_linear_aggregate, load_linear, store_linear};

/// Re-lowers `item` at link time with hybrid Object + Linear Memory codegen.
pub(crate) fn lower_item(
    item: &mut LinkItem,
    types: &TypeTable,
    byte_set: &ByteSet,
    lin_statics: &mut LinStaticPool,
) {
    let Some(ir) = item.ir.clone() else { return };
    let mut zombies = Vec::new();
    let decl = match ir {
        IrItem::Fn(ref ir_fn) => {
            lower_fn(item.name.as_str(), ir_fn, types, byte_set, lin_statics, &mut zombies)
        }
        IrItem::Static(ref ir_static) => {
            lower_static(item.name.as_str(), ir_static, types, byte_set, &mut zombies)
        }
    };
    let opts = crate::opts::get();
    let style = if opts.minify { jsast::Style::Compact } else { jsast::Style::Readable };
    let mut program = Vec::new();
    if opts.comments {
        program.push(jsast::comment(item.debug_path.clone()));
    }
    program.push(decl);
    item.js = jsast::program_to_string_styled(&program, style);
    // Refresh refs from the newly lowered declaration.
    item.refs.clear();
    for stmt in &program {
        jsast::visit_idents(stmt, &mut |ident| {
            if ident != item.name.as_str() {
                item.refs.insert(crate::item::JsName::new(ident.to_owned()));
            }
        });
    }
    item.zombies = zombies;
}

fn lower_static(
    name: &str,
    ir_static: &IrStatic,
    types: &TypeTable,
    byte_set: &ByteSet,
    zombies: &mut Vec<FlatZombie>,
) -> Stmt {
    let init = if byte_set.contains(ir_static.ty) {
        if let IrConst::RawAlloc { bytes, relocs, .. } = &ir_static.init {
            let align = types.get(ir_static.ty).map_or(4, |i| i.align.max(1));
            lin_static::build_lin_static_call(bytes, align, relocs, None)
        } else {
            let init =
                operand::lower_const_standalone(&ir_static.init, types, byte_set, None, zombies);
            if is_linear_aggregate(types, byte_set, ir_static.ty) {
                init
            } else {
                // Byte-backed scalar static: place in linear memory so `&STATIC` is a linear address.
                let size = types.get(ir_static.ty).map_or(4, |i| i.size.max(1));
                let align = types.get(ir_static.ty).map_or(4, |i| i.align.max(1));
                let addr = jsast::rt_call(
                    "lin_alloc",
                    vec![jsast::num(size as f64), jsast::num(align as f64)],
                );
                let store = store_linear(types, byte_set, ir_static.ty, jsast::id("$s"), init);
                let mut body_exprs = Vec::new();
                for s in store {
                    if let Stmt::Expr(e) = s {
                        body_exprs.push(e);
                    }
                }
                body_exprs.push(jsast::id("$s"));
                jsast::call(
                    jsast::arrow(vec!["$s".to_owned()], jsast::seq(body_exprs)),
                    vec![addr],
                )
            }
        }
    } else {
        let init = operand::lower_const_standalone(&ir_static.init, types, byte_set, None, zombies);
        if types.get(ir_static.ty).is_some_and(|i| i.is_indirect_js) {
            init
        } else {
            jsast::array(vec![init])
        }
    };
    jsast::let_(name, init)
}

pub(super) struct LowerCx<'a> {
    pub(super) types: &'a TypeTable,
    pub(super) byte_set: &'a ByteSet,
    pub(super) ir_fn: &'a IrFn,
    pub(super) lin_statics: RefCell<&'a mut LinStaticPool>,
    pub(super) zombies: RefCell<Vec<FlatZombie>>,
    pub(super) temps: RefCell<Vec<String>>,
    /// Whether this function saves and restores `__rt.sp` around its body.
    pub(super) has_sp_frame: bool,
}

impl<'a> LowerCx<'a> {
    pub(super) fn zombie(&self, msg: String) -> Expr {
        self.zombies
            .borrow_mut()
            .push(FlatZombie { loc: "<link-time>".to_owned(), message: msg.clone() });
        jsast::rt_call("js_abort", vec![jsast::string(msg)])
    }

    pub(super) fn temp(&self, value: Expr) -> (Stmt, Expr) {
        let mut temps = self.temps.borrow_mut();
        let name = format!("$t{}", temps.len());
        temps.push(name.clone());
        (jsast::assign_stmt(jsast::id(name.clone()), value), jsast::id(name))
    }

    pub(super) fn local_info(&self, idx: u32) -> &IrLocal {
        &self.ir_fn.locals[idx as usize]
    }

    pub(super) fn local_name(&self, idx: u32) -> String {
        self.local_info(idx).name.clone()
    }

    /// Whether `local` holds a linear stack address (`sp_alloc`) rather than a JS value/box.
    pub(super) fn is_linear_local(&self, idx: u32) -> bool {
        let local = self.local_info(idx);
        is_linear_aggregate(self.types, self.byte_set, local.ty)
            || (local.bare_borrowed && self.byte_set.contains(local.ty))
    }

    /// Whether `local` is boxed in a 1-element JS array `[v]` (Object-model borrowed primitive).
    pub(super) fn is_js_boxed(&self, idx: u32) -> bool {
        let local = self.local_info(idx);
        !self.is_linear_local(idx)
            && local.bare_borrowed
            && self.types.get(local.ty).is_some_and(|i| !i.is_indirect_js)
    }

    pub(super) fn type_size(&self, ty: TypeId) -> u32 {
        self.types.get(ty).map_or(0, |i| i.size)
    }

    pub(super) fn type_align(&self, ty: TypeId) -> u32 {
        self.types.get(ty).map_or(1, |i| i.align.max(1))
    }

    pub(super) fn is_zst(&self, ty: TypeId) -> bool {
        self.types.get(ty).is_some_and(|i| i.is_zst)
    }
}

fn lower_fn(
    name: &str,
    ir_fn: &IrFn,
    types: &TypeTable,
    byte_set: &ByteSet,
    lin_statics: &mut LinStaticPool,
    zombies_out: &mut Vec<FlatZombie>,
) -> Stmt {
    let ret_is_lin_agg = ir_fn
        .locals
        .first()
        .is_some_and(|ret| is_linear_aggregate(types, byte_set, ret.ty));

    let any_inner_linear = ir_fn.locals.iter().enumerate().skip(1).any(|(_, l)| {
        is_linear_aggregate(types, byte_set, l.ty)
            || (l.bare_borrowed && byte_set.contains(l.ty))
    });
    let has_sp_frame = any_inner_linear
        || ret_is_lin_agg
        || lin_static::has_const_lin_agg_call_arg(ir_fn, types, byte_set);

    let cx = LowerCx {
        types,
        byte_set,
        ir_fn,
        lin_statics: RefCell::new(lin_statics),
        zombies: RefCell::new(Vec::new()),
        temps: RefCell::new(Vec::new()),
        has_sp_frame,
    };

    let mut params = Vec::new();
    for local in ir_fn.locals.iter().skip(1).take(ir_fn.arg_count) {
        if let Some(arity) = local.spread_arity {
            for i in 0..arity {
                params.push(format!("{}${i}", local.name));
            }
        } else {
            params.push(local.name.clone());
        }
    }
    if ir_fn.tracks_caller {
        params.push("$caller".to_owned());
    }

    let body_stmts = lower_blocks(&cx);

    let mut prelude = Vec::new();
    // Allocate return place `_0` BEFORE saving `$sp` so `_0` survives `sp_restore($sp)` into
    // the caller's stack frame (zero-copy return of byte-backed aggregates).
    if let Some(ret) = ir_fn.locals.first() {
        if ret_is_lin_agg {
            let size = cx.type_size(ret.ty).max(1);
            let align = cx.type_align(ret.ty);
            prelude.push(jsast::let_(
                ret.name.clone(),
                jsast::rt_call("sp_alloc", vec![jsast::num(size as f64), jsast::num(align as f64)]),
            ));
        } else if cx.is_js_boxed(0) {
            prelude.push(jsast::let_(ret.name.clone(), jsast::array(Vec::new())));
        } else {
            prelude.push(Stmt::Let(ret.name.clone(), None));
        }
    }

    if has_sp_frame {
        prelude.push(jsast::let_("$sp", jsast::member(jsast::id("__rt"), "sp")));
    }

    // Declare remaining locals and initialize linear/boxed parameters.
    for (idx, local) in ir_fn.locals.iter().enumerate().skip(1) {
        let idx = idx as u32;
        if local.is_param {
            if let Some(arity) = local.spread_arity {
                if cx.is_linear_local(idx) {
                    let size = cx.type_size(local.ty).max(1);
                    let align = cx.type_align(local.ty);
                    prelude.push(jsast::let_(
                        local.name.clone(),
                        jsast::rt_call(
                            "sp_alloc",
                            vec![jsast::num(size as f64), jsast::num(align as f64)],
                        ),
                    ));
                    if let Some(TypeKind::Tuple { fields }) =
                        types.get(local.ty).map(|i| &i.kind)
                    {
                        for (i, f) in fields.iter().enumerate() {
                            prelude.extend(store_linear(
                                types,
                                byte_set,
                                f.ty,
                                mem::addr_offset(jsast::id(local.name.clone()), f.offset),
                                jsast::id(format!("{}${i}", local.name)),
                            ));
                        }
                    }
                } else {
                    let elems = (0..arity)
                        .map(|i| jsast::id(format!("{}${i}", local.name)))
                        .collect();
                    prelude.push(jsast::let_(local.name.clone(), jsast::array(elems)));
                }
            } else if cx.is_linear_local(idx) {
                // Spill by-value linear aggregate and bare-borrowed linear scalar parameters into
                // the callee's own stack slot so mutations cannot alias the caller's local.
                let size = cx.type_size(local.ty).max(1);
                let align = cx.type_align(local.ty);
                let slot = jsast::rt_call(
                    "sp_alloc",
                    vec![jsast::num(size as f64), jsast::num(align as f64)],
                );
                let (bind_v, v_id) = cx.temp(jsast::id(local.name.clone()));
                prelude.push(bind_v);
                prelude.push(jsast::assign_stmt(jsast::id(local.name.clone()), slot));
                prelude.extend(store_linear(
                    types,
                    byte_set,
                    local.ty,
                    jsast::id(local.name.clone()),
                    v_id,
                ));
            } else if cx.is_js_boxed(idx) {
                prelude.push(jsast::assign_stmt(
                    jsast::id(local.name.clone()),
                    jsast::array(vec![jsast::id(local.name.clone())]),
                ));
            }
        } else if cx.is_linear_local(idx) {
            let size = cx.type_size(local.ty).max(1);
            let align = cx.type_align(local.ty);
            prelude.push(jsast::let_(
                local.name.clone(),
                jsast::rt_call("sp_alloc", vec![jsast::num(size as f64), jsast::num(align as f64)]),
            ));
        } else if cx.is_js_boxed(idx) {
            prelude.push(jsast::let_(local.name.clone(), jsast::array(Vec::new())));
        } else {
            prelude.push(Stmt::Let(local.name.clone(), None));
        }
    }

    let mut stmts = Vec::with_capacity(cx.temps.borrow().len() + prelude.len() + body_stmts.len());
    for temp in cx.temps.borrow().iter() {
        stmts.push(Stmt::Let(temp.clone(), None));
    }
    stmts.extend(prelude);
    stmts.extend(body_stmts);
    zombies_out.extend(cx.zombies.into_inner());
    jsast::function(name, params, stmts)
}

/// Lowers the function's basic blocks. Single-block bodies emit straight-line statements;
/// multi-block bodies emit a clean `switch ($bb)` dispatch loop.
fn lower_blocks(cx: &LowerCx<'_>) -> Vec<Stmt> {
    if cx.ir_fn.blocks.is_empty() {
        return Vec::new();
    }
    if cx.ir_fn.blocks.len() == 1 {
        let mut out = lower_block_stmts(cx, &cx.ir_fn.blocks[0]);
        out.extend(lower_term(cx, &cx.ir_fn.blocks[0].term, false));
        return out;
    }

    let mut cases = Vec::with_capacity(cx.ir_fn.blocks.len());
    for (idx, block) in cx.ir_fn.blocks.iter().enumerate() {
        let mut stmts = lower_block_stmts(cx, block);
        stmts.extend(lower_term(cx, &block.term, true));
        cases.push(jsast::case(vec![jsast::num(idx as f64)], stmts));
    }
    vec![
        jsast::let_("$bb", jsast::num(0)),
        jsast::while_(jsast::boolean(true), vec![jsast::switch(jsast::id("$bb"), cases)]),
    ]
}

fn lower_block_stmts(cx: &LowerCx<'_>, block: &IrBlock) -> Vec<Stmt> {
    let mut out = Vec::new();
    for stmt in &block.stmts {
        match stmt {
            IrStmt::Loc(_) => {}
            IrStmt::Assign { place, rvalue } => {
                if let IrRvalue::Repeat { operand, elem_ty, count } = rvalue {
                    let (mut pre, resolved, _) = place::resolve_place(cx, place);
                    if let place::ResolvedPlace::Linear { addr, .. } = resolved {
                        out.append(&mut pre);
                        out.extend(expr::fill_linear_repeat(cx, addr, operand, *elem_ty, *count));
                        continue;
                    }
                }
                let (mut pre, value) = expr::lower_rvalue(cx, rvalue);
                out.append(&mut pre);
                out.extend(place::write_place(cx, place, value));
            }
            IrStmt::SetDiscriminant { place, ty, variant } => {
                out.extend(place::lower_set_discriminant(cx, place, *ty, *variant));
            }
            IrStmt::CopyNonOverlapping { src, dst, count, pointee } => {
                let (mut p1, src_e) = operand::lower_operand(cx, src);
                let (mut p2, dst_e) = operand::lower_operand(cx, dst);
                let (mut p3, cnt_e) = operand::lower_operand(cx, count);
                out.append(&mut p1);
                out.append(&mut p2);
                out.append(&mut p3);
                if cx.byte_set.contains(*pointee) {
                    let stride = cx.type_size(*pointee);
                    let bytes = if stride <= 1 {
                        cnt_e
                    } else {
                        jsast::binary(BinOp::Mul, cnt_e, jsast::num(stride as f64))
                    };
                    out.push(jsast::expr_stmt(jsast::rt_call(
                        "lin_copy",
                        vec![dst_e, src_e, bytes],
                    )));
                } else {
                    let mut args = vec![dst_e, src_e, cnt_e];
                    let clone_arg = if cx.types.get(*pointee).is_some_and(|i| i.is_indirect_js) {
                        Some(jsast::member(jsast::id("__rt"), "shallow_copy"))
                    } else {
                        None
                    };
                    if cx.type_size(*pointee) > 1
                        && let Some(kind) = operand::scalar_slot_kind(cx.types, *pointee)
                    {
                        args.push(clone_arg.unwrap_or_else(jsast::undefined));
                        args.push(jsast::string(kind));
                    } else if let Some(c) = clone_arg {
                        args.push(c);
                    }
                    out.push(jsast::expr_stmt(jsast::rt_call("copy_nonoverlapping", args)));
                }
            }
        }
    }
    out
}

fn lower_term(cx: &LowerCx<'_>, term: &IrTerm, in_switch: bool) -> Vec<Stmt> {
    let jump = |target: u32| -> Vec<Stmt> {
        if in_switch {
            vec![
                jsast::assign_stmt(jsast::id("$bb"), jsast::num(target as f64)),
                Stmt::Continue(None),
            ]
        } else {
            Vec::new()
        }
    };
    match term {
        IrTerm::Goto(target) => jump(*target),
        IrTerm::Return => {
            let mut out = Vec::new();
            let ret_val = if cx.ir_fn.locals.is_empty() || cx.is_zst(cx.ir_fn.locals[0].ty) {
                None
            } else if cx.is_linear_local(0) {
                let ty = cx.ir_fn.locals[0].ty;
                Some(load_linear(cx.types, cx.byte_set, ty, jsast::id(cx.local_name(0))))
            } else if cx.is_js_boxed(0) {
                Some(jsast::index(jsast::id(cx.local_name(0)), jsast::num(0)))
            } else {
                Some(jsast::id(cx.local_name(0)))
            };
            if cx.has_sp_frame {
                if let Some(val) = ret_val {
                    let (bind, tmp) = cx.temp(val);
                    out.push(bind);
                    out.push(jsast::expr_stmt(jsast::rt_call(
                        "sp_restore",
                        vec![jsast::id("$sp")],
                    )));
                    out.push(jsast::ret(tmp));
                } else {
                    out.push(jsast::expr_stmt(jsast::rt_call(
                        "sp_restore",
                        vec![jsast::id("$sp")],
                    )));
                    out.push(Stmt::Return(None));
                }
            } else if let Some(val) = ret_val {
                out.push(jsast::ret(val));
            } else {
                out.push(Stmt::Return(None));
            }
            out
        }
        IrTerm::Unreachable => {
            vec![jsast::throw_error("rustc_codegen_js: entered unreachable code")]
        }
        IrTerm::SwitchInt { discr, discr_ty, targets, otherwise } => {
            let (mut out, val) = operand::lower_operand(cx, discr);
            let scalar = match cx.types.get(*discr_ty).map(|i| &i.kind) {
                Some(TypeKind::Scalar(s)) => Some(*s),
                _ => None,
            };
            let mut cases = Vec::with_capacity(targets.len() + 1);
            for &(v, target) in targets {
                let lit = match scalar {
                    Some(crate::ir::types::ScalarKind::Bool) => jsast::boolean(v != 0),
                    Some(crate::ir::types::ScalarKind::Int { bits, signed: true }) if bits <= 32 => {
                        let shift = 32 - u32::from(bits);
                        let sv = ((v as i32) << shift) >> shift;
                        jsast::num(sv as f64)
                    }
                    Some(crate::ir::types::ScalarKind::Int { bits: 64, signed: true }) => {
                        let sv = v as i64;
                        if sv < 0 {
                            jsast::unary(jsast::UnOp::Neg, jsast::bigint(sv.unsigned_abs()))
                        } else {
                            jsast::bigint(sv as u64)
                        }
                    }
                    Some(crate::ir::types::ScalarKind::Int { bits: 128, signed: true }) => {
                        let sv = v as i128;
                        if sv < 0 {
                            jsast::unary(jsast::UnOp::Neg, jsast::bigint(sv.unsigned_abs()))
                        } else {
                            jsast::bigint(sv as u128)
                        }
                    }
                    Some(crate::ir::types::ScalarKind::Int { bits, signed: false }) if bits > 32 => {
                        jsast::bigint(v)
                    }
                    _ => jsast::num((v as u32) as f64),
                };
                cases.push(jsast::case(vec![lit], jump(target)));
            }
            cases.push(jsast::default_case(jump(*otherwise)));
            out.push(jsast::switch(val, cases));
            out
        }
        IrTerm::Drop { place, ty, drop_fn, is_dyn, target } => {
            let mut out = Vec::new();
            if *is_dyn {
                let (mut pre, val) = place::read_place(cx, place);
                out.append(&mut pre);
                let (bind, recv) = cx.temp(val);
                out.push(bind);
                let slot = jsast::index(jsast::member(recv.clone(), "meta"), jsast::num(0));
                out.push(jsast::if_(
                    jsast::binary(BinOp::StrictNe, slot.clone(), jsast::null()),
                    vec![jsast::expr_stmt(jsast::call(
                        slot,
                        vec![jsast::member(recv, "ptr")],
                    ))],
                ));
            } else if let Some(drop_name) = drop_fn {
                let (mut pre, ptr) = place::addr_of_place(cx, place, false);
                out.append(&mut pre);
                let _ = ty;
                out.push(jsast::expr_stmt(jsast::call(
                    jsast::id(drop_name.as_str()),
                    vec![ptr],
                )));
            }
            out.extend(jump(*target));
            out
        }
        IrTerm::Call { callee, is_rust_call, args, dest, target, caller_loc } => {
            let mut out = call::lower_call(
                cx,
                callee,
                *is_rust_call,
                args,
                dest,
                target.is_none(),
                caller_loc.as_ref(),
            );
            if let Some(next) = target {
                out.extend(jump(*next));
            }
            out
        }
        IrTerm::Assert { cond, expected, msg, target } => {
            let (mut out, cond_e) = operand::lower_operand(cx, cond);
            let fail_cond = if *expected {
                jsast::unary(jsast::UnOp::Not, cond_e)
            } else {
                cond_e
            };
            out.push(jsast::if_(
                fail_cond,
                vec![jsast::expr_stmt(jsast::rt_call(
                    "js_abort",
                    vec![jsast::string(msg.clone())],
                ))],
            ));
            out.extend(jump(*target));
            out
        }
    }
}
