use super::*;
use crate::ir::testing::{ISIZE, Types, layouts, variants};
use crate::ir::types::{EnumByteLayout, EnumJsRepr, ScalarKind};

/// `Result<(), ()>`-like: two variants of at most a unit each, told apart by a tag of one byte.
fn tag_of_units(t: &mut Types, unit: TypeId) -> TypeId {
    t.add(1, true, TypeKind::Enum {
        js_repr: EnumJsRepr::Tag { fieldless: false },
        discr: ISIZE,
        byte_layout: EnumByteLayout::Direct { tag_offset: 0, tag_size: 1, tag_signed: false },
        variants: variants(&[("Ok", &[("_0", unit, 0)]), ("Err", &[("_0", unit, 0)])]),
    })
}

#[test]
fn pointer_boundary_isolates_object_types_via_handle_table() {
    let mut t = Types::default();
    let word = t.int(32, false);
    let widget = t.record(4, &[("id", word, 0)]);
    let widget_ptr = t.ptr(widget, true);
    let bucket = t.record(8, &[("key", word, 0), ("val", widget_ptr, 4)]);

    let set = classify_program(&t.table, &[ByteSeed::ByteIntrinsic { ty: bucket }]);
    assert!(set.contains(bucket));
    for ty in [word, widget, widget_ptr] {
        assert!(!set.contains(ty));
    }
}

#[test]
fn transparent_wrapper_and_array_propagate_both_ways() {
    let mut t = Types::default();
    let word = t.int(32, false);
    let string = t.record(12, &[("len", word, 0)]);
    let maybe = t.add(12, true, TypeKind::Union {
        fields: layouts(&[("value", string, 0)]),
        transparent_field: Some(0),
    });
    let array = t.array(maybe, 4);

    let set = classify_program(&t.table, &[ByteSeed::PtrCast { from: word, to: maybe }]);
    for ty in [maybe, string, array] {
        assert!(set.contains(ty));
    }
}

#[test]
fn an_alias_asks_for_nothing_and_follows_the_other_one() {
    let mut t = Types::default();
    let word = t.int(32, false);
    let [table, header, inner, apart] =
        ["a", "b", "c", "d"].map(|name| t.record(8, &[(name, word, 0), ("n", word, 4)]));
    let kept = t.record(12, &[("table", table, 0), ("drop", word, 8)]);
    let aliases =
        [ByteSeed::Alias { from: table, to: header }, ByteSeed::Alias { from: inner, to: header }];
    assert!(classify_program(&t.table, &aliases).is_empty());
    assert!(!aliases.iter().any(ByteSeed::needs_bytes));
    for seed in [table, header, inner, kept] {
        let seeds = [&aliases[..], &[ByteSeed::ByteIntrinsic { ty: seed }]].concat();
        let set = classify_program(&t.table, &seeds);
        for ty in [table, header, inner, kept] {
            assert!(set.contains(ty));
        }
        assert!(!set.contains(apart));
    }
}

#[test]
fn empty_seeds_keep_program_pure_object_model() {
    let mut t = Types::default();
    t.int(32, false);
    let set = classify_program(&t.table, &[]);
    assert!(set.is_empty());
    assert_eq!(set.len(), 0);
}

#[test]
fn bare_scalars_and_transparent_scalar_wrappers_do_not_enter_byteset() {
    let mut t = Types::default();
    let (byte, word) = (t.int(8, false), t.int(32, false));
    let atomic = TypeId(100);
    t.transparent(atomic, word);
    let bytes = t.slice(byte);
    let arc_a = t.record(4, &[("strong", atomic, 0)]);
    let arc_b = t.record(4, &[("strong", atomic, 0)]);

    let set = classify_program(&t.table, &[ByteSeed::PtrCast { from: byte, to: arc_a }]);
    assert!(set.contains(arc_a));
    for ty in [byte, bytes, atomic, arc_b] {
        assert!(!set.contains(ty));
    }
}

/// A `[u8]` or `str` is a view of somebody's bytes. One struct in linear memory that ends in one
/// does not make a struct of every other that does.
#[test]
fn a_slice_of_scalars_is_a_boundary_and_a_slice_of_structs_is_not() {
    let mut t = Types::default();
    let (byte, word) = (t.int(8, false), t.int(32, false));
    let text = t.add(0, false, TypeKind::Str);
    let text_ref = t.ptr(text, false);
    let pair = t.record(8, &[("a", word, 0), ("b", word, 4)]);
    let (bytes, texts, pairs) = (t.slice(byte), t.slice(text_ref), t.slice(pair));
    let nested = t.slice(bytes);

    for (tail, spreads) in [(bytes, false), (texts, false), (nested, false), (text, false), (pairs, true)] {
        let linear = t.record(4, &[("id", word, 0), ("tail", tail, 4)]);
        let other = t.record(8, &[("strong", word, 0), ("value", tail, 8)]);
        let set = classify_program(&t.table, &[ByteSeed::ByteIntrinsic { ty: linear }]);
        assert!(set.contains(linear));
        assert_eq!(set.contains(tail), spreads);
        assert_eq!(set.contains(pair), spreads);
        assert_eq!(set.contains(other), spreads);
        assert!(!set.contains(byte) && !set.contains(text_ref));
    }
}

#[test]
fn fieldless_and_zst_field_enums_act_as_byteset_boundaries() {
    let mut t = Types::default();
    let (unit, word) = (t.unit(), t.int(32, false));
    let fieldless = t.direct(8, false, true, &[0, 1]);
    let result = tag_of_units(&mut t, unit);
    let parent = t.record(8, &[("e", fieldless, 0), ("r", result, 1), ("x", word, 4)]);
    let sibling = t.record(2, &[("e", fieldless, 0), ("r", result, 1)]);

    let set = classify_program(&t.table, &[ByteSeed::ByteIntrinsic { ty: parent }]);
    assert!(set.contains(parent));
    for ty in [fieldless, result, sibling] {
        assert!(!set.contains(ty));
    }
}

#[test]
fn niche_1byte_scalar_and_fieldless_payload_enums_act_as_byteset_boundaries() {
    let mut t = Types::default();
    let (unit, flag) = (t.unit(), t.scalar(1, ScalarKind::Bool));
    let error = t.direct(8, false, true, &[0, 1]);
    let option = t.option(flag, 2);
    // `Result<(), Error>`, whose `Ok` has a field without a byte.
    let mut kind = t.table.get(option).expect("just added").kind.clone();
    let TypeKind::Enum { variants, .. } = &mut kind else { unreachable!("an enum") };
    *variants = crate::ir::testing::variants(&[
        ("Ok", &[("_0", unit, 0)]),
        ("Err", &[("_0", error, 0)]),
    ]);
    let result = t.add(1, true, kind);
    let parent = t.record(2, &[("r", result, 0), ("b", option, 1)]);
    let sibling = t.record(2, &[("r", result, 0), ("b", option, 1)]);

    let set = classify_program(&t.table, &[ByteSeed::ByteIntrinsic { ty: parent }]);
    assert!(set.contains(parent));
    for ty in [result, option, sibling] {
        assert!(!set.contains(ty));
    }
}
