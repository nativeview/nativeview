use crate::classify::classify_program;
use crate::ir::body::*;
use crate::ir::types::ScalarKind;
use crate::ir::{ByteSeed, TypeId, TypeInfo, TypeKind, TypeTable};
use crate::jsast::{self, Style};
use crate::lower::{LinStaticPool, lower_fn};

fn render(ir_fn: &IrFn, types: &TypeTable, bs: &crate::classify::ByteSet) -> String {
    let mut pool = LinStaticPool::default();
    let mut zombies = Vec::new();
    let stmt = lower_fn("f$h0", ir_fn, types, bs, &mut pool, &mut zombies);
    jsast::program_to_string_styled(&[stmt], Style::Compact)
}

#[test]
fn byte_ptr_to_object_u32_ptr_calls_unscale_and_slice_to_lin_array_uses_lin_array_view() {
    let mut types = TypeTable::default();
    let u8_ty = TypeId(1);
    let u32_ty = TypeId(2);
    let ptr_u8 = TypeId(3);
    let ptr_u32 = TypeId(4);
    let slice_u32 = TypeId(5);
    let arr7_u32 = TypeId(6);
    let ref_slice = TypeId(7);
    let ref_arr7 = TypeId(8);
    types.insert(u8_ty, TypeInfo { size: 1, align: 1, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Scalar(ScalarKind::Int { bits: 8, signed: false }) });
    types.insert(u32_ty, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Scalar(ScalarKind::Int { bits: 32, signed: false }) });
    types.insert(ptr_u8, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: u8_ty, is_mut: true, is_raw: true } });
    types.insert(ptr_u32, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: u32_ty, is_mut: true, is_raw: true } });
    types.insert(slice_u32, TypeInfo { size: 0, align: 4, is_sized: false, is_zst: false, is_indirect_js: true, kind: TypeKind::Slice(u32_ty) });
    types.insert(arr7_u32, TypeInfo { size: 28, align: 4, is_sized: true, is_zst: false, is_indirect_js: true, kind: TypeKind::Array { elem: u32_ty, len: 7 } });
    types.insert(ref_slice, TypeInfo { size: 8, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: slice_u32, is_mut: false, is_raw: false } });
    types.insert(ref_arr7, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: arr7_u32, is_mut: false, is_raw: false } });
    let bs = classify_program(
        &types,
        &[
            ByteSeed::ByteIntrinsic { ty: u8_ty },
            ByteSeed::PtrCast { from: slice_u32, to: arr7_u32 },
        ],
    );

    let cast_u8_u32 = IrFn {
        arg_count: 1,
        tracks_caller: false,
        locals: vec![
            IrLocal { name: "_0".into(), ty: ptr_u32, is_param: false, bare_borrowed: false, spread_arity: None },
            IrLocal { name: "p".into(), ty: ptr_u8, is_param: true, bare_borrowed: false, spread_arity: None },
        ],
        blocks: vec![IrBlock {
            stmts: vec![IrStmt::Assign {
                place: IrPlace { local: 0, projections: vec![] },
                rvalue: IrRvalue::Cast {
                    kind: IrCastKind::PtrToPtr,
                    operand: IrOperand::Copy(IrPlace { local: 1, projections: vec![] }),
                    from_ty: ptr_u8,
                    to_ty: ptr_u32,
                },
            }],
            term: IrTerm::Return,
        }],
    };
    let js1 = render(&cast_u8_u32, &types, &bs);
    assert!(js1.contains("__rt.unscale(p,4,null)"), "expected unscale, got: {js1}");

    let slice_to_arr = IrFn {
        arg_count: 1,
        tracks_caller: false,
        locals: vec![
            IrLocal { name: "_0".into(), ty: ref_arr7, is_param: false, bare_borrowed: false, spread_arity: None },
            IrLocal { name: "s".into(), ty: ref_slice, is_param: true, bare_borrowed: false, spread_arity: None },
        ],
        blocks: vec![IrBlock {
            stmts: vec![IrStmt::Assign {
                place: IrPlace { local: 0, projections: vec![] },
                rvalue: IrRvalue::Cast {
                    kind: IrCastKind::PtrToPtr,
                    operand: IrOperand::Copy(IrPlace { local: 1, projections: vec![] }),
                    from_ty: ref_slice,
                    to_ty: ref_arr7,
                },
            }],
            term: IrTerm::Return,
        }],
    };
    let js2 = render(&slice_to_arr, &types, &bs);
    assert!(
        js2.contains("__rt.lin_array_view(s,7,\"u32\",4)") && js2.contains("__rt.sp_restore($sp)"),
        "expected lin_array_view with sp frame, got: {js2}"
    );
}

