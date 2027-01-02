//! What the MIR body does with each of its locals.
//!
//! One pre-pass over the body counts, per local, how often it is assigned, how often it is read,
//! and whether a reference to it ever escapes. Three questions are answered from those counts, and
//! `body/queue/` asks all three:
//!
//! * **Inlinable** — assigned once, read once, never borrowed, not a parameter and not the return
//!   place. The expression the assignment computes can move to the one place that reads it.
//! * **Dead** — assigned but never read, never borrowed. The assignment can lose its target: what
//!   is left is the expression, kept only for its effects.
//! * **Immutable** — assigned at most once (a parameter counts as its own assignment) and never
//!   borrowed. Reading one is reading a value that cannot change, which is what lets the queue
//!   classify such a read as pure and move it freely.
//!
//! # Counting through projections
//!
//! `_1.x` reads `_1` and `_1.x = 3` writes through it, so both are recorded against `_1` — the
//! read as a use, the write as a *projection* def. The distinction matters: a local written
//! through a projection is not single-assignment even if its bare form is assigned once, so
//! neither inlining nor the immutability that makes a read pure applies to it.
//!
//! rustc's own visitor already collapses a projected place's context to
//! [`MutatingUseContext::Projection`] / [`NonMutatingUseContext::Projection`], so a context that
//! is *not* `Projection` is a use of the bare local.
//!
//! # The return place
//!
//! rustc's visitor reports a `return` as a move out of `_0`. That read is not counted: what a
//! `return` does with `_0` is [`Uses::dead`]'s `unit_return` question, and counting it would keep
//! `_0 = undefined` alive in every function that returns nothing.
//!
//! # Conservative in the right direction
//!
//! Counts come from MIR, but the substitution `body/queue/` performs is on the JavaScript the
//! lowering produced, and one MIR use does not always come out as exactly one mention of the
//! local (`&mut xs[i]` names its base twice, a `Subslice` three times). Over-counting is
//! therefore harmless — it only declines an optimization — and under-counting would not be, so
//! anything ambiguous counts as a use. Cleanup blocks are counted too, even though the backend
//! never lowers them, for the same reason.

use rustc_middle::mir::visit::{
    MutatingUseContext, NonMutatingUseContext, PlaceContext, Visitor,
};
use rustc_middle::mir::{
    Body, BorrowKind, Local, Location, Place, PlaceElem, RETURN_PLACE, Rvalue, StatementKind,
    Terminator, TerminatorKind,
};
use rustc_middle::ty::{self, Instance, Ty, TyCtxt, TypeFoldable};

use crate::value::{transparent_field, typing_env};

/// What one local is used for.
#[derive(Clone, Copy, Default)]
struct LocalUse {
    /// Assignments to the bare local: `_5 = ..`, and a call whose destination it is.
    defs: u32,
    /// Writes through a projection: `_5.x = ..`, `(*_5) = ..`, a `SetDiscriminant`.
    proj_defs: u32,
    /// Reads, including reads of the base of a projection.
    uses: u32,
    /// Whether a reference to the local, or into it, is ever taken.
    borrowed: bool,
    /// Whether a reference to the local *itself* is ever taken: `&_5`, not `&_5.x`.
    ///
    /// A subset of [`LocalUse::borrowed`], and the question boxing is decided by — see
    /// [`Uses::bare_borrowed`].
    bare_borrowed: bool,
    /// Whether the local is a `Box<str>` or a raw pointer that a `&mut str` is taken out of.
    writes_str: bool,
    /// Whether a raw pointer to the local, or into it, is ever taken.
    raw_borrowed: bool,
    /// See [`Uses::keeps_object`].
    keeps_object: bool,
}

/// Per-local use counts for one body.
pub(crate) struct Uses {
    locals: Vec<LocalUse>,
    arg_count: usize,
}

