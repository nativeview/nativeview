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
//! Rather less than the intrinsic list suggests. Two rustc passes get there first:
//!
//! * `rustc_mir_transform::lower_intrinsics` rewrites a call into an rvalue for `wrapping_*`,
//!   `unchecked_*`, `*_with_overflow`, `three_way_compare`, `offset`, `ptr_metadata`,
//!   `aggregate_raw_ptr`, `slice_get_unchecked`, `discriminant_value`, `read_via_copy`,
//!   `transmute`, `forget`, `copy_nonoverlapping`, `assume` and `unreachable`. Those land in
//!   `rvalue/`/`base/`, not here.
//! * The nullary type queries (`size_of`, `align_of`, `needs_drop`, `type_name`, `type_id`,
//!   `variant_count`, `offset_of`) are wrapped in `const { .. }` blocks by `core`, so a program
//!   built on the real `core` never calls them at runtime.
//!
//! The arms for both groups are implemented anyway, and they are not dead weight: a `#![no_core]`
//! crate that declares an intrinsic with `#[rustc_intrinsic]` and calls it directly — which is
//! what `examples/mini_core.rs` and `examples/no-core/15_intrinsics.rs` do — reaches them, and the
//! MIR passes above are free to stop firing for a shape they do not recognise.
//!
//! # Integer representation
//!
//! Every integer arm dispatches on [`IntRepr`]: up to 32 bits (which on `wasm32-unknown-unknown`
//! includes `isize`/`usize`) a value is a JS number and the bit twiddling is the usual 32 bit
//! folklore; at 64 and 128 bits it is a `BigInt` and the same operations are spelled as small
//! loops. Correctness first — `ctpop` on a `u128` is a loop over 128 bits, and that is fine,
//! because nothing on a hot path calls it.
//!
//! # Floats
//!
//! An `f32` result goes through `Math.fround`, because JavaScript arithmetic is `f64` throughout.
//! The exact operations (`floor`, `ceil`, `trunc`, `round`, `fabs`, `copysign`, `minimum`,
//! `maximum`) do not need it: they map an `f32` to an `f32` exactly even when computed in double
//! precision. `f16` and `f128` have no JavaScript representation at all and are zombies.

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
use crate::value::{self, IntRepr, int_info, int_repr, is_zst, mask, typing_env};

mod atomic;
mod control;
mod float;
mod integer;
mod layout;
mod memory;
mod transmute;
mod transmute_fat;

pub(crate) use control::*;
use memory::*;
pub(crate) use transmute::*;
pub(crate) use transmute_fat::is_same_size_transmute_copy;

/// The hidden parameter a `#[track_caller]` function takes its caller's location in.
///
/// `$`-prefixed, so it can never collide with a MIR local (`_0`, `_1`, ...) or with an item name
/// (see the naming invariants in `naming.rs`).
pub(crate) const CALLER_LOCATION_PARAM: &str = "$loc";

/// The vtable slots the layout intrinsics read, per the vtable contract: `[drop, size, align,
/// methods...]`.
const VTABLE_SIZE_SLOT: f64 = 1.0;
const VTABLE_ALIGN_SLOT: f64 = 2.0;

/// The memory ordering words older toolchains spelled into an atomic intrinsic's name. This one
/// takes the ordering as a const generic instead, but stripping the suffixes costs nothing and
/// keeps the whole group handled if the spelling changes back.
const ORDERINGS: [&str; 5] = ["seqcst", "acquire", "release", "acqrel", "relaxed"];

