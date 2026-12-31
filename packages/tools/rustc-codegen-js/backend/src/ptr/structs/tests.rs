//! What a pointer to one struct finds at the places of another.

use super::*;
use crate::ir::testing::Types;
use crate::ir::types::ScalarKind;
use crate::jsast::Style;

/// What becomes of the pointer `p` to a `from`, or `None` if it takes bytes. Of a view, the fields.
fn shown(t: &Types, from: TypeId, to: TypeId) -> Option<String> {
    shown_from(t, from, to, jsast::id("p"))
}

fn shown_from(t: &Types, from: TypeId, to: TypeId, pointer: Expr) -> Option<String> {
    let mut kinds = |ty| crate::ptr::elem_kind(&t.table, None, ty, &mut |_, value| value);
    let found = reproject(&t.table, from, to, &mut kinds)?;
    let pointer = found.apply(pointer, || jsast::id("zero"));
    let js = jsast::expr_to_string_styled(&pointer, Style::Compact);
    Some(match js.split_once("fields:") {
        Some((_, fields)) => fields.trim_end_matches("})").to_owned(),
        None => js,
    })
}

fn is(js: &str) -> Option<String> {
    Some(js.to_owned())
}

/// Whether there are `count` values in a row.
fn reaches(t: &Types, from: TypeId, to: TypeId, count: u64) -> bool {
    let mut kinds = |ty| crate::ptr::elem_kind(&t.table, None, ty, &mut |_, value| value);
    reproject(&t.table, from, to, &mut kinds).is_some_and(|found| found.reaches(count))
}

