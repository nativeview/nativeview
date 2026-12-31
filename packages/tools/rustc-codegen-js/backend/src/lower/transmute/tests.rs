use crate::classify::{ByteSet, classify_program};
use crate::ir::body::*;
use crate::ir::testing::{Types, assign, at, cast, copy, func};
use crate::ir::types::ScalarKind;
use crate::ir::{ByteSeed, TypeId, TypeKind};
use crate::lower::tests::lower;

#[test]
fn byte_ptr_to_object_u32_ptr_calls_unscale_and_a_slice_moves_to_linear_memory_for_an_array() {
    let mut t = Types::default();
    let (u8_ty, u32_ty) = (t.int(8, false), t.int(32, false));
    let (bytes, words) = (t.ptr(u8_ty, true), t.ptr(u32_ty, true));
    let (slice, array) = (t.slice(u32_ty), t.array(u32_ty, 7));
    let (slice_ref, array_ref) = (t.ptr(slice, false), t.ptr(array, false));
    let bs = classify_program(&t.table, &[
        ByteSeed::ByteIntrinsic { ty: u8_ty },
        ByteSeed::PtrCast { from: slice, to: array },
    ]);

    let to_words = cast(IrCastKind::PtrToPtr, (0, words), (1, bytes));
    let js = lower(&func(words, &[("p", bytes)], &[], vec![to_words]), &t, &bs);
    assert!(js.contains("__rt.unscale(p,4,()=>0,\"u32\")"), "expected unscale, got: {js}");

    let to_array = cast(IrCastKind::PtrToPtr, (0, array_ref), (1, slice_ref));
    let js = lower(&func(array_ref, &[("s", slice_ref)], &[], vec![to_array]), &t, &bs);
    assert!(js.contains("__rt.to_linear(__rt.slice_ptr(s,\"u32\"),4,\"u32\")"), "got: {js}");
    assert!(!js.contains("sp_"), "the elements outlive this function: {js}");
}

#[test]
fn niche_scalar_to_object_enum_transmute_decodes_tag_without_sp_alloc() {
    let mut t = Types::default();
    let u64_ty = t.int(64, false);
    let nonzero = TypeId(100);
    t.transparent(nonzero, u64_ty);
    let option = t.option(nonzero, 0);
    let transmute = cast(IrCastKind::Transmute, (0, option), (1, u64_ty));
    let ir_fn = func(option, &[("x", u64_ty)], &[], vec![transmute]);
    let js = lower(&ir_fn, &t, &ByteSet::default());
    assert!(js.contains("TAG:\"None\"") && js.contains("TAG:\"Some\""), "got: {js}");
    assert!(!js.contains("sp_alloc"), "expected zero sp_alloc, got: {js}");
}

#[test]
fn raw_dyn_tail_preserves_the_allocation_and_vtable_in_hybrid_lowering() {
    let mut t = Types::default();
    let word = t.int(32, false);
    let meta = t.ptr(word, true);
    let object = t.add(0, true, TypeKind::DynTrait);
    let header = t.record(8, &[("header", word, 0), ("tail", object, 8)]);
    let (wide, thin) = (t.ptr(header, true), t.ptr(word, true));
    let build = IrRvalue::Aggregate {
        kind: IrAggregateKind::RawPtr,
        operands: vec![copy(1, &[]), copy(2, &[])],
        ty: wide,
    };
    let ir = func(wide, &[("p", thin), ("vt", meta)], &[], vec![assign(at(0, &[]), build)]);
    let js = lower(&ir, &t, &ByteSet::default());
    assert!(js.contains("__rt.dyn_tail(p,vt,8,4)"), "{js}");
    assert!(!js.contains("sp_alloc"), "{js}");
}

/// The word of a pointer is its address to a type that holds no pointer, and a handle otherwise.
#[test]
fn a_pointer_is_its_address_to_whoever_holds_no_pointer() {
    let mut t = Types::default();
    let (word, float) = (t.int(32, false), t.scalar(4, ScalarKind::Float { bits: 32 }));
    let signed = t.int(32, true);
    let ptr = t.ptr(word, true);
    let option = t.option(word, 0);
    let halves = {
        let half = t.int(16, false);
        t.record(4, &[("a", half, 0), ("b", half, 2)])
    };
    let holder = t.record(4, &[("p", ptr, 0)]);
    let object = t.record(8, &[("a", word, 0), ("b", float, 4)]);
    let (object_ptr, object_ref) = (t.ptr(object, true), t.ptr(object, false));
    let bytes = classify_program(&t.table, &[ByteSeed::ByteIntrinsic { ty: halves }]);
    let made_by = |kind, from, to| {
        let stmt = cast(kind, (0, to), (1, from));
        lower(&func(to, &[("x", from)], &[], vec![stmt]), &t, &bytes)
    };
    let transmuted = |from, to| made_by(IrCastKind::Transmute, from, to);
    let has = |js: String, part: &str| assert!(js.contains(part), "no `{part}` in: {js}");
    let address = "__rt.expose(x,4,\"u32\")";
    has(transmuted(ptr, word), &format!("return {address}"));
    has(transmuted(ptr, signed), &format!("return {address}|0"));
    has(transmuted(ptr, float), &format!("return __rt.u32_f32({address})"));
    has(transmuted(ptr, option), &format!("$t0={address}"));
    has(transmuted(ptr, halves), &format!("setUint32($t0,{address},!0)"));
    assert!(!transmuted(ptr, holder).contains(address));
    // `ptr.addr()` does not lead back.
    has(made_by(IrCastKind::Address, ptr, word), "return __rt.addr(x,4)");

    let named = |word: &str| format!("__rt.from_addr(__rt.from_handle({word}),4,\"u32\")");
    has(transmuted(word, ptr), &named("x>>>0"));
    has(transmuted(signed, ptr), &named("x>>>0"));
    has(transmuted(float, ptr), &named("__rt.f32_u32(x)>>>0"));
    has(transmuted(halves, ptr), &named("__rt.DV.getUint32(x,!0)"));
    has(transmuted(option, ptr), "__rt.from_handle(__rt.DV.getUint32(");
    assert!(!transmuted(holder, ptr).contains("from_addr"));
    // A reference to an object is the object, passing hoisted target leaves to `from_addr`.
    let obj_ptr_js = transmuted(word, object_ptr);
    assert!(obj_ptr_js.contains("return __rt.from_addr(__rt.from_handle(x>>>0),8,void 0,leaves$"), "{obj_ptr_js}");
    let obj_ref_js = transmuted(word, object_ref);
    assert!(obj_ref_js.contains("return __rt.tail_rec(__rt.from_addr(__rt.from_handle(x>>>0),8,void 0,leaves$"), "{obj_ref_js}");
}

