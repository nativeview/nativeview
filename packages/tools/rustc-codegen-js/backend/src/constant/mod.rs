//! Lowering of MIR constants to JavaScript literals.
//!
//! Scalars (integers, floats, `bool`, `char`), zero sized constants, aggregates, and the pointers to
//! a `static`, a promoted value, a function or a trait object. Anything else becomes a zombie rather
//! than a silent miscompilation.
//!
//! Every function here takes the codegen unit (for the namer) and a [`ZombieLog`] rather than a
//! `FnCx`: constants are also lowered for `static` initializers, which have no function around
//! them. The span is threaded explicitly for the same reason.
//!
//! # Pointers into allocations
//!
//! A constant of pointer type arrives as an allocation plus an offset, and the allocation the
//! offset points *into* is named by the pointer's provenance. [`pointer_expr`] is the one place
//! that dispatches on it: a `static` becomes the module level binding it was emitted as, a
//! function becomes the emitted function, and an anonymous allocation is decoded back into the
//! value it encodes. Provenance also has to be consulted *inside* an allocation being decoded —
//! the initializer of `static S: &str` is a pointer and a length, and neither means anything
//! without knowing which allocation the pointer belongs to.

pub(crate) mod bytes;
mod nested;
mod pointer;
pub(crate) mod raw;
mod slice;

pub(crate) use nested::static_type;
use pointer::{pointer_expr, read_pointer};
use slice::{slice_expr, static_slice_expr, str_expr};

use rustc_abi::Size;
use rustc_hir::def_id::DefId;
use rustc_middle::mir::interpret::{Allocation, GlobalAlloc, Scalar};
use rustc_middle::mir::{ConstOperand, ConstValue};
use rustc_middle::ty::layout::{LayoutCx, TyAndLayout};
use rustc_middle::ty::{self, Instance, ScalarInt, Ty};
use rustc_span::Span;

use crate::cgu::CguCx;
use crate::ir::ByteSeed;
use crate::item::ZombieLog;
use crate::jsast::{self, Expr};
use crate::naming::Namer;
use crate::value::{self, typing_env};

/// The byte length from which a `&str` constant is hoisted into a shared `const`.
const HOIST_STRING_BYTES: usize = 48;

/// Minimum compact-printed byte length to hoist an immutable freeze aggregate/slice constant.
const HOIST_CONST_BYTES: usize = 96;

/// Hoists a large immutable constant expression into a shared top-level `const` when
/// `js-hoist-consts` is enabled, deduplicating identical constant blobs/tables across all crates.
pub(super) fn maybe_hoist_const(cgu: &CguCx<'_>, expr: Expr, debug_path: &str) -> Expr {
    if !cgu.opts.hoist_consts || crate::ring::mentions_member(&expr) {
        return expr;
    }
    let printed = jsast::program_to_string_styled(
        std::slice::from_ref(&jsast::expr_stmt(expr.clone())),
        jsast::Style::Compact,
    );
    if printed.len() < HOIST_CONST_BYTES {
        return expr;
    }
    let digest = nativeview_hash::xxh64(printed.as_bytes(), 0x4E56_434F_4E53_5431);
    let key = format!("const\u{1}{digest:016x}\u{1}{}", printed.len());
    cgu.hoist(crate::naming::CONST_PREFIX, &key, debug_path.to_owned(), || expr)
}

/// Hoists a long byte payload string when `js-hoist-consts` is enabled.
pub(super) fn maybe_hoist_bytes(cgu: &CguCx<'_>, encoded: String) -> Expr {
    if cgu.opts.hoist_consts && encoded.len() >= HOIST_STRING_BYTES {
        let digest = nativeview_hash::xxh64(encoded.as_bytes(), 0x4E56_4236_3453_5452);
        let key = format!("bytes\u{1}{digest:016x}\u{1}{}", encoded.len());
        cgu.hoist(
            crate::naming::STRING_PREFIX,
            &key,
            format!("byte constant ({} bytes)", encoded.len()),
            || jsast::string(encoded),
        )
    } else {
        jsast::string(encoded)
    }
}

/// Reports a constant the backend cannot lower, standing in for it with a runtime abort.
fn zombie(cgu: &CguCx<'_>, log: &ZombieLog, span: Span, message: String) -> Expr {
    log.record(cgu.tcx, span, message)
}

