use std::collections::BTreeSet;

use crate::classify::{ByteSet, classify_program};
use crate::ir::body::*;
use crate::ir::testing::{Types, assign, at, cast, copy, func, int};
use crate::ir::types::{FieldLayout, ScalarKind};
use crate::ir::{ByteSeed, TypeId, TypeInfo, TypeKind};
use crate::jsast::{self, Expr, Stmt, Style};

use super::consts::{Constants, Mem};
use super::mem::{load_linear, store_linear};
use super::operand::{closure_once_wrapper, variant_tag};

fn render(stmts: &[Stmt]) -> String {
    jsast::program_to_string_styled(stmts, Style::Compact).trim().to_owned()
}

fn render_expr(expr: Expr) -> String {
    render(&[jsast::expr_stmt(expr)])
}

/// The JavaScript of `ir` as a function `f`.
pub(super) fn lower(ir: &IrFn, t: &Types, bs: &ByteSet) -> String {
    let mut pool = super::LinStaticPool::default();
    let mut zombies = Vec::new();
    let js = render(&[super::lower_fn("f", ir, &t.table, bs, &mut pool, &mut zombies)]);
    assert!(zombies.is_empty(), "{zombies:?}");
    js
}

/// The classification once somebody looked at the bytes of `ty`.
fn bytes_of(t: &Types, ty: TypeId) -> ByteSet {
    classify_program(&t.table, &[ByteSeed::ByteIntrinsic { ty }])
}

#[track_caller]
fn assert_has(js: &str, parts: &[&str]) {
    for part in parts {
        assert!(js.contains(part), "no `{part}` in: {js}");
    }
}

#[test]
fn signed_enum_number_uses_signed_scalar_and_negative_discriminant() {
    let mut t = Types::default();
    let ty = t.number(8, true, &[-2, 1]);
    let of = t.table.get(ty).and_then(|info| info.kind.tagged()).expect("an enum");
    assert_eq!(render_expr(variant_tag(of, 0)), "-2;");

    let bs = ByteSet::default();
    let loaded = load_linear(&t.table, &bs, ty, jsast::id("p"));
    assert_eq!(render_expr(loaded), "__rt.DV.getInt8(p);");
    let stored = store_linear(&t.table, &bs, ty, jsast::id("p"), jsast::id("v"));
    assert_eq!(render(&stored), "__rt.DV.setInt8(p,v);");
    let mem = Mem { bytes: &[(-2i8) as u8], unwritten: &[], relocs: &[], align: 1 };
    let decoded = Constants::new(&t.table, &bs, None).build(ty, mem);
    assert_eq!(render_expr(decoded), "-2;");
}

#[test]
fn store_linear_unpacks_object_model_composites_without_lin_copy() {
    let mut t = Types::default();
    let u32_ty = t.int(32, false);
    let pair = t.record(8, &[("a", u32_ty, 0), ("b", u32_ty, 4)]);
    let array = t.array(u32_ty, 3);
    let bs = ByteSet::default();

    let js = render(&store_linear(&t.table, &bs, pair, jsast::id("dst"), jsast::id("val")));
    assert!(!js.contains("lin_copy"), "expected field-wise store, got: {js}");
    assert_has(&js, &["setUint32($a0,$v0.a", "setUint32($a0+4,$v0.b"]);

    let js = render(&store_linear(&t.table, &bs, array, jsast::id("dst"), jsast::id("arr")));
    assert!(!js.contains("lin_copy"), "expected element-wise loop, got: {js}");
    assert_has(&js, &["while($i0<3)"]);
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
    assert_eq!(
        render(&[stmt]),
        "(...$a)=>core$ops$function$FnOnce$call_once$h1234(void 0,...$a);"
    );
}

#[test]
fn store_linear_skips_undefined_for_uninit_bigint_scalars() {
    let mut t = Types::default();
    let u64_ty = t.int(64, false);
    let bs = ByteSet::default();
    let stmts = store_linear(&t.table, &bs, u64_ty, jsast::id("out"), jsast::undefined());
    assert!(stmts.is_empty(), "expected no-op for uninit u64 store, got: {}", render(&stmts));
}

