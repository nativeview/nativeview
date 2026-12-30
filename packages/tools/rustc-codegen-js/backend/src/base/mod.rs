//! Per-mono-item codegen: the MIR walk.
//!
//! One `Instance` becomes one [`JsItem`] holding one top level JavaScript function. Its MIR locals
//! become JS locals named `_0`, `_1`, ... — `_0` is the return place and `_1..=arg_count` are the
//! parameters — and its control flow graph becomes structured JavaScript:
//!
//! ```js
//! function name(_1, _2) {
//!   return _1 + _2 | 0;
//! }
//! ```
//!
//! The graph is rebuilt into loops, labeled blocks, ifs and switches by the `structurizer` crate:
//! `body/cfg.rs` turns the body into the graph it reads, this module runs it, `body/queue/`
//! rewrites the region tree that comes back, and `body/emit.rs` prints it.
//! `-Cllvm-args=js-structure=trampoline` forces the flat `switch (sel)` dispatch loop the spike
//! emitted for everything, which is also what an irreducible graph falls back to;
//! `-Cllvm-args=js-queue=off` turns the rewrite off, leaving one statement per MIR statement.
//!
//! All the cases of a dispatch's `switch` share one block scope, so every local is declared once,
//! at the top of the function, and the body only assigns to them. Hoisted temporaries
//! ([`FnCx::temp`]) and the structurizer's own (`body/emit.rs`) join that same declaration list, which
//! is why it is built *after* the body: by then the queue has run, and a local whose one
//! assignment moved into the one expression that read it has nothing left to declare.
//!
//! # The current span
//!
//! Lowering methods do not take a span. `FnCx` carries the span of the statement or terminator
//! being lowered in a `Cell`, and [`FnCx::at`] narrows it for the sub-expressions that know
//! better — a call argument, a constant. Threading a span parameter through fifteen signatures is
//! how the spike ended up reporting fn-level spans for operand errors: every caller that forgot to
//! narrow it silently passed `mir.span`.
//!
//! Places and operands live in `place.rs`, rvalues and operators in `rvalue/`, value
//! representation in `value/` and calls in `abi/`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rustc_attr_ir::lang_items::LangItem;
use rustc_hir::def_id::DefId;
use rustc_middle::mir::{
    self, AssertKind, BasicBlockData, Body, Local, Statement, StatementKind, SwitchTargets,
    Terminator, TerminatorKind,
};
use rustc_middle::ty::print::with_no_trimmed_paths;
use rustc_middle::ty::{self, Instance, TyCtxt, TypeFoldable};
use rustc_span::Span;
use nativeview_structurizer::{Options as StructureOptions, Term};

use crate::body::cfg::{self, Blocks, Scrutinee};
use crate::cgu::CguCx;
use crate::ir::IrItem;
use crate::ir::extract::body::extract_static;
use crate::constant::static_type;
use crate::item::{ItemKind, JsItem, JsName, Linkage, ZombieLog};
use crate::jsast::{self, Expr, Stmt};
use crate::names::{LineComments, LocalNames, Locs};
use crate::opts::Structure;
use crate::value::typing_env;

mod flow;
mod statement;

pub(crate) use statement::{assert_message, assert_panic, is_unchecked};

