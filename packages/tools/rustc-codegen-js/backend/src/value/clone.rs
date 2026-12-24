//! Copies: which values are shared JavaScript objects that a Rust copy has to clone, and the clone.

use super::*;
use crate::cgu::CguCx;
use crate::item::{ItemKind, JsItem, Linkage};

/// Field count above which a flat struct/tuple/closure copy is outlined into an interned helper
/// function instead of expanded inline at every `Operand::Copy` site.
const INLINE_CLONE_FIELD_LIMIT: usize = 3;

/// Whether `Operand::Copy` of this type has to clone the JS object rather than alias it.
///
/// References are deliberately excluded: copying a `&mut T` must keep aliasing the same slot. So is
/// a `Box`, which is an owning handle to one allocation rather than a value to duplicate. The usual
/// box is peeled to its pointer before the match is reached ([`transparent_field_indexed`]); the
/// arm below is what still answers for one whose allocator is too large to peel away.
///
/// So is an enum whose JavaScript value is a [primitive](is_primitive_enum): a number or a string
/// has nothing to share, and rebuilding one as an object would be a wrong answer rather than a
/// wasteful one.
pub(crate) fn needs_clone<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> bool {
    if is_zst(tcx, ty) {
        return false;
    }
    // A transparent union is its field, and copies the way the field does.
    let ty = peel_transparent(tcx, ty);
    match ty.kind() {
        ty::Adt(def, _) if def.is_enum() => !is_primitive_enum(tcx, ty),
        ty::Adt(def, _) => !def.is_box(),
        ty::Tuple(tys) => !tys.is_empty(),
        ty::Array(..) => true,
        ty::Closure(..) => true,
        _ => false,
    }
}

/// The number of enum variants past which a copy stops being rebuilt variant by variant.
///
/// The per variant form repeats the source expression once per variant, so it is only worth it
/// while the chain stays small. Above the limit the copy falls back to `Object.assign`, which is
/// one level deep — correct unless a payload is itself an aggregate.
pub(super) const MAX_CLONED_VARIANTS: usize = 8;

/// Maximum recursion depth when checking whether a type is a pure-value tree.
const MAX_PURE_DEPTH: usize = 16;

/// Whether `peeled` (already stripped of transparent wrappers) has no child field/element that
/// itself requires cloning — so a one-level `__rt.shallow_copy(v)` is an exact copy.
fn is_flat_aggregate<'tcx>(tcx: TyCtxt<'tcx>, peeled: Ty<'tcx>) -> bool {
    match peeled.kind() {
        ty::Adt(def, args) if def.is_struct() || def.is_union() => {
            def.non_enum_variant().fields.iter().all(|f| {
                let fty = tcx.normalize_erasing_regions(typing_env(), f.ty(tcx, args));
                !needs_clone(tcx, fty)
            })
        }
        ty::Adt(def, args) if def.is_enum() => def.variants().iter().all(|v| {
            v.fields.iter().all(|f| {
                let fty = tcx.normalize_erasing_regions(typing_env(), f.ty(tcx, args));
                !needs_clone(tcx, fty)
            })
        }),
        ty::Tuple(tys) => tys.iter().all(|t| !needs_clone(tcx, t)),
        ty::Array(el, _) => !needs_clone(tcx, el),
        ty::Closure(_, args) => args.as_closure().upvar_tys().iter().all(|t| !needs_clone(tcx, t)),
        _ => false,
    }
}