impl Uses {
    /// Counts every mention of every local in `mir`.
    ///
    /// The instance is what makes the type questions below answerable: the body is the generic
    /// one, so a place's type has to be monomorphized before anything may be concluded from it.
    pub(crate) fn of<'tcx>(tcx: TyCtxt<'tcx>, instance: Instance<'tcx>, mir: &Body<'tcx>) -> Uses {
        let mut collector = Collector {
            tcx,
            instance,
            local_decls: mir.local_decls.iter().map(|decl| decl.ty).collect(),
            locals: vec![LocalUse::default(); mir.local_decls.len()],
            through_deref: false,
        };
        collector.visit_body(mir);
        collector.count_borrowed_strs(mir);
        collector.find_kept_objects(mir);
        Uses { locals: collector.locals, arg_count: mir.arg_count }
    }

    fn get(&self, local: Local) -> LocalUse {
        self.locals.get(local.as_usize()).copied().unwrap_or_default()
    }

    /// Whether the local is a parameter, which is bound by the function signature and so is
    /// neither declared nor assignable by the body's own prelude.
    pub(crate) fn is_arg(&self, local: Local) -> bool {
        local.as_usize() >= 1 && local.as_usize() <= self.arg_count
    }

    /// Whether any reference, raw pointer, or drop glue targets this local or a projection of it.
    pub(crate) fn borrowed(&self, local: Local) -> bool {
        self.get(local).borrowed
    }

    /// Whether the one expression assigned to this local may move to the one place that reads it.
    ///
    /// The return place is excluded because it is what a `return` reads, and a parameter because
    /// its "assignment" is the call.
    pub(crate) fn inlinable(&self, local: Local) -> bool {
        let use_ = self.get(local);
        use_.defs == 1
            && use_.uses == 1
            && use_.proj_defs == 0
            && !use_.borrowed
            && !self.is_arg(local)
            && local != RETURN_PLACE
    }

    /// Whether nothing ever reads this local, so an assignment to it only needs its right hand
    /// side.
    ///
    /// The return place qualifies only in a function whose return value is zero sized: `return;`
    /// says everything such a function can say, so what was stored in `_0` does not matter.
    pub(crate) fn dead(&self, local: Local, unit_return: bool) -> bool {
        let use_ = self.get(local);
        use_.defs >= 1
            && use_.uses == 0
            && use_.proj_defs == 0
            && !use_.borrowed
            && !self.is_arg(local)
            && (local != RETURN_PLACE || unit_return)
    }

    /// Whether any statement writes through a projection of this local (e.g. `_0.0 = ...`).
    pub(crate) fn has_proj_defs(&self, local: Local) -> bool {
        self.get(local).proj_defs > 0
    }

    /// Whether the local can be a `const` declared where it is assigned.
    ///
    /// One assignment and no borrow: nothing rebinds the name later, and no accessor's setter can
    /// either. Writes *through* the binding are fine — `const p = {}; p.x = 3` is legal — so a
    /// projection def does not disqualify it.
    pub(crate) fn constant(&self, local: Local) -> bool {
        let use_ = self.get(local);
        use_.defs == 1 && !use_.borrowed && !self.is_arg(local) && local != RETURN_PLACE
    }

    /// Whether a pointer to the local *itself* is ever taken, rather than into it.
    ///
    /// This is what decides that a local is **boxed**: a pointer is a `{ buf, off }` slot, and a
    /// bare JavaScript `let` is not a place any slot can name, so a local of a type whose values
    /// are JS primitives is declared as a one element array (`let x = []`, used as `x[0]`,
    /// with a parameter re-bound in the function prelude) as soon as something points at it. A
    /// local nothing points at, or one whose value is an object with an identity of its own, is
    /// left alone. See `ptr/` and `base/`.
    ///
    /// A boxed local is by construction also [`LocalUse::borrowed`], so it is excluded from
    /// inlining, from the dead-store rule and from the immutability that makes a read pure —
    /// which is what keeps the queue from moving a read of `x[0]` across a write through a
    /// pointer to it.
    pub(crate) fn bare_borrowed(&self, local: Local) -> bool {
        self.get(local).bare_borrowed
    }

    /// Whether the string in this local, a `Box` or a raw pointer, is written to somewhere.
    ///
    /// From then on it is bytes that everybody who has the local shares. The optimizer leaves copies of a
    /// `Box` behind (`t = Tag { name: copy _3 }`) and goes on to borrow from the original, so a copy has
    /// to be one of those bytes already. See [`crate::place::str_home`].
    pub(crate) fn writes_str(&self, local: Local) -> bool {
        self.get(local).writes_str
    }

    /// Whether an assignment to the local overwrites the object that it is, instead of putting another
    /// one there.
    ///
    /// A raw pointer to it outlives that: `p = &raw mut v; v = V { x: 1 }; (*p).x`. The optimizer also makes
    /// such an assignment of `*p = V { x: 1 }`. So the object stays where it is, and whoever the local is
    /// moved to gets another one.
    pub(crate) fn keeps_object(&self, local: Local) -> bool {
        self.get(local).keeps_object
    }

    /// Whether the local's value cannot change once it is there.
    ///
    /// A parameter counts as assigned by the call, so one that the body also assigns is mutable.
    /// Reading an immutable local is pure: there is no later write for the read to be moved past.
    pub(crate) fn immutable(&self, local: Local) -> bool {
        let use_ = self.get(local);
        let defs = use_.defs + u32::from(self.is_arg(local));
        defs <= 1 && use_.proj_defs == 0 && !use_.borrowed
    }
}