#[test]
fn lin_static_pool_deduplicates_identical_allocations() {
    let mut pool = super::LinStaticPool::default();
    let a = pool.intern(&[1, 2, 3, 4], 4, &[]);
    let b = pool.intern(&[1, 2, 3, 4], 4, &[]);
    let c = pool.intern(&[5, 6, 7, 8], 4, &[]);
    assert_eq!(render_expr(a), "lin_static$0();");
    assert_eq!(render_expr(b), "lin_static$0();");
    assert_eq!(render_expr(c), "lin_static$1();");
    let items = pool.drain_new();
    assert_eq!(items.len(), 2);
    assert_has(&items[0].js, &["__rt._ls[0]"]);
    assert_has(&items[1].js, &["__rt._ls[1]"]);
}

#[test]
fn linear_repeat_zeroes_full_byte_width_and_loops_nonzero_elements() {
    let mut t = Types::default();
    let unit = t.unit();
    let u32_ty = t.int(32, false);
    let (long, short) = (t.array(u32_ty, 40), t.array(u32_ty, 16));
    let seeds = [ByteSeed::ByteIntrinsic { ty: long }, ByteSeed::ByteIntrinsic { ty: short }];
    let bs = classify_program(&t.table, &seeds);
    assert!(bs.contains(long) && !bs.contains(u32_ty));

    let repeat = |local, value, count| {
        let rvalue = IrRvalue::Repeat { operand: int(32, value), elem_ty: u32_ty, count };
        assign(at(local, &[]), rvalue)
    };
    let stmts = vec![repeat(1, 0, 40), repeat(2, 7, 16)];
    let js = lower(&func(unit, &[], &[("a", long), ("b", short)], stmts), &t, &bs);
    assert_has(&js, &["__rt.lin_write_bytes(a,0,160)", "while(", "__rt.DV.setUint32(b+"]);
    assert!(!js.contains("new Array(40)"), "got: {js}");
}

#[test]
fn a_pointer_to_a_linear_scalar_becomes_a_slot_that_knows_its_type() {
    let mut t = Types::default();
    let unit = t.unit();
    let u64_ty = t.int(64, false);
    let pair = t.record(16, &[("a", u64_ty, 0), ("b", u64_ty, 8)]);
    let pairs = t.slice(pair);
    let (pair_ptr, pairs_ptr) = (t.ptr(pair, true), t.ptr(pairs, true));
    let u64_ptr = t.ptr(u64_ty, true);
    let u64_ptr_ptr = t.ptr(u64_ptr, true);
    let text = t.add(0, false, TypeKind::Str);
    let text_ref = t.ptr(text, false);
    let (text_ptr, text_ref_ref) = (t.ptr(text_ref, true), t.ptr(text_ref, false));
    let bs = bytes_of(&t, pair);

    let field = IrPlaceElem::Field { index: 1, ty: u64_ty };
    let js = lower(
        &func(
            unit,
            &[("s", pairs_ptr), ("r", text_ptr), ("w", pair_ptr)],
            &[("p", u64_ptr_ptr), ("sr", text_ref_ref), ("n", u64_ptr)],
            vec![
                cast(IrCastKind::PtrToPtr, (4, u64_ptr_ptr), (1, pairs_ptr)),
                assign(at(5, &[]), IrRvalue::Ref {
                    place: at(2, &[IrPlaceElem::Deref]),
                    is_mut: false,
                }),
                assign(at(6, &[]), IrRvalue::RawPtr {
                    place: at(3, &[IrPlaceElem::Deref, field]),
                    is_mut: true,
                }),
            ],
        ),
        &t,
        &bs,
    );
    assert_has(&js, &[
        "__rt.lin_slot(__rt.ptr_off(s),\"*u64\")",
        "__rt.lin_slot($t0,\"str\")",
        "__rt.lin_slot(w+8,\"u64\")",
    ]);
    assert!(!js.contains("from_handle"), "got: {js}");
}

#[test]
fn bool_bitwise_ops_produce_strict_booleans() {
    let mut t = Types::default();
    let flag = t.scalar(1, ScalarKind::Bool);
    let bs = ByteSet::default();
    let params = [("a", flag), ("b", flag)];
    let or = IrRvalue::BinaryOp {
        op: IrBinOp::BitOr,
        lhs: copy(1, &[]),
        rhs: copy(2, &[]),
        lhs_ty: flag,
        rhs_ty: flag,
        res_ty: flag,
    };
    let js = lower(&func(flag, &params, &[], vec![assign(at(0, &[]), or)]), &t, &bs);
    assert_has(&js, &["a||b"]);

    let disjoint = intrinsic("disjoint_bitor", None, flag, flag, &params);
    assert_has(&lower(&disjoint, &t, &bs), &["a||b"]);
}