/// Evaluates one `Operand::Constant` and lowers it to a JavaScript expression.
pub(crate) fn codegen_constant<'tcx>(
    cgu: &CguCx<'tcx>,
    log: &ZombieLog,
    instance: Instance<'tcx>,
    constant: &ConstOperand<'tcx>,
) -> Expr {
    let tcx = cgu.tcx;
    let konst = instance.instantiate_mir_and_normalize_erasing_regions(
        tcx,
        typing_env(),
        ty::EarlyBinder::bind(tcx, constant.const_),
    );
    let ty = konst.ty();
    match konst.eval(tcx, typing_env(), constant.span) {
        Ok(value) => codegen_const_value(cgu, log, value, ty, constant.span),
        Err(_) => {
            zombie(cgu, log, constant.span, format!("could not evaluate constant of type `{ty}`"))
        }
    }
}

/// Lowers the initializer of a `static` item.
///
/// The initializer is const evaluated to an allocation and decoded back into the value it encodes,
/// exactly like a promoted constant: there is no memory on the JavaScript side for the bytes to
/// live in, so the `static` becomes a module level binding holding the decoded value.
pub(crate) fn codegen_static_initializer<'tcx>(
    cgu: &CguCx<'tcx>,
    log: &ZombieLog,
    def_id: DefId,
    span: Span,
) -> Expr {
    let tcx = cgu.tcx;
    let ty = static_type(tcx, def_id);
    match tcx.eval_static_initializer(def_id) {
        Ok(alloc) => read_alloc(cgu, log, alloc.inner(), Size::ZERO, ty, span),
        // An `extern` static, or one whose initializer failed to evaluate (already reported).
        Err(_) => zombie(
            cgu,
            log,
            span,
            format!("the initializer of this `static` of type `{ty}` could not be evaluated"),
        ),
    }
}

/// Lowers an already evaluated constant.
pub(crate) fn codegen_const_value<'tcx>(
    cgu: &CguCx<'tcx>,
    log: &ZombieLog,
    value: ConstValue,
    ty: Ty<'tcx>,
    span: Span,
) -> Expr {
    let tcx = cgu.tcx;
    match value {
        ConstValue::ZeroSized => jsast::undefined(),
        ConstValue::Scalar(Scalar::Int(int)) => scalar_to_expr(cgu, log, int, ty, span),
        ConstValue::Scalar(Scalar::Ptr(pointer, _)) => {
            // A reference to a `static`, to a function, or to a promoted value like
            // `&Point { x: 1, y: 2 }`. A thin pointer, so there is no metadata to carry.
            let (provenance, offset) = pointer.prov_and_relative_offset();
            pointer_expr(cgu, log, provenance.alloc_id(), offset, ty, None, span)
        }
        ConstValue::Slice { alloc_id, meta } => {
            let GlobalAlloc::Memory(alloc) = tcx.global_alloc(alloc_id) else {
                return zombie(
                    cgu,
                    log,
                    span,
                    format!("the slice constant of type `{ty}` is not backed by an allocation"),
                );
            };
            let pointee = ty.peel_refs();
            let immutable = matches!(ty.kind(), ty::Ref(_, _, ty::Mutability::Not));
            if pointee.is_str() {
                return str_expr(cgu, log, alloc.inner(), Size::ZERO, Some(meta), span);
            }
            slice_expr(cgu, log, alloc.inner(), Size::ZERO, pointee, Some(meta), immutable, span)
        }
        // A constant whose value lives in an allocation rather than in a register: an aggregate
        // passed by value, `const C: Option<i32> = None` used directly. Decoded the same way a
        // `static`'s initializer is.
        ConstValue::Indirect { alloc_id, offset } => match tcx.global_alloc(alloc_id) {
            GlobalAlloc::Memory(alloc) => read_alloc(cgu, log, alloc.inner(), offset, ty, span),
            _ => zombie(
                cgu,
                log,
                span,
                format!("the constant of type `{ty}` is not backed by an allocation"),
            ),
        },
    }
}