struct Collector<'tcx> {
    tcx: TyCtxt<'tcx>,
    instance: Instance<'tcx>,
    /// The declared type of each local, in local order, so that a place's type can be walked
    /// without borrowing the body the visitor is already walking.
    local_decls: Vec<ty::Ty<'tcx>>,
    locals: Vec<LocalUse>,
    /// Whether the place being visited starts with a `Deref`, so that a write into it is a write
    /// *through* the local rather than to it. See [`Collector::visit_local`].
    through_deref: bool,
}

impl<'tcx> Collector<'tcx> {
    fn monomorphize<T>(&self, value: T) -> T
    where
        T: TypeFoldable<TyCtxt<'tcx>> + Copy,
    {
        crate::base::monomorphize(self.tcx, self.instance, value)
    }

    /// Counts what borrowing a `str` does to the `Box` or the raw pointer that has it, which MIR does
    /// not say. See [`crate::place::borrowed_str`] and [`crate::place::str_home`].
    fn count_borrowed_strs(&mut self, mir: &Body<'tcx>) {
        for statement in mir.basic_blocks.iter().flat_map(|block| &block.statements) {
            let StatementKind::Assign(assign) = &statement.kind else { continue };
            let (Rvalue::Ref(_, _, place) | Rvalue::RawPtr(_, place)) = assign.1 else { continue };
            let borrowed = crate::place::borrowed_str(self.tcx, self.instance, mir, place);
            let is_mut = matches!(assign.1, Rvalue::Ref(_, BorrowKind::Mut { .. }, _));
            let home = is_mut
                .then(|| crate::place::str_home(self.tcx, self.instance, mir, borrowed))
                .flatten();
            let through_deref = |home: Place<'tcx>| home.projection.first() == Some(&PlaceElem::Deref);
            let names_the_local = home.is_some_and(|home| self.names_the_local(&home));
            let writes_into = home.is_some_and(|home| !names_the_local && !through_deref(home));
            if let Some(slot) = self.locals.get_mut(borrowed.local.as_usize()) {
                slot.uses += u32::from(home.is_some() || borrowed != place);
                slot.defs += u32::from(names_the_local);
                slot.writes_str |= names_the_local;
                slot.proj_defs += u32::from(writes_into);
            }
        }
    }