#[test]
fn hybrid_zst_indexing_subslice_unsize_and_field_offsets() {
    let mut t = Types::default();
    let unit = t.unit();
    let word = t.int(32, false);
    let zst_arr = t.array(unit, 4);
    let zst_sub = t.array(unit, 2);
    let zst_slice = t.slice(unit);
    let zst_slice_ref = t.ptr(zst_slice, false);
    let zst_arr_ref = t.ptr(zst_arr, false);
    let zst_ptr = t.ptr(unit, true);

    // P3-1: ZST array-to-slice unsizing emits one `_dangling` call and `off:0`.
    let unsize = cast(IrCastKind::Unsize { vtable: None }, (0, zst_slice_ref), (1, zst_arr_ref));
    let js = lower(&func(zst_slice_ref, &[("a", zst_arr_ref)], &[], vec![unsize]), &t, &ByteSet::default());
    assert_eq!(js.matches("_dangling").count(), 1, "expected single _dangling call: {js}");
    assert!(js.contains("off:0"), "expected literal off:0: {js}");

    // P1-4: ZST slice Subslice passes stride=0 to `__rt.subslice`.
    let sub_slice = assign(
        at(0, &[]),
        IrRvalue::Ref {
            is_mut: false,
            place: at(1, &[IrPlaceElem::Deref, IrPlaceElem::Subslice { from: 1, to: 1, from_end: true, ty: zst_slice }]),
        },
    );
    let js = lower(&func(zst_slice_ref, &[("s", zst_slice_ref)], &[], vec![sub_slice]), &t, &ByteSet::default());
    assert!(js.contains("__rt.subslice(s,1,1,!0,0)"), "expected stride=0 subslice: {js}");

    // P1-4: ZST array Subslice does not emit window_slot on undefined.
    let sub_arr = assign(
        at(0, &[]),
        IrRvalue::RawPtr {
            is_mut: false,
            place: at(1, &[IrPlaceElem::Subslice { from: 1, to: 1, from_end: true, ty: zst_sub }]),
        },
    );
    let js = lower(&func(t.ptr(zst_sub, true), &[("a", zst_arr)], &[], vec![sub_arr]), &t, &ByteSet::default());
    assert!(!js.contains("w:2"), "ZST array subslice must not build window_slot: {js}");
    assert!(js.contains("__rt._dangling(1)"), "expected dangling pointer: {js}");

    // P2-2: ZST ConstantIndex on DualSlotPtr yields dangling pointer, not undefined[1].
    let arr_raw = t.ptr(zst_arr, true);
    let const_idx = assign(
        at(0, &[]),
        IrRvalue::RawPtr {
            is_mut: false,
            place: at(1, &[IrPlaceElem::Deref, IrPlaceElem::ConstantIndex { offset: 1, from_end: false }]),
        },
    );
    let js = lower(&func(zst_ptr, &[("p", arr_raw)], &[], vec![const_idx]), &t, &ByteSet::default());
    assert!(js.contains("__rt._dangling(1)"), "expected dangling on ZST ConstantIndex: {js}");

    // P1-1 / P1-2: Field raw pointers always emit `fo` byte offset (including `fo:0`).
    let pair = t.record(8, &[("x", word, 0), ("y", word, 4)]);
    let pair_ref = t.ptr(pair, false);
    let word_ptr = t.ptr(word, true);
    let raw_x = assign(at(0, &[]), IrRvalue::RawPtr {
        is_mut: false,
        place: at(1, &[IrPlaceElem::Deref, IrPlaceElem::Field { index: 0, ty: word }]),
    });
    let js_x = lower(&func(word_ptr, &[("s", pair_ref)], &[], vec![raw_x]), &t, &ByteSet::default());
    assert!(js_x.contains("fo:0"), "offset 0 should emit fo:0: {js_x}");
    let raw_y = assign(at(0, &[]), IrRvalue::RawPtr {
        is_mut: false,
        place: at(1, &[IrPlaceElem::Deref, IrPlaceElem::Field { index: 1, ty: word }]),
    });
    let js_y = lower(&func(word_ptr, &[("s", pair_ref)], &[], vec![raw_y]), &t, &ByteSet::default());
    assert!(js_y.contains("fo:4"), "offset 4 should emit fo:4: {js_y}");
}