/// A function that returns what the intrinsic `name` makes of its parameters.
fn intrinsic(
    name: &str,
    body: Option<&str>,
    ty: TypeId,
    ret: TypeId,
    params: &[(&str, TypeId)],
) -> IrFn {
    let mut ir = func(ret, params, &[], vec![]);
    let call = IrTerm::Call {
        callee: IrCallee::Intrinsic {
            name: name.to_owned(),
            type_args: vec![ty],
            body: body.map(|body| crate::item::JsName::new(body.to_owned())),
        },
        is_rust_call: false,
        args: (1..=params.len() as u32).map(|local| copy(local, &[])).collect(),
        dest: at(0, &[]),
        target: Some(1),
        caller_loc: None,
    };
    ir.blocks.insert(0, IrBlock { stmts: vec![], term: call });
    ir
}

#[test]
fn an_intrinsic_on_memory_names_its_operands_in_its_own_order() {
    let mut t = Types::default();
    let (unit, word, long) = (t.unit(), t.int(32, false), t.int(64, false));
    let pair = t.record(16, &[("a", long, 0), ("b", long, 8)]);
    let bs = bytes_of(&t, pair);
    let mut moved = |name, pointee| {
        let ptr = t.ptr(pointee, true);
        let params = [("p", ptr), ("q", ptr), ("n", word)];
        lower(&intrinsic(name, None, pointee, unit, &params), &t, &bs)
    };
    assert_has(&moved("copy", long), &["__rt.copy(q,p,n,void 0,\"u64\")"]);
    assert_has(&moved("volatile_copy_memory", long), &["__rt.copy(p,q,n,void 0,\"u64\")"]);
    let apart = moved("volatile_copy_nonoverlapping_memory", long);
    assert_has(&apart, &["__rt.copy_nonoverlapping(p,q,n,void 0,\"u64\")"]);
    assert_has(&moved("volatile_copy_memory", pair), &["__rt.lin_copy(p,q,n*16)"]);

    let (word_ptr, pair_ptr, void) = (t.ptr(word, true), t.ptr(pair, true), t.ptr(unit, true));
    let mask = |pointee, ptr| {
        lower(&intrinsic("ptr_mask", None, pointee, ptr, &[("p", ptr), ("m", word)]), &t, &bs)
    };
    assert_has(&mask(pair, pair_ptr), &["return(p&m)>>>0"]);
    assert_has(&mask(unit, void), &["return __rt.mask(__rt.recast(p,void 0,\"u8\"),m)"]);
    assert_has(&mask(word, word_ptr), &[
        "__rt.unscale(__rt.mask(__rt.scale(p,4,\"u32\"),m),4,()=>0,\"u32\")",
    ]);
    for (name, slot) in [("vtable_size", 1), ("vtable_align", 2)] {
        let js = lower(&intrinsic(name, None, unit, word, &[("vtable", void)]), &t, &bs);
        assert_has(&js, &[&format!("return vtable[{slot}]")]);
    }
}

/// What such a body returns in linear memory is on the stack of the caller, like after any call.
#[test]
fn an_intrinsic_without_a_lowering_is_a_call_of_its_body() {
    let mut t = Types::default();
    let word = t.int(32, false);
    let pair = t.record(8, &[("a", word, 0), ("b", word, 4)]);
    let bs = bytes_of(&t, pair);
    let mut ir = intrinsic("new_in_core", Some("new_in_core$body"), word, word, &[("a", word)]);
    assert_has(&lower(&ir, &t, &bs), &["return new_in_core$body(a)"]);

    ir.locals.push(IrLocal { ty: pair, ..ir.locals[1].clone() });
    let IrTerm::Call { dest, .. } = &mut ir.blocks[0].term else { unreachable!() };
    *dest = at(2, &[]);
    let js = lower(&ir, &t, &bs);
    assert_has(&js, &["$sp=__rt.sp", "new_in_core$body(a)", "__rt.sp_restore($sp)"]);

    let mut pool = super::LinStaticPool::default();
    let mut zombies = Vec::new();
    let ir = intrinsic("new_in_core", None, word, word, &[("a", word)]);
    super::lower_fn("f", &ir, &t.table, &bs, &mut pool, &mut zombies);
    let messages: Vec<_> = zombies.iter().map(|zombie| zombie.message.as_str()).collect();
    assert_eq!(messages, ["the intrinsic `new_in_core` is not supported by rustc_codegen_js"]);
}