/// A scalar constant, interpreted according to its Rust type.
fn scalar_to_expr<'tcx>(
    cgu: &CguCx<'tcx>,
    log: &ZombieLog,
    int: ScalarInt,
    ty: Ty<'tcx>,
    span: Span,
) -> Expr {
    let literal = value::scalar_kind(cgu.tcx, ty)
        .and_then(|scalar| scalar.literal(int.to_uint(int.size())));
    if let Some(literal) = literal {
        return literal;
    }
    match ty.kind() {
        // Reading one back out of a scratch allocation, as below, would only come here again.
        ty::Float(_) => zombie(
            cgu,
            log,
            span,
            format!("constants of type `{ty}` are not supported: JavaScript has no `{ty}`"),
        ),
        // Not a primitive, but small enough that const evaluation kept it in a register rather
        // than an allocation: `None::<&mut i32>`, a one-field newtype, a fieldless enum. The bits
        // are laid out exactly as they would be in memory, so they are decoded by putting them
        // back into a scratch allocation and reading that.
        _ => match raw::scratch_alloc(cgu.tcx, int, ty) {
            Some(alloc) => read_alloc(cgu, log, &alloc, Size::ZERO, ty, span),
            None => zombie(
                cgu,
                log,
                span,
                format!("constants of type `{ty}` are not supported by rustc_codegen_js"),
            ),
        },
    }
}

/// Rebuilds the value of type `ty` stored at `offset` in a constant allocation.
///
/// Promoted constants (`&Point { x: 1, y: 2 }`) reach codegen as bytes plus a type; since the
/// JavaScript side models values, not memory, the bytes are decoded field by field back into the
/// value they encode. Only the shapes the spike needs are decoded: scalars, structs, tuples and
/// arrays. Anything else — an enum, a nested reference — becomes a zombie.
fn read_alloc<'tcx>(
    cgu: &CguCx<'tcx>,
    log: &ZombieLog,
    alloc: &Allocation,
    offset: Size,
    ty: Ty<'tcx>,
    span: Span,
) -> Expr {
    let tcx = cgu.tcx;
    let Ok(layout) = tcx.layout_of(typing_env().as_query_input(ty)) else {
        return zombie(cgu, log, span, format!("no layout for `{ty}` in a constant"));
    };

    let field = |index: usize, field_ty: Ty<'tcx>| {
        read_alloc(cgu, log, alloc, offset + layout.fields.offset(index), field_ty, span)
    };

    // An uninitialized union constant (`const { MaybeUninit::uninit() }`) has all bytes marked
    // uninit in the allocation's init mask. Emit the same uninitialized JS value that
    // `Rvalue::Aggregate(Adt)` produces at runtime instead of reading backing zero bytes as `0`.
    if matches!(ty.kind(), ty::Adt(def, _) if def.is_union())
        && raw::is_uninit(alloc, offset, layout.size)
    {
        return crate::rvalue::uninit(tcx, ty);
    }

    // A transparent wrapper *is* its one non-1-ZST field (`value/`), so its bytes are that
    // field's bytes and its value is that field's value: a `NonNull<u8>` in a constant reads as
    // the pointer inside it, and a `MaybeUninit<u8>` as the byte. This arm comes first because it
    // covers unions, which have no shape of their own here at all.
    if let Some((index, field_ty)) = value::transparent_field_indexed(tcx, ty) {
        return field(index.as_usize(), field_ty);
    }

    match ty.kind() {
        ty::Bool | ty::Char | ty::Int(_) | ty::Uint(_) | ty::Float(_) => {
            match raw::read_scalar(tcx, alloc, offset, layout.size) {
                Some(int) => scalar_to_expr(cgu, log, int, ty, span),
                None => {
                    zombie(cgu, log, span, format!("could not read a `{ty}` out of a constant"))
                }
            }
        }
        // A pattern only restricts which values inhabit the type; the bytes are the base type's.
        ty::Pat(base, _) => read_alloc(cgu, log, alloc, offset, base, span),
        ty::Adt(def, _) if def.is_enum() => {
            read_enum(cgu, log, alloc, offset, ty, layout, span)
        }
        ty::Adt(def, args) if def.is_struct() => {
            if tcx.lang_items().type_id() == Some(def.did()) {
                let words = raw::read_type_id_words(tcx, alloc, offset)
                    .into_iter()
                    .map(|w| jsast::num(f64::from(w)))
                    .collect();
                return jsast::object_of(vec![("data", jsast::array(words))]);
            }
            let variant = def.non_enum_variant();
            let entries = variant
                .fields
                .iter_enumerated()
                .filter_map(|(index, field_def)| {
                    let field_ty =
                        tcx.normalize_erasing_regions(typing_env(), field_def.ty(tcx, args));
                    if value::is_zst(tcx, field_ty) {
                        return None;
                    }
                    Some((Namer::field_name(variant, index), field(index.as_usize(), field_ty)))
                })
                .collect();
            jsast::object(entries)
        }
        ty::Tuple(element_tys) => {
            if element_tys.is_empty() {
                jsast::undefined()
            } else {
                jsast::array(element_tys.iter().enumerate().map(|(i, el)| field(i, el)).collect())
            }
        }
        ty::Closure(_, args) => {
            let upvars = args.as_closure().upvar_tys();
            if upvars.is_empty() { jsast::undefined() } else { jsast::array(upvars.iter().enumerate().map(|(i, el)| field(i, el)).collect()) }
        }
        // A function item (`fn() {foo}`) is a zero-sized marker type.
        ty::FnDef(..) => jsast::undefined(),
        ty::Array(element_ty, count) => {
            let count = count.try_to_target_usize(tcx).unwrap_or_default() as usize;
            if let Some(buf) = bytes::array(cgu, alloc, offset, element_ty, count) {
                return buf;
            }
            jsast::array((0..count).map(|i| field(i, element_ty)).collect())
        }
        // A pointer stored *inside* an allocation: `static S: &str`, `static P: &Point`.
        ty::Ref(..) | ty::RawPtr(..) | ty::FnPtr(..) => {
            read_pointer(cgu, log, alloc, offset, ty, span)
        }
        // Which of its fields a union holds is not in its bytes, so the bytes are all it is. The link
        // step puts it in linear memory, and builds this constant again.
        ty::Adt(def, _) if def.is_union() => {
            log.seed(ByteSeed::MultiFieldUnion { ty: cgu.intern_type(ty) });
            let message = format!("a constant of the union `{ty}` is not in linear memory");
            zombie(cgu, log, span, message)
        }
        _ => zombie(
            cgu,
            log,
            span,
            format!("constants of type `{ty}` cannot be read out of an allocation"),
        ),
    }
}