/// Whether `ty` is a pure-value tree containing zero references (other than immutable `&str`, which
/// is a JS primitive string), raw pointers, boxes, trait objects, or opaque foreign values — so
/// `__rt.clone_val(v)` recursively copies every nested aggregate without breaking any aliasing.
fn is_pure_value_tree<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>, depth: usize) -> bool {
    if depth > MAX_PURE_DEPTH {
        return false;
    }
    if is_zst(tcx, ty) {
        return true;
    }
    let peeled = peel_pattern(peel_transparent(tcx, ty));
    match peeled.kind() {
        ty::Bool
        | ty::Char
        | ty::Int(_)
        | ty::Uint(_)
        | ty::Float(_)
        | ty::FnDef(..)
        | ty::FnPtr(..)
        | ty::Never => true,
        // Immutable `&str` is a JS primitive string (no mutable backing object).
        ty::Ref(_, inner, ty::Mutability::Not) if inner.is_str() => true,
        ty::Adt(def, _) if def.is_box() || def.is_unsafe_cell() => false,
        ty::Adt(def, args) if def.is_struct() || def.is_union() => {
            def.non_enum_variant().fields.iter().all(|f| {
                let fty = tcx.normalize_erasing_regions(typing_env(), f.ty(tcx, args));
                is_pure_value_tree(tcx, fty, depth + 1)
            })
        }
        ty::Adt(def, args) if def.is_enum() => {
            if is_primitive_enum(tcx, peeled) {
                return true;
            }
            def.variants().iter().all(|v| {
                v.fields.iter().all(|f| {
                    let fty = tcx.normalize_erasing_regions(typing_env(), f.ty(tcx, args));
                    is_pure_value_tree(tcx, fty, depth + 1)
                })
            })
        }
        ty::Tuple(tys) => tys.iter().all(|t| is_pure_value_tree(tcx, t, depth + 1)),
        ty::Array(el, _) => is_pure_value_tree(tcx, el, depth + 1),
        ty::Closure(_, args) => {
            args.as_closure().upvar_tys().iter().all(|t| is_pure_value_tree(tcx, t, depth + 1))
        }
        _ => false,
    }
}

/// Strategy for cloning a non-primitive aggregate `peeled` (already stripped of transparent wrappers).
enum CloneStrategy {
    /// One-level shallow copy (`__rt.shallow_copy(v)`): handles flat structs/tuples/arrays/enums
    /// and `undefined` from `MaybeUninit`, preserving aliasing of any ref/pointer fields.
    Shallow,
    /// Recursive pure-value copy (`__rt.clone_val(v)`): zero per-type `clone$*` helpers.
    DeepPure,
    /// Rare nested aggregate that mixes nested value aggregates with references/pointers/boxes.
    Custom,
}

fn clone_strategy<'tcx>(tcx: TyCtxt<'tcx>, peeled: Ty<'tcx>) -> CloneStrategy {
    if is_flat_aggregate(tcx, peeled) {
        CloneStrategy::Shallow
    } else if is_pure_value_tree(tcx, peeled, 0) {
        CloneStrategy::DeepPure
    } else {
        CloneStrategy::Custom
    }
}

/// Whether copying `peeled` (already stripped of transparent wrappers) is wide or nested enough
/// to justify interning a shared `clone$<Type>(v)` helper function (only reached for `Custom`).
fn should_outline<'tcx>(tcx: TyCtxt<'tcx>, peeled: Ty<'tcx>) -> bool {
    match peeled.kind() {
        ty::Adt(def, args) if def.is_struct() || def.is_union() => {
            let fields = &def.non_enum_variant().fields;
            fields.len() > INLINE_CLONE_FIELD_LIMIT
                || fields.iter().any(|f| {
                    let fty = tcx.normalize_erasing_regions(typing_env(), f.ty(tcx, args));
                    needs_clone(tcx, fty)
                })
        }
        ty::Adt(def, args) if def.is_enum() => {
            def.variants().len() <= MAX_CLONED_VARIANTS
                && def.variants().iter().any(|v| {
                    v.fields.iter().any(|f| {
                        let fty = tcx.normalize_erasing_regions(typing_env(), f.ty(tcx, args));
                        needs_clone(tcx, fty)
                    })
                })
        }
        ty::Tuple(tys) => {
            tys.len() > INLINE_CLONE_FIELD_LIMIT || tys.iter().any(|t| needs_clone(tcx, t))
        }
        ty::Closure(_, args) => {
            let upvars = args.as_closure().upvar_tys();
            upvars.len() > INLINE_CLONE_FIELD_LIMIT
                || upvars.iter().any(|t| needs_clone(tcx, t))
        }
        _ => false,
    }
}

/// Interns `function clone$<ty>(v) { return <body(v)>; }` once per module and returns its name.
fn intern_clone_fn<'tcx>(cgu: &CguCx<'tcx>, ty: Ty<'tcx>) -> Expr {
    let ty = cgu.tcx.erase_and_anonymize_regions(ty);
    let name = cgu.namer.clone_name(ty);
    cgu.intern(name.clone(), || {
        let param = "$v";
        let body = clone_inline(cgu, ty, jsast::id(param));
        let decl = jsast::function(
            name.as_str(),
            vec![param.to_string()],
            vec![jsast::ret(body)],
        );
        JsItem::new(
            name.clone(),
            ItemKind::Fn,
            decl,
            Vec::new(),
            Linkage::internal(),
            format!("clone<{ty}>"),
        )
    });
    jsast::id(name.into_string())
}