    /// Finds the locals that [`Uses::keeps_object`] is about. An assignment to one is a write into it, so the
    /// object has to be there before the first.
    fn find_kept_objects(&mut self, mir: &Body<'tcx>) {
        // `&mut v as *mut V`, `v.as_mut_ptr()`, and `ptr::from_ref(&v)` all pass through a reference first.
        let mut references: Vec<(Local, Local)> = Vec::new();
        let is_inside = |place: &Place<'tcx>| !place.is_indirect_first_projection();
        let mut changed = true;
        while changed {
            let before = references.len();
            for block in mir.basic_blocks.iter() {
                for statement in &block.statements {
                    let StatementKind::Assign(assign) = &statement.kind else { continue };
                    match &assign.1 {
                        Rvalue::Ref(_, _, place) if is_inside(place) => {
                            if let Some(dst) = assign.0.as_local()
                                && !references.contains(&(dst, place.local))
                            {
                                references.push((dst, place.local));
                            }
                        }
                        Rvalue::Use(op, _) | Rvalue::Cast(_, op, _) => {
                            if let Some(dst) = assign.0.as_local()
                                && let Some(src) = op.place().and_then(|p| p.as_local())
                            {
                                let origins: Vec<Local> = references
                                    .iter()
                                    .filter(|(r, _)| *r == src)
                                    .map(|(_, o)| *o)
                                    .collect();
                                for origin in origins {
                                    if !references.contains(&(dst, origin)) {
                                        references.push((dst, origin));
                                    }
                                }
                            }
                        }
                        Rvalue::RawPtr(_, place) if is_inside(place) => {
                            self.locals[place.local.as_usize()].raw_borrowed = true;
                        }
                        Rvalue::RawPtr(_, place) => {
                            for (_, local) in references.iter().filter(|(r, _)| *r == place.local) {
                                self.locals[local.as_usize()].raw_borrowed = true;
                            }
                        }
                        _ => {}
                    }
                }
                if let TerminatorKind::Call { args, destination, .. } = &block.terminator.kind {
                    let dest_ty = self.monomorphize(destination.ty(&mir.local_decls, self.tcx).ty);
                    let returns_raw = matches!(
                        dest_ty.kind(),
                        ty::RawPtr(..) | ty::Uint(ty::UintTy::Usize)
                    );
                    if returns_raw {
                        for arg in args {
                            if let Some(src) = arg.node.place().and_then(|p| p.as_local()) {
                                for (_, local) in references.iter().filter(|(r, _)| *r == src) {
                                    self.locals[local.as_usize()].raw_borrowed = true;
                                }
                            }
                        }
                    }
                }
            }
            changed = references.len() != before;
        }
        // A basic block is in a loop iff it can reach itself along >= 1 successor edge.
        let n_blocks = mir.basic_blocks.len();
        let mut in_loop = vec![false; n_blocks];
        let mut visited = vec![false; n_blocks];
        let mut stack = Vec::new();
        for start in mir.basic_blocks.indices() {
            visited.fill(false);
            stack.clear();
            for succ in mir.basic_blocks[start].terminator().successors() {
                if succ == start {
                    in_loop[start.as_usize()] = true;
                    break;
                }
                if !visited[succ.as_usize()] {
                    visited[succ.as_usize()] = true;
                    stack.push(succ);
                }
            }
            while !in_loop[start.as_usize()] && let Some(cur) = stack.pop() {
                for succ in mir.basic_blocks[cur].terminator().successors() {
                    if succ == start {
                        in_loop[start.as_usize()] = true;
                        break;
                    }
                    if !visited[succ.as_usize()] {
                        visited[succ.as_usize()] = true;
                        stack.push(succ);
                    }
                }
            }
        }
        let mut in_loop_def = vec![false; mir.local_decls.len()];
        let mut in_loop_dead = vec![false; mir.local_decls.len()];
        for (bb, block) in mir.basic_blocks.iter_enumerated() {
            if !in_loop[bb.as_usize()] { continue; }
            for stmt in &block.statements {
                match &stmt.kind {
                    StatementKind::Assign(box (place, _)) if place.projection.is_empty() => {
                        in_loop_def[place.local.as_usize()] = true;
                    }
                    StatementKind::StorageDead(local) => {
                        in_loop_dead[local.as_usize()] = true;
                    }
                    _ => {}
                }
            }
            if let TerminatorKind::Call { destination, .. } = &block.terminator().kind
                && destination.projection.is_empty()
            {
                in_loop_def[destination.local.as_usize()] = true;
            }
        }
        for local in mir.local_decls.indices() {
            let idx = local.as_usize();
            let slot = &mut self.locals[idx];
            let is_arg = (1..=mir.arg_count).contains(&idx);
            let persists_in_loop = in_loop_def[idx] && !in_loop_dead[idx];
            if slot.raw_borrowed && (slot.defs + u32::from(is_arg) > 1 || persists_in_loop) {
                slot.keeps_object = true;
                slot.proj_defs += slot.defs;
            }
        }
    }

