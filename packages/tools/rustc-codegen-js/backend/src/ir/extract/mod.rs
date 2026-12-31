//! Extracting canonical [`TypeInfo`] entries from `rustc_middle::ty::Ty<'tcx>`.

pub(crate) mod body;
mod const_eval;

use rustc_abi::{TagEncoding, Variants};
use rustc_middle::ty::{self, Ty, TyCtxt};

use crate::ir::types::*;
use crate::naming::Namer;
use crate::value::{self, EnumRepr, typing_env};

/// Interns `ty` (and any types it structurally references) into `table`, returning its
/// canonical [`TypeId`].
pub(crate) fn intern_type<'tcx>(tcx: TyCtxt<'tcx>, table: &mut TypeTable, ty: Ty<'tcx>) -> TypeId {
    let ty = value::peel_pattern(ty);
    let id = type_id_of(tcx, ty);
    if table.types.contains_key(&id) {
        return id;
    }
    // Insert a placeholder first to break recursive type cycles (e.g. `struct Node { next: *mut Node }`).
    let placeholder = TypeInfo {
        size: 0,
        align: 1,
        is_sized: true,
        is_zst: false,
        is_indirect_js: false,
        kind: TypeKind::Opaque,
    };
    table.types.insert(id, placeholder);
    let info = build_type_info(tcx, table, ty);
    table.types.insert(id, info);
    id
}

/// Deterministic cross-crate `TypeId` for a normalized, monomorphic `Ty`.
///
/// Uses rustc's own `type_id_hash` (backed by `DefPathHash`), which is identical in the defining
/// crate and every downstream crate — unlike `format!("{ty:?}")`, which omits the crate name for
/// local items.
pub(crate) fn type_id_of<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> TypeId {
    let ty = tcx.erase_and_anonymize_regions(ty);
    let hash = tcx.type_id_hash(ty).as_u128();
    TypeId(nativeview_hash::xxh64(&hash.to_le_bytes(), 0))
}