/// A JS function expression `(v) => clone(v)` for `Array.prototype.map` and `__rt.copy*`.
///
/// Outlined types return their interned helper identifier directly (zero per-call closure
/// allocation); small inline types wrap [`clone_expr`] in a single-parameter arrow.
pub(crate) fn clone_fn_expr<'tcx>(cgu: &CguCx<'tcx>, ty: Ty<'tcx>, param: &str) -> Expr {
    let tcx = cgu.tcx;
    let ty = tcx.erase_and_anonymize_regions(ty);
    let peeled = peel_transparent(tcx, ty);
    if peeled != ty && !needs_clone(tcx, peeled) {
        return jsast::arrow(vec![param.to_string()], jsast::id(param));
    }
    match clone_strategy(tcx, peeled) {
        CloneStrategy::Shallow => jsast::member(jsast::id("__rt"), "shallow_copy"),
        CloneStrategy::DeepPure => jsast::member(jsast::id("__rt"), "clone_val"),
        CloneStrategy::Custom => {
            if peeled != ty && !crosses_transparent_union(tcx, ty) {
                return clone_fn_expr(cgu, peeled, param);
            }
            if should_outline(tcx, peeled) {
                return intern_clone_fn(cgu, ty);
            }
            jsast::arrow(vec![param.to_string()], clone_inline(cgu, ty, jsast::id(param)))
        }
    }
}

/// A copy of an aggregate value that shares nothing with the original.
///
/// Flat aggregates call `__rt.shallow_copy(v)` and pure-value nested trees call `__rt.clone_val(v)`
/// (both aliased to 2-char helpers in minified builds), avoiding thousands of monomorphized
/// `clone$*` functions. Only nested aggregates mixing value children with references/pointers fall
/// back to a per-type clone helper.
pub(crate) fn clone_expr<'tcx>(cgu: &CguCx<'tcx>, ty: Ty<'tcx>, value: Expr) -> Expr {
    let tcx = cgu.tcx;
    let ty = tcx.erase_and_anonymize_regions(ty);
    let peeled = peel_transparent(tcx, ty);
    if peeled != ty && !needs_clone(tcx, peeled) {
        return value;
    }
    match clone_strategy(tcx, peeled) {
        CloneStrategy::Shallow => jsast::rt_call("shallow_copy", vec![value]),
        CloneStrategy::DeepPure => jsast::rt_call("clone_val", vec![value]),
        CloneStrategy::Custom => {
            if peeled != ty && !crosses_transparent_union(tcx, ty) {
                return clone_expr(cgu, peeled, value);
            }
            if should_outline(tcx, peeled) {
                return jsast::call(intern_clone_fn(cgu, ty), vec![value]);
            }
            clone_inline(cgu, ty, value)
        }
    }
}

/// Builds the inline clone expression for `ty` (used directly for small types and as the body of
/// interned clone helpers for wider/nested types).
fn clone_inline<'tcx>(cgu: &CguCx<'tcx>, ty: Ty<'tcx>, value: Expr) -> Expr {
    let tcx = cgu.tcx;
    // A transparent wrapper is its field, and is copied the way the field is — except when a union
    // is among the wrappers, where it may hold nothing at all. `MaybeUninit::uninit()` is
    // `undefined` (see [`transparent_field_indexed`]), and a copy of an uninitialized value is
    // another uninitialized value rather than a walk through fields that are not there:
    // `[MaybeUninit::uninit(); N]` is exactly that copy, N times.
    let peeled = peel_transparent(tcx, ty);
    if peeled != ty {
        if !needs_clone(tcx, peeled) {
            return value;
        }
        let copy = clone_expr(cgu, peeled, value.clone());
        if !crosses_transparent_union(tcx, ty) {
            return copy;
        }
        return jsast::cond(
            jsast::binary(jsast::BinOp::StrictNe, value, jsast::undefined()),
            copy,
            jsast::undefined(),
        );
    }
    // `x` if `x` is copied as is, `clone_expr(x)` if it needs one of its own.
    let clone_field = |field_ty: Ty<'tcx>, read: Expr| {
        if needs_clone(tcx, field_ty) { clone_expr(cgu, field_ty, read) } else { read }
    };

    match ty.kind() {
        ty::Adt(def, args) if def.is_struct() || def.is_union() => {
            let variant = def.non_enum_variant();
            let entries = variant
                .fields
                .iter_enumerated()
                .filter_map(|(idx, field)| {
                    let field_ty = tcx.normalize_erasing_regions(typing_env(), field.ty(tcx, args));
                    if is_zst(tcx, field_ty) {
                        return None;
                    }
                    let key = Namer::field_name(variant, idx);
                    let read = clone_field(field_ty, jsast::member(value.clone(), key.clone()));
                    Some((key, read))
                })
                .collect();
            jsast::object(entries)
        }
        ty::Adt(def, args) if def.is_enum() => clone_enum(cgu, def, args, value),
        ty::Tuple(tys) => jsast::array(
            tys.iter()
                .enumerate()
                .map(|(i, field_ty)| {
                    clone_field(field_ty, jsast::index(value.clone(), jsast::num(i as f64)))
                })
                .collect(),
        ),
        // `slice()` copies the spine; an element that is itself an aggregate needs its own copy,
        // which `Array.prototype.map` provides without naming the source twice.
        ty::Array(element_ty, _) if needs_clone(tcx, element_ty) => jsast::method_call(
            value,
            "map",
            vec![clone_fn_expr(cgu, element_ty, "$e")],
        ),
        ty::Array(..) => jsast::method_call(value, "slice", vec![]),
        // A closure environment is an array of the captured values, in capture order.
        ty::Closure(_, args) => jsast::array(
            args.as_closure()
                .upvar_tys()
                .iter()
                .enumerate()
                .map(|(i, upvar_ty)| {
                    clone_field(upvar_ty, jsast::index(value.clone(), jsast::num(i as f64)))
                })
                .collect(),
        ),
        _ => shallow_clone(value),
    }
}