#[test]
fn ptr_to_byte_set_scalar_uses_handles_and_dual_deref() {
    let mut t = Types::default();
    let f32_ty = t.scalar(4, ScalarKind::Float { bits: 32 });
    let f32_ref = t.ptr(f32_ty, false);
    let bs = bytes_of(&t, f32_ty);
    assert!(!bs.contains(f32_ty));

    let stored = store_linear(&t.table, &bs, f32_ref, jsast::id("p"), jsast::id("v"));
    assert_eq!(render(&stored), "__rt.DV.setUint32(p,__rt.handle_of(v),!0);");
    let loaded = load_linear(&t.table, &bs, f32_ref, jsast::id("p"));
    assert_eq!(render_expr(loaded), "__rt.from_handle_slot(__rt.DV.getUint32(p,!0),\"f32\");");

    let read = assign(at(0, &[]), IrRvalue::Use(copy(1, &[IrPlaceElem::Deref])));
    let js = lower(&func(f32_ty, &[("r", f32_ref)], &[], vec![read]), &t, &bs);
    assert_has(&js, &["Number.isInteger($t0)?__rt.DV.getFloat32($t0,!0):$t0.buf[$t0.off]"]);
}

#[test]
fn constant_index_on_object_slice_indexes_buf_off_and_unsize_uses_unwindow_slice() {
    let mut t = Types::default();
    let unit = t.unit();
    let u32_ty = t.int(32, false);
    let (one, many) = (t.array(u32_ty, 1), t.slice(u32_ty));
    let (one_ptr, many_ptr) = (t.ptr(one, true), t.ptr(many, true));
    let first = IrPlaceElem::ConstantIndex { offset: 0, from_end: false };
    let ir = func(unit, &[("a", one_ptr)], &[("s", many_ptr)], vec![
        cast(IrCastKind::Unsize { vtable: None }, (2, many_ptr), (1, one_ptr)),
        assign(at(2, &[IrPlaceElem::Deref, first]), IrRvalue::Use(int(32, 99))),
    ]);
    let js = lower(&ir, &t, &ByteSet::default());
    assert_has(&js, &[
        "__rt.slice_slot(__rt.unwindow_slice(a,1,4,\"u32\"),0,4,\"u32\")",
        "$t0.buf[$t0.off]=99",
    ]);
}

/// `(*p)[offset]`, counted from the front or the back.
fn element(offset: u64, from_end: bool) -> [IrPlaceElem; 2] {
    [IrPlaceElem::Deref, IrPlaceElem::ConstantIndex { offset, from_end }]
}

#[test]
fn an_index_from_the_end_counts_back_from_the_length() {
    let mut t = Types::default();
    let u32_ty = t.int(32, false);
    let pair = t.record(8, &[("a", u32_ty, 0), ("b", u32_ty, 4)]);
    let pairs = t.slice(pair);
    let pairs_ref = t.ptr(pairs, false);
    let bs = bytes_of(&t, pair);

    let second = [IrPlaceElem::Field { index: 1, ty: u32_ty }];
    let read = |ty, offset, from_end| {
        let place = [element(offset, from_end).as_slice(), &second].concat();
        let stmt = assign(at(0, &[]), IrRvalue::Use(copy(1, &place)));
        lower(&func(u32_ty, &[("s", ty)], &[], vec![stmt]), &t, &bs)
    };
    assert_has(&read(pairs_ref, 1, true), &["($t0.len-1)*8+4"]);
    assert_has(&read(pairs_ref, 3, true), &["($t0.len-3)*8+4"]);
    assert!(!read(pairs_ref, 1, false).contains("len"));

    // The object model counts the same way.
    let object = ByteSet::default();
    let stmt = assign(at(0, &[]), IrRvalue::Use(copy(1, &element(1, true))));
    let numbers = t.slice(u32_ty);
    let numbers_ref = t.ptr(numbers, false);
    let js = lower(&func(u32_ty, &[("s", numbers_ref)], &[], vec![stmt]), &t, &object);
    assert_has(&js, &["$t0.len-1"]);
}

