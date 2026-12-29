use std::collections::BTreeSet;

use crate::classify::ByteSet;
use crate::ir::types::{EnumByteLayout, EnumJsRepr, FieldLayout, ScalarKind, VariantLayout};
use crate::ir::{TypeId, TypeInfo, TypeKind, TypeTable};
use crate::jsast::{self, Stmt, Style};

use super::const_decode::decode_const_bytes;
use super::mem::{load_linear, store_linear};
use super::operand::{closure_once_wrapper, enum_number_scalar, enum_number_variant_expr};

fn render(stmts: &[Stmt]) -> String {
    jsast::program_to_string_styled(stmts, Style::Compact).trim().to_owned()
}

#[test]
fn signed_enum_number_uses_signed_scalar_and_negative_discriminant() {
    let info = TypeInfo {
        size: 1,
        align: 1,
        is_sized: true,
        is_zst: false,
        is_indirect_js: false,
        kind: TypeKind::Enum {
            js_repr: EnumJsRepr::Number,
            byte_layout: EnumByteLayout::Direct {
                tag_offset: 0,
                tag_size: 1,
                tag_signed: true,
                discriminants: vec![(0, (-2i8 as u8) as u128), (1, 1)],
            },
            variants: vec![
                VariantLayout { name: "Neg".to_owned(), fields: vec![] },
                VariantLayout { name: "Pos".to_owned(), fields: vec![] },
            ],
        },
    };
    assert_eq!(enum_number_scalar(&info), ScalarKind::Int { bits: 8, signed: true });
    let discr = enum_number_variant_expr(&info, 0);
    assert_eq!(render(&[jsast::expr_stmt(discr)]), "-2;");

    let mut types = TypeTable::default();
    let ty = TypeId(1);
    types.insert(ty, info);
    let bs = ByteSet::default();

    let loaded = load_linear(&types, &bs, ty, jsast::id("p"));
    assert_eq!(render(&[jsast::expr_stmt(loaded)]), "__rt.DV.getInt8(p);");

    let stored = store_linear(&types, &bs, ty, jsast::id("p"), jsast::id("v"));
    assert_eq!(render(&stored), "__rt.DV.setInt8(p,v);");

    let decoded = decode_const_bytes(&types, ty, &[(-2i8) as u8], &[], 0).expect("decode");
    assert_eq!(render(&[jsast::expr_stmt(decoded)]), "-2;");
}

#[test]
fn store_linear_unpacks_object_model_composites_without_lin_copy() {
    let mut types = TypeTable::default();
    let u32_ty = TypeId(1);
    let pair_ty = TypeId(2);
    let arr_ty = TypeId(3);
    types.insert(
        u32_ty,
        TypeInfo {
            size: 4,
            align: 4,
            is_sized: true,
            is_zst: false,
            is_indirect_js: false,
            kind: TypeKind::Scalar(ScalarKind::Int { bits: 32, signed: false }),
        },
    );
    types.insert(
        pair_ty,
        TypeInfo {
            size: 8,
            align: 4,
            is_sized: true,
            is_zst: false,
            is_indirect_js: true,
            kind: TypeKind::Struct {
                fields: vec![
                    FieldLayout { name: "a".to_owned(), ty: u32_ty, offset: 0 },
                    FieldLayout { name: "b".to_owned(), ty: u32_ty, offset: 4 },
                ],
                transparent_field: None,
                unsized_tail: None,
            },
        },
    );
    types.insert(
        arr_ty,
        TypeInfo {
            size: 12,
            align: 4,
            is_sized: true,
            is_zst: false,
            is_indirect_js: true,
            kind: TypeKind::Array { elem: u32_ty, len: 3 },
        },
    );

    let bs = ByteSet::default();
    let struct_js = render(&store_linear(&types, &bs, pair_ty, jsast::id("dst"), jsast::id("val")));
    assert!(!struct_js.contains("lin_copy"), "expected field-wise store, got: {struct_js}");
    assert!(struct_js.contains("setUint32($a0,$v0.a"), "{struct_js}");
    assert!(struct_js.contains("setUint32($a0+4,$v0.b"), "{struct_js}");

    let arr_js = render(&store_linear(&types, &bs, arr_ty, jsast::id("dst"), jsast::id("arr")));
    assert!(!arr_js.contains("lin_copy"), "expected element-wise loop, got: {arr_js}");
    assert!(arr_js.contains("while($i0<3)"), "{arr_js}");
}

