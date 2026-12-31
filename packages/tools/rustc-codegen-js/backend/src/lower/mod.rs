//! Link-time hybrid lowerer: turns serialized [`IrItem`]s into JavaScript using the
//! whole-program [`ByteSet`] computed by [`crate::classify::classify_program`].
//!
//! Only reachable items that touch at least one type in `ByteSet` are re-lowered here; pure
//! Object-model items keep the JS emitted during `codegen_crate` unchanged.

use std::cell::RefCell;
use std::collections::HashSet;

use crate::classify::ByteSet;
use crate::ir::body::*;
use crate::ir::{TypeId, TypeKind, TypeTable};
use crate::item::{FlatZombie, JsName, LinkItem};
use crate::jsast::{self, Expr, Stmt};

mod aggregate;
mod call;
mod cast;
pub(crate) mod cfg;
mod consts;
mod expr;
mod intrinsics;
mod lin_static;
mod marker;
mod mem;
mod operand;
mod place;
mod stmt;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_addr;
mod touch;
mod transmute;

pub(crate) use lin_static::LinStaticPool;
pub(crate) use touch::{
    collect_hybrid_callees, linear_unsized_targets, touches_byte_set,
};
use mem::is_linear_aggregate;
use stmt::{
    collect_borrowed_locals, collect_may_overwrite_locals, collect_proj_written_locals,
    js_local_init, lower_block_stmts,
};

/// Whether `ir_fn` has any borrowed owned stack aggregate or boxed scalar local that could be
/// promoted to linear memory by a callee and therefore needs `__rt._free_locals` cleanup (`P1-1`).
pub(crate) fn has_reclaimable_locals(ir_fn: &IrFn, types: &TypeTable, byte_set: &ByteSet) -> bool {
    if byte_set.is_empty() {
        return false;
    }
    let borrowed = collect_borrowed_locals(ir_fn);
    ir_fn.locals.iter().enumerate().any(|(idx, local)| {
        if !borrowed.get(idx).copied().unwrap_or(false) {
            return false;
        }
        let is_lin = is_linear_aggregate(types, byte_set, local.ty)
            || (local.bare_borrowed && byte_set.contains(local.ty));
        if is_lin {
            return false;
        }
        let is_boxed =
            local.bare_borrowed && types.get(local.ty).is_some_and(|i| !i.is_indirect_js);
        is_boxed || cfg::emit::is_owned_stack_agg(types, local.ty)
    })
}