fn build_type_info<'tcx>(tcx: TyCtxt<'tcx>, table: &mut TypeTable, ty: Ty<'tcx>) -> TypeInfo {
    let layout = tcx.layout_of(typing_env().as_query_input(ty)).ok();
    let (size, align, is_sized, is_zst) = match layout {
        Some(l) => (l.size.bytes() as u32, l.align.bytes() as u32, l.is_sized(), l.is_zst()),
        None => (0, 1, false, false),
    };
    let is_indirect_js = value::is_indirect(tcx, ty);

    let kind = if is_zst && !matches!(ty.kind(), ty::Adt(..) | ty::Array(..) | ty::Tuple(..)) {
        TypeKind::Zst
    } else if let Some(scalar) = value::scalar_kind(tcx, ty) {
        TypeKind::Scalar(scalar)
    } else {
        match ty.kind() {
            ty::Ref(_, pointee, mutbl) => TypeKind::Ptr {
                pointee: intern_type(tcx, table, pointee),
                is_raw: false,
                is_mut: mutbl.is_mut(),
            },
            ty::RawPtr(pointee, mutbl) => TypeKind::Ptr {
                pointee: intern_type(tcx, table, pointee),
                is_raw: true,
                is_mut: mutbl.is_mut(),
            },
            ty::Str => TypeKind::Str,
            ty::Slice(elem) => TypeKind::Slice(intern_type(tcx, table, elem)),
            ty::Array(elem, len) => TypeKind::Array {
                elem: intern_type(tcx, table, elem),
                len: len.try_to_target_usize(tcx).unwrap_or(0),
            },
            ty::Tuple(elems) => {
                let fields = elems
                    .iter()
                    .enumerate()
                    .map(|(i, elem_ty)| FieldLayout {
                        name: i.to_string(),
                        ty: intern_type(tcx, table, elem_ty),
                        offset: layout
                            .map(|l| l.fields.offset(i).bytes() as u32)
                            .unwrap_or(0),
                    })
                    .collect();
                TypeKind::Tuple { fields }
            }
            ty::Closure(_, args) => {
                let upvars = args
                    .as_closure()
                    .upvar_tys()
                    .iter()
                    .enumerate()
                    .map(|(i, upvar_ty)| FieldLayout {
                        name: i.to_string(),
                        ty: intern_type(tcx, table, upvar_ty),
                        offset: layout
                            .map(|l| l.fields.offset(i).bytes() as u32)
                            .unwrap_or(0),
                    })
                    .collect();
                TypeKind::Closure { upvars }
            }
            ty::Dynamic(..) => TypeKind::DynTrait,
            ty::Adt(def, args) if def.is_struct() => {
                let variant = def.non_enum_variant();
                let fields = variant
                    .fields
                    .iter_enumerated()
                    .map(|(idx, field)| {
                        let field_ty =
                            tcx.normalize_erasing_regions(typing_env(), field.ty(tcx, args));
                        FieldLayout {
                            name: Namer::field_name(variant, idx),
                            ty: intern_type(tcx, table, field_ty),
                            offset: layout
                                .map(|l| l.fields.offset(idx.as_usize()).bytes() as u32)
                                .unwrap_or(0),
                        }
                    })
                    .collect();
                let transparent_field =
                    value::transparent_field_indexed(tcx, ty).map(|(idx, _)| idx.as_usize());
                let unsized_tail =
                    value::unsized_tail_indexed(tcx, ty).map(|(idx, _)| idx.as_usize());
                let is_rc_inner = value::is_rc_inner_adt(tcx, def);
                TypeKind::Struct { fields, transparent_field, unsized_tail, is_rc_inner }
            }
            ty::Adt(def, args) if def.is_union() => {
                let variant = def.non_enum_variant();
                let fields = variant
                    .fields
                    .iter_enumerated()
                    .map(|(idx, field)| {
                        let field_ty =
                            tcx.normalize_erasing_regions(typing_env(), field.ty(tcx, args));
                        FieldLayout {
                            name: Namer::field_name(variant, idx),
                            ty: intern_type(tcx, table, field_ty),
                            offset: 0,
                        }
                    })
                    .collect();
                let transparent_field =
                    value::transparent_field_indexed(tcx, ty).map(|(idx, _)| idx.as_usize());
                TypeKind::Union { fields, transparent_field }
            }
            ty::Adt(def, args) if def.is_enum() => {
                let js_repr = match value::enum_repr(tcx, ty) {
                    Some(EnumRepr::Number) => EnumJsRepr::Number,
                    Some(EnumRepr::Tag { fieldless }) => EnumJsRepr::Tag { fieldless },
                    Some(EnumRepr::State) => EnumJsRepr::State,
                    None => EnumJsRepr::Tag { fieldless: false },
                };
                let byte_layout = match layout {
                    Some(l) => extract_byte_layout(tcx, l),
                    None => EnumByteLayout::Empty,
                };
                let variants = def
                    .variants()
                    .iter_enumerated()
                    .map(|(v_idx, variant)| {
                        let v_layout = layout.map(|l| l.for_variant(&rustc_middle::ty::layout::LayoutCx::new(tcx, typing_env()), v_idx));
                        let fields = variant
                            .fields
                            .iter_enumerated()
                            .map(|(f_idx, field)| {
                                let field_ty = tcx
                                    .normalize_erasing_regions(typing_env(), field.ty(tcx, args));
                                FieldLayout {
                                    name: Namer::field_name(variant, f_idx),
                                    ty: intern_type(tcx, table, field_ty),
                                    offset: v_layout
                                        .map(|vl| vl.fields.offset(f_idx.as_usize()).bytes() as u32)
                                        .unwrap_or(0),
                                }
                            })
                            .collect();
                        let discr = ty.discriminant_for_variant(tcx, v_idx);
                        VariantLayout {
                            name: variant.name.as_str().to_owned(),
                            discr: discr.map_or(0, |discr| discr.val),
                            fields,
                        }
                    })
                    .collect();
                let discr = value::int_of(tcx, ty.discriminant_ty(tcx));
                let discr = discr.unwrap_or(Int { bits: 32, signed: true });
                TypeKind::Enum { js_repr, discr, byte_layout, variants }
            }
            ty::Coroutine(def_id, args) => {
                let byte_layout = match layout {
                    Some(l) => extract_byte_layout(tcx, l),
                    None => EnumByteLayout::Empty,
                };
                let upvar_fields: Vec<FieldLayout> = args
                    .as_coroutine()
                    .upvar_tys()
                    .iter()
                    .enumerate()
                    .map(|(i, upvar_ty)| FieldLayout {
                        name: i.to_string(),
                        ty: intern_type(tcx, table, upvar_ty),
                        offset: layout
                            .map(|l| l.fields.offset(i).bytes() as u32)
                            .unwrap_or(0),
                    })
                    .collect();
                let variants = match tcx.coroutine_layout(def_id, args) {
                    Ok(cor_layout) => cor_layout
                        .variant_fields
                        .iter_enumerated()
                        .map(|(v_idx, saved_locals)| {
                            let fields = if v_idx.as_u32() == 0 {
                                upvar_fields.clone()
                            } else {
                                let v_layout = layout.map(|l| {
                                    l.for_variant(
                                        &rustc_middle::ty::layout::LayoutCx::new(
                                            tcx,
                                            typing_env(),
                                        ),
                                        v_idx,
                                    )
                                });
                                saved_locals
                                    .iter_enumerated()
                                    .map(|(f_idx, &saved)| {
                                        let field_ty = tcx.erase_and_anonymize_regions(
                                            cor_layout.field_tys[saved].ty,
                                        );
                                        FieldLayout {
                                            name: format!("$s{}", saved.as_usize()),
                                            ty: intern_type(tcx, table, field_ty),
                                            offset: v_layout
                                                .map(|vl| {
                                                    vl.fields.offset(f_idx.as_usize()).bytes()
                                                        as u32
                                                })
                                                .unwrap_or(0),
                                        }
                                    })
                                    .collect()
                            };
                            let state = v_idx.as_u32();
                            VariantLayout { name: state.to_string(), discr: state.into(), fields }
                        })
                        .collect(),
                    Err(_) => {
                        vec![VariantLayout { name: "0".to_owned(), discr: 0, fields: upvar_fields }]
                    }
                };
                TypeKind::Coroutine { byte_layout, variants }
            }
            _ => TypeKind::Opaque,
        }
    };

    TypeInfo { size, align, is_sized, is_zst, is_indirect_js, kind }
}