#[test]
fn closure_once_wrapper_preserves_ident_refs_and_compact_parens() {
    let expr = closure_once_wrapper("core$ops$function$FnOnce$call_once$h1234");
    let stmt = jsast::expr_stmt(expr);
    let mut idents = BTreeSet::new();
    jsast::visit_idents(&stmt, &mut |id| {
        idents.insert(id.to_owned());
    });
    assert!(idents.contains("core$ops$function$FnOnce$call_once$h1234"));

    let compact = render(std::slice::from_ref(&stmt));
    assert_eq!(compact, "(...$a)=>core$ops$function$FnOnce$call_once$h1234(void 0,...$a);");
}

#[test]
fn decode_const_bytes_uses_b64_for_large_u8_arrays() {
    let mut types = TypeTable::default();
    let u8_ty = TypeId(1);
    let big_arr = TypeId(2);
    let small_arr = TypeId(3);
    types.insert(
        u8_ty,
        TypeInfo {
            size: 1,
            align: 1,
            is_sized: true,
            is_zst: false,
            is_indirect_js: false,
            kind: TypeKind::Scalar(ScalarKind::Int { bits: 8, signed: false }),
        },
    );
    types.insert(
        big_arr,
        TypeInfo {
            size: 70,
            align: 1,
            is_sized: true,
            is_zst: false,
            is_indirect_js: true,
            kind: TypeKind::Array { elem: u8_ty, len: 70 },
        },
    );
    types.insert(
        small_arr,
        TypeInfo {
            size: 4,
            align: 1,
            is_sized: true,
            is_zst: false,
            is_indirect_js: true,
            kind: TypeKind::Array { elem: u8_ty, len: 4 },
        },
    );

    let data: Vec<u8> = (0u8..70).collect();
    let big = decode_const_bytes(&types, big_arr, &data, &[], 0).expect("big");
    let big_js = render(&[jsast::expr_stmt(big)]);
    assert!(big_js.starts_with("__rt.b64(\""), "got: {big_js}");

    let small = decode_const_bytes(&types, small_arr, &data, &[], 0).expect("small");
    assert_eq!(render(&[jsast::expr_stmt(small)]), "[0,1,2,3];");
}

#[test]
fn store_linear_skips_undefined_for_uninit_bigint_scalars() {
    let mut types = TypeTable::default();
    let u64_ty = TypeId(1);
    types.insert(
        u64_ty,
        TypeInfo {
            size: 8,
            align: 8,
            is_sized: true,
            is_zst: false,
            is_indirect_js: false,
            kind: TypeKind::Scalar(ScalarKind::Int { bits: 64, signed: false }),
        },
    );
    let bs = ByteSet::default();
    let stmts = store_linear(&types, &bs, u64_ty, jsast::id("out"), jsast::undefined());
    assert!(stmts.is_empty(), "expected no-op for uninit u64 store, got: {}", render(&stmts));
}

#[test]
fn decode_const_bytes_empty_array_and_empty_slice_produce_array_buf() {
    let mut types = TypeTable::default();
    let u32_ty = TypeId(1);
    let empty_arr_ty = TypeId(2);
    let slice_ty = TypeId(3);
    let slice_ref_ty = TypeId(4);
    let str_ty = TypeId(5);
    let str_ref_ty = TypeId(6);
    types.insert(
        u32_ty,
        TypeInfo {
            size: 4,
            align: 4,
            is_sized: true,
            is_zst: false,
            is_indirect_js: false,
            kind: TypeKind::Scalar(ScalarKind::Int { bits: 32, signed: false }),
        },
    );
    types.insert(
        empty_arr_ty,
        TypeInfo {
            size: 0,
            align: 4,
            is_sized: true,
            is_zst: true,
            is_indirect_js: true,
            kind: TypeKind::Array { elem: u32_ty, len: 0 },
        },
    );
    types.insert(
        slice_ty,
        TypeInfo {
            size: 0,
            align: 4,
            is_sized: false,
            is_zst: false,
            is_indirect_js: true,
            kind: TypeKind::Slice(u32_ty),
        },
    );
    types.insert(
        slice_ref_ty,
        TypeInfo {
            size: 8,
            align: 4,
            is_sized: true,
            is_zst: false,
            is_indirect_js: false,
            kind: TypeKind::Ptr { pointee: slice_ty, is_mut: false, is_raw: false },
        },
    );
    types.insert(
        str_ty,
        TypeInfo {
            size: 0,
            align: 1,
            is_sized: false,
            is_zst: false,
            is_indirect_js: false,
            kind: TypeKind::Str,
        },
    );
    types.insert(
        str_ref_ty,
        TypeInfo {
            size: 8,
            align: 4,
            is_sized: true,
            is_zst: false,
            is_indirect_js: false,
            kind: TypeKind::Ptr { pointee: str_ty, is_mut: false, is_raw: false },
        },
    );

    let arr = decode_const_bytes(&types, empty_arr_ty, &[], &[], 0).expect("empty array");
    assert_eq!(render(&[jsast::expr_stmt(arr)]), "[];");

    let dangling_slice_bytes = [4, 0, 0, 0, 0, 0, 0, 0];
    let slice = decode_const_bytes(&types, slice_ref_ty, &dangling_slice_bytes, &[], 0)
        .expect("empty slice");
    assert_eq!(render(&[jsast::expr_stmt(slice)]), "({buf:[],off:0,len:0});");

    let empty_str = decode_const_bytes(&types, str_ref_ty, &dangling_slice_bytes, &[], 0)
        .expect("empty str");
    assert_eq!(render(&[jsast::expr_stmt(empty_str)]), "\"\";");
}

