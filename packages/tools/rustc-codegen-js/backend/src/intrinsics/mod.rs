//! Native intrinsic lowerings.
//!
//! `abi/`'s `InstanceKind::Intrinsic` arm calls [`codegen_intrinsic`] FIRST, and only on `None`
//! falls back to the intrinsic's MIR fallback body (via `Instance::new_raw`) or, when there is no
//! such body, to a zombie.
//!
//! * `None` means "no native lowering — the caller decides between the fallback body and a zombie".
//! * `Some(stmts)` is the complete lowering INCLUDING the write to `destination`, but NOT the block
//!   edge that follows it. The one exception is a *diverging* intrinsic (`abort`, `unreachable`):
//!   there is no destination to write, so the statements end in a throw instead.
//!
//! # What actually reaches this file
//!
//! Less than the intrinsic list suggests. rustc's own `LowerIntrinsics` pass, which runs for every
//! crate, rewrites a call into an rvalue for `wrapping_*`, `unchecked_*`, `*_with_overflow`,
//! `three_way_compare`, `offset`, `ptr_metadata`, `aggregate_raw_ptr`, `slice_get_unchecked`,
//! `discriminant_value`, `read_via_copy`, `transmute`, `forget`, `copy_nonoverlapping`, `assume` and
//! `unreachable`. Those land in `rvalue/` and `base/`.
//!
//! # Numbers
//!
//! The intrinsics on integers and floats are in `numeric`, which the link-time lowering shares.

use std::cell::RefCell;

use rustc_abi::FieldIdx;
use rustc_middle::mir;
use rustc_middle::ty::layout::ValidityRequirement;
use rustc_middle::ty::print::with_no_trimmed_paths;
use rustc_middle::ty::{self, Instance, Ty, TyCtxt};
use rustc_span::{Span, Spanned, Symbol};
use rustc_target::spec::PanicStrategy;

use crate::base::FnCx;
use crate::jsast::{self, BinOp as JsBinOp, Expr, Stmt};
use crate::naming::Namer;
use crate::ptr;
use crate::ir::types::{Int, ScalarKind};
use crate::numeric::{self, Call};
use crate::value::{self, is_zst, typing_env};

mod atomic;
mod control;
mod layout;
mod memory;
mod transmute;

pub(crate) use control::*;
use memory::*;
pub(crate) use transmute::*;

/// The hidden parameter a `#[track_caller]` function takes its caller's location in.
///
/// `$`-prefixed, so it can never collide with a MIR local (`_0`, `_1`, ...) or with an item name
/// (see the naming invariants in `naming.rs`).
pub(crate) const CALLER_LOCATION_PARAM: &str = "$loc";

/// The memory ordering words older toolchains spelled into an atomic intrinsic's name. This one
/// takes the ordering as a const generic instead, but stripping the suffixes costs nothing and
/// keeps the whole group handled if the spelling changes back.
const ORDERINGS: [&str; 5] = ["seqcst", "acquire", "release", "acqrel", "relaxed"];

/// One lowered intrinsic call.
enum Outcome {
    /// The value to write to the destination.
    Value(Expr),
    /// Statements that are the whole lowering; nothing is written to the destination.
    Done(Vec<Stmt>),
}

/// Lowers a call to an intrinsic natively, or reports that it has no native lowering.
pub(crate) fn codegen_intrinsic<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    instance: Instance<'tcx>,
    args: &[Spanned<mir::Operand<'tcx>>],
    destination: &mir::Place<'tcx>,
) -> Option<Vec<Stmt>> {
    // Backend-specific intrinsics fall back to their library bodies.
    let rustc_middle::ty::Intrinsic::Rustc(name) = fx.tcx.intrinsic(instance.def_id())?.name else {
        return None;
    };
    let cx = Intrinsic {
        fx,
        instance,
        args,
        destination: *destination,
        prelude: RefCell::new(Vec::new()),
    };

    let outcome = cx.lower(name.as_str())?;
    let mut out = cx.prelude.into_inner();
    match outcome {
        Outcome::Value(value) => out.extend(fx.write_place(*destination, value)),
        Outcome::Done(stmts) => out.extend(stmts),
    }
    Some(out)
}

/// The state of one intrinsic call's lowering: its arguments, and the statements that have to run
/// before the destination write.
struct Intrinsic<'a, 'tcx> {
    fx: &'a FnCx<'a, 'tcx>,
    instance: Instance<'tcx>,
    args: &'a [Spanned<mir::Operand<'tcx>>],
    destination: mir::Place<'tcx>,
    prelude: RefCell<Vec<Stmt>>,
}

