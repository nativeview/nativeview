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

use rustc_attr_ir::lang_items::LangItem;
use rustc_hir::def_id::DefId;
use rustc_middle::mir::{
    self, AssertKind, BasicBlock, BasicBlockData, Body, Local, START_BLOCK, Statement,
    StatementKind, SwitchTargets, Terminator, TerminatorKind,
};
use rustc_middle::ty::print::with_no_trimmed_paths;
use rustc_middle::ty::{self, Instance, TyCtxt, TypeFoldable};
use rustc_span::Span;
use nativeview_structurizer::{Options as StructureOptions, Term};

use crate::body::cfg::{self, Blocks, Scrutinee};
use crate::cgu::CguCx;
use crate::item::{ItemKind, JsItem, ZombieLog};
use crate::jsast::{self, Expr, Stmt};
use crate::names::{LineComments, LocalNames, Locs};
use crate::opts::Structure;
use crate::value::typing_env;

mod flow;
mod statement;

use flow::*;

/// Lower a single monomorphized function.
pub(crate) fn codegen_fn<'tcx>(cgu: &CguCx<'tcx>, instance: Instance<'tcx>) -> JsItem {
    let tcx = cgu.tcx;
    let mir = tcx.instance_mir(instance.def);
    let fx = FnCx::new(cgu, instance, mir);
    let name = cgu.namer.fn_name(instance);

    let body = fx.codegen_body();
    let params = fx.params();
    // Only an entry point is described: a `.d.ts` is about the module's interface, and an internal
    // item is renamed by the minifier and exported by nothing.
    let dts = match cgu.namer.linkage_of(instance).exported {
        true => crate::dts::signature(tcx, instance, &params),
        false => None,
    };
    let decl = jsast::function(name.as_str(), params, body);
    let debug_path = with_no_trimmed_paths!(tcx.def_path_str(instance.def_id()));

    // What the source map is told this item's names stand for: the function itself, and every
    // local whose JavaScript spelling is not the Rust one (`names.rs`).
    let mut names = vec![(name.as_str().to_owned(), debug_path.clone())];
    names.extend(fx.names.originals().iter().cloned());

    JsItem::new(
        name,
        ItemKind::Fn,
        decl,
        fx.zombies.take(),
        cgu.namer.linkage_of(instance),
        debug_path,
    )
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
pub(crate) fn codegen_static<'tcx>(cgu: &CguCx<'tcx>, def_id: DefId) -> JsItem {
    let tcx = cgu.tcx;
    let name = cgu.namer.static_name(def_id);
    let zombies = ZombieLog::default();
    let value =
        crate::constant::codegen_static_initializer(cgu, &zombies, def_id, tcx.def_span(def_id));
    let ty = tcx.normalize_erasing_regions(typing_env(), tcx.type_of(def_id).instantiate_identity());
    let value =
        if crate::value::is_indirect(tcx, ty) { value } else { jsast::array(vec![value]) };
    let debug_path = with_no_trimmed_paths!(tcx.def_path_str(def_id));

    let names = vec![(name.as_str().to_owned(), debug_path.clone())];

    JsItem::new(
        name.clone(),
        ItemKind::Static,
        jsast::let_(name.as_str(), value),
        zombies.take(),
        cgu.namer.linkage_of(Instance::mono(tcx, def_id)),
        debug_path,
    )
    .with_source(crate::names::location_of(tcx, tcx.def_span(def_id)), names)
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
    /// The span lowering is currently at. See the module docs.
    span: Cell<Span>,
    /// The block lowering is currently at, for the lowerings that need to know whether the code
    /// they emit runs more than once. See [`FnCx::in_cycle`].
    block: Cell<BasicBlock>,
    /// Which blocks lie on a control flow cycle, indexed by block. See [`cyclic_blocks`].
    cyclic: Vec<bool>,
    /// The hoisted temporaries this body has asked for, in allocation order.
    temps: RefCell<Vec<String>>,
    /// What the body does with each of its locals. See `body/uses.rs`.
    pub(crate) uses: crate::body::uses::Uses,
    /// Which locals hold an enum tag rather than a discriminant number. See `body/tag.rs`.
    pub(crate) tag_discrs: crate::body::tag::TagDiscrs<'tcx>,
    /// Which locals are boxed, indexed by local. See [`FnCx::is_boxed`].
    boxed: Vec<bool>,
    /// Which locals only carry an argument to a `view-abi` marker that reads it instead of
    /// lowering it, indexed by local. See [`crate::abi::consumed_locals`].
    consumed: Vec<bool>,
    /// The `view!` templates this body has instantiated, by the local each one's root landed in.
    ///
    /// A template arrives as one marker call and its holes as one call each, so what the first
    /// call worked out — the cloner, the walk, where every hole writes — has to be waiting when
    /// the later ones are lowered. See `abi/`.
    pub(crate) templates: RefCell<std::collections::HashMap<Local, crate::abi::Instantiation>>,
}

