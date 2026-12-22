//! Link-time hybrid lowerer: turns serialized [`IrItem`]s into JavaScript using the
//! whole-program [`ByteSet`] computed by [`crate::classify::classify_program`].
//!
//! Only reachable items that touch at least one type in `ByteSet` are re-lowered here; pure
//! Object-model items keep the JS emitted during `codegen_crate` unchanged.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;

use crate::classify::ByteSet;
use crate::ir::body::*;
use crate::ir::{TypeId, TypeKind, TypeTable};
use crate::item::{FlatZombie, LinkItem};
use crate::jsast::{self, BinOp, Expr, Stmt};

mod aggregate;
mod call;
mod cast;
mod cfg;
mod const_decode;
mod expr;
mod intrinsics;
mod lin_static;
mod marker;
mod mem;
mod operand;
mod place;
#[cfg(test)]
mod tests;
mod touch;
mod transmute;

pub(crate) use lin_static::LinStaticPool;
pub(crate) use touch::{
    collect_chunk_cast_seeds, collect_hybrid_callees, collect_linear_unsized_targets,
    touches_byte_set,
};
use mem::is_linear_aggregate;

/// Re-lowers `item` at link time with hybrid Object + Linear Memory codegen.
pub(crate) fn lower_item(
    item: &mut LinkItem,
    types: &TypeTable,
    byte_set: &ByteSet,
    lin_statics: &mut LinStaticPool,
) {
    let Some(ir) = item.ir.clone() else { return };
    let mut zombies = Vec::new();
    let mut decl = match ir {
        IrItem::Fn(ref ir_fn) => {
            lower_fn(item.name.as_str(), ir_fn, types, byte_set, lin_statics, &mut zombies)
        }
        IrItem::Static(ref ir_static) => {
            lower_static(item.name.as_str(), ir_static, types, byte_set, lin_statics, &mut zombies)
        }
    };
    // Collect item references BEFORE local renaming so a minified local name can never
    // spuriously match a short `#[no_mangle]` item name in `table`.
    item.refs.clear();
    jsast::visit_idents(&decl, &mut |ident| {
        if ident != item.name.as_str() {
            item.refs.insert(crate::item::JsName::new(ident.to_owned()));
        }
    });
    let opts = crate::opts::get();
    if opts.minify {
        crate::minify::shorten_locals_in(&mut decl);
    }
    let style = if opts.minify { jsast::Style::Compact } else { jsast::Style::Readable };
    let mut program = Vec::new();
    if opts.comments {
        program.push(jsast::comment(item.debug_path.clone()));
    }
    program.push(decl);
    item.js = jsast::program_to_string_styled(&program, style);
    item.zombies = zombies;
}

fn lower_static(
    name: &str,
    ir_static: &IrStatic,
    types: &TypeTable,
    byte_set: &ByteSet,
    lin_statics: &mut LinStaticPool,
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
                let store = mem::store_linear_pooled(
                    types,
                    byte_set,
                    ir_static.ty,
                    jsast::id("$s"),
                    init,
                    Some(lin_statics),
                );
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
    /// Set when any reachable call invokes a function returning a linear aggregate (which
    /// allocates its return place on this caller's linear stack frame).
    pub(super) calls_lin_agg_ret: Cell<bool>,
}

impl<'a> LowerCx<'a> {
    pub(super) fn zombie(&self, msg: String) -> Expr {
        self.zombies
            .borrow_mut()
            .push(FlatZombie { loc: "<link-time>".to_owned(), message: msg.clone() });
        jsast::rt_call("js_abort", vec![jsast::string(msg)])
    }

    pub(super) fn temp(&self, value: Expr) -> (Stmt, Expr) {
        let name = self.fresh_temp_name();
        (jsast::assign_stmt(jsast::id(name.clone()), value), jsast::id(name))
    }