/// One-level shallow copy for a shape this module cannot take apart.
pub(super) fn shallow_clone(value: Expr) -> Expr {
    if crate::opts::get().minify {
        jsast::rt_call("shallow_copy", vec![value])
    } else {
        jsast::call(jsast::member(jsast::id("Object"), "assign"), vec![jsast::object(vec![]), value])
    }
}

/// A copy of an enum value: `TAG === "A" ? { TAG: "A", _0: ... } : ...`.
///
/// An enum with a payload is `{ TAG, ...fields of the active variant }`, and which fields are live
/// depends on the variant, so the copy is a chain over the variants. Rebuilding each variant rather
/// than spreading the source is what copies a payload that is itself an aggregate, and it also
/// drops the keys of whatever variant the value used to hold.
///
/// Only reached for an enum that has an object: a [primitive](is_primitive_enum) one needs no copy
/// at all ([`needs_clone`]).
pub(super) fn clone_enum<'tcx>(
    cgu: &CguCx<'tcx>,
    def: ty::AdtDef<'tcx>,
    args: ty::GenericArgs<'tcx>,
    value: Expr,
) -> Expr {
    let tcx = cgu.tcx;
    let payload_needs_clone = def.variants().iter().any(|variant| {
        variant.fields.iter().any(|field| {
            needs_clone(tcx, tcx.normalize_erasing_regions(typing_env(), field.ty(tcx, args)))
        })
    });

    // With none of the payloads holding a JS object of their own, a one level copy is already a
    // copy that shares nothing, and it is a fraction of the size.
    if !payload_needs_clone || def.variants().len() > MAX_CLONED_VARIANTS {
        return shallow_clone(value);
    }

    let variant_copy = |index: VariantIdx| {
        let variant = def.variant(index);
        let tag = tag_literal(variant, index);
        let mut entries = vec![(tag_key().to_string(), tag.clone())];
        for (idx, field) in variant.fields.iter_enumerated() {
            let field_ty = tcx.normalize_erasing_regions(typing_env(), field.ty(tcx, args));
            if is_zst(tcx, field_ty) {
                continue;
            }
            let key = Namer::field_name(variant, idx);
            let read = jsast::member(value.clone(), key.clone());
            let read = if needs_clone(tcx, field_ty) {
                clone_expr(cgu, field_ty, read)
            } else {
                read
            };
            entries.push((key, read));
        }
        (tag, jsast::object(entries))
    };

    // The last variant is the fallback of the chain, so it needs no test of its own.
    let mut indices = def.variants().indices();
    let Some(last) = indices.next_back() else { return shallow_clone(value) };
    let mut copy = variant_copy(last).1;
    for index in indices.rev() {
        let (tag, variant) = variant_copy(index);
        copy = jsast::cond(
            jsast::binary(
                jsast::BinOp::StrictEq,
                jsast::member(value.clone(), tag_key()),
                tag,
            ),
            variant,
            copy,
        );
    }
    copy
}