impl<'a, 'tcx> FnCx<'a, 'tcx> {
    fn new(
        cgu: &'a CguCx<'tcx>,
        instance: Instance<'tcx>,
        mir: &'tcx Body<'tcx>,
    ) -> FnCx<'a, 'tcx> {
        let uses = crate::body::uses::Uses::of(cgu.tcx, instance, mir, &[]);
        let mut fx = FnCx {
            cgu,
            tcx: cgu.tcx,
            instance,
            mir,
            zombies: ZombieLog::default(),
            names: LocalNames::new(mir, crate::opts::get().names),
            span: Cell::new(mir.span),
            block: Cell::new(START_BLOCK),
            cyclic: cyclic_blocks(mir),
            temps: RefCell::new(Vec::new()),
            uses,
            tag_discrs: crate::body::tag::TagDiscrs::of(cgu.tcx, instance, mir),
            boxed: Vec::new(),
            consumed: Vec::new(),
            templates: RefCell::new(std::collections::HashMap::new()),
        };
        fx.consumed = crate::abi::consumed_locals(fx.tcx, mir, &fx.uses);
        // Counted a second time now that the dropped assignments are known, because a borrow one of
        // them takes is not in the emitted program and so needs no box to point at. The first round
        // is what named them, and it answers every other question the same way either round would:
        // only the boxing flag moves. See `body/uses.rs`.
        if fx.consumed.iter().any(|consumed| *consumed) {
            fx.uses = crate::body::uses::Uses::of(fx.tcx, instance, mir, &fx.consumed);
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

    /// Whether this local only carries an argument to a `view-abi` marker that read it instead of
    /// lowering it, so that the assignment filling it has nothing left to feed.
    fn is_consumed(&self, local: Local) -> bool {
        self.consumed.get(local.as_usize()).copied().unwrap_or(false)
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
        self.span.get()
    }

    /// Whether the block being lowered lies on a control flow cycle, so that everything it emits
    /// may run more than once in one call of this function.
    ///
    /// Every local is declared once, in the function prelude, and a loop assigns to the same
    /// binding on every turn. A lowering that hands a *binding* to something outliving the
    /// iteration -- a closure over the environment of a `view!` handler -- therefore has to
    /// snapshot the value instead; see `abi/::closure_thunk`.
    pub(crate) fn in_cycle(&self) -> bool {
        self.cyclic.get(self.block.get().as_usize()).copied().unwrap_or(false)
    }

    /// Runs `f` with the current span narrowed to `span`.
    pub(crate) fn at<R>(&self, span: Span, f: impl FnOnce() -> R) -> R {
        let saved = self.span.replace(span);
        let result = f();
        self.span.set(saved);
        result
    }

    /// Records something the backend cannot lower, and stands in for it with a runtime abort.
    ///
    /// Nothing is reported here. If the finished program can reach this item, `link/` reports
    /// every zombie in it, with the chain of calls that made it reachable; if it cannot, the item
    /// is dropped and the zombie with it. That is what lets a crate define `impl Add for i64`
    /// without every program that links it failing to compile.
    pub(crate) fn zombie(&self, message: String) -> Expr {
        self.zombies.record(self.tcx, self.span.get(), message)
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
        let name = {
            let mut temps = self.temps.borrow_mut();
            let name = format!("$t{}", temps.len());
            temps.push(name.clone());
            name
        };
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