    pub(super) fn fresh_temp_name(&self) -> String {
        let mut temps = self.temps.borrow_mut();
        let name = format!("$t{}", temps.len());
        temps.push(name.clone());
        name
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

    pub(super) fn load_linear(&self, ty: TypeId, addr: Expr) -> Expr {
        let mut pool = self.lin_statics.borrow_mut();
        mem::load_linear_pooled(self.types, self.byte_set, ty, addr, Some(*pool))
    }

    pub(super) fn store_linear(&self, ty: TypeId, addr: Expr, value: Expr) -> Vec<Stmt> {
        let mut pool = self.lin_statics.borrow_mut();
        mem::store_linear_pooled(self.types, self.byte_set, ty, addr, value, Some(*pool))
    }

    pub(super) fn zst_tag_enum_view(&self, ty: TypeId, addr: Expr) -> Option<Expr> {
        let mut pool = self.lin_statics.borrow_mut();
        mem::zst_tag_enum_view_call(self.types, ty, addr, Some(*pool))
    }
}

fn mentioned_names(body: &[Stmt]) -> HashSet<String> {
    let mut names = HashSet::new();
    for stmt in body {
        jsast::visit_idents(stmt, &mut |name| {
            names.insert(name.to_owned());
        });
    }
    names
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

    let cx = LowerCx {
        types,
        byte_set,
        ir_fn,
        lin_statics: RefCell::new(lin_statics),
        zombies: RefCell::new(Vec::new()),
        temps: RefCell::new(Vec::new()),
        calls_lin_agg_ret: Cell::new(false),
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

    let (body_stmts, structure_temps, has_sp_frame) = cfg::lower_body(&cx);
    let mentioned = mentioned_names(&body_stmts);

    let proj_written = collect_proj_written_locals(ir_fn);

    // Build one collapsed `let ...;` declaration list preserving exact evaluation order:
    //   1. return aggregate `_0` (allocated BEFORE `$sp` so it survives `sp_restore($sp)`)
    //   2. `$sp = __rt.sp` (only when the frame moves `sp` after saving)
    //   3. remaining live locals & temps
    let mut decls: Vec<(String, Option<Expr>)> = Vec::new();
    let mut declared_set: HashSet<String> = HashSet::new();
    let mut prelude_stmts: Vec<Stmt> = Vec::new();

    if let Some(ret) = ir_fn.locals.first()
        && mentioned.contains(&ret.name)
    {
        if ret_is_lin_agg {
            let size = cx.type_size(ret.ty).max(1);
            let align = cx.type_align(ret.ty);
            declared_set.insert(ret.name.clone());
            decls.push((
                ret.name.clone(),
                Some(jsast::rt_call(
                    "sp_alloc",
                    vec![jsast::num(size as f64), jsast::num(align as f64)],
                )),
            ));
        } else if !cx.is_linear_local(0) {
            declared_set.insert(ret.name.clone());
            let init = js_local_init(&cx, 0, proj_written.first().copied().unwrap_or(false));
            decls.push((ret.name.clone(), init));
        }
    }

    if has_sp_frame {
        declared_set.insert("$sp".to_owned());
        decls.push(("$sp".to_owned(), Some(jsast::member(jsast::id("__rt"), "sp"))));
    }

    if let Some(ret) = ir_fn.locals.first()
        && !ret_is_lin_agg
        && cx.is_linear_local(0)
        && mentioned.contains(&ret.name)
    {
        let size = cx.type_size(ret.ty).max(1);
        let align = cx.type_align(ret.ty);
        declared_set.insert(ret.name.clone());
        decls.push((
            ret.name.clone(),
            Some(jsast::rt_call(
                "sp_alloc",
                vec![jsast::num(size as f64), jsast::num(align as f64)],
            )),
        ));
    }

    for (idx, local) in ir_fn.locals.iter().enumerate().skip(1) {
        let idx = idx as u32;
        if !mentioned.contains(&local.name) {
            continue;
        }
        if local.is_param {
            if let Some(arity) = local.spread_arity {
                if cx.is_linear_local(idx) {
                    let size = cx.type_size(local.ty).max(1);
                    let align = cx.type_align(local.ty);
                    declared_set.insert(local.name.clone());
                    decls.push((
                        local.name.clone(),
                        Some(jsast::rt_call(
                            "sp_alloc",
                            vec![jsast::num(size as f64), jsast::num(align as f64)],
                        )),
                    ));
                    if let Some(TypeKind::Tuple { fields }) =
                        types.get(local.ty).map(|i| &i.kind)
                    {
                        for (i, f) in fields.iter().enumerate() {
                            prelude_stmts.extend(cx.store_linear(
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
                    declared_set.insert(local.name.clone());
                    decls.push((local.name.clone(), Some(jsast::array(elems))));
                }
            } else if cx.is_linear_local(idx) {
                // Spill by-value linear aggregate / bare-borrowed scalar parameter into the
                // callee's own stack slot so mutations cannot alias the caller's local.
                let size = cx.type_size(local.ty).max(1);
                let align = cx.type_align(local.ty);
                let slot = jsast::rt_call(
                    "sp_alloc",
                    vec![jsast::num(size as f64), jsast::num(align as f64)],
                );
                let saved = cx.fresh_temp_name();
                declared_set.insert(saved.clone());
                decls.push((saved.clone(), Some(jsast::id(local.name.clone()))));
                prelude_stmts.push(jsast::assign_stmt(jsast::id(local.name.clone()), slot));
                prelude_stmts.extend(cx.store_linear(
                    local.ty,
                    jsast::id(local.name.clone()),
                    jsast::id(saved),
                ));
            } else if cx.is_js_boxed(idx) {
                prelude_stmts.push(jsast::assign_stmt(
                    jsast::id(local.name.clone()),
                    jsast::array(vec![jsast::id(local.name.clone())]),
                ));
            }
        } else if cx.is_linear_local(idx) {
            let size = cx.type_size(local.ty).max(1);
            let align = cx.type_align(local.ty);
            declared_set.insert(local.name.clone());
            decls.push((
                local.name.clone(),
                Some(jsast::rt_call(
                    "sp_alloc",
                    vec![jsast::num(size as f64), jsast::num(align as f64)],
                )),
            ));
        } else {
            declared_set.insert(local.name.clone());
            let init =
                js_local_init(&cx, idx, proj_written.get(idx as usize).copied().unwrap_or(false));
            decls.push((local.name.clone(), init));
        }
    }

    for temp in cx.temps.borrow().iter() {
        if mentioned.contains(temp) && declared_set.insert(temp.clone()) {
            decls.push((temp.clone(), None));
        }
    }
    for temp in structure_temps {
        if mentioned.contains(&temp) && declared_set.insert(temp.clone()) {
            decls.push((temp, None));
        }
    }

    let mut stmts = Vec::with_capacity(1 + prelude_stmts.len() + body_stmts.len());
    if !decls.is_empty() {
        stmts.push(jsast::lets(decls));
    }
    stmts.extend(prelude_stmts);
    stmts.extend(body_stmts);
    zombies_out.extend(cx.zombies.into_inner());
    jsast::function(name, params, stmts)
}

pub(super) fn lower_block_stmts(cx: &LowerCx<'_>, block: &IrBlock) -> Vec<Stmt> {
    let mut out = Vec::new();
    for stmt in &block.stmts {
        match stmt {
            IrStmt::Loc(_) => {}
            IrStmt::Assign { place, rvalue } => {
                if let IrRvalue::Repeat { operand, elem_ty, count } = rvalue {
                    let (mut pre, resolved, _) = place::resolve_place(cx, place);
                    if let place::ResolvedPlace::Linear { addr, .. } = resolved {
                        out.append(&mut pre);
                        out.extend(aggregate::fill_linear_repeat(
                            cx, addr, operand, *elem_ty, *count,
                        ));
                        continue;
                    }
                }
                if let IrRvalue::Aggregate { kind, operands, ty } = rvalue
                    && is_linear_aggregate(cx.types, cx.byte_set, *ty)
                    && can_init_aggregate_in_place(cx, place, operands)
                {
                    let (mut pre, resolved, _) = place::resolve_place(cx, place);
                    if let place::ResolvedPlace::Linear { addr, .. } = resolved {
                        out.append(&mut pre);
                        out.extend(aggregate::store_linear_aggregate(
                            cx, addr, kind, operands, *ty,
                        ));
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

/// Whether `place = Aggregate(operands)` can initialize `place`'s linear slot directly without
/// risking aliasing any operand or re-evaluating a dynamic address expression.
fn can_init_aggregate_in_place(
    cx: &LowerCx<'_>,
    place: &IrPlace,
    operands: &[IrOperand],
) -> bool {
    if place.projections.iter().any(|p| {
        matches!(p, IrPlaceElem::Deref | IrPlaceElem::Index { .. } | IrPlaceElem::Subslice { .. })
    }) {
        return false;
    }
    let dst_local = place.local;
    let dst_borrowed = cx.local_info(dst_local).bare_borrowed;
    for op in operands {
        let (IrOperand::Copy(p) | IrOperand::Move(p)) = op else { continue };
        if p.local == dst_local {
            return false;
        }
        for elem in &p.projections {
            if matches!(elem, IrPlaceElem::Index { local } if *local == dst_local) {
                return false;
            }
            if dst_borrowed && matches!(elem, IrPlaceElem::Deref) {
                return false;
            }
        }
    }
    true
}

fn collect_proj_written_locals(ir_fn: &IrFn) -> Vec<bool> {
    let mut flags = vec![false; ir_fn.locals.len()];
    let mut mark = |place: &IrPlace| {
        if !place.projections.is_empty()
            && !matches!(place.projections.first(), Some(IrPlaceElem::Deref))
            && let Some(slot) = flags.get_mut(place.local as usize)
        {
            *slot = true;
        }
    };
    for blk in &ir_fn.blocks {
        for stmt in &blk.stmts {
            if let IrStmt::Assign { place, .. } | IrStmt::SetDiscriminant { place, .. } = stmt {
                mark(place);
            }
        }
        if let IrTerm::Call { dest, .. } = &blk.term {
            mark(dest);
        }
    }
    flags
}

fn js_local_init(cx: &LowerCx<'_>, idx: u32, proj_written: bool) -> Option<Expr> {
    if cx.is_js_boxed(idx) {
        return Some(jsast::array(Vec::new()));
    }
    if !proj_written {
        return None;
    }
    let ty = cast::peel_transparent(cx.types, cx.local_info(idx).ty);
    let info = cx.types.get(ty)?;
    if !info.is_indirect_js {
        return None;
    }
    match info.kind {
        TypeKind::Tuple { .. } | TypeKind::Array { .. } | TypeKind::Closure { .. } => {
            Some(jsast::array(Vec::new()))
        }
        TypeKind::Struct { .. } | TypeKind::Enum { .. } | TypeKind::Union { .. } => {
            Some(jsast::object(Vec::new()))
        }
        _ => None,
    }
}
