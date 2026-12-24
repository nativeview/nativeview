//! Rvalues, aggregates, operators and casts.
//!
//! # Integer arithmetic
//!
//! Every integer type has one of two JavaScript representations ([`IntRepr`]): a number for
//! anything up to 32 bits — which after the move to `wasm32-unknown-unknown` includes
//! `isize`/`usize` — and a `BigInt` for `i64`/`u64`/`i128`/`u128`. The two never mix implicitly:
//! JavaScript throws on `1n + 1`, so a value crossing the boundary is converted explicitly, and
//! that is exactly what the cast matrix in [`FnCx::codegen_int_to_int`] and the shift-amount
//! coercion in [`FnCx::codegen_binop`] are for. Both representations then wrap the same way: an
//! operation is performed at full width and truncated afterwards, with `| 0` / `>>> 0` /
//! `<< n >> n` for numbers and `BigInt.asIntN`/`asUintN` for `BigInt`s.

use rustc_abi::VariantIdx;
use rustc_middle::mir::{AggregateKind, CastKind, Local, Operand, Rvalue};
use rustc_middle::mir::{BinOp as MirBinOp, UnOp as MirUnOp};
use rustc_middle::ty::{self, CoroutineArgsExt, Instance, Ty, TyCtxt};

use crate::base::FnCx;
use crate::jsast::{self, BinOp as JsBinOp, Expr};
use crate::value::{self, IntRepr, int_info, int_repr, mask, mask_ty, typing_env};

mod cast;
mod ops;

use cast::*;
use ops::*;

/// The parameter the checked-arithmetic arrow binds its exact result to. `$`-leading, so it can
/// never collide with a Rust identifier or with a local (`naming.rs` reserves the namespace).
const OVERFLOW_PARAM: &str = "$w";