/// Lower a single monomorphized function.
pub(crate) fn codegen_fn<'tcx>(cgu: &CguCx<'tcx>, instance: Instance<'tcx>) -> JsItem {
    let tcx = cgu.tcx;
    let mir = crate::body::retype::body_of(tcx, instance);
    let fx = FnCx::new(cgu, instance, mir);
    let name = cgu.namer.fn_name(instance);
    let debug_path = with_no_trimmed_paths!(tcx.def_path_str(instance.def_id()));

    // `core::ptr::*::align_offset`: Object-model slots have no byte alignment, so returning
    // `usize::MAX` for `align > elem_size` tells SWAR/SIMD paths (`memchr`, `from_utf8`,
    // `align_to`) to take their element-wise fallback while linear pointers compute real offsets.
    if tcx.crate_name(instance.def_id().krate) == rustc_span::sym::core
        && debug_path.ends_with("::align_offset")
        && let Some(elem_ty) = instance.args.types().next()
        && let Ok(layout) = tcx.layout_of(typing_env().as_query_input(elem_ty))
    {
        let params = fx.params();
        if params.len() == 2 {
            let body = vec![jsast::ret(jsast::rt_call(
                "align_offset",
                vec![
                    jsast::id(&params[0]),
                    jsast::id(&params[1]),
                    jsast::num(layout.size.bytes() as f64),
                ],
            ))];
            let decl = jsast::function(name.as_str(), params, body);
            return JsItem::new(
                name,
                ItemKind::Fn,
                decl,
                Vec::new(),
                cgu.namer.linkage_of(instance),
                debug_path,
            );
        }
    }

    let body = fx.codegen_body();
    let params = fx.params();
    // Only an entry point is described: a `.d.ts` is about the module's interface, and an internal
    // item is renamed by the minifier and exported by nothing.
    let dts = match cgu.namer.linkage_of(instance).exported {
        true => crate::dts::signature(tcx, instance, &params),
        false => None,
    };
    let decl = jsast::function(name.as_str(), params, body);

    // What the source map is told this item's names stand for: the function itself, and every
    // local whose JavaScript spelling is not the Rust one (`names.rs`).
    let mut names = vec![(name.as_str().to_owned(), debug_path.clone())];
    names.extend(fx.names.originals().iter().cloned());

    let ir = crate::ir::extract::body::extract_fn(cgu, instance);
    JsItem::new(
        name,
        ItemKind::Fn,
        decl,
        fx.zombies.take(),
        cgu.namer.linkage_of(instance),
        debug_path,
    )
    .with_seeds(fx.zombies.take_seeds())
    .with_ir(IrItem::Fn(ir))
    .with_source(crate::names::location_of(tcx, mir.span), names)
    .with_dts(dts)
}

/// Lower a `static` item.
///
/// A `static` is a module level `let` holding the value its initializer const evaluates to. Always
/// a `let`, never a `const`: a `static mut` is assignable.
///
/// A `static` whose type is a JS primitive is **boxed**, `let S = [value]`, for the same reason a
/// local whose address is taken is: a reference to it is a `{ buf: S, off: 0 }` slot, and a bare
/// module level binding is not something a slot can name. `constant/` builds that reference; the
/// two have to agree, which is why the shape is decided by the same [`is_indirect`] question.
///
/// [`is_indirect`]: crate::value::is_indirect
pub(crate) fn codegen_static(cgu: &CguCx<'_>, def_id: DefId) -> JsItem {
    let tcx = cgu.tcx;
    let name = cgu.namer.static_name(def_id);
    let linkage = cgu.namer.linkage_of(Instance::mono(tcx, def_id));
    let debug_path = with_no_trimmed_paths!(tcx.def_path_str(def_id));
    let names = vec![(name.as_str().to_owned(), debug_path.clone())];
    let ring = crate::ring::of(cgu, def_id);
    let item = |value, zombies| {
        let decl = jsast::let_(name.as_str(), value);
        JsItem::new(name.clone(), ItemKind::Static, decl, zombies, linkage, debug_path)
    };
    let item = match ring.iter().position(|&member| member == def_id) {
        Some(index) => item(jsast::index(ring_expr(cgu, &ring), jsast::num(index as f64)), Vec::new()),
        None => {
            let zombies = ZombieLog::default();
            let value = static_value(cgu, &zombies, def_id);
            item(value, zombies.take())
                .with_seeds(zombies.take_seeds())
                .with_ir(IrItem::Static(extract_static(cgu, def_id)))
        }
    };
    item.with_source(crate::names::location_of(tcx, tcx.def_span(def_id)), names)
}

