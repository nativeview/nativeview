//! Operand, constant and type-layout helpers for the link-time hybrid lowerer.

use crate::classify::ByteSet;
use crate::ir::body::*;
use crate::ir::types::{EnumJsRepr, Int, ScalarKind, Tagged};
use crate::ir::{TypeId, TypeKind, TypeTable};
use crate::item::FlatZombie;
use crate::jsast::{self, Expr, Stmt};

use super::LowerCx;
use super::consts::{Constants, Mem};
use super::lin_static::LinStaticPool;
use super::place::read_place;

pub(super) fn lower_operand(cx: &LowerCx<'_>, op: &IrOperand) -> (Vec<Stmt>, Expr) {
    match op {
        IrOperand::Copy(place) => {
            let (pre, value) = read_place(cx, place);
            (pre, cx.copy(super::cfg::place_ty(cx, place), value))
        }
        IrOperand::Move(place) => {
            let (pre, value) = read_place(cx, place);
            let ty = super::cfg::place_ty(cx, place);
            let is_indirect_agg = !cx.is_zst(ty)
                && !cx.byte_set.contains(ty)
                && cx.types
                    .get(super::cast::peel_transparent(cx.types, ty))
                    .is_some_and(|i| i.is_indirect_js);
            let out = if place.projections.is_empty() {
                if cx.keeps_object(place.local) {
                    jsast::rt_call("shallow_copy", vec![value])
                } else if is_indirect_agg && cx.is_raw_borrowed(place.local) {
                    jsast::rt_call("_own", vec![value])
                } else {
                    value
                }
            } else if is_indirect_agg
                && (place.projections.iter().any(|p| matches!(p, IrPlaceElem::Deref))
                    || cx.is_borrowed(place.local)
                    || cx.is_proj_written(place.local)
                    || cx.local_info(place.local).is_param)
            {
                jsast::rt_call("_own", vec![value])
            } else {
                value
            };
            (pre, out)
        }
        IrOperand::Const(konst) => {
            let mut zombies = cx.zombies.borrow_mut();
            let mut pool = cx.lin_statics.borrow_mut();
            (
                Vec::new(),
                lower_const_standalone(konst, cx.types, cx.byte_set, Some(*pool), &mut zombies),
            )
        }
    }
}

pub(super) fn lower_const_standalone(
    konst: &IrConst,
    types: &TypeTable,
    byte_set: &ByteSet,
    lin_statics: Option<&mut LinStaticPool>,
    zombies: &mut Vec<FlatZombie>,
) -> Expr {
    match konst {
        IrConst::Zst => jsast::undefined(),
        IrConst::Bool(b) => jsast::boolean(*b),
        IrConst::Char(c) => jsast::num(*c as f64),
        IrConst::Int { bits, signed, value } => {
            Int { bits: *bits, signed: *signed }.literal(*value)
        }
        IrConst::Float { bits, raw_bits } => ScalarKind::Float { bits: *bits }
            .literal(u128::from(*raw_bits))
            .unwrap_or_else(|| unsupported(format!("JavaScript has no `f{bits}`"), zombies)),
        IrConst::Str(s) => jsast::string(s.clone()),
        IrConst::FnPtr(name) => jsast::id(name.as_str()),
        IrConst::StaticRef { name, ty, of } => {
            let mut constants = Constants::new(types, byte_set, lin_statics);
            constants.pointer_to_static(name, *of, *ty)
        }
        IrConst::ClosureOnceFnPtr(name) => closure_once_wrapper(name.as_str()),
        IrConst::RawAlloc { bytes, unwritten, relocs, ty } => {
            let align = types.get(*ty).map_or(4, |info| info.align.max(1));
            let mut constants = Constants::new(types, byte_set, lin_statics);
            let value = constants.build(*ty, Mem { bytes, unwritten, relocs, align });
            match constants.refused() {
                Some(why) => unsupported(why, zombies),
                None => value,
            }
        }
        IrConst::Unsupported(why) => unsupported(why.clone(), zombies),
    }
}

/// Reports a constant nothing can be made of.
pub(super) fn unsupported(why: String, zombies: &mut Vec<FlatZombie>) -> Expr {
    zombies.push(FlatZombie { loc: "<const>".to_owned(), message: why.clone() });
    jsast::rt_call("js_abort", vec![jsast::string(why)])
}

/// Wraps a `ClosureOnceShim` function (which expects `undefined` as its ZST environment argument)
/// as a proper AST arrow expression so `jsast::visit_idents` and whole-program minification see
/// the target symbol.
pub(super) fn closure_once_wrapper(name: &str) -> Expr {
    jsast::arrow(
        vec!["...$a".to_owned()],
        jsast::call(jsast::id(name), vec![jsast::undefined(), jsast::id("...$a")]),
    )
}

pub(super) fn ptr_pointee(types: &TypeTable, ty: TypeId) -> Option<TypeId> {
    let info = types.get(ty)?;
    match &info.kind {
        TypeKind::Ptr { pointee, .. } => Some(*pointee),
        TypeKind::Struct { fields, transparent_field: Some(idx), .. }
        | TypeKind::Union { fields, transparent_field: Some(idx) } => {
            ptr_pointee(types, fields.get(*idx)?.ty)
        }
        _ => None,
    }
}