/// How an enum, or the states of a coroutine, are told apart in memory.
fn extract_byte_layout<'tcx>(
    tcx: TyCtxt<'tcx>,
    layout: rustc_middle::ty::layout::TyAndLayout<'tcx>,
) -> EnumByteLayout {
    match &layout.variants {
        Variants::Empty => EnumByteLayout::Empty,
        Variants::Single { index } => EnumByteLayout::Single { variant: index.as_u32() },
        Variants::Multiple { tag, tag_encoding, tag_field, .. } => {
            let tag_offset = layout.fields.offset(tag_field.as_usize()).bytes() as u32;
            let tag_size = tag.size(&tcx).bytes() as u8;
            match tag_encoding {
                TagEncoding::Direct => {
                    let tag_signed = matches!(
                        tag.primitive(),
                        rustc_abi::Primitive::Int(_, rustc_abi::Signedness::Signed)
                    );
                    EnumByteLayout::Direct { tag_offset, tag_size, tag_signed }
                }
                TagEncoding::Niche { untagged_variant, niche_variants, niche_start } => {
                    EnumByteLayout::Niche {
                        tag_offset,
                        tag_size,
                        untagged_variant: untagged_variant.as_u32(),
                        niche_start: niche_variants.start.as_u32(),
                        niche_end: niche_variants.last.as_u32(),
                        niche_value_start: *niche_start,
                    }
                }
            }
        }
    }
}