#[test]
fn a_copy_names_the_elements_it_moves() {
    let mut t = Types::default();
    let unit = t.unit();
    let u64_ty = t.int(64, false);
    let (u8_ty, text) = (t.int(8, false), t.add(0, false, TypeKind::Str));
    let text_ref = t.ptr(text, false);
    let pair = t.record(16, &[("a", u64_ty, 0), ("b", u64_ty, 8)]);
    let bs = bytes_of(&t, pair);
    let mut copied = |pointee| {
        let ptr = t.ptr(pointee, true);
        let stmt = IrStmt::CopyNonOverlapping {
            src: copy(1, &[]),
            dst: copy(2, &[]),
            count: int(32, 3),
            pointee,
        };
        lower(&func(unit, &[("p", ptr), ("q", ptr)], &[], vec![stmt]), &t, &bs)
    };
    // A kind says how large its elements are. Bytes are the default, and an aggregate has a size.
    assert_has(&copied(u64_ty), &["__rt.copy_nonoverlapping(q,p,3,void 0,\"u64\")"]);
    assert_has(&copied(text_ref), &["__rt.copy_nonoverlapping(q,p,3,void 0,\"str\")"]);
    assert_has(&copied(u8_ty), &["__rt.copy_nonoverlapping(q,p,3)"]);
    assert_has(&copied(pair), &["__rt.lin_copy(q,p,48)"]);
}

/// A bounds check is a branch to a block that calls the panic function with the location of the
/// expression, or with the one a `#[track_caller]` function was given itself.
#[test]
fn a_failed_check_calls_the_panic_with_a_location() {
    let mut t = Types::default();
    let (flag, word) = (t.scalar(1, ScalarKind::Bool), t.int(32, false));
    let bs = ByteSet::default();
    let check = |caller_loc: IrCallerLoc| {
        let tracks_caller = caller_loc == IrCallerLoc::Own;
        let mut ir = func(word, &[("ok", flag), ("i", word)], &[], vec![]);
        ir.tracks_caller = tracks_caller;
        ir.blocks[0].term = IrTerm::SwitchInt {
            discr: copy(1, &[]),
            discr_ty: flag,
            targets: vec![(0, 2)],
            otherwise: 1,
        };
        ir.blocks.push(IrBlock {
            stmts: vec![assign(at(0, &[]), IrRvalue::Use(copy(2, &[])))],
            term: IrTerm::Return,
        });
        ir.blocks.push(IrBlock { stmts: vec![], term: IrTerm::Call {
            callee: IrCallee::Direct(crate::item::JsName::new("panic_bounds_check".to_owned())),
            is_rust_call: false,
            args: vec![copy(2, &[]), int(32, 3)],
            dest: at(0, &[]),
            target: None,
            caller_loc: Some(caller_loc),
        } });
        lower(&ir, &t, &bs)
    };
    let js = check(IrCallerLoc::At { file: "a.rs".to_owned(), line: 7, column: 9 });
    assert_has(&js, &["function f(ok,i)", "panic_bounds_check(i,3,loc$0)", "return i"]);
    assert_has(&check(IrCallerLoc::Own), &["function f(ok,i,$loc)", "panic_bounds_check(i,3,$loc)"]);
}

#[test]
fn a_location_is_one_constant_however_many_calls_name_it() {
    let mut pool = super::LinStaticPool::default();
    let names = [("a.rs", 1, 2), ("a.rs", 1, 2), ("a.rs", 1, 3), ("", 0, 0), ("", 0, 0)]
        .map(|(file, line, column)| render_expr(pool.intern_loc(file, line, column)));
    assert_eq!(names, ["loc$0;", "loc$0;", "loc$1;", "loc$2;", "loc$2;"]);
    let items = pool.drain_new();
    assert_eq!(items.len(), 3);
    assert_has(&items[0].js, &["a.rs", "filename", "line", "col"]);
}

#[test]
fn repr_u64_enum_and_transparent_int_casts_use_peeled_scalar_width_and_mask() {
    let mut t = Types::default();
    let (u32_ty, u8_ty) = (t.int(32, false), t.int(8, false));
    let big = t.number(64, false, &[1, 0x1_0000_0001]);
    let byte = TypeId(100);
    t.transparent(byte, u8_ty);
    let ir = func(byte, &[("e", big)], &[("mid", u32_ty)], vec![
        cast(IrCastKind::IntToInt, (2, u32_ty), (1, big)),
        cast(IrCastKind::IntToInt, (0, byte), (2, u32_ty)),
    ]);
    let js = lower(&ir, &t, &ByteSet::default());
    assert_has(&js, &["Number(BigInt.asUintN(32,e))", "&255"]);
}

