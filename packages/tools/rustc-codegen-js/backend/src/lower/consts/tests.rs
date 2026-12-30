use std::collections::HashSet;

use super::*;
use crate::classify::classify_program;
use crate::ir::ByteSeed;
use crate::ir::testing::Types;
use crate::item::JsName;

fn render(expr: Expr) -> String {
    let stmts = [jsast::expr_stmt(expr)];
    jsast::program_to_string_styled(&stmts, jsast::Style::Compact).trim().to_owned()
}

fn bytes_of(t: &Types, ty: TypeId) -> ByteSet {
    classify_program(&t.table, &[ByteSeed::ByteIntrinsic { ty }])
}

fn words(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

fn alloc(bytes: &[u8], relocs: &[(u32, IrRelocTarget)], align: u32) -> IrRelocTarget {
    IrRelocTarget::Alloc { bytes: bytes.to_vec(), unwritten: Vec::new(), relocs: at(relocs), align }
}

fn at(relocs: &[(u32, IrRelocTarget)]) -> Vec<IrReloc> {
    let reloc = |(offset, target): &(u32, IrRelocTarget)| IrReloc {
        offset: *offset,
        target: target.clone(),
    };
    relocs.iter().map(reloc).collect()
}

fn named(name: &str, ty: TypeId) -> IrRelocTarget {
    IrRelocTarget::Static { name: JsName::new(name.to_owned()), ty }
}

/// The constant of type `ty`, or why there is none.
fn build(
    t: &Types,
    bs: &ByteSet,
    ty: TypeId,
    bytes: &[u8],
    relocs: &[(u32, IrRelocTarget)],
) -> Result<String, String> {
    let relocs = at(relocs);
    let mut constants = Constants::new(&t.table, bs, None);
    let value = constants.build(ty, Mem { bytes, unwritten: &[], relocs: &relocs, align: 4 });
    constants.refused().map_or_else(|| Ok(render(value)), Err)
}

#[test]
fn a_niche_holding_a_pointer_is_no_niche() {
    let mut t = Types::default();
    let u8_ty = t.int(8, false);
    let byte_ref = t.ptr(u8_ty, false);
    let option = t.option(byte_ref, 0);
    let bs = ByteSet::default();
    // The bytes of a pointer are its offset, which is the niche value here.
    let some = build(&t, &bs, option, &[0; 4], &[(0, alloc(b"@", &[], 1))]);
    let none = build(&t, &bs, option, &[0; 4], &[]);
    assert_eq!(some.as_deref(), Ok("({TAG:\"Some\",_0:__rt.box(64)});"));
    assert_eq!(none.as_deref(), Ok("({TAG:\"None\"});"));
}

#[test]
fn bytes_are_encoded_once_there_are_many() {
    let mut t = Types::default();
    let u8_ty = t.int(8, false);
    let (big, small) = (t.array(u8_ty, 70), t.array(u8_ty, 4));
    let data: Vec<u8> = (0u8..70).collect();
    let bs = ByteSet::default();
    let big = build(&t, &bs, big, &data, &[]).expect("big");
    assert!(big.starts_with("__rt.b64(\""), "got: {big}");
    assert_eq!(build(&t, &bs, small, &data, &[]).as_deref(), Ok("[0,1,2,3];"));
}

#[test]
fn nothing_has_a_value_too() {
    let mut t = Types::default();
    let word = t.int(32, false);
    let (empty, slice) = (t.array(word, 0), t.slice(word));
    let text = t.add(0, false, TypeKind::Str);
    let (slice_ref, text_ref) = (t.ptr(slice, false), t.ptr(text, false));
    let bs = ByteSet::default();
    let dangling = words(&[4, 0]);
    let build = |ty, bytes: &[u8]| build(&t, &bs, ty, bytes, &[]).expect("a constant");
    assert_eq!(build(empty, &[]), "[];");
    assert_eq!(build(slice_ref, &dangling), "({buf:[],off:0,len:0});");
    assert_eq!(build(text_ref, &dangling), "\"\";");
}

/// The offset of a pointer counts in every place a pointer can be to.
#[test]
fn a_pointer_goes_to_its_offset() {
    let mut t = Types::default();
    let (byte, word) = (t.int(8, false), t.int(32, false));
    let text = t.add(0, false, TypeKind::Str);
    let pair = t.record(8, &[("a", word, 0), ("b", word, 4)]);
    let row = t.array(word, 2);
    let rows = t.array(row, 3);
    let slice = t.slice(word);
    let (word_ref, word_ptr) = (t.ptr(word, false), t.ptr(word, true));
    let (pair_ref, pair_ptr) = (t.ptr(pair, false), t.ptr(pair, true));
    let (text_ref, slice_ref) = (t.ptr(text, false), t.ptr(slice, false));
    let (row_ref, byte_ref) = (t.ptr(row, false), t.ptr(byte, false));
    let bs = ByteSet::default();
    let numbers = alloc(&words(&[1, 2, 3, 4, 5, 6]), &[], 4);
    let build = |ty, bytes: &[u32], target: &IrRelocTarget| {
        build(&t, &bs, ty, &words(bytes), &[(0, target.clone())]).expect("a constant")
    };

    assert_eq!(build(word_ref, &[8], &numbers), "__rt.box(3);");
    // A raw pointer may go on from there.
    assert_eq!(build(word_ptr, &[8], &numbers), "({buf:[1,2,3,4,5,6],off:2});");
    assert_eq!(build(byte_ref, &[2], &alloc(b"abc", &[], 1)), "({buf:[97,98,99],off:2});");
    assert_eq!(build(pair_ref, &[8], &numbers), "({a:3,b:4});");
    assert_eq!(build(pair_ptr, &[8], &numbers), "__rt.box({a:3,b:4});");
    assert_eq!(build(row_ref, &[16], &numbers), "[5,6];");
    assert_eq!(build(slice_ref, &[4, 3], &numbers), "({buf:[2,3,4],off:0,len:3});");
    assert_eq!(build(text_ref, &[1, 2], &alloc(b"abcd", &[], 1)), "\"bc\";");

    let rows = named("ROWS", rows);
    assert_eq!(build(row_ref, &[8], &rows), "ROWS[1];");
    assert_eq!(build(word_ref, &[12], &rows), "({buf:ROWS[1],off:1});");
    assert_eq!(build(slice_ref, &[8, 2], &rows), "__rt.slice(ROWS[1],2,\"u32\");");
}

/// What a pointer in the object model points at may be in linear memory, and the other way around.
#[test]
fn the_two_models_meet_at_a_pointer() {
    let mut t = Types::default();
    let (byte, word) = (t.int(8, false), t.int(32, false));
    let key = t.array(byte, 4);
    let keys = t.slice(key);
    let (key_ref, keys_ref) = (t.ptr(key, false), t.ptr(keys, false));
    let entry = t.record(8, &[("id", word, 0), ("key", key_ref, 4)]);
    let object = t.record(8, &[("a", word, 0), ("b", word, 4)]);
    let object_ref = t.ptr(object, false);
    let holder = t.record(8, &[("key", key, 0), ("object", object_ref, 4)]);
    let bs = bytes_of(&t, key);
    assert!(bs.contains(holder) && !bs.contains(entry) && !bs.contains(object));
    let build = |ty, bytes: &[u32], relocs: &[(u32, IrRelocTarget)]| {
        build(&t, &bs, ty, &words(bytes), relocs).expect("a constant")
    };
    let all = alloc(b"abcdefgh", &[], 1);
    let linear = "__rt.lin_static(new Uint8Array([97,98,99,100,101,102,103,104]),1)";

    assert_eq!(build(key_ref, &[4], &[(0, all.clone())]), format!("{linear}+4;"));
    assert_eq!(build(entry, &[7, 4], &[(4, all.clone())]), format!("({{id:7,key:{linear}+4}});"));
    assert_eq!(build(keys_ref, &[0, 2], &[(0, all)]), format!("__rt.lin_slice({linear},2,\"u8\");"));
    // A static in linear memory is its address.
    let keys = named("KEYS", key);
    assert_eq!(build(key_ref, &[0], &[(0, keys.clone())]), "KEYS;");
    assert_eq!(build(entry, &[7, 4], &[(4, keys)]), "({id:7,key:KEYS+4});");
    // One that is an object is held by what is in linear memory as a value.
    let holder = build(holder, &[9, 0], &[(4, named("OBJECT", object))]);
    assert_eq!(holder, "__rt.lin_static(new Uint8Array([9,0,0,0,0,0,0,0]),4,[4,OBJECT]);");
}

/// Behind a trait object, the vtable is all that knows what a pointer is to.
#[test]
fn a_trait_object_is_a_reference_and_a_vtable() {
    let mut t = Types::default();
    let (byte, word) = (t.int(8, false), t.int(32, false));
    let object = t.add(0, true, TypeKind::DynTrait);
    let (object_ref, object_ptr) = (t.ptr(object, false), t.ptr(object, true));
    let key = t.array(byte, 4);
    let pair = t.record(8, &[("a", word, 0), ("b", word, 4)]);
    let held = t.record(12, &[("key", key, 0), ("object", object_ref, 4)]);
    let tail = t.record(4, &[("id", word, 0), ("value", object, 4)]);
    let tail_ref = t.ptr(tail, false);
    let bs = bytes_of(&t, key);
    let vtable = |ty| IrRelocTarget::Vtable { name: JsName::new("VT".to_owned()), ty };
    let build = |ty, bytes: &[u32], relocs: &[(u32, IrRelocTarget)]| {
        build(&t, &bs, ty, &words(bytes), relocs)
    };
    let numbers = || alloc(&words(&[5, 6, 7]), &[], 4);
    let at_four = |ty| build(object_ref, &[4, 0], &[(0, numbers()), (4, vtable(ty))]);

    assert_eq!(at_four(pair).as_deref(), Ok("({ptr:{a:6,b:7},meta:VT});"));
    assert_eq!(at_four(word).as_deref(), Ok("({ptr:__rt.box(6),meta:VT});"));
    let raw = build(object_ptr, &[0, 0], &[(0, numbers()), (4, vtable(pair))]);
    assert_eq!(raw.as_deref(), Ok("({ptr:{a:5,b:6},meta:VT});"));
    let shared = build(object_ref, &[0, 0], &[(0, named("PAIR", pair)), (4, vtable(pair))]);
    assert_eq!(shared.as_deref(), Ok("({ptr:PAIR,meta:VT});"));

    let linear = "__rt.lin_static(new Uint8Array([97,98,99,100]),1)";
    let key_at = build(object_ref, &[0, 0], &[(0, alloc(b"abcd", &[], 1)), (4, vtable(key))]);
    assert_eq!(key_at, Ok(format!("({{ptr:{linear},meta:VT}});")));
    // Two words in linear memory, and the first is no address unless the object is there as well.
    let bytes = "new Uint8Array([1,0,0,0,4,0,0,0,0,0,0,0])";
    let inside = build(held, &[1, 4, 0], &[(4, numbers()), (8, vtable(word))]);
    let expected = format!("__rt.lin_static({bytes},4,[4,__rt.box(6),8,VT]);");
    assert_eq!(inside, Ok(expected));

    let refused = build(tail_ref, &[0, 0], &[(0, numbers()), (4, vtable(word))]);
    assert!(refused.is_err_and(|why| why.contains("a struct that ends in")));
    // `MaybeUninit::uninit()` of one is a constant too, and leads nowhere.
    assert_eq!(build(tail_ref, &[0, 0], &[]).as_deref(), Ok("0;"));
}

/// Inside a ring, a member goes by its place there.
#[test]
fn a_member_of_a_ring_is_not_named_by_its_binding() {
    let mut t = Types::default();
    let (byte, word) = (t.int(8, false), t.int(32, false));
    let pair = t.record(8, &[("a", word, 0), ("b", word, 4)]);
    let key = t.array(byte, 4);
    let (pair_ref, key_ref, word_ref) = (t.ptr(pair, false), t.ptr(key, false), t.ptr(word, false));
    let bs = bytes_of(&t, key);
    let ring = ["PAIR", "KEY"].map(|name| JsName::new(name.to_owned()));
    let build = |ty, offset, target| {
        let relocs = at(&[(0, target)]);
        let mem = Mem { bytes: &words(&[offset]), unwritten: &[], relocs: &relocs, align: 4 };
        render(Constants::new(&t.table, &bs, None).in_ring(&ring).build(ty, mem))
    };
    assert_eq!(build(pair_ref, 0, named("PAIR", pair)), "$r0;");
    assert_eq!(build(word_ref, 4, named("PAIR", pair)), "({buf:$r0,off:\"b\"});");
    assert_eq!(build(key_ref, 4, named("KEY", key)), "$r1+4;");
    assert_eq!(build(pair_ref, 0, named("OTHER", pair)), "OTHER;");
}

/// Eight levels were once all there were.
#[test]
fn a_chain_of_pointers_has_no_longest_one() {
    let mut t = Types::default();
    let word = t.int(32, false);
    let (mut ty, mut target) = (word, alloc(&words(&[7]), &[], 4));
    for _ in 0..12 {
        ty = t.ptr(ty, false);
        target = alloc(&[0; 4], &[(0, target)], 4);
    }
    let IrRelocTarget::Alloc { relocs, .. } = target else { unreachable!() };
    let relocs: Vec<_> = relocs.into_iter().map(|reloc| (reloc.offset, reloc.target)).collect();
    let value = build(&t, &ByteSet::default(), ty, &[0; 4], &relocs).expect("a constant");
    assert_eq!(value.matches("__rt.box(").count(), 12, "got: {value}");
    assert!(value.contains("(7)"), "got: {value}");
}

/// An allocation keeps the alignment it has, wherever it is found.
#[test]
fn a_nested_allocation_is_aligned() {
    let mut t = Types::default();
    let wide = t.int(64, false);
    let block = t.array(wide, 2);
    let block_ref = t.ptr(block, false);
    let outer = t.record(4, &[("block", block_ref, 0)]);
    let bs = bytes_of(&t, block);
    let value = build(&t, &bs, outer, &[0; 4], &[(0, alloc(&[0; 16], &[], 16))]);
    let expected = "({block:__rt.lin_static(new Uint8Array(Array(16).fill(0)),16)});";
    assert_eq!(value.as_deref(), Ok(expected));
}

#[test]
fn what_has_no_value_says_so() {
    let mut t = Types::default();
    let word = t.int(32, false);
    let (byte, pair) = (t.int(8, false), t.record(8, &[("a", word, 0), ("b", word, 4)]));
    let (byte_ref, word_ref) = (t.ptr(byte, false), t.ptr(word, false));
    let bs = ByteSet::default();
    // The second byte of a number has no place in the object model.
    let middle = build(&t, &bs, byte_ref, &words(&[1]), &[(0, named("PAIR", pair))]);
    assert!(middle.is_err_and(|why| why.contains("into the middle of a `static`")));
    let vtable = IrRelocTarget::Unsupported("no trait objects".to_owned());
    let refused = build(&t, &bs, word_ref, &[0; 4], &[(0, vtable)]);
    assert_eq!(refused, Err("no trait objects".to_owned()));
}

#[test]
fn a_zero_element_is_spelled_for_every_type_that_has_one() {
    let mut t = Types::default();
    let (word, wide) = (t.int(32, false), t.int(64, false));
    let flag = t.scalar(1, ScalarKind::Bool);
    let float = t.scalar(8, ScalarKind::Float { bits: 64 });
    let ptr = t.ptr(word, true);
    let flags = t.array(flag, 2);
    let record = t.record(24, &[("n", wide, 0), ("p", ptr, 8), ("flags", flags, 12)]);
    let option = t.option(ptr, 0);
    // `enum { A = 1, B = 2 }` has no variant for zero.
    let no_zero = t.direct(8, false, true, &[1, 2]);
    let slice = t.slice(word);
    for (ty, factory) in [
        (word, "()=>0;"),
        (wide, "()=>0n;"),
        (flag, "()=>!1;"),
        (float, "()=>0;"),
        (record, "()=>({n:0n,p:0,flags:[!1,!1]});"),
        (option, "()=>({TAG:\"None\"});"),
        (no_zero, "null;"),
        (slice, "null;"),
    ] {
        assert_eq!(render(zero_factory(&t.table, ty)), factory);
    }
    // `fill` puts the same number into every element, but each needs an object of its own.
    let long = t.array(word, 65);
    assert_eq!(render(vec_zero_arg(&t.table, word)), "0;");
    assert_eq!(render(vec_zero_arg(&t.table, record)), "()=>({n:0n,p:0,flags:[!1,!1]});");
    assert_eq!(render(vec_zero_arg(&t.table, no_zero)), "null;");
    assert_ne!(render(vec_zero_arg(&t.table, long)), "null;");
}

/// `RcInner<Header<[u32]>>`, whose counters and `id` exist before the tail does.
#[test]
fn the_header_of_an_unsized_struct_names_the_way_to_the_nested_one() {
    let mut t = Types::default();
    let word = t.int(32, false);
    let (unit, words) = (t.unit(), t.slice(word));
    let header = t.record(8, &[("id", word, 0), ("mark", unit, 4), ("tail", words, 4)]);
    let inner = t.record(8, &[("strong", word, 0), ("weak", word, 4), ("value", header, 8)]);
    let path_and_header = |ty| {
        let mut path = Vec::new();
        let header = header_value(&t.table, ty, &mut path).map(render);
        (header, path.into_iter().map(render).collect::<Vec<_>>())
    };
    assert_eq!(
        path_and_header(inner),
        (Some("({strong:0,weak:0,value:{id:0}});".to_owned()), vec!["\"value\";".to_owned()])
    );
    assert_eq!(path_and_header(header), (Some("({id:0});".to_owned()), vec![]));
    assert_eq!(path_and_header(words), (None, vec![]));
    assert_eq!(path_and_header(word), (None, vec![]));
}

/// A function that only passes a constant along has to be lowered again if anything in it is linear.
#[test]
fn a_function_with_a_pointer_to_linear_memory_in_a_constant_is_lowered_again() {
    use crate::ir::body::{IrConst, IrItem, IrOperand, IrRvalue, IrStatic};
    use crate::ir::testing::{assign, at as place, func};

    let mut t = Types::default();
    let (byte, word) = (t.int(8, false), t.int(32, false));
    let key = t.array(byte, 4);
    let key_ref = t.ptr(key, false);
    let entry = t.record(8, &[("id", word, 0), ("key", key_ref, 4)]);
    let plain = t.record(8, &[("id", word, 0), ("next", word, 4)]);
    let word_ptr = t.ptr(word, true);
    let bs = bytes_of(&t, key);
    let touches = |konst: IrConst, ty| {
        let stmt = assign(place(0, &[]), IrRvalue::Use(IrOperand::Const(konst)));
        let ir = IrItem::Fn(func(ty, &[], &[], vec![stmt]));
        crate::lower::touch::touches_byte_set(&ir, &t.table, &bs, &HashSet::new())
    };
    let raw = |ty, relocs: &[(u32, IrRelocTarget)]| IrConst::RawAlloc {
        bytes: vec![0; 8],
        unwritten: Vec::new(),
        relocs: at(relocs),
        ty,
    };
    let bytes = || alloc(b"abcd", &[], 1);

    assert!(touches(raw(entry, &[(4, bytes())]), entry));
    assert!(!touches(raw(entry, &[]), entry));
    assert!(!touches(raw(plain, &[(4, bytes())]), plain));
    // The type says nothing about these, but the static they point into is linear.
    assert!(touches(raw(plain, &[(4, named("KEY", key))]), plain));
    assert!(touches(raw(plain, &[(4, alloc(&[0; 4], &[(0, named("KEY", key))], 4))]), plain));
    let vtable = IrRelocTarget::Vtable { name: JsName::new("VT".to_owned()), ty: key };
    assert!(touches(raw(plain, &[(4, vtable)]), plain));
    let ring = |ty| IrItem::Ring(vec![
        (JsName::new("A".to_owned()), IrStatic { ty: plain, init: raw(plain, &[]) }),
        (JsName::new("B".to_owned()), IrStatic { ty, init: raw(ty, &[]) }),
    ]);
    let is_touched =
        |ir| crate::lower::touch::touches_byte_set(&ir, &t.table, &bs, &HashSet::new());
    assert!(is_touched(ring(key)) && !is_touched(ring(plain)));
    let name = JsName::new("KEY".to_owned());
    assert!(touches(IrConst::StaticRef { name: name.clone(), ty: word_ptr, of: key }, word_ptr));
    assert!(!touches(IrConst::StaticRef { name, ty: word_ptr, of: word }, word_ptr));
}

#[test]
fn what_was_never_written_is_no_zero() {
    let mut t = Types::default();
    let (byte, word) = (t.int(8, false), t.int(32, false));
    let maybe = |t: &mut Types, inner: TypeId| {
        let size = t.table.get(inner).map_or(0, |info| info.size);
        let fields = crate::ir::testing::layouts(&[("value", inner, 0)]);
        t.add(size, false, TypeKind::Union { fields, transparent_field: Some(0) })
    };
    let (maybe_byte, maybe_word) = (maybe(&mut t, byte), maybe(&mut t, word));
    let pair = t.array(word, 2);
    let maybe_pair = maybe(&mut t, pair);
    let bs = ByteSet::default();
    let built = |t: &Types, ty: TypeId, unwritten: &[(u32, u32)]| {
        let bytes = vec![0; t.table.get(ty).map_or(0, |info| info.size as usize)];
        let mem = Mem { bytes: &bytes, unwritten, relocs: &[], align: 4 };
        render(Constants::new(&t.table, &bs, None).build(ty, mem))
    };
    assert_eq!(built(&t, maybe_word, &[(0, 4)]), "void 0;");
    assert_eq!(built(&t, maybe_word, &[]), "0;");
    // Half a value is the value it would be with zeros in the other half, and so is no value.
    assert_eq!(built(&t, maybe_word, &[(0, 2)]), "0;");
    assert_eq!(built(&t, maybe_pair, &[(0, 8)]), "Array(2);");
    let (buffer, pairs, few) = (t.array(maybe_byte, 4096), t.array(maybe_pair, 2), t.array(maybe_word, 3));
    assert_eq!(built(&t, buffer, &[(0, 4096)]), "Array(4096);");
    assert_eq!(built(&t, pairs, &[(0, 16)]), "[Array(2),Array(2)];");
    assert_eq!(built(&t, few, &[(4, 12)]), "[0,void 0,void 0];");
    let block = t.record(4104, &[("bytes", buffer, 0), ("used", word, 4096), ("last", maybe_word, 4100)]);
    assert_eq!(
        built(&t, block, &[(0, 4096), (4100, 4104)]),
        "({bytes:Array(4096),used:0,last:void 0});"
    );
    // Padding between fields belongs to none of them.
    let padded = t.record(8, &[("a", byte, 0), ("b", word, 4)]);
    assert_eq!(built(&t, padded, &[(1, 4)]), "({a:0,b:0});");
}