/// Rebuilds an enum value out of a constant allocation.
///
/// Two steps, and the first is the interesting one: the bytes hold a *tag*, and which variant that
/// tag names depends on how the layout chose to encode it. A direct tag is the discriminant
/// itself; a niche tag is an otherwise-invalid value of some field, which is how `Option<&T>` fits
/// in one pointer. Once the variant is known its fields are read at that variant's own offsets,
/// and the value comes out shaped exactly like the one `rvalue/` builds for `Rvalue::Aggregate`,
/// through the same `value/` entry point.
fn read_enum<'tcx>(
    cgu: &CguCx<'tcx>,
    log: &ZombieLog,
    alloc: &Allocation,
    offset: Size,
    ty: Ty<'tcx>,
    layout: TyAndLayout<'tcx>,
    span: Span,
) -> Expr {
    let tcx = cgu.tcx;
    let ty::Adt(def, args) = ty.kind() else {
        return zombie(cgu, log, span, format!("`{ty}` is not an enum"));
    };

    let variant_index = match raw::variant_index(tcx, alloc, offset, layout, def) {
        Ok(index) => index,
        Err(raw::TagError::Uninhabited) => {
            return zombie(
                cgu,
                log,
                span,
                format!("a constant of the uninhabited type `{ty}` cannot be read"),
            );
        }
        Err(raw::TagError::Unreadable) => {
            return zombie(
                cgu,
                log,
                span,
                format!("could not read the discriminant of `{ty}` out of a constant"),
            );
        }
        Err(raw::TagError::NoSuchVariant(bits)) => {
            return zombie(
                cgu,
                log,
                span,
                format!(
                    "a constant of type `{ty}` has the discriminant `{bits}`, which names no \
                     variant"
                ),
            );
        }
    };

    let variant = value::variant_def(def, Some(variant_index));
    let variant_layout = layout.for_variant(&LayoutCx::new(tcx, typing_env()), variant_index);

    let mut entries = Vec::with_capacity(variant.fields.len());
    for (index, field_def) in variant.fields.iter_enumerated() {
        let field_ty = tcx.normalize_erasing_regions(typing_env(), field_def.ty(tcx, args));
        if value::is_zst(tcx, field_ty) {
            continue;
        }
        let field_offset = offset + variant_layout.fields.offset(index.as_usize());
        entries.push((
            Namer::field_name(variant, index),
            read_alloc(cgu, log, alloc, field_offset, field_ty, span),
        ));
    }
    value::enum_value(tcx, ty, variant_index, entries)
        .unwrap_or_else(|| zombie(cgu, log, span, format!("`{ty}` is not an enum")))
}
