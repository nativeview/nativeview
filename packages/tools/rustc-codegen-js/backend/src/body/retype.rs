//! Memory that is given a type while somebody goes on to look at its bytes.
//!
//! A block of memory is born as bytes, and the first cast of a pointer to it says what is in it
//! (`__rt.unscale`). In the object model its elements are values from then on, and offsets count those, which
//! the pointer that was cast knows nothing about:
//!
//! ```text
//! let p = alloc(layout);
//! let w = p.cast::<u32>();
//! *p.add(4) = 7;              // the fifth byte, but the fifth element of the buffer
//! ```
//!
//! Nobody has to write that: `w.cast::<u8>().add(4)` is the same to the optimizer, which knows that
//! `w.cast::<u8>()` is `p`. So the pointer is made to be just that here, a pointer to the bytes of what it was
//! cast to, by `p = w as *mut u8` after the cast. Most casts are the last that is heard of the bytes, or hand
//! them to a `Vec`, which casts them again whenever it looks at them; those stay as they are.

use rustc_middle::mir::visit::{PlaceContext, Visitor};
use rustc_middle::mir::{
    AggregateKind, BasicBlock, BasicBlockData, BinOp, Body, CastKind, Local, Location,
    NonDivergingIntrinsic, Operand, Place, Rvalue, Statement, StatementKind, Terminator, TerminatorKind,
};
use rustc_middle::ty::{Instance, Ty, TyCtxt};
use rustc_span::sym;

use crate::ir::types::{Int, ScalarKind};
use crate::value::{peel_pattern, peel_transparent, scalar_kind};

/// The body that both lowerings of `instance` start from.
pub(crate) fn body_of<'tcx>(tcx: TyCtxt<'tcx>, instance: Instance<'tcx>) -> &'tcx Body<'tcx> {
    let mir = tcx.instance_mir(instance.def);
    let bodies = Bytes { tcx, instance, mir };
    let casts: Vec<Cast> = bodies.casts().into_iter().filter(|cast| bodies.is_read_after(cast)).collect();
    if casts.is_empty() { mir } else { tcx.arena.alloc(bodies.with_bytes_back(casts)) }
}

/// `to = from as *mut T`, for a `from` that is a pointer to bytes.
#[derive(Clone, Copy)]
struct Cast {
    from: Local,
    to: Local,
    at: Location,
}

struct Bytes<'tcx> {
    tcx: TyCtxt<'tcx>,
    instance: Instance<'tcx>,
    mir: &'tcx Body<'tcx>,
}

