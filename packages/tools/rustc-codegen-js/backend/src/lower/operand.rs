//! Operand, constant, and type-layout/masking helpers for the link-time hybrid lowerer.

use crate::classify::ByteSet;
use crate::ir::body::*;
use crate::ir::types::{EnumJsRepr, ScalarKind};
use crate::ir::{TypeId, TypeInfo, TypeKind, TypeTable};
use crate::item::FlatZombie;
use crate::jsast::{self, BinOp, Expr, Stmt};

use super::LowerCx;
use super::mem::{is_linear_aggregate, load_linear};
use super::place::read_place;

pub(super) fn scalar_slot_kind(types: &TypeTable, ty: TypeId) -> Option<&'static str> {
    let info = types.get(ty)?;
    match &info.kind {
        TypeKind::Scalar(s) => match s {
            ScalarKind::Bool => Some("bool"),
            ScalarKind::Char => Some("u32"),
            ScalarKind::Float { bits: 32 } => Some("f32"),
            ScalarKind::Float { .. } => Some("f64"),
            ScalarKind::Int { bits: 8, signed: false } => Some("u8"),
            ScalarKind::Int { bits: 8, signed: true } => Some("i8"),
            ScalarKind::Int { bits: 16, signed: false } => Some("u16"),
            ScalarKind::Int { bits: 16, signed: true } => Some("i16"),
            ScalarKind::Int { bits: 32, signed: false } => Some("u32"),
            ScalarKind::Int { bits: 32, signed: true } => Some("i32"),
            ScalarKind::Int { bits: 64, signed: false } => Some("u64"),
            ScalarKind::Int { bits: 64, signed: true } => Some("i64"),
            _ => None,
        },
        TypeKind::Enum { js_repr: EnumJsRepr::Number, .. } => match info.size {
            1 => Some("u8"),
            2 => Some("u16"),
            4 => Some("u32"),
            _ => None,
        },
        _ => None,
    }
}

pub(super) fn lower_operand(cx: &LowerCx<'_>, op: &IrOperand) -> (Vec<Stmt>, Expr) {
    match op {
        IrOperand::Copy(place) | IrOperand::Move(place) => read_place(cx, place),
        IrOperand::Const(konst) => {
            let mut zombies = cx.zombies.borrow_mut();
            (Vec::new(), lower_const_standalone(konst, cx.types, cx.byte_set, &mut zombies))
        }
    }
}

pub(super) fn lower_const_standalone(
    konst: &IrConst,
    types: &TypeTable,
    byte_set: &ByteSet,
    zombies: &mut Vec<FlatZombie>,
) -> Expr {
    match konst {
        IrConst::Zst => jsast::undefined(),
        IrConst::Bool(b) => jsast::boolean(*b),
        IrConst::Char(c) => jsast::num(*c as f64),
        IrConst::Int { bits, signed, value } => {
            if *bits > 32 {
                if *signed {
                    let shift = 128 - u32::from(*bits);
                    let signed_val = ((*value as i128) << shift) >> shift;
                    jsast::bigint(signed_val)
                } else {
                    jsast::bigint(*value)
                }
            } else if *signed {
                let shift = 32 - u32::from(*bits);
                let signed_val = ((*value as i32) << shift) >> shift;
                jsast::num(signed_val as f64)
            } else {
                jsast::num((*value as u32) as f64)
            }
        }
        IrConst::Float { bits, raw_bits } => {
            let f = if *bits == 32 {
                f32::from_bits(*raw_bits as u32) as f64
            } else {
                f64::from_bits(*raw_bits)
            };
            jsast::num(f)
        }
        IrConst::Str(s) => jsast::string(s.clone()),
        IrConst::FnPtr(name) => jsast::id(name.as_str()),
        IrConst::StaticRef { name, ty } => {
            let binding = jsast::id(name.as_str());
            if let Some(TypeKind::Ptr { pointee, is_raw, .. }) = types.get(*ty).map(|i| &i.kind)
                && !byte_set.contains(*pointee)
            {
                if types.get(*pointee).is_some_and(|i| i.is_indirect_js) {
                    if *is_raw { jsast::rt_call("box", vec![binding]) } else { binding }
                } else {
                    jsast::object_of(vec![("buf", binding), ("off", jsast::num(0))])
                }
            } else {
                binding
            }
        }
        IrConst::ClosureOnceFnPtr(name) => {
            Expr::Raw(format!("((...$a) => {}(undefined, ...$a))", name.as_str()))
        }
        IrConst::RawAlloc { bytes, relocs, ty } => {
            if types.get(*ty).is_some_and(|i| i.size == 8)
                && bytes.len() == 8
                && relocs.iter().any(|r| r.offset == 0)
                && let Some(decoded) =
                    super::mem::decode_const_bytes(types, *ty, bytes, relocs, 0)
            {
                return decoded;
            }
            if let Some(TypeKind::Ptr { pointee, is_raw, .. }) = types.get(*ty).map(|i| &i.kind) {
                let pointee_info = types.get(*pointee);
                if !byte_set.contains(*pointee) {
                    if let Some(decoded) =
                        super::mem::decode_const_bytes(types, *pointee, bytes, relocs, 0)
                    {
                        return if !*is_raw && pointee_info.is_some_and(|i| i.is_indirect_js) {
                            decoded
                        } else {
                            jsast::rt_call("box", vec![decoded])
                        };
                    }
                    if let Some(TypeKind::Slice(elem)) = pointee_info.map(|i| &i.kind) {
                        let elem_size = types.get(*elem).map_or(1, |i| i.size.max(1)) as usize;
                        let count = bytes.len() / elem_size;
                        if let Some(elems) = (0..count)
                            .map(|i| {
                                super::mem::decode_const_bytes(
                                    types,
                                    *elem,
                                    bytes,
                                    relocs,
                                    i * elem_size,
                                )
                            })
                            .collect::<Option<Vec<_>>>()
                        {
                            return jsast::object_of(vec![
                                ("buf", jsast::array(elems)),
                                ("off", jsast::num(0)),
                                ("len", jsast::num(count as f64)),
                            ]);
                        }
                    }
                }
                let align = pointee_info.map_or(4, |i| i.align.max(1));
                let addr = emit_lin_static(bytes, align, relocs);
                if let Some(TypeKind::Slice(elem)) = pointee_info.map(|i| &i.kind) {
                    let elem_size = types.get(*elem).map_or(1, |i| i.size.max(1)) as usize;
                    let count = bytes.len() / elem_size;
                    return jsast::object_of(vec![
                        ("buf", jsast::member(jsast::id("__rt"), "U8")),
                        ("off", addr),
                        ("len", jsast::num(count as f64)),
                    ]);
                }
                return addr;
            }
            if !is_linear_aggregate(types, byte_set, *ty)
                && !byte_set.contains(*ty)
                && let Some(expr) = super::mem::decode_const_bytes(types, *ty, bytes, relocs, 0)
            {
                return expr;
            }
            let align = types.get(*ty).map_or(4, |i| i.align.max(1));
            let addr = emit_lin_static(bytes, align, relocs);
            if is_linear_aggregate(types, byte_set, *ty) || byte_set.contains(*ty) {
                addr
            } else {
                load_linear(types, byte_set, *ty, addr)
            }
        }
        IrConst::Unsupported(msg) => {
            zombies.push(FlatZombie { loc: "<const>".to_owned(), message: msg.clone() });
            jsast::rt_call("js_abort", vec![jsast::string(msg.clone())])
        }
    }
}