/// What the binding of a `static` holds.
fn static_value(cgu: &CguCx<'_>, zombies: &ZombieLog, def_id: DefId) -> Expr {
    let tcx = cgu.tcx;
    let value =
        crate::constant::codegen_static_initializer(cgu, zombies, def_id, tcx.def_span(def_id));
    match crate::value::is_indirect(tcx, static_type(tcx, def_id)) {
        true => value,
        false => jsast::array(vec![value]),
    }
}

/// The item that builds all statics of `ring`, as the expression that names it.
fn ring_expr(cgu: &CguCx<'_>, ring: &Rc<[DefId]>) -> Expr {
    let names: Vec<JsName> = ring.iter().map(|&member| cgu.namer.static_name(member)).collect();
    let key = names.iter().map(JsName::as_str).collect::<Vec<_>>().join("\u{1}");
    let name = cgu.namer.synthetic_name("ring", &key);
    cgu.intern(name.clone(), || {
        let zombies = ZombieLog::default();
        let values = cgu.in_ring(ring, || {
            ring.iter().map(|&member| static_value(cgu, &zombies, member)).collect()
        });
        let paths = ring.iter().map(|&member| with_no_trimmed_paths!(cgu.tcx.def_path_str(member)));
        let debug_path = format!("ring of {}", paths.collect::<Vec<_>>().join(", "));
        let irs = ring.iter().map(|&member| extract_static(cgu, member));
        JsItem::new(
            name.clone(),
            ItemKind::Static,
            crate::ring::declare(name.as_str(), values),
            zombies.take(),
            Linkage::internal(),
            debug_path,
        )
        .with_seeds(zombies.take_seeds())
        .with_ir(IrItem::Ring(names.into_iter().zip(irs).collect()))
    });
    jsast::id(name.into_string())
}

/// The state of one function's lowering.
pub(crate) struct FnCx<'a, 'tcx> {
    pub(crate) cgu: &'a CguCx<'tcx>,
    pub(crate) tcx: TyCtxt<'tcx>,
    pub(crate) instance: Instance<'tcx>,
    pub(crate) mir: &'tcx Body<'tcx>,
    pub(crate) zombies: ZombieLog,
    /// What each MIR local is called in the emitted JavaScript. See `names.rs`.
    pub(crate) names: LocalNames,
    /// The span lowering is currently at, and the scope it is in. See the module docs.
    source: Cell<mir::SourceInfo>,
    /// The hoisted temporaries this body has asked for, in allocation order.
    temps: RefCell<Vec<String>>,
    /// What the body does with each of its locals. See `body/uses.rs`.
    pub(crate) uses: crate::body::uses::Uses,
    /// Which locals hold an enum tag rather than a discriminant number. See `body/tag.rs`.
    pub(crate) tag_discrs: crate::body::tag::TagDiscrs<'tcx>,
    /// Which locals are boxed, indexed by local. See [`FnCx::is_boxed`].
    boxed: Vec<bool>,
}