/// Re-lowers `item` at link time with hybrid Object + Linear Memory codegen.
pub(crate) fn lower_item(
    item: &mut LinkItem,
    types: &TypeTable,
    byte_set: &ByteSet,
    lin_statics: &mut LinStaticPool,
    reclaim_locals: bool,
) {
    let Some(ir) = item.ir.clone() else { return };
    let mut zombies = Vec::new();
    let mut decl = match ir {
        IrItem::Fn(ref ir_fn) => {
            lower_fn_with(item.name.as_str(), ir_fn, types, byte_set, lin_statics, reclaim_locals, &mut zombies)
        }
        IrItem::Static(ref ir_static) => {
            let value = static_value(ir_static, &[], types, byte_set, &mut zombies);
            jsast::let_(item.name.as_str(), value)
        }
        IrItem::Ring(ref all) => {
            let ring: Vec<JsName> = all.iter().map(|(name, _)| name.clone()).collect();
            let value =
                |(_, one): &(_, _)| static_value(one, &ring, types, byte_set, &mut zombies);
            crate::ring::declare(item.name.as_str(), all.iter().map(value).collect())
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
    let (js, map) = render_item_js(&program, &item.map, style, opts.source_map);
    item.js = js;
    item.map = map;
    item.zombies = zombies;
}

/// Renders a link-time re-lowered item's JS and refreshes its source map against the new text,
/// preserving the item's declaration location while discarding stale object-mode body segments.
fn render_item_js(
    program: &[Stmt],
    prev_map: &crate::item::ItemMap,
    style: jsast::Style,
    source_map: bool,
) -> (String, crate::item::ItemMap) {
    if !source_map {
        return (jsast::program_to_string_styled(program, style), crate::item::ItemMap::default());
    }
    let decl_loc = prev_map.segments.first().and_then(|&(_, _, src, line, col, _)| {
        prev_map
            .sources
            .get(src as usize)
            .map(|file| jsast::Loc { file: file.clone(), line, col })
    });
    let (js, mappings) = jsast::program_to_string_mapped_styled(
        program,
        std::collections::BTreeMap::new(),
        decl_loc,
        style,
    );
    (js, crate::item::ItemMap::of(mappings))
}

/// What the binding of a static holds: an address in linear memory, or the value, in an array unless
/// it is an object.
fn static_value(
    ir_static: &IrStatic,
    ring: &[JsName],
    types: &TypeTable,
    byte_set: &ByteSet,
    zombies: &mut Vec<FlatZombie>,
) -> Expr {
    let IrStatic { ty, init } = ir_static;
    let IrConst::RawAlloc { bytes, unwritten, relocs, .. } = init else {
        return operand::lower_const_standalone(init, types, byte_set, None, zombies);
    };
    let info = types.get(*ty);
    let align = info.map_or(4, |info| info.align.max(1));
    let mem = consts::Mem { bytes, unwritten, relocs, align };
    let mut constants = consts::Constants::new(types, byte_set, None).in_ring(ring);
    let value = if byte_set.contains(*ty) {
        constants.linear(mem, Some(*ty), 0)
    } else {
        let value = constants.build(*ty, mem);
        match info.is_some_and(|info| info.is_indirect_js) {
            true => value,
            false => jsast::array(vec![value]),
        }
    };
    match constants.refused() {
        Some(why) => operand::unsupported(why, zombies),
        None => value,
    }
}

pub(super) struct LowerCx<'a> {
    pub(super) types: &'a TypeTable,
    pub(super) byte_set: &'a ByteSet,
    pub(super) ir_fn: &'a IrFn,
    pub(super) borrowed: Vec<bool>,
    pub(super) proj_written: Vec<bool>,
    pub(super) may_overwrite: Vec<bool>,
    pub(super) reclaim_locals: bool,
    pub(super) lin_statics: RefCell<&'a mut LinStaticPool>,
    pub(super) zombies: RefCell<Vec<FlatZombie>>,
    pub(super) temps: RefCell<Vec<String>>,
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
        crate::base::alloc_temp_name(&self.temps)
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

    /// Whether an assignment to `local` overwrites the object that it is.
    pub(super) fn keeps_object(&self, idx: u32) -> bool {
        self.local_info(idx).keeps_object
            && !self.is_linear_local(idx)
            && !self.is_js_boxed(idx)
            && stmt::empty_object(self, idx).is_some()
    }

    pub(super) fn is_borrowed(&self, idx: u32) -> bool {
        self.borrowed.get(idx as usize).copied().unwrap_or(false)
    }

    pub(super) fn is_proj_written(&self, idx: u32) -> bool {
        self.proj_written.get(idx as usize).copied().unwrap_or(false)
    }

    pub(super) fn may_overwrite(&self, idx: u32) -> bool {
        self.may_overwrite.get(idx as usize).copied().unwrap_or(false)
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

    /// A copy of `value`, a `ty`, that shares nothing with it. What lives in linear memory is only
    /// an address, and whoever stores it copies the bytes.
    pub(super) fn copy(&self, ty: TypeId, value: Expr) -> Expr {
        if self.byte_set.contains(ty) {
            return value;
        }
        self.lin_statics.borrow_mut().copy(self.types, ty, value)
    }

    /// The function that copies an object of type `ty`, unless reading one is enough.
    pub(super) fn copy_fn(&self, ty: TypeId) -> Option<Expr> {
        self.lin_statics.borrow_mut().copy_fn(self.types, ty)
    }

    /// How one `ty` is encoded in linear memory, for the types that are not aggregates there.
    pub(super) fn elem_kind(&self, ty: TypeId) -> Option<Expr> {
        let mut pool = self.lin_statics.borrow_mut();
        mem::elem_kind_pooled(self.types, self.byte_set, ty, Some(*pool))
    }

    /// What an address of a `ty` has to remember to find a byte of it again.
    pub(super) fn address_layout(&self, ty: TypeId) -> (Option<Expr>, Option<Expr>) {
        let (kind, leaves) = crate::ptr::address_layout(self.types, ty, &mut |ty| self.elem_kind(ty));
        let leaves = leaves.map(|leaves| self.lin_statics.borrow_mut().intern_const("leaves", leaves));
        (kind, leaves)
    }

    /// The element spec of a run operation over `ty` (see [`crate::ptr::elem_spec`]).
    pub(super) fn elem_spec(&self, ty: TypeId) -> Option<Expr> {
        crate::ptr::elem_spec(self.elem_kind(ty), u64::from(self.type_size(ty)))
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

#[cfg(test)]
fn lower_fn(
    name: &str,
    ir_fn: &IrFn,
    types: &TypeTable,
    byte_set: &ByteSet,
    lin_statics: &mut LinStaticPool,
    zombies_out: &mut Vec<FlatZombie>,
) -> Stmt {
    lower_fn_with(name, ir_fn, types, byte_set, lin_statics, true, zombies_out)
}

fn lower_fn_with(
    name: &str,
    ir_fn: &IrFn,
    types: &TypeTable,
    byte_set: &ByteSet,
    lin_statics: &mut LinStaticPool,
    reclaim_locals: bool,
    zombies_out: &mut Vec<FlatZombie>,
) -> Stmt {
    let ret_is_lin_agg = ir_fn
        .locals
        .first()
        .is_some_and(|ret| is_linear_aggregate(types, byte_set, ret.ty));

    let borrowed = collect_borrowed_locals(ir_fn);
    let proj_written = collect_proj_written_locals(ir_fn);
    let may_overwrite = if reclaim_locals {
        collect_may_overwrite_locals(ir_fn)
    } else {
        vec![false; ir_fn.locals.len()]
    };

    let cx = LowerCx {
        types,
        byte_set,
        ir_fn,
        borrowed,
        proj_written,
        may_overwrite,
        reclaim_locals,
        lin_statics: RefCell::new(lin_statics),
        zombies: RefCell::new(Vec::new()),
        temps: RefCell::new(Vec::new()),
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
        params.push(crate::intrinsics::CALLER_LOCATION_PARAM.to_owned());
    }

    let (mut body_stmts, structure_temps, has_sp_frame) = cfg::lower_body(&cx);
    let mentioned = mentioned_names(&body_stmts);

    let proj_written = &cx.proj_written;

    // Build one collapsed `let ...;` declaration list preserving exact evaluation order:
    //   1. return aggregate `_0` (allocated BEFORE `$sp` so it survives `sp_restore($sp)`)
    //   2. `$sp = __rt.sp` (only when the frame moves `sp` after saving)
    //   3. remaining live locals & temps
    //   4. `$fp = __rt.sp`, what is left of the stack below all of them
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

    if mentioned.contains(cfg::TOP) {
        let top = jsast::member(jsast::id("__rt"), "sp");
        if prelude_stmts.is_empty() {
            decls.push((cfg::TOP.to_owned(), Some(top)));
        } else {
            decls.push((cfg::TOP.to_owned(), None));
            prelude_stmts.push(jsast::assign_stmt(jsast::id(cfg::TOP), top));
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

    if prelude_stmts.is_empty() {
        jsast::fold_leading_let_inits(&mut decls, &mut body_stmts, crate::opts::get().source_map);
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

#[cfg(test)]
mod sourcemap_tests {
    use super::*;

    #[test]
    fn render_item_js_refreshes_stale_map_segments_for_relowered_body() {
        let stale = crate::item::ItemMap {
            sources: vec!["examples/foo.rs".to_owned()],
            names: vec!["old_local".to_owned()],
            segments: vec![
                (0, 0, 0, 12, 0, -1),
                // Stale segment past the end of a shorter re-lowered body.
                (1, 2, 0, 14, 4, 0),
                (9, 10, 0, 20, 0, -1),
            ],
        };
        let decl = jsast::function("f", Vec::new(), Vec::new());
        let (js, map) = render_item_js(&[decl], &stale, jsast::Style::Readable, true);
        let lines: Vec<&str> = js.lines().collect();
        assert_eq!(map.sources, vec!["examples/foo.rs"]);
        assert!(!map.segments.is_empty(), "declaration mapping must be preserved");
        for &(line, col, _, src_line, _, _) in &map.segments {
            let text = lines.get(line as usize).expect("segment line in range");
            assert!(
                (col as usize) <= text.len(),
                "segment ({line}:{col}) overflows line `{text}`"
            );
            assert_eq!(src_line, 12);
        }
        let (_, cleared) = render_item_js(&[jsast::function("f", Vec::new(), Vec::new())], &stale, jsast::Style::Readable, false);
        assert!(cleared.segments.is_empty());
    }
}