pub(super) fn is_raw_ptr(types: &TypeTable, ty: TypeId) -> bool {
    let Some(info) = types.get(ty) else { return false };
    match &info.kind {
        TypeKind::Ptr { is_raw, .. } => *is_raw,
        TypeKind::Struct { fields, transparent_field: Some(idx), .. }
        | TypeKind::Union { fields, transparent_field: Some(idx) } => {
            fields.get(*idx).is_some_and(|f| is_raw_ptr(types, f.ty))
        }
        _ => false,
    }
}

pub(super) fn peel_scalar_kind(types: &TypeTable, mut ty: TypeId) -> Option<ScalarKind> {
    for _ in 0..8 {
        let info = types.get(ty)?;
        match &info.kind {
            TypeKind::Scalar(s) => return Some(*s),
            TypeKind::Enum { js_repr: EnumJsRepr::Number, discr, .. } => {
                return Some(ScalarKind::Int(*discr));
            }
            TypeKind::Struct { fields, transparent_field: Some(idx), .. }
            | TypeKind::Union { fields, transparent_field: Some(idx) } => {
                ty = fields.get(*idx)?.ty;
            }
            _ => return None,
        }
    }
    None
}

/// What says that an enum or coroutine outside linear memory is in the variant at `index`: the
/// value itself, or what it has under [`tag_key`](crate::value::tag_key).
pub(super) fn variant_tag(of: Tagged<'_>, index: u32) -> Expr {
    let variant = of.variants.get(index as usize);
    match of.js_repr {
        EnumJsRepr::Number => of.discr.literal(variant.map_or(0, |variant| variant.discr)),
        EnumJsRepr::State => jsast::num(index),
        EnumJsRepr::Tag { .. } => {
            crate::value::tag_literal(variant.map_or("", |variant| &variant.name), index)
        }
    }
}

pub(super) fn is_transparent(types: &TypeTable, ty: TypeId) -> bool {
    transparent_idx(types, ty).is_some()
}

pub(super) fn transparent_idx(types: &TypeTable, ty: TypeId) -> Option<usize> {
    match &types.get(ty)?.kind {
        TypeKind::Struct { transparent_field, .. } | TypeKind::Union { transparent_field, .. } => {
            *transparent_field
        }
        _ => None,
    }
}

pub(super) fn field_offset(
    types: &TypeTable,
    ty: TypeId,
    variant: Option<u32>,
    idx: usize,
) -> u32 {
    let Some(info) = types.get(ty) else { return 0 };
    match &info.kind {
        TypeKind::Struct { fields, .. }
        | TypeKind::Union { fields, .. }
        | TypeKind::Tuple { fields } => fields.get(idx).map_or(0, |f| f.offset),
        TypeKind::Closure { upvars } => upvars.get(idx).map_or(0, |f| f.offset),
        TypeKind::Enum { variants, .. } | TypeKind::Coroutine { variants, .. } => {
            let v = variant.unwrap_or(0) as usize;
            variants.get(v).and_then(|vi| vi.fields.get(idx)).map_or(0, |f| f.offset)
        }
        _ => 0,
    }
}

pub(super) fn field_name_opt(
    types: &TypeTable,
    ty: TypeId,
    variant: Option<u32>,
    idx: usize,
) -> Option<String> {
    let info = types.get(ty)?;
    match &info.kind {
        TypeKind::Struct { fields, .. } | TypeKind::Union { fields, .. } => {
            fields.get(idx).map(|f| f.name.clone())
        }
        TypeKind::Enum { variants, .. } | TypeKind::Coroutine { variants, .. } => {
            let v = variant.unwrap_or(0) as usize;
            variants.get(v).and_then(|vi| vi.fields.get(idx)).map(|f| f.name.clone())
        }
        _ => None,
    }
}

pub(super) fn field_js_access(
    types: &TypeTable,
    ty: TypeId,
    variant: Option<u32>,
    idx: usize,
    base: Expr,
) -> Expr {
    let Some(info) = types.get(ty) else { return jsast::index(base, jsast::num(idx as f64)) };
    match &info.kind {
        TypeKind::Tuple { .. } | TypeKind::Closure { .. } => {
            jsast::index(base, jsast::num(idx as f64))
        }
        TypeKind::Struct { fields, .. } | TypeKind::Union { fields, .. } => {
            let name = fields.get(idx).map_or_else(
                || crate::naming::Namer::field_ident(&idx.to_string()),
                |f| f.name.clone(),
            );
            jsast::member(base, name)
        }
        TypeKind::Enum { variants, .. } => {
            let v = variant.unwrap_or(0) as usize;
            let name = variants
                .get(v)
                .and_then(|vi| vi.fields.get(idx))
                .map_or_else(
                    || crate::naming::Namer::field_ident(&idx.to_string()),
                    |f| f.name.clone(),
                );
            jsast::member(base, name)
        }
        TypeKind::Coroutine { variants, .. } => match variant {
            None => jsast::index(base, jsast::num(idx as f64)),
            Some(v) => {
                let name = variants
                    .get(v as usize)
                    .and_then(|vi| vi.fields.get(idx))
                    .map_or_else(|| format!("$s{idx}"), |f| f.name.clone());
                jsast::member(base, name)
            }
        },
        _ => jsast::index(base, jsast::num(idx as f64)),
    }
}

pub(super) fn elem_type(types: &TypeTable, ty: TypeId) -> Option<TypeId> {
    match &types.get(ty)?.kind {
        TypeKind::Array { elem, .. } | TypeKind::Slice(elem) => Some(*elem),
        _ => None,
    }
}