fn emit_lin_static(bytes: &[u8], align: u32, relocs: &[IrReloc]) -> Expr {
    let byte_arr = jsast::new(
        jsast::id("Uint8Array"),
        vec![jsast::array(bytes.iter().map(|&b| jsast::num(f64::from(b))).collect())],
    );
    let mut args = vec![byte_arr, jsast::num(align as f64)];
    if !relocs.is_empty() {
        let mut flat = Vec::with_capacity(relocs.len() * 2);
        for r in relocs {
            flat.push(jsast::num(f64::from(r.offset)));
            let target = match &r.target {
                IrRelocTarget::Static(name) | IrRelocTarget::Fn(name) => jsast::id(name.as_str()),
                IrRelocTarget::ClosureOnceFn(name) => {
                    Expr::Raw(format!("((...$a) => {}(undefined, ...$a))", name.as_str()))
                }
                IrRelocTarget::Alloc { bytes, relocs } => emit_lin_static(bytes, 4, relocs),
            };
            flat.push(target);
        }
        args.push(jsast::array(flat));
    }
    jsast::rt_call("lin_static", args)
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
            TypeKind::Enum { js_repr: EnumJsRepr::Number, .. } => {
                return Some(ScalarKind::Int {
                    bits: (info.size.max(1) as u16) * 8,
                    signed: false,
                });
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
            let name = fields.get(idx).map_or_else(|| format!("_{idx}"), |f| f.name.clone());
            jsast::member(base, name)
        }
        TypeKind::Enum { variants, .. } => {
            let v = variant.unwrap_or(0) as usize;
            let name = variants
                .get(v)
                .and_then(|vi| vi.fields.get(idx))
                .map_or_else(|| format!("_{idx}"), |f| f.name.clone());
            jsast::member(base, name)
        }
        _ => jsast::index(base, jsast::num(idx as f64)),
    }
}

pub(super) fn elem_type(types: &TypeTable, ty: TypeId) -> Option<TypeId> {
    match &types.get(ty)?.kind {
        TypeKind::Array { elem, .. } | TypeKind::Slice(elem) => Some(*elem),
        _ => None,
    }
}

pub(super) fn mask_int(types: &TypeTable, ty: TypeId, expr: Expr) -> Expr {
    let Some(TypeInfo { kind: TypeKind::Scalar(ScalarKind::Int { bits, signed }), .. }) =
        types.get(ty)
    else {
        return expr;
    };
    match (*bits, *signed) {
        (8, false) => jsast::binary(BinOp::BitAnd, expr, jsast::num(0xff)),
        (16, false) => jsast::binary(BinOp::BitAnd, expr, jsast::num(0xffff)),
        (32, false) => jsast::binary(BinOp::UShr, expr, jsast::num(0)),
        (8, true) => jsast::binary(
            BinOp::Shr,
            jsast::binary(BinOp::Shl, expr, jsast::num(24)),
            jsast::num(24),
        ),
        (16, true) => jsast::binary(
            BinOp::Shr,
            jsast::binary(BinOp::Shl, expr, jsast::num(16)),
            jsast::num(16),
        ),
        (32, true) => jsast::binary(BinOp::BitOr, expr, jsast::num(0)),
        (64 | 128, signed) => {
            let fn_name = if signed { "asIntN" } else { "asUintN" };
            jsast::method_call(
                jsast::id("BigInt"),
                fn_name,
                vec![jsast::num(f64::from(*bits)), expr],
            )
        }
        _ => expr,
    }
}