#[test]
fn niche_scalar_to_object_enum_transmute_decodes_tag_without_sp_alloc() {
    use crate::ir::types::{EnumByteLayout, EnumJsRepr, FieldLayout, VariantLayout};

    let mut types = TypeTable::default();
    let u64_ty = TypeId(1);
    let nz_u64 = TypeId(2);
    let opt_nz_u64 = TypeId(3);
    types.insert(u64_ty, TypeInfo { size: 8, align: 8, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Scalar(ScalarKind::Int { bits: 64, signed: false }) });
    types.insert(nz_u64, TypeInfo { size: 8, align: 8, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Struct { fields: vec![FieldLayout { name: "_0".into(), ty: u64_ty, offset: 0 }], transparent_field: Some(0), unsized_tail: None } });
    types.insert(opt_nz_u64, TypeInfo {
        size: 8,
        align: 8,
        is_sized: true,
        is_zst: false,
        is_indirect_js: true,
        kind: TypeKind::Enum {
            js_repr: EnumJsRepr::Tag { fieldless: false },
            byte_layout: EnumByteLayout::Niche {
                tag_offset: 0,
                tag_size: 8,
                untagged_variant: 1,
                niche_start: 0,
                niche_end: 0,
                niche_value_start: 0,
            },
            variants: vec![
                VariantLayout { name: "None".into(), fields: vec![] },
                VariantLayout { name: "Some".into(), fields: vec![FieldLayout { name: "_0".into(), ty: nz_u64, offset: 0 }] },
            ],
        },
    });
    let bs = crate::classify::ByteSet::default();
    let ir_fn = IrFn {
        arg_count: 1,
        tracks_caller: false,
        locals: vec![
            IrLocal { name: "_0".into(), ty: opt_nz_u64, is_param: false, bare_borrowed: false, spread_arity: None },
            IrLocal { name: "x".into(), ty: u64_ty, is_param: true, bare_borrowed: false, spread_arity: None },
        ],
        blocks: vec![IrBlock {
            stmts: vec![IrStmt::Assign {
                place: IrPlace { local: 0, projections: vec![] },
                rvalue: IrRvalue::Cast {
                    kind: IrCastKind::Transmute,
                    operand: IrOperand::Copy(IrPlace { local: 1, projections: vec![] }),
                    from_ty: u64_ty,
                    to_ty: opt_nz_u64,
                },
            }],
            term: IrTerm::Return,
        }],
    };
    let js = render(&ir_fn, &types, &bs);
    assert!(js.contains("TAG:\"None\"") && js.contains("TAG:\"Some\""), "got: {js}");
    assert!(!js.contains("sp_alloc"), "expected zero sp_alloc, got: {js}");
}

#[test]
fn raw_dyn_tail_preserves_the_allocation_and_vtable_in_hybrid_lowering() {
    use crate::ir::types::FieldLayout;
    let mut types = TypeTable::default();
    let [data, meta, leaf, inner, wide, thin] = [1, 2, 3, 4, 5, 6].map(TypeId);
    let mut insert = |id, size, is_sized, kind| {
        types.insert(id, TypeInfo {
            size,
            align: 4,
            is_sized,
            is_zst: false,
            is_indirect_js: !is_sized,
            kind,
        });
    };
    insert(data, 4, true, TypeKind::Scalar(ScalarKind::Int { bits: 32, signed: false }));
    insert(meta, 4, true, TypeKind::Ptr { pointee: data, is_raw: true, is_mut: false });
    insert(leaf, 0, false, TypeKind::DynTrait);
    insert(inner, 8, false, TypeKind::Struct {
        fields: vec![
            FieldLayout { name: "header".into(), ty: data, offset: 0 },
            FieldLayout { name: "tail".into(), ty: leaf, offset: 8 },
        ],
        transparent_field: None,
        unsized_tail: Some(1),
    });
    insert(wide, 8, true, TypeKind::Ptr { pointee: inner, is_raw: true, is_mut: true });
    insert(thin, 4, true, TypeKind::Ptr { pointee: data, is_raw: true, is_mut: true });
    let local = |name: &str, ty, is_param| IrLocal {
        name: name.into(),
        ty,
        is_param,
        bare_borrowed: false,
        spread_arity: None,
    };
    let place = |local| IrPlace { local, projections: vec![] };
    let ir = IrFn {
        arg_count: 2,
        tracks_caller: false,
        locals: vec![local("_0", wide, false), local("p", thin, true), local("vt", meta, true)],
        blocks: vec![IrBlock {
            stmts: vec![IrStmt::Assign {
                place: place(0),
                rvalue: IrRvalue::Aggregate {
                    kind: IrAggregateKind::RawPtr,
                    operands: vec![IrOperand::Copy(place(1)), IrOperand::Copy(place(2))],
                    ty: wide,
                },
            }],
            term: IrTerm::Return,
        }],
    };
    let js = render(&ir, &types, &crate::classify::ByteSet::default());
    assert!(js.contains("__rt.dyn_tail(p,vt,8,4)"), "{js}");
    assert!(!js.contains("sp_alloc"), "{js}");
}