#[test]
fn lin_static_pool_deduplicates_identical_allocations() {
    let mut pool = super::LinStaticPool::default();
    let a = pool.intern(&[1, 2, 3, 4], 4, &[]);
    let b = pool.intern(&[1, 2, 3, 4], 4, &[]);
    let c = pool.intern(&[5, 6, 7, 8], 4, &[]);
    assert_eq!(render(&[jsast::expr_stmt(a)]), "lin_static$0();");
    assert_eq!(render(&[jsast::expr_stmt(b)]), "lin_static$0();");
    assert_eq!(render(&[jsast::expr_stmt(c)]), "lin_static$1();");
    let items = pool.drain_new();
    assert_eq!(items.len(), 2);
    assert!(items[0].js.contains("__rt._ls[0]"), "{}", items[0].js);
    assert!(items[1].js.contains("__rt._ls[1]"), "{}", items[1].js);
}

#[test]
fn linear_repeat_zeroes_full_byte_width_and_loops_nonzero_elements() {
    use crate::classify::classify_program;
    use crate::ir::ByteSeed;
    use crate::ir::body::*;

    let mut types = TypeTable::default();
    let unit = TypeId(0);
    let u32_ty = TypeId(1);
    let arr40 = TypeId(2);
    let arr16 = TypeId(3);
    types.insert(unit, TypeInfo { size: 0, align: 1, is_sized: true, is_zst: true, is_indirect_js: false, kind: TypeKind::Tuple { fields: vec![] } });
    types.insert(u32_ty, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Scalar(ScalarKind::Int { bits: 32, signed: false }) });
    types.insert(arr40, TypeInfo { size: 160, align: 4, is_sized: true, is_zst: false, is_indirect_js: true, kind: TypeKind::Array { elem: u32_ty, len: 40 } });
    types.insert(arr16, TypeInfo { size: 64, align: 4, is_sized: true, is_zst: false, is_indirect_js: true, kind: TypeKind::Array { elem: u32_ty, len: 16 } });
    let bs = classify_program(&types, &[ByteSeed::ByteIntrinsic { ty: arr40 }, ByteSeed::ByteIntrinsic { ty: arr16 }]);
    assert!(bs.contains(arr40) && !bs.contains(u32_ty));

    let ir_fn = IrFn {
        arg_count: 0,
        tracks_caller: false,
        locals: vec![
            IrLocal { name: "_0".into(), ty: unit, is_param: false, bare_borrowed: false, spread_arity: None },
            IrLocal { name: "a".into(), ty: arr40, is_param: false, bare_borrowed: false, spread_arity: None },
            IrLocal { name: "b".into(), ty: arr16, is_param: false, bare_borrowed: false, spread_arity: None },
        ],
        blocks: vec![IrBlock {
            stmts: vec![
                IrStmt::Assign {
                    place: IrPlace { local: 1, projections: vec![] },
                    rvalue: IrRvalue::Repeat {
                        operand: IrOperand::Const(IrConst::Int { bits: 32, signed: false, value: 0 }),
                        elem_ty: u32_ty,
                        count: 40,
                    },
                },
                IrStmt::Assign {
                    place: IrPlace { local: 2, projections: vec![] },
                    rvalue: IrRvalue::Repeat {
                        operand: IrOperand::Const(IrConst::Int { bits: 32, signed: false, value: 7 }),
                        elem_ty: u32_ty,
                        count: 16,
                    },
                },
            ],
            term: IrTerm::Return,
        }],
    };
    let mut pool = super::LinStaticPool::default();
    let mut zombies = Vec::new();
    let stmt = super::lower_fn("test_repeat", &ir_fn, &types, &bs, &mut pool, &mut zombies);
    let js = render(&[stmt]);
    assert!(js.contains("__rt.lin_write_bytes(a,0,160)"), "got: {js}");
    assert!(js.contains("while(") && js.contains("__rt.DV.setUint32(b+"), "got: {js}");
    assert!(!js.contains("new Array(40)"), "got: {js}");
}