impl<'tcx> FnCx<'_, 'tcx> {
    /// Lowers one rvalue.
    ///
    /// `dest` is the local the value is being assigned to, where it is a bare local, and `None`
    /// otherwise. Only [`FnCx::codegen_discriminant`] reads it: whether a tag may stand for a
    /// discriminant is a question about what the *destination* is later used for (`body/tag.rs`).
    pub(crate) fn codegen_rvalue(&self, rvalue: &Rvalue<'tcx>, dest: Option<Local>) -> Expr {
        match rvalue {
            Rvalue::Use(operand, _) => self.codegen_operand(operand),
            Rvalue::CopyForDeref(place) => {
                let (source, _) = self.codegen_place(*place);
                self.read(&source)
            }
            // The two part ways for an aggregate pointee: a reference to one is the object
            // itself, a raw pointer to one is a slot. See `ptr/`.
            Rvalue::Ref(_, kind, place) => {
                self.codegen_ref(*place, matches!(kind, rustc_middle::mir::BorrowKind::Mut { .. }))
            }
            Rvalue::RawPtr(_, place) => self.codegen_raw_ptr(*place),
            Rvalue::Reborrow(_, _, place) => {
                // The place already holds a reference; a reborrow copies it.
                let (source, _) = self.codegen_place(*place);
                self.read(&source)
            }
            Rvalue::BinaryOp(op, operands) => {
                // The two operands do not always have the same type: a shift takes its amount at
                // whatever width the source wrote it, so `i64 << u32` is one `BinaryOp` with a
                // `BigInt` on the left and a number on the right.
                let lhs_ty = self.operand_ty(&operands.0);
                let rhs_ty = self.operand_ty(&operands.1);
                let lhs = self.codegen_operand(&operands.0);
                let rhs = self.codegen_operand(&operands.1);
                match op {
                    // The three operators whose result type is not the operands': a `Cmp` produces
                    // an `Ordering` and a `*WithOverflow` a `(T, bool)`.
                    MirBinOp::Cmp => {
                        let ordering_ty =
                            self.monomorphize(rvalue.ty(&self.mir.local_decls, self.tcx));
                        self.codegen_three_way(lhs_ty, ordering_ty, lhs, rhs)
                    }
                    MirBinOp::AddWithOverflow
                    | MirBinOp::SubWithOverflow
                    | MirBinOp::MulWithOverflow => self.codegen_with_overflow(*op, lhs_ty, lhs, rhs),
                    _ => self.codegen_binop(*op, lhs_ty, rhs_ty, lhs, rhs),
                }
            }
            Rvalue::UnaryOp(op, operand) => {
                let ty = self.operand_ty(operand);
                let value = self.codegen_operand(operand);
                self.codegen_unop(*op, ty, value)
            }
            Rvalue::Cast(kind, operand, to_ty) => {
                self.codegen_cast(*kind, operand, self.monomorphize(*to_ty))
            }
            Rvalue::Discriminant(place) => {
                let (source, ty) = self.codegen_place(*place);
                match ty.kind() {
                    // A coroutine is an enum over its states (`value::EnumRepr::State`), and its
                    // discriminant is the state the resume switches on. Answering zero here, which
                    // is what the arm below used to do for it, made every resume re-enter the
                    // unresumed state.
                    ty::Adt(_, _) | ty::Coroutine(..) if value::enum_repr(self.tcx, ty).is_some() => {
                        self.codegen_discriminant(ty, source, dest)
                    }
                    // Everything else has exactly one variant, whose discriminant is zero.
                    _ => jsast::num(0),
                }
            }
            Rvalue::Aggregate(kind, operands) => {
                let ty = self.monomorphize(rvalue.ty(&self.mir.local_decls, self.tcx));
                let first_op_ty = operands.iter().next().map(|op| self.operand_ty(op));
                let values = operands.iter().map(|op| self.codegen_operand(op)).collect::<Vec<_>>();
                self.codegen_aggregate(kind, ty, values, first_op_ty)
            }
            Rvalue::Repeat(operand, count) => {
                let element_ty = self.operand_ty(operand);
                let count =
                    self.monomorphize(*count).try_to_target_usize(self.tcx).unwrap_or_default();

                // `fill` puts the *same* JS object in every slot, so a write through one element
                // would be visible through all the others. An element that is an object therefore
                // gets built once per slot by `Array.from`, whose callback runs `count` times.
                if !value::needs_clone(self.tcx, element_ty) {
                    let value = self.codegen_operand(operand);
                    return jsast::method_call(
                        jsast::new(jsast::id("Array"), vec![jsast::num(count as f64)]),
                        "fill",
                        vec![value],
                    );
                }

                // A constant builds a fresh value every time it is evaluated; a place has to be
                // read without cloning first, so that the clone happens inside the callback.
                let element = match operand {
                    Operand::Constant(_) | Operand::RuntimeChecks(_) => {
                        self.codegen_operand(operand)
                    }
                    _ => value::clone_expr(
                        self.cgu,
                        element_ty,
                        self.codegen_operand_aliased(operand),
                    ),
                };
                jsast::call(
                    jsast::member(jsast::id("Array"), "from"),
                    vec![
                        jsast::object_of(vec![("length", jsast::num(count as f64))]),
                        jsast::arrow(vec![], element),
                    ],
                )
            }
            Rvalue::WrapUnsafeBinder(operand, _) => self.codegen_operand(operand),
            Rvalue::ThreadLocalRef(def_id) => {
                // JS is single-threaded, so a `#[thread_local]` static is an ordinary static.
                let pointee = self.tcx.normalize_erasing_regions(
                    typing_env(),
                    self.tcx.type_of(*def_id).instantiate_identity(),
                );
                let binding = jsast::id(self.cgu.namer.static_name(*def_id).into_string());
                if value::is_indirect(self.tcx, pointee) {
                    if crate::ptr::is_slot_pointee(self.tcx, pointee) {
                        jsast::rt_call("box", vec![binding])
                    } else {
                        binding
                    }
                } else {
                    crate::ptr::slot(binding, jsast::num(0))
                }
            }
        }
    }

    /// `Rvalue::Discriminant` of an enum place.
    ///
    /// Two answers, and which one a caller gets is what `body/tag.rs` decides. A destination whose every
    /// use is the `SwitchInt` that follows gets the **tag** -- the value itself for a fieldless
    /// enum, its `TAG` otherwise -- because a match over names is a comparison of names. Everything
    /// else gets the discriminant **number**, which is what a program that asked for the integer
    /// meant; for a `#[repr(int)]` enum the two are the same expression.
    ///
    /// The layout is consulted first, because a type with one possible variant has no tag to read.
    /// `Option<Infallible>` is the case that matters: it has one inhabited variant, so it is zero
    /// sized and its JavaScript value is `undefined`. That type is not exotic, it is what `?` on an
    /// `Option` produces as its residual, so every `?` in the program depends on this. When there is
    /// only one variant its discriminant is known at compile time anyway.
    fn codegen_discriminant(
        &self,
        ty: Ty<'tcx>,
        place: crate::place::JsPlace,
        dest: Option<Local>,
    ) -> Expr {
        let layout = match self.tcx.layout_of(typing_env().as_query_input(ty)) {
            Ok(layout) => layout,
            Err(_) => return self.zombie(format!("no layout for `{ty}`")),
        };
        match layout.variants {
            rustc_abi::Variants::Multiple { .. } => {
                let value = self.read(&place);
                let Some(repr) = value::enum_repr(self.tcx, ty) else {
                    return self.zombie(format!("`{ty}` is not an enum"));
                };
                if dest.is_some_and(|local| self.tag_discrs.get(local).is_some()) {
                    return value::tag_expr(repr, value);
                }
                value::discriminant_number(self.tcx, ty, value)
                    .unwrap_or_else(|| self.zombie(format!("`{ty}` is not an enum")))
            }
            rustc_abi::Variants::Single { index } => {
                value::discriminant_literal(self.tcx, ty, index)
            }
            // Uninhabited: any code reading this discriminant is unreachable.
            rustc_abi::Variants::Empty => jsast::num(0),
        }
    }

    fn codegen_aggregate(
        &self,
        kind: &AggregateKind<'tcx>,
        ty: Ty<'tcx>,
        values: Vec<Expr>,
        first_op_ty: Option<Ty<'tcx>>,
    ) -> Expr {
        match kind {
            AggregateKind::Array(_) | AggregateKind::Closure(..) => jsast::array(values),
            // A coroutine is built in its UNRESUMED state, holding its upvars and nothing else: the
            // saved locals belong to the states a suspension leaves it in, and MIR writes them one
            // statement at a time after the tag has moved. The upvars are keyed by index, which is
            // what `value::field_key` reads them back by with no state downcast in hand.
            AggregateKind::Coroutine(..) => {
                let unresumed = VariantIdx::from_usize(ty::CoroutineArgs::UNRESUMED);
                let upvars = values
                    .into_iter()
                    .enumerate()
                    .map(|(index, value)| (index.to_string(), value))
                    .collect();
                value::enum_value(self.tcx, ty, unresumed, upvars)
                    .unwrap_or_else(|| self.zombie(format!("`{ty}` is not a coroutine")))
            }
            AggregateKind::Tuple => {
                if values.is_empty() { jsast::undefined() } else { jsast::array(values) }
            }
            AggregateKind::Adt(def_id, variant_index, args, _, active_field) => {
                if value::is_zst(self.tcx, ty) {
                    return jsast::undefined();
                }
                let def = self.tcx.adt_def(*def_id);
                let args = self.monomorphize(*args);
                let variant = value::variant_def(def, Some(*variant_index));
                let mut entries = Vec::new();

                // A transparent wrapper *is* its one non-1-ZST field, so building one builds the
                // field: `MaybeUninit::new(v)` is `v`, `NonNull { pointer: p }` is `p`, and
                // `MaybeUninit::uninit()` — which names the zero sized arm, whose value is
                // `undefined` — is `undefined`. A union initializes one field and so has one
                // operand whichever arm it names; a struct has an operand per field, and the one
                // that is the value is at the transparent field's own index.
                if let Some((index, field_ty)) = value::transparent_field_indexed(self.tcx, ty) {
                    // A union initializes one field and so has one operand whichever arm it names.
                    // Naming the *other* arm is `MaybeUninit::uninit()`: there is no value, and
                    // what stands for one depends on what the payload is (see [`uninit`]).
                    if def.is_union() {
                        if active_field.is_some_and(|active| active != index) {
                            return uninit(self.tcx, field_ty);
                        }
                        return values.into_iter().next().unwrap_or_else(jsast::undefined);
                    }
                    // A struct has an operand per field, and the one that is the value is at the
                    // transparent field's own index.
                    return values
                        .into_iter()
                        .nth(index.as_usize())
                        .unwrap_or_else(jsast::undefined);
                }

                match active_field {
                    // A union write names the one field it initializes.
                    Some(field) => {
                        let field_ty = self.tcx.normalize_erasing_regions(
                            typing_env(),
                            variant.fields[*field].ty(self.tcx, args),
                        );
                        if !value::is_zst(self.tcx, field_ty)
                            && let Some(value) = values.into_iter().next()
                        {
                            entries.push((crate::naming::Namer::field_name(variant, *field), value));
                        }
                    }
                    None => {
                        for (field, value) in variant.fields.indices().zip(values) {
                            let field_ty = self.tcx.normalize_erasing_regions(
                                typing_env(),
                                variant.fields[field].ty(self.tcx, args),
                            );
                            if !value::is_zst(self.tcx, field_ty) {
                                entries.push((crate::naming::Namer::field_name(variant, field), value));
                            }
                        }
                    }
                }

                // An enum's shape is `value/`'s to spell: the variant's tag, or the number a
                // `#[repr(int)]` fieldless one is.
                if def.is_enum() {
                    return value::enum_value(self.tcx, ty, *variant_index, entries)
                        .unwrap_or_else(|| self.zombie(format!("`{ty}` is not an enum")));
                }

                jsast::object(entries)
            }
            // `from_raw_parts`: a fat pointer built from a thin data pointer and its metadata.
            AggregateKind::RawPtr(pointee, _) => {
                let pointee = self.monomorphize(*pointee);
                let mut values = values.into_iter();
                let (Some(data), Some(meta)) = (values.next(), values.next()) else {
                    return self.zombie(format!(
                        "`*const {pointee}` needs both a data pointer and its metadata"
                    ));
                };
                // When the data pointer names an array (e.g. `MaybeUninit<[T; 48]>::as_mut_ptr()`
                // passed straight into `slice::from_raw_parts_mut`), step into the array buffer.
                let data_is_array = first_op_ty
                    .and_then(|t| value::peel_pattern(value::peel_transparent(self.tcx, t)).builtin_deref(true))
                    .is_some_and(|p| {
                        matches!(
                            value::peel_pattern(value::peel_transparent(self.tcx, p)).kind(),
                            ty::Array(..)
                        )
                    });
                if data_is_array
                    && matches!(pointee.kind(), ty::Slice(elem) if !matches!(elem.kind(), ty::Array(..)))
                {
                    return jsast::rt_call("unwindow_slice", vec![data, meta]);
                }
                crate::ptr::build_fat(self, pointee, data, meta)
            }
            _ => self.zombie(format!("`{kind:?}` aggregates are not supported by rustc_codegen_js")),
        }
    }

    /// A `SwitchInt` case value, which MIR stores as an unsigned bit pattern: a `-1i64` arm
    /// arrives as `18446744073709551615`, and `switch` compares with `===`, so the literal has to
    /// come back out in the scrutinee's own representation and signedness.
    pub(crate) fn switch_case_value(&self, ty: Ty<'tcx>, value: u128) -> Expr {
        value::int_literal(self.tcx, ty, value).unwrap_or_else(|| jsast::num(value as f64))
    }
}

/// The value of an *uninitialized* place of type `ty`: `MaybeUninit::<T>::uninit()`.
///
/// `undefined` says it exactly — nothing is there — and that is what a scalar, an aggregate or a
/// pointer gets. The only lawful thing a program may do with such a value is write to it, and a
/// write reaches the place through the pointer that named it, which for a local is the box the
/// borrow forced (`body/uses.rs`).
///
/// An **array** payload is different, and `MaybeUninit::<[T; N]>::uninit()` is how `core` spells
/// every uninitialized scratch buffer it sorts and merges through. A pointer *into* one is
/// `{ buf, off }` over the array itself, so the buffer has to exist before the first write:
/// `new Array(N)` is N holes, a real JavaScript buffer of the right length whose elements read
/// `undefined` until they are written.
pub(crate) fn uninit<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> Expr {
    let peeled = value::peel_pattern(value::peel_transparent(tcx, ty));
    match peeled.kind() {
        ty::Array(_, count) => match count.try_to_target_usize(tcx) {
            Some(len) => jsast::new(jsast::id("Array"), vec![jsast::num(len as f64)]),
            None => jsast::undefined(),
        },
        _ => jsast::undefined(),
    }
}