impl<'tcx> Bytes<'tcx> {
    fn ty(&self, local: Local) -> Ty<'tcx> {
        crate::base::monomorphize(self.tcx, self.instance, self.mir.local_decls[local].ty)
    }

    /// What a pointer or a reference is to, or an array or a slice of what.
    fn pointee(&self, ty: Ty<'tcx>) -> Option<Ty<'tcx>> {
        let peel = |ty| peel_pattern(peel_transparent(self.tcx, ty));
        let pointee = peel(peel(ty).builtin_deref(true)?);
        Some(pointee.builtin_index().map_or(pointee, peel))
    }

    fn is_to_bytes(&self, local: Local) -> bool {
        let kind = self.pointee(self.ty(local)).and_then(|ty| scalar_kind(self.tcx, ty));
        matches!(kind, Some(ScalarKind::Int(Int { bits: 8, .. })))
    }

    /// Whether the memory that `from` points to gets another type by a cast to what `to` is.
    fn gives_a_type(&self, from: Local, to: Local) -> bool {
        let (from_ty, to_ty) = (self.ty(from), self.ty(to));
        let size = |ty: Ty<'tcx>| crate::ptr::size_of(self.tcx, ty.builtin_deref(true)?);
        from != to
            && from_ty.is_raw_ptr()
            && to_ty.is_raw_ptr()
            && size(from_ty) == Some(1)
            && size(to_ty).is_some_and(|size| size > 1)
            && self.is_to_bytes(from)
    }

    fn casts(&self) -> Vec<Cast> {
        let mut casts = Vec::new();
        for (block, data) in self.mir.basic_blocks.iter_enumerated().filter(|(_, data)| !data.is_cleanup) {
            let mut add = |from: &Operand<'tcx>, to: Place<'tcx>, statement_index| {
                let from = from.place().and_then(|place| place.as_local());
                if let Some((from, to)) = from.zip(to.as_local()).filter(|&(from, to)| self.gives_a_type(from, to)) {
                    casts.push(Cast { from, to, at: Location { block, statement_index } });
                }
            };
            for (index, statement) in data.statements.iter().enumerate() {
                if let StatementKind::Assign(assign) = &statement.kind
                    && let Rvalue::Cast(CastKind::PtrToPtr | CastKind::Transmute, from, _) = &assign.1
                {
                    add(from, assign.0, index);
                }
            }
            // The same as a method, where nothing is inlined.
            if let TerminatorKind::Call { func, args, destination, target: Some(_), .. } = &data.terminator.kind
                && let Some((callee, _)) = func.const_fn_def()
                && [sym::ptr_cast, sym::const_ptr_cast].iter().any(|name| self.tcx.is_diagnostic_item(*name, callee))
                && let [from] = &**args
            {
                add(&from.node, *destination, data.statements.len());
            }
        }
        casts
    }

    /// Whether somebody reads or writes bytes through the pointer once it was cast.
    fn is_read_after(&self, cast: &Cast) -> bool {
        let mut reached = Vec::new();
        let mut next: Vec<BasicBlock> = self.mir.basic_blocks[cast.at.block].terminator.successors().collect();
        while let Some(block) = next.pop() {
            if !reached.contains(&block) {
                reached.push(block);
                next.extend(self.mir.basic_blocks[block].terminator.successors());
            }
        }
        self.is_read(cast.from, &mut Vec::new(), &|at: Location| {
            reached.contains(&at.block)
                || (at.block == cast.at.block && at.statement_index > cast.at.statement_index)
        })
    }

    /// Whether `pointer`, or another local that gets it, is used for bytes in one of the places that `is_asked`
    /// about.
    fn is_read(&self, pointer: Local, seen: &mut Vec<Local>, is_asked: &dyn Fn(Location) -> bool) -> bool {
        if seen.contains(&pointer) {
            return false;
        }
        seen.push(pointer);
        let is_pointer = |operand: &Operand<'tcx>| operand.place().and_then(|place| place.as_local()) == Some(pointer);
        let mut others = Vec::new();
        for (block, data) in self.mir.basic_blocks.iter_enumerated().filter(|(_, data)| !data.is_cleanup) {
            for (statement_index, statement) in data.statements.iter().enumerate() {
                let at = Location { block, statement_index };
                if !is_asked(at) {
                    continue;
                }
                let mut through = Through { pointer, is_found: false };
                through.visit_statement(statement, at);
                let is_used = match &statement.kind {
                    StatementKind::Assign(assign) => match &assign.1 {
                        Rvalue::BinaryOp(BinOp::Offset, operands) => is_pointer(&operands.0),
                        Rvalue::Use(from, ..) | Rvalue::Cast(_, from, _) if is_pointer(from) => {
                            others.extend(assign.0.as_local());
                            false
                        }
                        Rvalue::Aggregate(kind, operands)
                            if matches!(**kind, AggregateKind::RawPtr(..)) && operands.iter().any(is_pointer) =>
                        {
                            others.extend(assign.0.as_local());
                            false
                        }
                        _ => false,
                    },
                    StatementKind::Intrinsic(intrinsic) => match &**intrinsic {
                        NonDivergingIntrinsic::CopyNonOverlapping(copy) => is_pointer(&copy.src) || is_pointer(&copy.dst),
                        NonDivergingIntrinsic::Assume(_) => false,
                    },
                    _ => false,
                };
                if is_used || through.is_found {
                    return true;
                }
            }
            let at = Location { block, statement_index: data.statements.len() };
            if is_asked(at)
                && let TerminatorKind::Call { func, args, .. } = &data.terminator.kind
                && args.iter().any(|arg| is_pointer(&arg.node))
                && !self.is_about_the_block(func)
            {
                return true;
            }
        }
        others.into_iter().any(|other| self.is_to_bytes(other) && self.is_read(other, seen, &|_| true))
    }

    /// Whether a function of the standard library has no interest in the bytes at the pointer that it is given.
    fn is_about_the_block(&self, func: &Operand<'tcx>) -> bool {
        let Some((callee, _)) = func.const_fn_def() else { return false };
        let krate = self.tcx.crate_name(callee.krate);
        let names = ["__rust_dealloc", "__rust_realloc", "dealloc", "realloc", "deallocate", "cast", "is_null", "addr"];
        [sym::core, sym::alloc, sym::std].contains(&krate)
            && self.tcx.opt_item_name(callee).is_some_and(|name| names.contains(&name.as_str()))
    }

    /// The body with a cast back to bytes after each of the `casts`.
    fn with_bytes_back(&self, mut casts: Vec<Cast>) -> Body<'tcx> {
        let mut mir = self.mir.clone();
        // From the last on, so that the others stay where they are.
        casts.sort_by_key(|cast| std::cmp::Reverse(cast.at));
        for Cast { from, to, at } in casts {
            let ty = self.mir.local_decls[from].ty;
            let back = Rvalue::Cast(CastKind::PtrToPtr, Operand::Copy(to.into()), ty);
            let source_info = *self.mir.source_info(at);
            let assign = Statement::new(source_info, StatementKind::Assign(Box::new((from.into(), back))));
            let blocks = mir.basic_blocks_mut();
            if at.statement_index < self.mir.basic_blocks[at.block].statements.len() {
                blocks[at.block].statements.insert(at.statement_index + 1, assign);
                continue;
            }
            // After a call there is a block that others may go to as well.
            let between = blocks.next_index();
            let TerminatorKind::Call { target: Some(target), .. } = &mut blocks[at.block].terminator.kind else {
                continue;
            };
            let after = std::mem::replace(target, between);
            let kind = TerminatorKind::Goto { target: after, loop_hint_attrs: Default::default() };
            let terminator = Terminator { source_info, kind };
            blocks.push(BasicBlockData::new_stmts([assign].into_iter().collect(), terminator, false));
        }
        mir
    }
}

/// Finds a place that starts with what `pointer` points to.
struct Through {
    pointer: Local,
    is_found: bool,
}

impl<'tcx> Visitor<'tcx> for Through {
    fn visit_place(&mut self, place: &Place<'tcx>, _: PlaceContext, _: Location) {
        self.is_found |= place.local == self.pointer && place.is_indirect_first_projection();
    }
}