#[test]
fn linear_slice_to_ptr_ptr_and_dual_slot_str_ref_lower_without_handle_corruption() {
    use crate::classify::classify_program;
    use crate::ir::ByteSeed;
    use crate::ir::body::*;

    let mut types = TypeTable::default();
    let unit = TypeId(0);
    let u64_ty = TypeId(1);
    let mu_u64 = TypeId(2);
    let slice_mu = TypeId(3);
    let ptr_slice = TypeId(4);
    let ptr_u64 = TypeId(5);
    let ptr_ptr_u64 = TypeId(6);
    let str_ty = TypeId(7);
    let ref_str = TypeId(8);
    let raw_ref_str = TypeId(9);
    let ref_ref_str = TypeId(10);
    types.insert(unit, TypeInfo { size: 0, align: 1, is_sized: true, is_zst: true, is_indirect_js: false, kind: TypeKind::Tuple { fields: vec![] } });
    types.insert(u64_ty, TypeInfo { size: 8, align: 8, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Scalar(ScalarKind::Int { bits: 64, signed: false }) });
    types.insert(mu_u64, TypeInfo { size: 16, align: 8, is_sized: true, is_zst: false, is_indirect_js: true, kind: TypeKind::Struct { fields: vec![FieldLayout { name: "a".into(), ty: u64_ty, offset: 0 }, FieldLayout { name: "b".into(), ty: u64_ty, offset: 8 }], transparent_field: None, unsized_tail: None } });
    types.insert(slice_mu, TypeInfo { size: 0, align: 8, is_sized: false, is_zst: false, is_indirect_js: true, kind: TypeKind::Slice(mu_u64) });
    types.insert(ptr_slice, TypeInfo { size: 8, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: slice_mu, is_mut: true, is_raw: true } });
    types.insert(ptr_u64, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: u64_ty, is_mut: true, is_raw: true } });
    types.insert(ptr_ptr_u64, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: ptr_u64, is_mut: true, is_raw: true } });
    types.insert(str_ty, TypeInfo { size: 0, align: 1, is_sized: false, is_zst: false, is_indirect_js: false, kind: TypeKind::Str });
    types.insert(ref_str, TypeInfo { size: 8, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: str_ty, is_mut: false, is_raw: false } });
    types.insert(raw_ref_str, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: ref_str, is_mut: false, is_raw: true } });
    types.insert(ref_ref_str, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: ref_str, is_mut: false, is_raw: false } });
    let bs = classify_program(&types, &[ByteSeed::ByteIntrinsic { ty: mu_u64 }]);

    let ir_fn = IrFn {
        arg_count: 2,
        tracks_caller: false,
        locals: vec![
            IrLocal { name: "_0".into(), ty: unit, is_param: false, bare_borrowed: false, spread_arity: None },
            IrLocal { name: "s".into(), ty: ptr_slice, is_param: true, bare_borrowed: false, spread_arity: None },
            IrLocal { name: "r".into(), ty: raw_ref_str, is_param: true, bare_borrowed: false, spread_arity: None },
            IrLocal { name: "p".into(), ty: ptr_ptr_u64, is_param: false, bare_borrowed: false, spread_arity: None },
            IrLocal { name: "sr".into(), ty: ref_ref_str, is_param: false, bare_borrowed: false, spread_arity: None },
        ],
        blocks: vec![IrBlock {
            stmts: vec![
                IrStmt::Assign {
                    place: IrPlace { local: 3, projections: vec![] },
                    rvalue: IrRvalue::Cast {
                        kind: IrCastKind::PtrToPtr,
                        operand: IrOperand::Copy(IrPlace { local: 1, projections: vec![] }),
                        from_ty: ptr_slice,
                        to_ty: ptr_ptr_u64,
                    },
                },
                IrStmt::Assign {
                    place: IrPlace { local: 4, projections: vec![] },
                    rvalue: IrRvalue::Ref {
                        place: IrPlace { local: 2, projections: vec![IrPlaceElem::Deref] },
                        is_mut: false,
                    },
                },
            ],
            term: IrTerm::Return,
        }],
    };
    let mut pool = super::LinStaticPool::default();
    let mut zombies = Vec::new();
    let stmt = super::lower_fn("test_ptr_and_str", &ir_fn, &types, &bs, &mut pool, &mut zombies);
    let js = render(&[stmt]);
    assert!(js.contains("__rt.ptr_off(s)"), "got: {js}");
    assert!(!js.contains("from_handle"), "got: {js}");
    assert!(js.contains("__rt.lin_slot(r,\"str\")"), "got: {js}");
}