    /// Whether a place still names its local: every projection on it produces no JavaScript at
    /// all, so a reference to the place is a reference to the local itself.
    ///
    /// A downcast and an opaque cast are the obvious ones. The interesting one is a **field of a
    /// transparent aggregate** — `&t.0` on a `repr(transparent)` struct, `&mu.value` on a
    /// `MaybeUninit` — which reads as the whole value (`value/`), so the borrow is bare and the
    /// local has to be boxed for the slot to have somewhere to point. Without this the boxing pass
    /// and the lowering disagree, and the lowering is the one that has to report it.
    fn names_the_local(&self, place: &Place<'tcx>) -> bool {
        for (base, elem) in place.iter_projections() {
            match elem {
                PlaceElem::Downcast(..)
                | PlaceElem::OpaqueCast(_)
                | PlaceElem::UnwrapUnsafeBinder(_) => {}
                PlaceElem::Field(..) => {
                    let Some(base_ty) = self.projected_ty(base.local, base.projection) else {
                        return false;
                    };
                    if transparent_field(self.tcx, base_ty).is_none() {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        true
    }

    /// The monomorphized type a local reaches through a run of projections, or `None` if this pass
    /// cannot work it out.
    fn projected_ty(
        &self,
        local: Local,
        projection: &[PlaceElem<'tcx>],
    ) -> Option<Ty<'tcx>> {
        let &local_ty = self.local_decls.get(local.as_usize())?;
        let ty = projection.iter().fold(local_ty, |ty, elem| {
            rustc_middle::mir::PlaceTy::from_ty(ty).projection_ty(self.tcx, *elem).ty
        });
        Some(self.monomorphize(ty))
    }

    /// Whether this use is a `Drop` of a place that really has drop glue.
    ///
    /// Dropping takes a reference to the place, and where the place's JavaScript value is a
    /// primitive that reference is a slot, so the local has to be boxed for the slot to have
    /// somewhere to point. `Box` is what makes this reachable: a box *is* the pointer it owns
    /// (`value/`), so it is one of the few types that are direct *and* droppable.
    ///
    /// The glue is asked about rather than assumed. A `Drop` terminator survives monomorphization
    /// even where the type turns out to need no drop at all, and such a terminator produces no
    /// JavaScript, so it forces nothing into a box.
    fn drops_with_glue(&self, place: &Place<'tcx>, context: PlaceContext) -> bool {
        if !matches!(context, PlaceContext::MutatingUse(MutatingUseContext::Drop)) {
            return false;
        }
        self.projected_ty(place.local, place.projection)
            .is_some_and(|ty| ty.needs_drop(self.tcx, typing_env()))
    }
}

impl<'tcx> Visitor<'tcx> for Collector<'tcx> {
    /// Everything but the read of `_0` in a `return`. See the module documentation.
    fn visit_terminator(&mut self, terminator: &Terminator<'tcx>, location: Location) {
        if !matches!(terminator.kind, TerminatorKind::Return) {
            self.super_terminator(terminator, location);
        }
    }

    /// Borrows are recorded here rather than in [`Collector::visit_local`], because that one can
    /// no longer tell `&_5` from `&_5.x`: `super_place` collapses a projected place's context to
    /// `Projection` before it gets there.
    ///
    /// A projection that produces no JavaScript at all — a downcast, an opaque cast — leaves the
    /// borrow bare: `&(_5 as Variant)` still points at the whole of `_5`.
    fn visit_place(&mut self, place: &Place<'tcx>, context: PlaceContext, location: Location) {
        if (is_borrow(context) || self.drops_with_glue(place, context))
            && self.names_the_local(place)
            && let Some(slot) = self.locals.get_mut(place.local.as_usize()) {
                slot.bare_borrowed = true;
            }
        let outer = self.through_deref;
        self.through_deref = matches!(place.projection.first(), Some(PlaceElem::Deref));
        self.super_place(place, context, location);
        self.through_deref = outer;
    }

    fn visit_local(&mut self, local: Local, context: PlaceContext, _location: Location) {
        let Some(slot) = self.locals.get_mut(local.as_usize()) else { return };
        match context {
            // Storage markers and debug info do not read or write anything.
            PlaceContext::NonUse(_) => {}
            PlaceContext::MutatingUse(context) => match context {
                MutatingUseContext::Store
                | MutatingUseContext::Call
                | MutatingUseContext::Yield
                | MutatingUseContext::AsmOutput => slot.defs += 1,
                // A write that reaches into the local rather than replacing it.
                MutatingUseContext::SetDiscriminant if !self.through_deref => slot.proj_defs += 1,
                MutatingUseContext::Projection | MutatingUseContext::SetDiscriminant => {
                    // `(*_5) = ..` writes through `_5`, and leaves `_5` itself alone: a pointer is
                    // an immutable record naming a place, so the only thing this does to the local
                    // is read it. A projection that does *not* start with a `Deref` — `_5.x = ..`
                    // — really does reach into the local's own value.
                    if !self.through_deref {
                        slot.proj_defs += 1;
                    }
                    slot.uses += 1;
                }
                // Dropping takes a reference to the place, exactly as a borrow does.
                MutatingUseContext::Borrow
                | MutatingUseContext::RawBorrow
                | MutatingUseContext::Drop => {
                    slot.borrowed = true;
                    slot.uses += 1;
                }
            },
            PlaceContext::NonMutatingUse(context) => match context {
                NonMutatingUseContext::SharedBorrow
                | NonMutatingUseContext::FakeBorrow
                | NonMutatingUseContext::RawBorrow => {
                    slot.borrowed = true;
                    slot.uses += 1;
                }
                _ => slot.uses += 1,
            },
        }
    }
}

/// Whether this context takes a pointer to the place, of the kind that has to be able to name it.
///
/// A fake borrow takes one that produces no code, so it does not count here; it still sets
/// [`LocalUse::borrowed`], which is the conservative half of the pair. A `Drop` takes a reference
/// too, and whether *that* forces a box depends on the type -- see [`Collector::drops_with_glue`].
fn is_borrow(context: PlaceContext) -> bool {
    matches!(
        context,
        PlaceContext::MutatingUse(MutatingUseContext::Borrow | MutatingUseContext::RawBorrow)
            | PlaceContext::NonMutatingUse(
                NonMutatingUseContext::SharedBorrow | NonMutatingUseContext::RawBorrow
            )
    )
}