/// The parameters `raw_eq` binds an array's element and index to. `$`-prefixed, so neither can
/// shadow a local of the function the comparison is inlined into.
const RAW_EQ_ELEMENT: &str = "$e";
const RAW_EQ_INDEX: &str = "$i";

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
        // Everything vector shaped, and the two float widths JavaScript cannot hold, are refused up
        // front rather than misread by a later group's suffix matching.
        if name.starts_with("simd_") {
            return Some(self.unsupported(format!(
                "the SIMD intrinsic `{name}` is not supported by rustc_codegen_js"
            )));
        }
        if name.ends_with("f16") || name.ends_with("f128") {
            return Some(self.unsupported(format!(
                "`{name}` is not supported by rustc_codegen_js: JavaScript has no `f16` or `f128`"
            )));
        }

        self.layout(name)
            .or_else(|| self.control(name))
            .or_else(|| self.integer(name))
            .or_else(|| self.float(name))
            .or_else(|| self.pointer(name))
            .or_else(|| self.atomic(name))
    }

    // ---------------------------------------------------------------------------------------
    // Types and layout
    // ---------------------------------------------------------------------------------------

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

    /// Evaluates `value` into a hoisted temporary, and returns the expression that reads it.
    fn temp(&self, value: Expr) -> Expr {
        let (statement, name) = self.fx.temp(value);
        self.prelude.borrow_mut().push(statement);
        name
    }

    /// Records an intrinsic this backend cannot lower. The zombie stands in for the value, so the
    /// call site is still a complete lowering.
    fn unsupported(&self, message: String) -> Outcome {
        Outcome::Value(self.fx.zombie(message))
    }
}

/// An integer type, reduced to what the arms above need to know about it.
#[derive(Clone, Copy)]
struct Int {
    repr: IntRepr,
    signed: bool,
    bits: u32,
}

impl Int {
    /// The same width, read as unsigned.
    fn unsigned(self) -> Int {
        Int { signed: false, ..self }
    }

    /// A literal in this representation.
    fn literal(self, value: i128) -> Expr {
        match self.repr {
            IntRepr::BigInt => jsast::bigint(value),
            IntRepr::Number => jsast::num(value as f64),
        }
    }

    /// The value's bit pattern, as a non-negative number.
    fn zero_extend(self, value: Expr) -> Expr {
        if !self.signed {
            return value;
        }
        mask(self.repr, false, self.bits, value)
    }

    /// `lhs * rhs`, exactly. A 32 bit product needs `Math.imul`, because a double cannot hold it.
    fn multiply(self, lhs: Expr, rhs: Expr) -> Expr {
        if self.repr == IntRepr::Number && self.bits == 32 {
            jsast::imul(lhs, rhs)
        } else {
            jsast::binary(JsBinOp::Mul, lhs, rhs)
        }
    }

    /// A right shift with this type's signedness. A `BigInt` has no `>>>` and needs none: an
    /// unsigned value is a non-negative `BigInt`, for which the arithmetic shift is the logical
    /// one.
    fn shift_right(self, value: Expr, amount: Expr) -> Expr {
        let op = if self.signed || self.repr == IntRepr::BigInt {
            JsBinOp::Shr
        } else {
            JsBinOp::UShr
        };
        jsast::binary(op, value, amount)
    }

    /// The smallest and largest values of the type.
    fn range(self) -> (Expr, Expr) {
        match (self.repr, self.signed, self.bits) {
            // `u128::MAX` does not fit an `i128`, so the widest unsigned range is spelled apart.
            (IntRepr::BigInt, false, 128) => (jsast::bigint(0u32), jsast::bigint(u128::MAX)),
            (IntRepr::BigInt, true, 128) => (jsast::bigint(i128::MIN), jsast::bigint(i128::MAX)),
            (repr, signed, bits) => {
                let (min, max) = if signed {
                    let magnitude = 1i128 << (bits - 1);
                    (-magnitude, magnitude - 1)
                } else {
                    (0, ((1u128 << bits) - 1) as i128)
                };
                match repr {
                    IntRepr::BigInt => (jsast::bigint(min), jsast::bigint(max)),
                    IntRepr::Number => (jsast::num(min as f64), jsast::num(max as f64)),
                }
            }
        }
    }
}