#[test]
fn bool_bitwise_ops_produce_strict_booleans() {
    use crate::ir::body::*;

    let mut types = TypeTable::default();
    let bool_ty = TypeId(1);
    types.insert(
        bool_ty,
        TypeInfo {
            size: 1,
            align: 1,
            is_sized: true,
            is_zst: false,
            is_indirect_js: false,
            kind: TypeKind::Scalar(ScalarKind::Bool),
        },
    );
    let bs = ByteSet::default();
    let ir_fn = IrFn {
        arg_count: 2,
        tracks_caller: false,
        locals: vec![
            IrLocal { name: "_0".into(), ty: bool_ty, is_param: false, bare_borrowed: false, spread_arity: None },
            IrLocal { name: "a".into(), ty: bool_ty, is_param: true, bare_borrowed: false, spread_arity: None },
            IrLocal { name: "b".into(), ty: bool_ty, is_param: true, bare_borrowed: false, spread_arity: None },
        ],
        blocks: vec![IrBlock {
            stmts: vec![IrStmt::Assign {
                place: IrPlace { local: 0, projections: vec![] },
                rvalue: IrRvalue::BinaryOp {
                    op: IrBinOp::BitOr,
                    lhs: IrOperand::Copy(IrPlace { local: 1, projections: vec![] }),
                    rhs: IrOperand::Copy(IrPlace { local: 2, projections: vec![] }),
                    lhs_ty: bool_ty,
                    rhs_ty: bool_ty,
                    res_ty: bool_ty,
                },
            }],
            term: IrTerm::Return,
        }],
    };
    let mut pool = super::LinStaticPool::default();
    let mut zombies = Vec::new();
    let stmt = super::lower_fn("test_bool_or", &ir_fn, &types, &bs, &mut pool, &mut zombies);
    let js = render(&[stmt]);
    assert!(js.contains("(a|b)!==0"), "got: {js}");

    let ir_disjoint = IrFn {
        arg_count: 2,
        tracks_caller: false,
        locals: ir_fn.locals.clone(),
        blocks: vec![
            IrBlock {
                stmts: vec![],
                term: IrTerm::Call {
                    callee: IrCallee::Intrinsic {
                        name: "disjoint_bitor".into(),
                        type_args: vec![bool_ty],
                    },
                    is_rust_call: false,
                    args: vec![
                        IrOperand::Copy(IrPlace { local: 1, projections: vec![] }),
                        IrOperand::Copy(IrPlace { local: 2, projections: vec![] }),
                    ],
                    dest: IrPlace { local: 0, projections: vec![] },
                    target: Some(1),
                    caller_loc: None,
                },
            },
            IrBlock { stmts: vec![], term: IrTerm::Return },
        ],
    };
    let stmt2 = super::lower_fn("test_disjoint_bool", &ir_disjoint, &types, &bs, &mut pool, &mut zombies);
    let js2 = render(&[stmt2]);
    assert!(js2.contains("(a|b)!==0"), "got: {js2}");
}