impl<'a, 'tcx> FnCx<'a, 'tcx> {
    fn new(
        cgu: &'a CguCx<'tcx>,
        instance: Instance<'tcx>,
        mir: &'tcx Body<'tcx>,
    ) -> FnCx<'a, 'tcx> {
        let uses = crate::body::uses::Uses::of(cgu.tcx, instance, mir);
        let mut fx = FnCx {
            cgu,
            tcx: cgu.tcx,
            instance,
            mir,
            zombies: ZombieLog::default(),
            names: LocalNames::new(mir, crate::opts::get().names),
            source: Cell::new(mir::SourceInfo::outermost(mir.span)),
            temps: RefCell::new(Vec::new()),
            uses,
            tag_discrs: crate::body::tag::TagDiscrs::of(cgu.tcx, instance, mir),
            boxed: Vec::new(),
        };
        // Seed multi-field unions that are type-punned in this body (both written and read
        // across distinct fields). Externally tagged unions that never reinterpret fields stay
        // in the Object model unless seeded elsewhere.
        for ty in punned_unions(fx.tcx, instance, mir) {
            let id = fx.cgu.intern_type(ty);
            fx.record_seed(crate::ir::ByteSeed::MultiFieldUnion { ty: id });
        }
        // A local whose address is taken and whose value is a JS primitive has no place a
        // `{ buf, off }` slot could name, so it is declared as a one element array instead. An
        // aggregate needs no box: its own object is the thing pointers point at.
        fx.boxed = mir
            .local_decls
            .indices()
            .map(|local| {
                let ty = fx.monomorphize(mir.local_decls[local].ty);
                fx.uses.bare_borrowed(local) && !crate::value::is_indirect(fx.tcx, ty)
            })
            .collect();
        fx
    }

    /// Whether this local is boxed: declared `let x = []`, read as `x[0]`, pointed at with
    /// `{ buf: x, off: 0 }`.
    ///
    /// See `body/uses.rs` for the question this answers and `place.rs` for what it does to the walk.
    pub(crate) fn is_boxed(&self, local: Local) -> bool {
        self.boxed.get(local.as_usize()).copied().unwrap_or(false)
    }

    /// The object that a local is before anything was written into it, if it is one.
    pub(crate) fn empty_object(&self, local: Local) -> Option<Expr> {
        let ty = self.monomorphize(self.mir.local_decls[local].ty);
        let ty = crate::value::peel_pattern(crate::value::peel_transparent(self.tcx, ty));
        if !crate::value::is_indirect(self.tcx, ty) {
            return None;
        }
        match ty.kind() {
            ty::Tuple(_) | ty::Array(..) | ty::Closure(..) | ty::CoroutineClosure(..) => {
                Some(jsast::array(Vec::new()))
            }
            ty::Adt(..) => Some(jsast::object(Vec::new())),
            _ => None,
        }
    }

    /// Whether an assignment to the local overwrites the object that it is
    /// ([`crate::body::uses::Uses::keeps_object`]).
    pub(crate) fn keeps_object(&self, local: Local) -> bool {
        let ty = self.monomorphize(self.mir.local_decls[local].ty);
        self.uses.keeps_object(local)
            && !self.is_boxed(local)
            && crate::value::is_indirect(self.tcx, ty)
            && self.empty_object(local).is_some()
    }

    /// Records a byte-observation seed for whole-program hybrid memory classification.
    pub(crate) fn record_seed(&self, seed: crate::ir::ByteSeed) {
        self.zombies.seed(seed);
    }

    /// Substitutes the instance's generic arguments into a type read off the MIR body.
    pub(crate) fn monomorphize<T>(&self, value: T) -> T
    where
        T: TypeFoldable<TyCtxt<'tcx>> + Copy,
    {
        monomorphize(self.tcx, self.instance, value)
    }

    /// The span lowering is currently at.
    ///
    /// For the lowerings that have to hand a span to a rustc query rather than to a zombie.
    pub(crate) fn span(&self) -> Span {
        self.source.get().span
    }

    /// The span and the scope lowering is currently at. After inlining, the scope is what says
    /// which function a statement was written in.
    pub(crate) fn source(&self) -> mir::SourceInfo {
        self.source.get()
    }

    /// Runs `f` with the current span narrowed to `span`.
    pub(crate) fn at<R>(&self, span: Span, f: impl FnOnce() -> R) -> R {
        let saved = self.source.get();
        self.source.set(mir::SourceInfo { span, ..saved });
        let result = f();
        self.source.set(saved);
        result
    }