impl<'tcx> Intrinsic<'_, 'tcx> {
    /// The dispatch table. Each group returns `None` for a name it does not own, so the chain falls
    /// through to the next group and finally to the caller's fallback.
    fn lower(&self, name: &str) -> Option<Outcome> {
        if name.starts_with("simd_") {
            return Some(self.unsupported(format!(
                "the SIMD intrinsic `{name}` is not supported by rustc_codegen_js"
            )));
        }

        self.layout(name)
            .or_else(|| self.control(name))
            .or_else(|| numeric::intrinsic(self, name).map(Outcome::Value))
            .or_else(|| self.pointer(name))
            .or_else(|| self.atomic(name))
    }

    // ---------------------------------------------------------------------------------------
    // Types and layout
    // ---------------------------------------------------------------------------------------

    /// The type of one argument, monomorphized.
    fn arg_ty(&self, index: usize) -> Ty<'tcx> {
        match self.args.get(index) {
            Some(arg) => self.fx.operand_ty(&arg.node),
            None => self.fx.tcx.types.unit,
        }
    }

    /// The pointee of an argument that is a pointer.
    ///
    /// Read off the argument rather than the generic arguments, because the pointer intrinsics do
    /// not agree on what their parameters are: `offset` is generic over the *pointer* type
    /// (`offset<Ptr: BuiltinDeref, Delta>`) while `copy` is generic over the pointee.
    fn pointee_of(&self, index: usize) -> Option<Ty<'tcx>> {
        self.arg_ty(index).builtin_deref(true)
    }

    /// The zombie a pointer intrinsic records when the argument it was handed is not a pointer —
    /// which a `#![no_core]` crate that declares the intrinsic itself can arrange.
    fn not_a_pointer(&self, name: &str, index: usize) -> Outcome {
        self.unsupported(format!(
            "`{name}` was called on `{}`, which is not a pointer",
            self.arg_ty(index)
        ))
    }

    /// One of the intrinsic's generic arguments — where the type it operates on lives for
    /// everything that takes no value of that type (`size_of`, `atomic_load`, ...).
    fn type_at(&self, index: usize) -> Ty<'tcx> {
        self.instance.args.type_at(index)
    }

    /// The type the result is written at.
    fn ret_ty(&self) -> Ty<'tcx> {
        self.fx.monomorphize(self.destination.ty(&self.fx.mir.local_decls, self.fx.tcx).ty)
    }

    /// A `usize` literal, in whichever representation `usize` has on this target.
    fn usize_literal(&self, value: u64) -> Expr {
        value::int_literal(self.fx.tcx, self.ret_ty(), value as u128)
            .unwrap_or_else(|| jsast::num(value as f64))
    }

    /// Records an intrinsic this backend cannot lower. The zombie stands in for the value, so the
    /// call site is still a complete lowering.
    fn unsupported(&self, message: String) -> Outcome {
        Outcome::Value(self.fx.zombie(message))
    }
}

impl Call for Intrinsic<'_, '_> {
    /// One argument, reported against its own span rather than the callee's.
    fn arg(&self, index: usize) -> Expr {
        match self.args.get(index) {
            Some(arg) => self.fx.at(arg.span, || self.fx.codegen_operand(&arg.node)),
            None => self.fx.zombie(format!(
                "an intrinsic was called with {} arguments, but needs at least {}",
                self.args.len(),
                index + 1
            )),
        }
    }

    fn generic(&self, index: usize) -> Option<ScalarKind> {
        value::scalar_kind(self.fx.tcx, self.instance.args.types().nth(index)?)
    }

    fn temp(&self, value: Expr) -> Expr {
        let (statement, name) = self.fx.temp(value);
        self.prelude.borrow_mut().push(statement);
        name
    }

    fn run(&self, stmt: Stmt) {
        self.prelude.borrow_mut().push(stmt);
    }
}

/// The function that a call to the intrinsic `instance` runs if nothing else is made of it.
///
/// The collector emits it as an `InstanceKind::Item`, so that is what its name comes from. It never
/// collects the body of an intrinsic that `must_be_overridden`.
pub(crate) fn fallback_body<'tcx>(
    tcx: TyCtxt<'tcx>,
    instance: Instance<'tcx>,
) -> Option<Instance<'tcx>> {
    let def_id = instance.def_id();
    let must_override = tcx.intrinsic(def_id).is_some_and(|it| it.must_be_overridden);
    (!must_override && tcx.is_mir_available(def_id)).then(|| Instance::new_raw(def_id, instance.args))
}
