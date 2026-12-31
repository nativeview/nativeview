//! Address provenance, pinning, ZST stride, and move detachment unit tests for hybrid lowering.

use crate::classify::{ByteSet, classify_program};
use crate::ir::body::*;
use crate::ir::testing::{Types, assign, at, cast, copy, func};
use crate::ir::types::FieldLayout;
use crate::ir::{ByteSeed, TypeId, TypeInfo, TypeKind};

use super::tests::{bytes_of, lower};

fn assert_has(js: &str, parts: &[&str]) {
    for part in parts {
        assert!(js.contains(part), "expected `{part}` in:\n{js}");
    }
}

#[test]
fn pass7_through_pass12_address_provenance_pinning_zst_and_move_detachment() {
    let mut t = Types::default();
    let (u8_ty, u32_ty, unit) = (t.int(8, false), t.int(32, false), t.unit());
    let pair = t.record(8, &[("x", u32_ty, 0), ("y", u32_ty, 4)]);
    let tup = t.tuple(8, &[(u32_ty, 0), (u8_ty, 4)]);
    let (ptr_u8, ptr_u32, ptr_pair) = (t.ptr(u8_ty, true), t.ptr(u32_ty, true), t.ptr(pair, true));

    // P0-2 sub-case 4: unscale(*mut u8 -> *mut Pair) passes Pair leaves to __rt.unscale
    let js_unscale = lower(
        &func(ptr_pair, &[("p", ptr_u8)], &[], vec![cast(IrCastKind::PtrToPtr, (0, ptr_pair), (1, ptr_u8))]),
        &t,
        &ByteSet::default(),
    );
    assert_has(&js_unscale, &["__rt.unscale(p,8,", ",void 0,leaves$0)"]);

    // P1-1 & P1-8: struct field 0 emits fo:0, and tuple fields emit fo:0 / fo:4 with fs/fl
    let s_f0 = assign(at(0, &[]), IrRvalue::RawPtr { is_mut: false, place: at(1, &[IrPlaceElem::Field { index: 0, ty: u32_ty }]) });
    let js_sf0 = lower(&func(ptr_u32, &[("s", pair)], &[], vec![s_f0]), &t, &ByteSet::default());
    assert_has(&js_sf0, &["buf:s", "off:\"x\"", "fo:0", "fs:8"]);

    let t_f1 = assign(at(0, &[]), IrRvalue::RawPtr { is_mut: false, place: at(1, &[IrPlaceElem::Field { index: 1, ty: u8_ty }]) });
    let js_tf1 = lower(&func(ptr_u8, &[("tup", tup)], &[], vec![t_f1]), &t, &ByteSet::default());
    assert_has(&js_tf1, &["buf:tup", "off:1", "fo:4", "fs:8"]);

    // P1-7 & Pass 11 P1 #5: ByteSet from_addr / expose / addr
    let bs_pair = bytes_of(&t, pair);
    let js_lin = lower(
        &func(ptr_pair, &[("a", u32_ty)], &[], vec![cast(IrCastKind::PointerWithExposedProvenance, (0, ptr_pair), (1, u32_ty))]),
        &t,
        &bs_pair,
    );
    assert_has(&js_lin, &["__rt.lin_from_addr(a,4)"]);
    let js_exp = lower(
        &func(u32_ty, &[("p", ptr_pair)], &[], vec![cast(IrCastKind::PointerExposeProvenance, (0, u32_ty), (1, ptr_pair))]),
        &t,
        &bs_pair,
    );
    assert_has(&js_exp, &["__rt.addr(p,1)"]);
    let js_addr = lower(
        &func(u32_ty, &[("p", ptr_pair)], &[], vec![cast(IrCastKind::Address, (0, u32_ty), (1, ptr_pair))]),
        &t,
        &bs_pair,
    );
    assert_has(&js_addr, &["__rt.addr(p,1)"]);

    // Pass 8 P0-1 & P2-2: explicit `is_rc_inner` flag
    let ptr_unit = t.ptr(unit, true);
    let unsafe_cell = TypeId(201);
    t.table.insert(unsafe_cell, TypeInfo {
        size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false,
        kind: TypeKind::Struct {
            fields: vec![FieldLayout { name: "value".into(), ty: u32_ty, offset: 0 }],
            transparent_field: Some(0), unsized_tail: None, is_rc_inner: false,
        },
    });
    let cell_usize = TypeId(202);
    t.table.insert(cell_usize, TypeInfo {
        size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false,
        kind: TypeKind::Struct {
            fields: vec![FieldLayout { name: "value".into(), ty: unsafe_cell, offset: 0 }],
            transparent_field: Some(0), unsized_tail: None, is_rc_inner: false,
        },
    });
    let fake_rc_cell = t.record(8, &[("strong", cell_usize, 0), ("weak", cell_usize, 4), ("value", unit, 8)]);
    let raw_fake = assign(at(0, &[]), IrRvalue::RawPtr { is_mut: false, place: at(1, &[IrPlaceElem::Field { index: 2, ty: unit }]) });
    let js_fake = lower(&func(ptr_unit, &[("f", fake_rc_cell)], &[], vec![raw_fake]), &t, &ByteSet::default());
    assert_has(&js_fake, &["__rt._dangling(1)"]);
    assert!(!js_fake.contains("off:\"value\""), "{js_fake}");

    let real_arc = TypeId(204);
    t.table.insert(real_arc, TypeInfo {
        size: 8, align: 4, is_sized: true, is_zst: false, is_indirect_js: true,
        kind: TypeKind::Struct {
            fields: vec![
                FieldLayout { name: "strong".into(), ty: u32_ty, offset: 0 },
                FieldLayout { name: "weak".into(), ty: u32_ty, offset: 4 },
                FieldLayout { name: "data".into(), ty: unit, offset: 8 },
            ],
            transparent_field: None, unsized_tail: None, is_rc_inner: true,
        },
    });
    let raw_arc = assign(at(0, &[]), IrRvalue::RawPtr { is_mut: false, place: at(1, &[IrPlaceElem::Field { index: 2, ty: unit }]) });
    let js_arc = lower(&func(ptr_unit, &[("r", real_arc)], &[], vec![raw_arc]), &t, &ByteSet::default());
    assert_has(&js_arc, &["buf:r", "off:\"data\"", "fo:8"]);

    // Pass 8 P1-2 & P1-6: `_pin` passes parent `fl` and `scale` passes leaves for HasPtr2 -> *const u8
    let nest = t.record(12, &[("inner", pair, 0), ("z", u32_ty, 8)]);
    let raw_nested = assign(at(0, &[]), IrRvalue::RawPtr {
        is_mut: false,
        place: at(1, &[IrPlaceElem::Field { index: 0, ty: pair }, IrPlaceElem::Field { index: 1, ty: u32_ty }]),
    });
    let js_nested = lower(&func(ptr_u32, &[("n", nest)], &[], vec![raw_nested]), &t, &ByteSet::default());
    assert_has(&js_nested, &["__rt._pin(n,\"inner\",0,12,leaves$"]);

    let has_ptr = t.record(8, &[("x", u32_ty, 0), ("p", ptr_u32, 4)]);
    let ptr_has_ptr = t.ptr(has_ptr, true);
    let js_scale = lower(
        &func(ptr_u8, &[("p", ptr_has_ptr)], &[], vec![cast(IrCastKind::PtrToPtr, (0, ptr_u8), (1, ptr_has_ptr))]),
        &t,
        &ByteSet::default(),
    );
    assert_has(&js_scale, &["__rt.scale(p,8,void 0,void 0,leaves$"]);

    // Pass 12 P1-2: projected aggregate Move (*box_ptr, o.inner) detaches via __rt._own,
    // while unborrowed non-param temporaries skip redundant __rt._own wrappers.
    let mv_field = assign(at(0, &[]), IrRvalue::Use(IrOperand::Move(at(1, &[IrPlaceElem::Field { index: 0, ty: pair }]))));
    let js_mv = lower(&func(pair, &[("n", nest)], &[], vec![mv_field]), &t, &ByteSet::default());
    assert_has(&js_mv, &["__rt._own(n.inner)"]);

    let mv_tmp = assign(at(0, &[]), IrRvalue::Use(IrOperand::Move(at(1, &[IrPlaceElem::Field { index: 0, ty: pair }]))));
    let js_mv_tmp = lower(&func(pair, &[], &[("tmp", nest)], vec![mv_tmp]), &t, &ByteSet::default());
    assert!(!js_mv_tmp.contains("__rt._own"), "unborrowed non-param temp must skip _own:\n{js_mv_tmp}");

    let mv_deref = assign(at(0, &[]), IrRvalue::Use(IrOperand::Move(at(1, &[IrPlaceElem::Deref]))));
    let js_unbox = lower(&func(pair, &[("b", ptr_pair)], &[], vec![mv_deref]), &t, &ByteSet::default());
    assert_has(&js_unbox, &["__rt._own("]);

    // Pass 13 P1-4: ByteSet pointer offset_from, Eq, and Gt route through canonical helpers
    let bs_eq = assign(
        at(0, &[]),
        IrRvalue::BinaryOp {
            op: IrBinOp::Eq,
            lhs: copy(1, &[]),
            rhs: copy(2, &[]),
            lhs_ty: ptr_pair,
            rhs_ty: ptr_pair,
            res_ty: u8_ty,
        },
    );
    let js_bs_eq = lower(&func(u8_ty, &[("a", ptr_pair), ("b", ptr_pair)], &[], vec![bs_eq]), &t, &bs_pair);
    assert_has(&js_bs_eq, &["__rt.ptr_eq(a,b)"]);
    let bs_gt = assign(
        at(0, &[]),
        IrRvalue::BinaryOp {
            op: IrBinOp::Gt,
            lhs: copy(1, &[]),
            rhs: copy(2, &[]),
            lhs_ty: ptr_pair,
            rhs_ty: ptr_pair,
            res_ty: u8_ty,
        },
    );
    let js_bs_gt = lower(&func(u8_ty, &[("a", ptr_pair), ("b", ptr_pair)], &[], vec![bs_gt]), &t, &bs_pair);
    assert_has(&js_bs_gt, &["__rt.ptr_cmp(a,b)>0"]);

    // Pass 13 P1-9: whole-local Move(s) detaches via __rt._own when s was borrowed via &mut s
    let borrow_s = assign(at(2, &[]), IrRvalue::Ref { is_mut: true, place: at(1, &[]) });
    let move_s = assign(at(0, &[]), IrRvalue::Use(IrOperand::Move(at(1, &[]))));
    let js_mv_borrowed = lower(
        &func(pair, &[], &[("s", pair), ("r", ptr_pair)], vec![borrow_s, move_s]),
        &t,
        &ByteSet::default(),
    );
    assert_has(&js_mv_borrowed, &["__rt._own(s)"]);

    // P2-2: hybrid linear ZST array indexing and pointer Offset use stride 0, not 1
    let a16 = TypeId(203);
    t.table.insert(a16, TypeInfo { size: 0, align: 16, is_sized: true, is_zst: true, is_indirect_js: false, kind: TypeKind::Zst });
    let zarr = t.array(a16, 4);
    let ptr_a16 = t.ptr(a16, true);
    let bs_zst = classify_program(
        &t.table,
        &[ByteSeed::ByteIntrinsic { ty: a16 }, ByteSeed::ByteIntrinsic { ty: zarr }],
    );
    let idx_stmt = assign(at(0, &[]), IrRvalue::RawPtr { is_mut: false, place: at(1, &[IrPlaceElem::Index { local: 2 }]) });
    let js_idx = lower(&func(ptr_a16, &[("arr", zarr), ("i", u32_ty)], &[], vec![idx_stmt]), &t, &bs_zst);
    assert!(!js_idx.contains("+i"), "linear ZST index must use stride 0: {js_idx}");
    let off_stmt = assign(
        at(0, &[]),
        IrRvalue::BinaryOp {
            op: IrBinOp::Offset,
            lhs: copy(1, &[]),
            rhs: copy(2, &[]),
            lhs_ty: ptr_a16,
            rhs_ty: u32_ty,
            res_ty: ptr_a16,
        },
    );
    let js_off = lower(&func(ptr_a16, &[("p", ptr_a16), ("n", u32_ty)], &[], vec![off_stmt]), &t, &bs_zst);
    assert!(!js_off.contains("+n"), "linear ZST offset must use stride 0: {js_off}");

    // Pass 14 P1-4: raw-pointer deref field projections pin both the outer `*mut` slot via
    // `__rt.made(..., fs)` and interior struct/enum fields via `__rt._pin` / `__rt._pin_made`.
    let pay_enum = t.add(16, true, TypeKind::Enum {
        js_repr: crate::ir::types::EnumJsRepr::Tag { fieldless: false },
        discr: crate::ir::testing::ISIZE,
        byte_layout: crate::ir::types::EnumByteLayout::Direct {
            tag_offset: 0,
            tag_size: 4,
            tag_signed: false,
        },
        variants: crate::ir::testing::variants(&[("One", &[("_0", u32_ty, 8)]), ("Two", &[])]),
    });
    let wrap_enum = t.record(24, &[("a", u32_ty, 0), ("e", pay_enum, 8)]);
    let ptr_mut_wrap = t.ptr(wrap_enum, true);
    let ref_enum_payload = assign(
        at(0, &[]),
        IrRvalue::Ref {
            is_mut: true,
            place: at(1, &[
                IrPlaceElem::Deref,
                IrPlaceElem::Field { index: 1, ty: pay_enum },
                IrPlaceElem::Downcast { variant: 0 },
                IrPlaceElem::Field { index: 0, ty: u32_ty },
            ]),
        },
    );
    let js_raw_enum = lower(
        &func(ptr_u32, &[("p", ptr_mut_wrap)], &[], vec![ref_enum_payload]),
        &t,
        &ByteSet::default(),
    );
    assert_has(&js_raw_enum, &["__rt.made(p,void 0,24)", "__rt._pin(__rt.made(p,void 0,24),\"e\",8,24,leaves$"]);

    let ptr_mut_nest = t.ptr(nest, true);
    let ref_nested_raw = assign(
        at(0, &[]),
        IrRvalue::RawPtr {
            is_mut: true,
            place: at(1, &[
                IrPlaceElem::Deref,
                IrPlaceElem::Field { index: 0, ty: pair },
                IrPlaceElem::Field { index: 1, ty: u32_ty },
            ]),
        },
    );
    let js_raw_nest = lower(
        &func(ptr_u32, &[("p", ptr_mut_nest)], &[], vec![ref_nested_raw]),
        &t,
        &ByteSet::default(),
    );
    assert_has(&js_raw_nest, &["__rt._pin_made(__rt.made(p,void 0,12),\"inner\",void 0,0,12,leaves$"]);

    // `MaybeUninit<Pair>` has `is_indirect_js: false` (references to it are `{buf,off}` slots so
    // uninitialized elements can be written via `MaybeUninit::write`). Neither `&raw mut slots[i].value`
    // nor `&mut (*raw_slots)[i]` may wrap the slot read in `__rt.box(__rt._pin(...))`.
    let mu_pair = TypeId(210);
    t.table.insert(mu_pair, TypeInfo {
        size: 8, align: 4, is_sized: true, is_zst: false, is_indirect_js: false,
        kind: TypeKind::Union {
            fields: vec![FieldLayout { name: "value".into(), ty: pair, offset: 0 }],
            transparent_field: Some(0),
        },
    });
    let mu_slice = t.slice(mu_pair);
    let raw_mu_slice = t.ptr(mu_slice, true);
    let ref_mu_elem = assign(
        at(0, &[]),
        IrRvalue::Ref {
            is_mut: true,
            place: at(1, &[IrPlaceElem::Deref, IrPlaceElem::Index { local: 2 }]),
        },
    );
    let js_mu_ref = lower(
        &func(ptr_pair, &[("slots", raw_mu_slice), ("i", u32_ty)], &[], vec![ref_mu_elem]),
        &t,
        &ByteSet::default(),
    );
    assert!(!js_mu_ref.contains("__rt.box("), "&mut (*slots)[i] on MaybeUninit must stay {{buf,off}}:\n{js_mu_ref}");
    assert!(!js_mu_ref.contains("__rt._pin("), "&mut (*slots)[i] on MaybeUninit must not pin:\n{js_mu_ref}");
    let raw_mu_slot = assign(
        at(0, &[]),
        IrRvalue::RawPtr {
            is_mut: true,
            place: at(1, &[
                IrPlaceElem::Deref,
                IrPlaceElem::Index { local: 2 },
                IrPlaceElem::Field { index: 0, ty: pair },
            ]),
        },
    );
    let js_mu_slot = lower(
        &func(ptr_pair, &[("slots", raw_mu_slice), ("i", u32_ty)], &[], vec![raw_mu_slot]),
        &t,
        &ByteSet::default(),
    );
    assert!(!js_mu_slot.contains("__rt.box("), "MaybeUninit slot must stay {{buf,off}}:\n{js_mu_slot}");
    assert!(!js_mu_slot.contains("__rt._pin("), "MaybeUninit slot must not pin leaf:\n{js_mu_slot}");
}