#[test]
fn a_struct_starts_with_what_is_in_it() {
    let mut t = Types::default();
    let (word, long) = (t.int(32, false), t.int(64, false));
    let header = t.record(8, &[("version", word, 0), ("size", word, 4)]);
    let table = t.record(16, &[("header", header, 0), ("n", long, 8)]);
    let kept = t.record(24, &[("ops", table, 0), ("drop", long, 16)]);
    assert_eq!(shown(&t, kept, table), is(r#"__rt.field(p,["ops"])"#));
    assert_eq!(shown(&t, kept, header), is(r#"__rt.field(p,["ops","header"])"#));
    assert_eq!(shown(&t, table, long), None);
    let pair = t.tuple(16, &[(header, 0), (long, 8)]);
    assert_eq!(shown(&t, pair, header), is("__rt.field(p,[0])"));
    // The object in a field that is in sight has no need to be looked for.
    let ops = jsast::object_of(vec![("buf", jsast::id("a")), ("off", jsast::string("b"))]);
    let sight = |t: &Types, from, to, at| shown_from(t, from, to, at);
    assert_eq!(sight(&t, kept, header, ops), is(r#"{buf:a.b.ops,off:"header"}"#));
    let ops = |object| jsast::object_of(vec![("buf", object), ("off", jsast::string("b"))]);
    assert_eq!(sight(&t, pair, header, ops(jsast::id("a"))), is("{buf:a.b,off:0}"));
    let made = jsast::rt_call("made", vec![jsast::id("q")]);
    let unwritten = r#"__rt.field({buf:__rt.made(q),off:"b"},[0])"#;
    assert_eq!(sight(&t, pair, header, ops(made)), is(unwritten));
}

#[test]
fn what_comes_after_the_first_value_is_in_reach() {
    let mut t = Types::default();
    let (word, float) = (t.int(32, false), t.scalar(4, ScalarKind::Float { bits: 32 }));
    let long = t.int(64, false);
    let vector = t.record(12, &[("x", float, 0), ("y", float, 4), ("z", float, 8)]);
    let xyz = r#"[[0,["x"],"f32"],[4,["y"],"f32"],[8,["z"],"f32"]]"#;
    assert_eq!(shown(&t, vector, float), is(&format!(r#"__rt.run(p,12,"f32",4,{xyz})"#)));
    // As far as anybody goes, because there may be another one behind it.
    assert!(reaches(&t, vector, float, 3) && reaches(&t, vector, float, 30));
    // In other structs and in arrays, in the order of their bytes.
    let row = t.array(float, 4);
    let mixed = t.record(28, &[("row", row, 12), ("at", vector, 0)]);
    let leaves = r#"[[0,["at","x"],"f32"],[4,["at","y"],"f32"],[8,["at","z"],"f32"],[12,["row"],"f32",4]]"#;
    assert_eq!(shown(&t, mixed, float), is(&format!(r#"__rt.run(p,28,"f32",4,{leaves})"#)));
    // Structs in a row, which have no kind.
    let two = t.tuple(24, &[(vector, 0), (vector, 12)]);
    assert_eq!(shown(&t, two, vector), is(r##"__rt.run(p,24,"#",12,[[0,[0],"#"],[12,[1],"#"]])"##));
    let vectors = t.array(vector, 2);
    let more = t.record(32, &[("first", vector, 0), ("rest", vectors, 12)]);
    let leaves = r##"[[0,["first"],"#"],[12,["rest"],"#",2]]"##;
    assert_eq!(shown(&t, more, vector), is(&format!(r##"__rt.run(p,32,"#",12,{leaves})"##)));
    // What is not of that type can be read as long as it is numbers.
    let head = t.record(16, &[("n", word, 0), ("x", float, 4), ("id", long, 8)]);
    let leaves = r#"[[0,["n"],"u32"],[4,["x"],"f32"],[8,["id"],"u64"]]"#;
    assert_eq!(shown(&t, head, word), is(&format!(r#"__rt.run(p,16,"u32",4,{leaves})"#)));
    assert!(reaches(&t, head, word, 4));
    // Behind a pointer there are only as many as there are, and a single one is a field.
    let raw = t.ptr(word, true);
    let list = t.record(12, &[("a", word, 0), ("b", word, 4), ("to", raw, 8)]);
    let leaves = r#"[[0,["a"],"u32"],[4,["b"],"u32"],[8,["to"],"*u32"]]"#;
    assert_eq!(shown(&t, list, word), is(&format!(r#"__rt.run(p,12,"u32",4,{leaves})"#)));
    assert!(reaches(&t, list, word, 2) && !reaches(&t, list, word, 3));
    let node = t.record(8, &[("n", word, 0), ("next", raw, 4)]);
    assert_eq!(shown(&t, node, word), is(r#"__rt.field(p,["n"])"#));
    assert!(reaches(&t, node, word, 1) && !reaches(&t, node, word, 2));
    // More than anybody would list.
    let names: Vec<String> = (0..70).map(|i| format!("f{i}")).collect();
    let fields: Vec<_> = (0..70).zip(&names).map(|(i, name)| (name.as_str(), word, 4 * i)).collect();
    let large = t.record(280, &fields);
    assert_eq!(shown(&t, large, word), is(r#"__rt.field(p,["f0"])"#));
}

#[test]
fn a_struct_that_is_one_scalar_is_read_as_that() {
    let mut t = Types::default();
    let (word, signed) = (t.int(32, false), t.int(32, true));
    let (byte, flag) = (t.int(8, false), t.scalar(1, ScalarKind::Bool));
    let inner = t.record(4, &[("n", word, 0)]);
    let outer = t.record(4, &[("inner", inner, 0)]);
    let leaves = r#"[[0,["inner","n"],"u32"]]"#;
    let run = format!(r#"__rt.run(p,4,"u32",4,{leaves})"#);
    assert_eq!(shown(&t, outer, word), is(&run));
    assert_eq!(shown(&t, outer, signed), is(&format!(r#"__rt.recast({run},"u32","i32")"#)));
    let sight = jsast::object_of(vec![("buf", jsast::id("a")), ("off", jsast::string("b"))]);
    assert_eq!(shown_from(&t, outer, word, sight), is(r#"{buf:a.b.inner,off:"n"}"#));
    // And back, to an object that may be made up around the scalar.
    assert_eq!(shown(&t, word, outer), is(r#"__rt.wrap(p,["inner","n"],void 0,"u32")"#));
    let as_signed = r#"__rt.wrap(__rt.recast(p,"i32","u32"),["inner","n"],void 0,"u32")"#;
    assert_eq!(shown(&t, signed, outer), is(as_signed));
    let atomic = t.record(1, &[("v", byte, 0)]);
    assert_eq!(shown(&t, byte, atomic), is(r#"__rt.wrap(p,["v"],zero)"#));
    let from_flag = r#"__rt.wrap(__rt.recast(p,"bool","u8",()=>0),["v"],zero)"#;
    assert_eq!(shown(&t, flag, atomic), is(from_flag));
    let flag_wrap = t.record(1, &[("v", flag, 0)]);
    assert_eq!(shown(&t, byte, flag_wrap), is(r#"__rt.wrap(__rt.recast(p,"u8","bool",()=>!1),["v"],zero,"bool")"#));
    // Something larger, smaller, or with more in it is none.
    let long = t.int(64, false);
    let pair = t.record(8, &[("a", word, 0), ("b", word, 4)]);
    assert_eq!(shown(&t, long, outer), None);
    assert_eq!(shown(&t, word, atomic), None);
    assert_eq!(shown(&t, long, pair), None);
}

#[test]
fn a_byte_is_one_of_all_the_bytes() {
    let mut t = Types::default();
    let (byte, word) = (t.int(8, false), t.int(32, false));
    let flags = t.record(8, &[("n", word, 4), ("kind", byte, 0), ("more", byte, 1)]);
    let kept = t.record(12, &[("flags", flags, 0), ("n", word, 8)]);
    let bytes = |size, leaves: &str| is(&format!("__rt.scale(p,{size},void 0,void 0,[{leaves}])"));
    let leaves = r#"[0,["kind"],"u8"],[1,["more"],"u8"],[4,["n"],"u32"]"#;
    assert_eq!(shown(&t, flags, byte), bytes(8, leaves));
    let leaves = r#"[0,["flags","kind"],"u8"],[1,["flags","more"],"u8"],[4,["flags","n"],"u32"],[8,["n"],"u32"]"#;
    assert_eq!(shown(&t, kept, byte), bytes(12, leaves));
    assert_eq!(shown(&t, kept, flags), is(r#"__rt.field(p,["flags"])"#));
    let sole = t.record(1, &[("value", byte, 0)]);
    assert_eq!(shown(&t, sole, byte), bytes(1, r#"[0,["value"],"u8"]"#));
    // Any number has bytes, and those can be read as something else.
    let (run, words) = (t.array(byte, 6), t.array(word, 2));
    let (text, numbers) = (t.record(8, &[("text", run, 0)]), t.record(8, &[("all", words, 0)]));
    assert_eq!(shown(&t, text, byte), bytes(8, r#"[0,["text"],"u8",6]"#));
    assert_eq!(shown(&t, numbers, byte), bytes(8, r#"[0,["all"],"u32",2]"#));
    let signed = t.int(8, true);
    let expected = r#"__rt.scale(p,8,void 0,"i8",[[0,["all"],"u32",2]])"#;
    assert_eq!(shown(&t, numbers, signed), is(expected));
    assert!(reaches(&t, numbers, byte, 8));
    assert_eq!(shown(&t, numbers, word), None);
    // A pointer has none, so behind the bytes that a struct starts with there is nothing to see. One
    // that does not start with any is freed as it is.
    let raw = t.ptr(word, true);
    let tagged = t.record(8, &[("tag", byte, 0), ("to", raw, 4)]);
    assert_eq!(shown(&t, tagged, byte), bytes(8, r#"[0,["tag"],"u8"],[1,[],"",7]"#));
    let node = t.record(8, &[("n", word, 0), ("next", raw, 4)]);
    assert_eq!(shown(&t, node, byte), None);
}

#[test]
fn a_prefix_with_the_same_names_is_the_object() {
    let mut t = Types::default();
    let (word, long) = (t.int(32, false), t.int(64, false));
    let table = t.record(24, &[("version", word, 0), ("size", word, 4), ("hash", long, 8), ("more", word, 16)]);
    let header = t.record(16, &[("version", word, 0), ("size", word, 4), ("hash", long, 8)]);
    let kept = t.record(32, &[("ops", table, 0), ("drop", word, 24)]);
    assert_eq!(shown(&t, table, header), is("p"));
    assert_eq!(shown(&t, kept, header), is(r#"__rt.field(p,["ops"])"#));
    // The other way there are bytes that nobody has.
    assert_eq!(shown(&t, header, table), None);
    let mut kinds = |_| None;
    let found = reproject(&t.table, kept, header, &mut kinds).expect("a prefix");
    assert_eq!(found.alias, Some((table, header)));
}

#[test]
fn a_field_is_found_by_its_offset() {
    let mut t = Types::default();
    let (word, float) = (t.int(32, false), t.scalar(4, ScalarKind::Float { bits: 32 }));
    let vector = t.record(8, &[("x", float, 0), ("y", float, 4)]);
    let size = t.record(8, &[("w", float, 0), ("h", float, 4)]);
    assert_eq!(shown(&t, size, vector), is(r#"{x:[["w"]],y:[["h"]]}"#));
    let rect = t.record(20, &[("at", vector, 0), ("size", size, 8), ("tag", word, 16)]);
    let frame = t.record(16, &[("origin", vector, 0), ("extent", vector, 8)]);
    let nested = r#"{origin:[["at"]],extent:[["size"],{x:[["w"]],y:[["h"]]}]}"#;
    assert_eq!(shown(&t, rect, frame), is(nested));
    let flat = t.record(12, &[("x", float, 0), ("y", float, 4), ("w", float, 8)]);
    assert_eq!(shown(&t, rect, flat), is(r#"{x:[["at","x"]],y:[["at","y"]],w:[["size","w"]]}"#));
    // Half of a field is not a field, and neither is what lies between two.
    let long = t.int(64, false);
    let halves = t.record(8, &[("low", word, 0), ("high", word, 4)]);
    let whole = t.record(8, &[("all", long, 0)]);
    assert_eq!(shown(&t, whole, halves), None);
    assert_eq!(shown(&t, halves, whole), None);
}

#[test]
fn a_field_of_another_type_is_read_by_its_kinds() {
    let mut t = Types::default();
    let (word, signed) = (t.int(32, false), t.int(32, true));
    let function = t.scalar(4, ScalarKind::FnPtr);
    let maybe = t.option(function, 0);
    let (raw, shared) = (t.ptr(word, true), t.ptr(word, false));
    let table = t.record(12, &[("n", word, 0), ("get", function, 4), ("at", raw, 8)]);
    let view = t.record(12, &[("m", signed, 0), ("tear", maybe, 4), ("to", shared, 8)]);
    let fields = shown(&t, table, view).expect("no bytes");
    let maybe_kind = r#"["?","TAG","Some","None","_0"]"#;
    let expected =
        format!(r#"{{m:[["n"],"u32","i32"],tear:[["get"],"ptr",{maybe_kind}],to:[["at"]]}}"#);
    assert_eq!(fields, expected);
    let back = format!(r#"{{n:[["m"],"i32","u32"],get:[["tear"],{maybe_kind},"ptr"],at:[["to"]]}}"#);
    assert_eq!(shown(&t, view, table), is(&back));
    // An object by reference is not what a raw pointer to it is.
    let (raw, shared) = (t.ptr(table, true), t.ptr(table, false));
    let (a, b) = (t.record(4, &[("p", raw, 0)]), t.record(4, &[("q", shared, 0)]));
    assert_eq!(shown(&t, a, b), None);
}

#[test]
fn a_pointer_or_nothing_is_a_pointer() {
    let mut t = Types::default();
    let (word, float) = (t.int(32, false), t.scalar(4, ScalarKind::Float { bits: 32 }));
    let object = t.record(4, &[("x", float, 0)]);
    let held = |t: &mut Types, name: &str, ty: TypeId, niche: Option<u128>| {
        let ty = niche.map_or(ty, |niche| t.option(ty, niche));
        t.record(4, &[(name, ty, 0)])
    };
    let (a, b) = (t.scalar(4, ScalarKind::FnPtr), t.scalar(4, ScalarKind::FnPtr));
    let (a, b) = (held(&mut t, "f", a, Some(0)), held(&mut t, "f", b, Some(0)));
    // Two functions of different types, and nothing else.
    assert_eq!(shown(&t, a, b), is("p"));
    let (shared, raw) = (t.ptr(word, false), t.ptr(word, true));
    let next = held(&mut t, "next", shared, Some(0));
    let link = held(&mut t, "link", raw, None);
    let kind = r#"["?","TAG","Some","None","_0"]"#;
    assert_eq!(shown(&t, next, link), is(&format!(r#"{{link:[["next"],{kind},"*u32"]}}"#)));
    assert_eq!(shown(&t, link, next), is(&format!(r#"{{next:[["link"],"*u32",{kind}]}}"#)));
    // A number is no pointer, and neither is an object: those take bytes.
    let number = held(&mut t, "n", word, None);
    assert_eq!(shown(&t, next, number), None);
    assert_eq!(shown(&t, number, next), None);
    let (shared, raw) = (t.ptr(object, false), t.ptr(object, true));
    let (shared, raw) = (held(&mut t, "o", shared, Some(0)), held(&mut t, "o", raw, None));
    assert_eq!(shown(&t, shared, raw), None);
    // Nothing is the null pointer, or it is not one.
    let odd = t.int(32, false);
    let (odd, function) = (held(&mut t, "f", odd, Some(5)), a);
    assert_eq!(shown(&t, odd, function), None);
}

#[test]
fn what_pointers_lead_to_is_one_object_or_bytes() {
    let mut t = Types::default();
    let (word, float) = (t.int(32, false), t.scalar(4, ScalarKind::Float { bits: 32 }));
    let [vector, size, same] =
        [["x", "y"], ["w", "h"], ["x", "y"]].map(|[a, b]| t.record(8, &[(a, float, 0), (b, float, 4)]));
    let behind = |t: &Types, from, to| {
        let mut kinds = |ty| crate::ptr::elem_kind(&t.table, None, ty, &mut |_, value| value);
        behind_pointers(&t.table, from, to, &mut kinds)
    };
    let bytes = vec![ByteSeed::PtrCast { from: size, to: vector }];
    // The two themselves are what the cast is about.
    assert_eq!(behind(&t, size, vector), []);
    let [to_vector, to_size, to_same, to_word] = [vector, size, same, word].map(|ty| t.ptr(ty, true));
    assert_eq!(behind(&t, to_size, to_vector), bytes);
    assert_eq!(behind(&t, to_same, to_vector), [ByteSeed::Alias { from: same, to: vector }]);
    // Nothing is known of what is behind an erased pointer, and a number is no struct.
    let unit = t.unit();
    let erased = t.ptr(unit, true);
    for other in [erased, to_word, word] {
        assert_eq!(behind(&t, to_size, other), []);
        assert_eq!(behind(&t, other, to_vector), []);
    }
    // In a field at the same place, in an array or a slice, or where there may be none.
    let (some_size, some_vector) = (t.option(to_size, 0), t.option(to_vector, 0));
    let a = t.record(12, &[("n", word, 0), ("a", some_size, 4), ("b", to_word, 8)]);
    let b = t.record(12, &[("n", word, 0), ("c", to_vector, 4), ("d", to_vector, 8)]);
    assert_eq!(behind(&t, a, b), bytes);
    let c = t.record(12, &[("e", to_vector, 0), ("n", word, 4), ("f", some_vector, 8)]);
    assert_eq!(behind(&t, a, c), []);
    let (sizes, vectors) = (t.slice(to_size), t.array(to_vector, 3));
    assert_eq!(behind(&t, sizes, vectors), bytes);
    let (run_of_sizes, run_of_vectors) = (t.slice(size), t.slice(vector));
    let (run_of_sizes, run_of_vectors) = (t.ptr(run_of_sizes, false), t.ptr(run_of_vectors, false));
    assert_eq!(behind(&t, run_of_sizes, run_of_vectors), bytes);
    // However far away it is, and in a list that leads back to itself.
    let (first, second) = (TypeId(901), TypeId(902));
    let (to_first, to_second) = (t.ptr(first, true), t.ptr(second, true));
    for (ty, fields) in [
        (first, [("size", to_size, 0), ("next", to_first, 4)]),
        (second, [("at", to_vector, 0), ("link", to_second, 4)]),
    ] {
        t.set(ty, 8, true, TypeKind::Struct {
            fields: crate::ir::testing::layouts(&fields),
            transparent_field: None,
            unsized_tail: None,
            is_rc_inner: false,
        });
    }
    let mut found = behind(&t, first, second);
    found.sort();
    let mut expected = vec![bytes[0], ByteSeed::PtrCast { from: first, to: second }];
    expected.sort();
    assert_eq!(found, expected);
    let (far, away) = (t.ptr(to_size, true), t.ptr(to_vector, true));
    assert_eq!(behind(&t, far, away), bytes);
}

#[test]
fn an_address_remembers_what_it_named() {
    let mut t = Types::default();
    let word = t.int(32, false);
    let pair = t.record(8, &[("x", word, 0), ("y", word, 4)]);
    let mut kinds = |ty| crate::ptr::elem_kind(&t.table, None, ty, &mut |_, value| value);
    let (kind, leaves) = address_layout(&t.table, pair, &mut kinds);
    assert_eq!(kind, None);
    let js = jsast::expr_to_string_styled(&leaves.expect("leaves"), Style::Compact);
    assert!(js.contains("\"x\"") && js.contains("\"y\""), "{js}");
    let (kind, leaves) = address_layout(&t.table, word, &mut kinds);
    assert_eq!(kind, Some(jsast::string("u32")));
    assert_eq!(leaves, None);

    // 1-element aggregate arrays emit exact compiler stride markers (`packed` 5, `padded` 8, `align(16)` 16).
    let mut t2 = Types::default();
    let (w2, b2) = (t2.int(32, false), t2.int(8, false));
    let packed = t2.record(5, &[("a", w2, 0), ("b", b2, 4)]);
    let padded = t2.record(8, &[("a", w2, 0), ("b", b2, 4)]);
    let align16 = t2.record(16, &[("a", w2, 0)]);
    let (ap, ad, aa) = (t2.array(packed, 1), t2.array(padded, 1), t2.array(align16, 1));
    let with_packed = t2.record(12, &[("head", w2, 0), ("arr", ap, 4), ("tail", w2, 9)]);
    let with_padded = t2.record(16, &[("head", w2, 0), ("arr", ad, 4), ("tail", w2, 12)]);
    let with_align16 = t2.record(48, &[("head", w2, 0), ("arr", aa, 16), ("tail", w2, 32)]);
    let mut kinds2 = |ty| crate::ptr::elem_kind(&t2.table, None, ty, &mut |_, value| value);
    for (ty, want) in [
        (with_packed, r#"[4,["arr",0],"",0,5]"#),
        (with_padded, r#"[4,["arr",0],"",0,8]"#),
        (with_align16, r#"[16,["arr",0],"",0,16]"#),
    ] {
        let (_, l) = address_layout(&t2.table, ty, &mut kinds2);
        let js = jsast::expr_to_string_styled(&l.expect("leaves"), Style::Compact);
        assert!(js.contains(want), "expected {want} in {js}");
    }
}

#[test]
fn structs_with_other_names_are_told_apart() {
    let mut t = Types::default();
    let word = t.int(32, false);
    let [a, b, c] = ["x", "x", "y"].map(|name| t.record(4, &[(name, word, 0)]));
    assert!(!are_named_apart(&t.table, a, b));
    assert!(are_named_apart(&t.table, a, c));
    assert!(!are_named_apart(&t.table, a, word));
    // An array has numbers for names, like a tuple.
    let pair = t.record(8, &[("x", word, 0), ("y", word, 4)]);
    let (two, three, tuple) = (t.array(word, 2), t.array(word, 3), t.tuple(8, &[(word, 0), (word, 4)]));
    assert!(are_named_apart(&t.table, pair, two));
    assert!(are_named_apart(&t.table, three, two));
    assert!(!are_named_apart(&t.table, tuple, two));
}