    /// Records something the backend cannot lower, and stands in for it with a runtime abort.
    ///
    /// Nothing is reported here. If the finished program can reach this item, `link/` reports
    /// every zombie in it, with the chain of calls that made it reachable; if it cannot, the item
    /// is dropped and the zombie with it. That is what lets a crate define `impl Add for i64`
    /// without every program that links it failing to compile.
    pub(crate) fn zombie(&self, message: String) -> Expr {
        self.zombies.record(self.tcx, self.span(), message)
    }

    /// Allocates a hoisted temporary name (`$tN`) declared in the function prelude.
    pub(crate) fn temp_name(&self) -> String {
        alloc_temp_name(&self.temps)
    }

    /// Allocates a hoisted temporary holding `value`.
    ///
    /// Returns the statement that fills it and the expression that reads it. The name is declared
    /// in the function prelude rather than at the use site, because the cases of the trampoline's
    /// `switch` share one block scope.
    ///
    /// The lowerings that need one all need a subexpression evaluated exactly once: the index of
    /// `&mut arr[i]` (`place.rs`), a virtual call's receiver and a `dyn` drop's (`abi/`).
    pub(crate) fn temp(&self, value: Expr) -> (Stmt, Expr) {
        let name = self.temp_name();
        (jsast::assign_stmt(jsast::id(name.clone()), value), jsast::id(name))
    }

    /// What a MIR local is called in the emitted JavaScript.
    ///
    /// `_0`, `_1`, ... unless the body's `var_debug_info` says what the programmer called it; see
    /// `names.rs` for the rules and for why an item name can never collide with one of these.
    pub(crate) fn local_name(&self, local: Local) -> String {
        self.names.get(local)
    }

    /// The name of the JS parameter carrying element `i` of a splatted `"rust-call"` tuple.
    ///
    /// The `$e` marker keeps these out of the way of a readable local name's collision suffix: a
    /// closure whose argument tuple is called `args` takes `args$e0`, `args$e1`, ..., while a
    /// second local also called `args` would become `args$1`.
    fn spread_param(&self, local: Local, i: usize) -> String {
        format!("{}$e{i}", self.local_name(local))
    }

    /// The function's JavaScript parameter list.
    ///
    /// A `#[track_caller]` function takes one parameter more than its MIR declares: the caller's
    /// `Location`, which the Rust ABI passes as a hidden trailing argument and which the
    /// `caller_location` intrinsic reads back. `abi/` appends the matching argument at every call
    /// site — see `intrinsics::caller_location_argument`.
    fn params(&self) -> Vec<String> {
        let mut params = Vec::new();
        for local in self.mir.args_iter() {
            match self.spread_arity(local) {
                Some(arity) => params.extend((0..arity).map(|i| self.spread_param(local, i))),
                None => params.push(self.local_name(local)),
            }
        }
        if self.instance.def.requires_caller_location(self.tcx) {
            params.push(crate::intrinsics::CALLER_LOCATION_PARAM.to_string());
        }
        params
    }

    /// The number of elements of `local`'s tuple, if it is the splatted `"rust-call"` argument.
    fn spread_arity(&self, local: Local) -> Option<usize> {
        if self.mir.spread_arg != Some(local) {
            return None;
        }
        match self.monomorphize(self.mir.local_decls[local].ty).kind() {
            ty::Tuple(tys) => Some(tys.len()),
            _ => None,
        }
    }

}

/// Substitutes `instance`'s generic arguments into `value`, read off its MIR body.
pub(crate) fn monomorphize<'tcx, T>(tcx: TyCtxt<'tcx>, instance: Instance<'tcx>, value: T) -> T
where
    T: TypeFoldable<TyCtxt<'tcx>> + Copy,
{
    instance.instantiate_mir_and_normalize_erasing_regions(tcx, typing_env(), ty::EarlyBinder::bind(tcx, value))
}