#[test]
fn ptr_to_byte_set_scalar_uses_handles_and_dual_deref() {
    use crate::classify::classify_program;
    use crate::ir::ByteSeed;
    use crate::ir::body::*;

    let mut types = TypeTable::default();
    let f32_ty = TypeId(1);
    let ref_f32 = TypeId(2);
    types.insert(
        f32_ty,
        TypeInfo {
            size: 4,
            align: 4,
            is_sized: true,
            is_zst: false,
            is_indirect_js: false,
            kind: TypeKind::Scalar(ScalarKind::Float { bits: 32 }),
        },
    );
    types.insert(
        ref_f32,
        TypeInfo {
            size: 4,
            align: 4,
            is_sized: true,
            is_zst: false,
            is_indirect_js: false,
            kind: TypeKind::Ptr { pointee: f32_ty, is_mut: false, is_raw: false },
        },
    );
    let bs = classify_program(&types, &[ByteSeed::ByteIntrinsic { ty: f32_ty }]);
    assert!(!bs.contains(f32_ty));

    let stmts = store_linear(&types, &bs, ref_f32, jsast::id("p"), jsast::id("v"));
    assert_eq!(render(&stmts), "__rt.DV.setUint32(p,__rt.handle_of(v),!0);");
    let loaded = load_linear(&types, &bs, ref_f32, jsast::id("p"));
    assert_eq!(render(&[jsast::expr_stmt(loaded)]), "__rt.from_handle_slot(__rt.DV.getUint32(p,!0),\"f32\");");

    let ir_fn = IrFn {
        arg_count: 1,
        tracks_caller: false,
        locals: vec![
            IrLocal { name: "_0".into(), ty: f32_ty, is_param: false, bare_borrowed: false, spread_arity: None },
            IrLocal { name: "r".into(), ty: ref_f32, is_param: true, bare_borrowed: false, spread_arity: None },
        ],
        blocks: vec![IrBlock {
            stmts: vec![IrStmt::Assign {
                place: IrPlace { local: 0, projections: vec![] },
                rvalue: IrRvalue::Use(IrOperand::Copy(IrPlace {
                    local: 1,
                    projections: vec![IrPlaceElem::Deref],
                })),
            }],
            term: IrTerm::Return,
        }],
    };
    let mut pool = super::LinStaticPool::default();
    let mut zombies = Vec::new();
    let stmt = super::lower_fn("test_deref_f32", &ir_fn, &types, &bs, &mut pool, &mut zombies);
    let js = render(&[stmt]);
    assert!(js.contains("Number.isInteger($t0)?__rt.DV.getFloat32($t0,!0):$t0.buf[$t0.off]"), "got: {js}");
}

#[test]
fn constant_index_on_object_slice_indexes_buf_off_and_unsize_uses_unwindow_slice() {
    use crate::ir::body::*;

    let mut types = TypeTable::default();
    let unit = TypeId(0);
    let u32_ty = TypeId(1);
    let arr1 = TypeId(2);
    let slice_u32 = TypeId(3);
    let ptr_arr1 = TypeId(4);
    let ptr_slice = TypeId(5);
    types.insert(unit, TypeInfo { size: 0, align: 1, is_sized: true, is_zst: true, is_indirect_js: false, kind: TypeKind::Tuple { fields: vec![] } });
    types.insert(u32_ty, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Scalar(ScalarKind::Int { bits: 32, signed: false }) });
    types.insert(arr1, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: true, kind: TypeKind::Array { elem: u32_ty, len: 1 } });
    types.insert(slice_u32, TypeInfo { size: 0, align: 4, is_sized: false, is_zst: false, is_indirect_js: true, kind: TypeKind::Slice(u32_ty) });
    types.insert(ptr_arr1, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: arr1, is_mut: true, is_raw: true } });
    types.insert(ptr_slice, TypeInfo { size: 8, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: slice_u32, is_mut: true, is_raw: false } });
    let bs = ByteSet::default();

    let ir_fn = IrFn {
        arg_count: 1,
        tracks_caller: false,
        locals: vec![
            IrLocal { name: "_0".into(), ty: unit, is_param: false, bare_borrowed: false, spread_arity: None },
            IrLocal { name: "a".into(), ty: ptr_arr1, is_param: true, bare_borrowed: false, spread_arity: None },
            IrLocal { name: "s".into(), ty: ptr_slice, is_param: false, bare_borrowed: false, spread_arity: None },
        ],
        blocks: vec![IrBlock {
            stmts: vec![
                IrStmt::Assign {
                    place: IrPlace { local: 2, projections: vec![] },
                    rvalue: IrRvalue::Cast {
                        kind: IrCastKind::Unsize { vtable: None },
                        operand: IrOperand::Copy(IrPlace { local: 1, projections: vec![] }),
                        from_ty: ptr_arr1,
                        to_ty: ptr_slice,
                    },
                },
                IrStmt::Assign {
                    place: IrPlace {
                        local: 2,
                        projections: vec![
                            IrPlaceElem::Deref,
                            IrPlaceElem::ConstantIndex { offset: 0, min_length: 1, from_end: false },
                        ],
                    },
                    rvalue: IrRvalue::Use(IrOperand::Const(IrConst::Int { bits: 32, signed: false, value: 99 })),
                },
            ],
            term: IrTerm::Return,
        }],
    };
    let mut pool = super::LinStaticPool::default();
    let mut zombies = Vec::new();
    let stmt = super::lower_fn("test_slice_idx", &ir_fn, &types, &bs, &mut pool, &mut zombies);
    let js = render(&[stmt]);
    assert!(js.contains("__rt.slice_slot(__rt.unwindow_slice(a,1),0,4,\"u32\")"), "got: {js}");
    assert!(js.contains("$t0.buf[$t0.off]=99"), "got: {js}");
}