#[test]
fn a_local_that_raw_pointers_go_to_keeps_its_object() {
    let mut t = Types::default();
    let word = t.int(32, false);
    let pair = t.record(8, &[("a", word, 0), ("b", word, 4)]);
    let body = |keeps_object, bs: &ByteSet| {
        let moved = IrRvalue::Use(IrOperand::Move(at(2, &[])));
        let stmts = vec![assign(at(2, &[]), IrRvalue::Use(copy(1, &[]))), assign(at(0, &[]), moved)];
        let mut ir = func(pair, &[("p", pair)], &[("v", pair)], stmts);
        ir.locals[2].keeps_object = keeps_object;
        lower(&ir, &t, bs)
    };
    assert_has(&body(true, &ByteSet::default()), &["v={}", "__rt.overwrite(v,", "__rt.shallow_copy(v)"]);
    // In linear memory it has a place anyway, and whatever has none is assigned.
    for js in [body(false, &ByteSet::default()), body(true, &bytes_of(&t, pair))] {
        assert!(!js.contains("overwrite") && !js.contains("shallow_copy(v)"), "{js}");
    }
}

#[test]
fn a_write_through_a_raw_pointer_goes_into_the_object_that_is_there() {
    let mut t = Types::default();
    let (unit, word) = (t.unit(), t.int(32, false));
    let pair = t.record(8, &[("a", word, 0), ("b", word, 4)]);
    let to_pair = t.ptr(pair, true);
    let write = assign(at(1, &[IrPlaceElem::Deref]), IrRvalue::Use(copy(2, &[])));
    let js = lower(&func(unit, &[("p", to_pair), ("v", pair)], &[], vec![write]), &t, &ByteSet::default());
    assert_has(&js, &["__rt._put($t0.buf,$t0.off,"]);
}

#[test]
fn a_struct_moves_to_where_an_array_of_its_numbers_is() {
    let mut t = Types::default();
    let float = t.scalar(4, ScalarKind::Float { bits: 32 });
    let vector = t.record(12, &[("x", float, 0), ("y", float, 4), ("z", float, 8)]);
    let (three, two) = (t.array(float, 3), t.array(vector, 2));
    let [to_vector, to_three, to_two] = [vector, three, two].map(|ty| t.ptr(ty, true));
    let bs = bytes_of(&t, three);
    assert!(!bs.contains(vector));
    let cast_to = |from, to| {
        let stmts = vec![cast(IrCastKind::PtrToPtr, (0, to), (1, from))];
        lower(&func(to, &[("p", from)], &[], stmts), &t, &bs)
    };
    let js = cast_to(to_vector, to_three);
    assert_has(&js, &["__rt.to_linear(__rt.run(p,12,\"f32\",4,", ",4,\"f32\")"]);
    assert!(!js.contains("lin_alloc"), "a copy: {js}");
    assert_has(&cast_to(to_two, to_three), &["__rt.to_linear(__rt.run(__rt.unwindow(p,2,12),12,"]);
}

#[test]
fn a_pointer_to_rows_becomes_one_to_the_first() {
    let mut t = Types::default();
    let half = t.int(16, false);
    let row = t.array(half, 2);
    let maybe = TypeId(100);
    t.transparent(maybe, half);
    let wrapped = t.array(maybe, 2);
    let (rows, flat) = (t.array(row, 3), t.array(half, 3));
    let [to_row, to_wrapped, to_rows, to_flat] = [row, wrapped, rows, flat].map(|ty| t.ptr(ty, true));
    let cast_to = |from, to| {
        let stmts = vec![cast(IrCastKind::PtrToPtr, (0, to), (1, from))];
        lower(&func(to, &[("p", from)], &[], stmts), &t, &ByteSet::default())
    };
    assert_has(&cast_to(to_rows, to_row), &["return __rt.unwindow(p,3,4)"]);
    assert_has(&cast_to(to_rows, to_flat), &["__rt.window(__rt.unwindow(__rt.unwindow(p,3,4),2,2,\"u16\"),3,\"u16\")"]);
    // The same values in wrappers are the same array.
    let js = cast_to(to_row, to_wrapped);
    assert!(!js.contains("unwindow"), "{js}");
}

#[test]
fn pass7_field_offsets_unscale_leaves_lin_from_addr_fake_rc_and_zst_stride() {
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

    // P1-7: PointerWithExposedProvenance to a ByteSet pointee calls __rt.lin_from_addr;
    // Pass 11 P1 #5: PointerExposeProvenance & Address from a ByteSet pointer route through __rt.addr(..., 1).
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

    // Pass 8 P0-1 & P2-2: explicit `is_rc_inner` flag distinguishes real RcInner/ArcInner from
    // user FakeRcCell { strong: Cell<usize>, weak: Cell<usize>, value: () } (never field-name guesses).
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
}