/// Multi-field unions that are type-punned in `mir`: at least one field is written and a
/// distinct field is read in the same body.
fn punned_unions<'tcx>(
    tcx: TyCtxt<'tcx>,
    instance: Instance<'tcx>,
    mir: &Body<'tcx>,
) -> Vec<ty::Ty<'tcx>> {
    use std::collections::{BTreeSet, HashMap};
    let mut written: HashMap<ty::Ty<'tcx>, BTreeSet<u32>> = HashMap::new();
    let mut read: HashMap<ty::Ty<'tcx>, BTreeSet<u32>> = HashMap::new();
    let is_multi_union = |ty: ty::Ty<'tcx>| {
        matches!(crate::value::peel_pattern(ty).kind(), ty::Adt(def, _) if def.is_union())
            && crate::value::transparent_field(tcx, ty).is_none()
    };
    let record_place = |place: mir::Place<'tcx>,
                        is_write: bool,
                        written: &mut HashMap<ty::Ty<'tcx>, BTreeSet<u32>>,
                        read: &mut HashMap<ty::Ty<'tcx>, BTreeSet<u32>>| {
        let mut cur = monomorphize(tcx, instance, mir.local_decls[place.local].ty);
        for elem in place.projection {
            if let mir::PlaceElem::Field(idx, field_ty) = elem {
                if is_multi_union(cur) {
                    let map = if is_write { &mut *written } else { &mut *read };
                    map.entry(cur).or_default().insert(idx.as_u32());
                }
                cur = monomorphize(tcx, instance, field_ty);
            } else {
                cur = monomorphize(
                    tcx,
                    instance,
                    mir::PlaceTy::from_ty(cur).projection_ty(tcx, elem).ty,
                );
            }
        }
    };
    for data in mir.basic_blocks.iter() {
        for stmt in &data.statements {
            if let StatementKind::Assign(assign) = &stmt.kind {
                record_place(assign.0, true, &mut written, &mut read);
                match &assign.1 {
                    mir::Rvalue::Aggregate(kind, ops) => {
                        if let mir::AggregateKind::Adt(_, _, _, _, Some(active)) = **kind {
                            let ty = monomorphize(tcx, instance, assign.1.ty(&mir.local_decls, tcx));
                            if is_multi_union(ty) {
                                written.entry(ty).or_default().insert(active.as_u32());
                            }
                        }
                        for op in ops {
                            if let Some(p) = op.place() {
                                record_place(p, false, &mut written, &mut read);
                            }
                        }
                    }
                    mir::Rvalue::Use(op, _) | mir::Rvalue::UnaryOp(_, op) | mir::Rvalue::Cast(_, op, _) | mir::Rvalue::Repeat(op, _) => {
                        if let Some(p) = op.place() {
                            record_place(p, false, &mut written, &mut read);
                        }
                    }
                    mir::Rvalue::BinaryOp(_, ops) => {
                        if let Some(p) = ops.0.place() { record_place(p, false, &mut written, &mut read); }
                        if let Some(p) = ops.1.place() { record_place(p, false, &mut written, &mut read); }
                    }
                    mir::Rvalue::Ref(_, _, p) | mir::Rvalue::RawPtr(_, p) | mir::Rvalue::CopyForDeref(p) | mir::Rvalue::Reborrow(_, _, p) | mir::Rvalue::Discriminant(p) => {
                        record_place(*p, false, &mut written, &mut read);
                    }
                    _ => {}
                }
            }
        }
    }
    written
        .into_iter()
        .filter(|(ty, w_fields)| {
            read.get(ty).is_some_and(|r_fields| {
                r_fields.iter().any(|r| w_fields.iter().any(|w| w != r))
            })
        })
        .map(|(ty, _)| ty)
        .collect()
}

/// Allocates a hoisted temporary name (`$tN`) in `temps`.
pub(crate) fn alloc_temp_name(temps: &std::cell::RefCell<Vec<String>>) -> String {
    let mut temps = temps.borrow_mut();
    let name = format!("$t{}", temps.len());
    temps.push(name.clone());
    name
}