#[test]
fn repr_u64_enum_and_transparent_int_casts_use_peeled_scalar_width_and_mask() {
    use crate::ir::body::*;
    use crate::ir::types::{EnumByteLayout, EnumJsRepr, FieldLayout};

    let mut types = TypeTable::default();
    let u32_ty = TypeId(0);
    let u8_ty = TypeId(1);
    let big_enum = TypeId(2);
    let wrap_u8 = TypeId(3);
    types.insert(u32_ty, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Scalar(ScalarKind::Int { bits: 32, signed: false }) });
    types.insert(u8_ty, TypeInfo { size: 1, align: 1, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Scalar(ScalarKind::Int { bits: 8, signed: false }) });
    types.insert(big_enum, TypeInfo {
        size: 8,
        align: 8,
        is_sized: true,
        is_zst: false,
        is_indirect_js: false,
        kind: TypeKind::Enum {
            js_repr: EnumJsRepr::Number,
            byte_layout: EnumByteLayout::Direct {
                tag_offset: 0,
                tag_size: 8,
                tag_signed: false,
                discriminants: vec![(0, 1), (1, 0x1_0000_0001)],
            },
            variants: vec![],
        },
    });
    types.insert(wrap_u8, TypeInfo {
        size: 1,
        align: 1,
        is_sized: true,
        is_zst: false,
        is_indirect_js: false,
        kind: TypeKind::Struct {
            fields: vec![FieldLayout { name: "_0".into(), ty: u8_ty, offset: 0 }],
            transparent_field: Some(0),
            unsized_tail: None,
        },
    });
    let bs = ByteSet::default();

    let ir_fn = IrFn {
        arg_count: 1,
        tracks_caller: false,
        locals: vec![
            IrLocal { name: "_0".into(), ty: wrap_u8, is_param: false, bare_borrowed: false, spread_arity: None },
            IrLocal { name: "e".into(), ty: big_enum, is_param: true, bare_borrowed: false, spread_arity: None },
            IrLocal { name: "mid".into(), ty: u32_ty, is_param: false, bare_borrowed: false, spread_arity: None },
        ],
        blocks: vec![IrBlock {
            stmts: vec![
                IrStmt::Assign {
                    place: IrPlace { local: 2, projections: vec![] },
                    rvalue: IrRvalue::Cast {
                        kind: IrCastKind::IntToInt,
                        operand: IrOperand::Copy(IrPlace { local: 1, projections: vec![] }),
                        from_ty: big_enum,
                        to_ty: u32_ty,
                    },
                },
                IrStmt::Assign {
                    place: IrPlace { local: 0, projections: vec![] },
                    rvalue: IrRvalue::Cast {
                        kind: IrCastKind::IntToInt,
                        operand: IrOperand::Copy(IrPlace { local: 2, projections: vec![] }),
                        from_ty: u32_ty,
                        to_ty: wrap_u8,
                    },
                },
            ],
            term: IrTerm::Return,
        }],
    };
    let mut pool = super::LinStaticPool::default();
    let mut zombies = Vec::new();
    let stmt = super::lower_fn("test_big_enum_cast", &ir_fn, &types, &bs, &mut pool, &mut zombies);
    let js = render(&[stmt]);
    assert!(js.contains("Number(BigInt.asUintN(32,e))"), "expected BigInt->u32 narrowing: {js}");
    assert!(js.contains("&255"), "expected transparent u8 mask: {js}");
}
