use super::*;
use crate::flat::record::{FlatRecordHeader, FlatRecordList};
use crate::FloatConstraint;

const TAGGED: FlatRecordDesc = FlatRecordDesc {
    name: "Tagged",
    kind_name: "nv.res.tagged",
    header: Some(FlatRecordHeader {
        tag_bits: 4,
        fields: &[FlatHeaderField { name: "mode", shift: 8, bits: 4, max: 2 }],
    }),
    shapes: &[
        FlatRecordShape {
            name: "Point",
            tag: 1,
            fields: &[FlatRecordField::f32("x", FloatConstraint::Positive).clamped(1.0, 8.0)],
            tail: FlatRecordTail::None,
        },
        FlatRecordShape {
            name: "Label",
            tag: 2,
            fields: &[],
            tail: FlatRecordTail::Str(FlatRecordStr { name: "text", max_bytes: 5, policy: None }),
        },
    ],
    host_encoder: false,
};
const LIST: FlatRecordDesc = FlatRecordDesc {
    name: "List",
    kind_name: "nv.res.list",
    header: None,
    shapes: &[FlatRecordShape {
        name: "Items",
        tag: 0,
        fields: &[FlatRecordField::u32_in("n", 1, 3), FlatRecordField::u32("at")],
        tail: FlatRecordTail::List(FlatRecordList {
            name: "item",
            item: "Item",
            count: "n",
            offset: Some("at"),
            fields: &[
                FlatRecordField::f32("t", FloatConstraint::Finite).within(0.0, 1.0).non_decreasing(),
                FlatRecordField::flag("on").array(2),
            ],
        }),
    }],
    host_encoder: false,
};

fn accepts(desc: &FlatRecordDesc, words: &[u32]) -> bool {
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    desc.rules().accept(words, |tail| &bytes[bytes.len() - tail.len() * 4..])
}

fn f(v: f32) -> u32 {
    v.to_bits()
}

#[test]
fn headers_select_a_shape_and_keep_their_other_bits_zero() {
    assert!(accepts(&TAGGED, &[0x001, f(2.0)]));
    assert!(accepts(&TAGGED, &[0x201, f(2.0)]));
    for header in [0x301, 0x011, 0x1001, 0x8000_0001, 0x000, 0x003] {
        assert!(!accepts(&TAGGED, &[header, f(2.0)]), "{header:#x}");
    }
    assert!(!accepts(&TAGGED, &[]));
    assert!(!accepts(&TAGGED, &[1]));
    assert!(!accepts(&TAGGED, &[1, f(2.0), 0]));
    assert!(!accepts(&TAGGED, &[1, f(0.0)]) && !accepts(&TAGGED, &[1, f(f32::NAN)]));
}

#[test]
fn strings_end_the_record_with_zero_padding() {
    assert!(accepts(&TAGGED, &[2, 0]));
    assert!(accepts(&TAGGED, &[2, 5, 0x6463_6261, 0x65]));
    assert!(!accepts(&TAGGED, &[2, 5, 0x6463_6261, 0x165]), "padding");
    assert!(!accepts(&TAGGED, &[2, 5, 0x6463_6261]), "missing word");
    assert!(!accepts(&TAGGED, &[2, 5, 0x6463_6261, 0x65, 0]), "trailing word");
    assert!(!accepts(&TAGGED, &[2, 6, 0x6463_6261, 0x6665]), "too long");
    assert!(!accepts(&TAGGED, &[2, 1, 0xFF]), "UTF-8");
    assert!(!accepts(&TAGGED, &[2, u32::MAX, 0]));
}

#[test]
fn lists_match_their_count_and_offset() {
    assert!(accepts(&LIST, &[2, 2, f(0.0), 0, 1, f(0.0), 1, 1]));
    assert!(accepts(&LIST, &[1, 4, 9, 9, f(1.0), 0, 1]), "other data before the items");
    assert!(!accepts(&LIST, &[1, 1, f(1.0), 0, 1]), "offset inside the fixed fields");
    assert!(!accepts(&LIST, &[1, u32::MAX, f(1.0), 0, 1]));
    assert!(!accepts(&LIST, &[2, 2, f(0.5), 0, 1, f(0.25), 1, 1]), "decreasing");
    assert!(!accepts(&LIST, &[1, 2, f(0.5), 0, 2]), "flag");
    assert!(!accepts(&LIST, &[1, 2, f(1.5), 0, 1]), "range");
    assert!(!accepts(&LIST, &[0, 2]) && !accepts(&LIST, &[1, 2]) && !accepts(&LIST, &[2, 2, f(0.5), 0, 1]));
    let mut four = vec![4, 2];
    four.extend([f(0.5), 0, 1].repeat(4));
    assert!(!accepts(&LIST, &four), "count over its range");
}

#[test]
fn clamped_fields_read_as_their_nearest_bound() {
    let x = TAGGED.shapes[0].fields[0];
    for (value, read) in [(0.5, 1.0), (1.0, 1.0), (3.0, 3.0), (8.0, 8.0), (1e30, 8.0)] {
        assert!(x.accepts(f(value)));
        assert_eq!(x.read_f32(f(value)), read);
        assert_eq!(x.read_word(f(value)), f(read));
    }
    let from_zero = FlatRecordField::f32("r", FloatConstraint::NonNegative).clamped(0.0, 1.0);
    assert_eq!(from_zero.read_word(f(-0.0)), f(-0.0), "a value equal to a bound is kept");
    assert_eq!(FlatRecordField::color("c").read_word(u32::MAX), u32::MAX);
}

#[test]
fn floats_accept_exactly_their_constraint_and_range() {
    let smallest = f32::from_bits(1);
    let finite = FlatRecordField::f32("v", FloatConstraint::Finite);
    let positive = FlatRecordField::f32("v", FloatConstraint::Positive);
    let not_negative = FlatRecordField::f32("v", FloatConstraint::NonNegative);
    for v in [f32::NAN, -f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        for field in [finite, positive, not_negative, finite.within(-1.0, 1.0), finite.clamped(-1.0, 1.0)] {
            assert!(!field.accepts(f(v)), "{v} {field:?}");
        }
    }
    for (field, yes, no) in [
        (finite, vec![0.0, -0.0, f32::MIN, f32::MAX, smallest, -smallest], vec![]),
        (positive, vec![smallest, f32::MAX], vec![0.0, -0.0, -smallest, f32::MIN]),
        (not_negative, vec![0.0, -0.0, f32::MAX], vec![-smallest, f32::MIN]),
        (finite.within(-1.0, 1.0), vec![-1.0, 1.0, 0.0], vec![(-1.0f32).next_down(), 1.0f32.next_up()]),
        (positive.within(0.0, 1.0), vec![smallest, 1.0], vec![0.0, 1.0f32.next_up()]),
        (finite.clamped(-1.0, 1.0), vec![f32::MIN, f32::MAX], vec![]),
    ] {
        assert!(yes.iter().all(|v| field.accepts(f(*v))), "{field:?}");
        assert!(!no.iter().any(|v| field.accepts(f(*v))), "{field:?}");
    }
}

#[test]
fn words_accept_exactly_their_range() {
    let kind = FlatRecordField::u32_in("k", 2, 5);
    assert!([2, 3, 5].into_iter().all(|w| kind.accepts(w)));
    assert!(![0, 1, 6, 1 << 31, u32::MAX].into_iter().any(|w| kind.accepts(w)));
    assert!(FlatRecordField::u32("any").accepts(u32::MAX));
}

#[test]
fn every_item_is_checked() {
    let valid = [3, 2, f(0.0), 0, 1, f(0.5), 1, 0, f(1.0), 0, 0];
    assert!(accepts(&LIST, &valid));
    for item in 0..3 {
        for (word, bad) in [(0, f(-0.1)), (0, f(1.1)), (0, f(f32::NAN)), (1, 2), (2, 2)] {
            let mut words = valid;
            words[2 + item * 3 + word] = bad;
            assert!(!accepts(&LIST, &words), "item {item} word {word}");
        }
    }
}

/// Why `desc` does not resolve (`static` rules would fail to compile with this message).
fn refusal(desc: FlatRecordDesc) -> String {
    let error = std::panic::catch_unwind(|| desc.rules()).expect_err("must be refused");
    match error.downcast::<&'static str>() {
        Ok(message) => (*message).to_owned(),
        Err(error) => *error.downcast::<String>().expect("a message"),
    }
}

#[test]
fn descriptors_that_make_no_sense_do_not_resolve() {
    use FloatConstraint::{Finite, NonNegative, Positive};
    const N: FlatRecordField = FlatRecordField::u32_in("n", 0, 3);
    const AT: FlatRecordField = FlatRecordField::u32("at");
    const V: FlatRecordField = FlatRecordField::f32("v", Finite);
    const MODE: FlatHeaderField = FlatHeaderField { name: "mode", shift: 8, bits: 4, max: 2 };
    const HEADER: FlatRecordHeader = FlatRecordHeader { tag_bits: 4, fields: &[] };
    const POINT: FlatRecordShape =
        FlatRecordShape { name: "Point", tag: 1, fields: &[], tail: FlatRecordTail::None };

    fn leak<T>(values: Vec<T>) -> &'static [T] {
        Vec::leak(values)
    }
    let shapes = |shapes: Vec<FlatRecordShape>| FlatRecordDesc { shapes: leak(shapes), ..TAGGED };
    let header = |tag_bits, fields: Vec<FlatHeaderField>| FlatRecordDesc {
        header: Some(FlatRecordHeader { tag_bits, fields: leak(fields) }),
        ..TAGGED
    };
    let field = |f: FlatRecordField| shapes(vec![FlatRecordShape { fields: leak(vec![f]), ..POINT }]);
    let list = |fixed: Vec<FlatRecordField>, offset, item: Vec<FlatRecordField>| {
        let fields = leak(item);
        let tail = FlatRecordTail::List(FlatRecordList { name: "item", item: "Item", count: "n", offset, fields });
        shapes(vec![FlatRecordShape { fields: leak(fixed), tail, ..POINT }])
    };
    let item = |fields| list(vec![N, AT], Some("at"), fields);

    for (desc, reason) in [
        // Shapes
        (shapes(vec![]), "has a shape"),
        (shapes(vec![POINT; 9]), "too many shapes"),
        (shapes(vec![POINT, POINT]), "its own tag"),
        (shapes(vec![FlatRecordShape { tag: 16, ..POINT }]), "tag fits the header"),
        (FlatRecordDesc { header: None, ..shapes(vec![POINT]) }, "tag fits the header"),
        (FlatRecordDesc { header: None, ..TAGGED }, "without header has one shape"),
        // Header
        (header(0, vec![]), "1 to 31 bits"),
        (header(32, vec![]), "1 to 31 bits"),
        (header(4, vec![FlatHeaderField { bits: 0, ..MODE }]), "fits the header word"),
        (header(4, vec![FlatHeaderField { shift: 30, ..MODE }]), "fits the header word"),
        (header(4, vec![FlatHeaderField { shift: u32::MAX, ..MODE }]), "fits the header word"),
        (header(4, vec![FlatHeaderField { shift: 3, ..MODE }]), "do not overlap"),
        (header(4, vec![MODE, MODE]), "do not overlap"),
        (header(4, vec![FlatHeaderField { max: 16, ..MODE }]), "hold its largest value"),
        (header(4, vec![MODE; 9]), "too many header enums"),
        // Fields
        (field(V.array(0)), "at least one word"),
        (field(FlatRecordField { ty: FlatOpFieldType::StrSlice { max_bytes: 4 }, ..V }), "is U32, ColorRgba or F32"),
        (field(FlatRecordField::color("c").within(0.0, 1.0)), "only U32 and F32"),
        (field(FlatRecordField::u32_in("k", 5, 2)), "not empty"),
        (field(V.within(f64::NAN, 1.0)), "not empty"),
        (field(V.within(0.0, f64::NAN)), "not empty"),
        (field(FlatRecordField::u32("k").within(-1.0, 1.0)), "U32 bounds are exact"),
        (field(FlatRecordField::u32("k").within(0.0, 1.5)), "U32 bounds are exact"),
        (field(FlatRecordField::u32("k").within(0.0, 4294967296.0)), "U32 bounds are exact"),
        (field(FlatRecordField::u32("k").clamped(0.0, 1.0)), "only F32 fields can be clamped"),
        (field(V.within(0.0, f64::INFINITY)), "F32 bounds are finite"),
        (field(V.within(0.0, 0.1)), "F32 bounds are exact"),
        (field(FlatRecordField::f32("v", NonNegative).within(-1.0, 1.0)), "keeps to its constraint"),
        (field(FlatRecordField::f32("v", Positive).clamped(0.0, 1.0)), "keeps to its constraint"),
        (field(V.within(0.0, 1.0).non_decreasing()), "only list items are ordered"),
        (shapes(vec![FlatRecordShape { fields: leak(vec![V; 9]), ..POINT }]), "too many checked fields"),
        // Lists
        (list(vec![AT], Some("at"), vec![V]), "names its count and offset"),
        (list(vec![N], Some("at"), vec![V]), "names its count and offset"),
        (list(vec![N.array(2), AT], Some("at"), vec![V]), "one U32"),
        (list(vec![N], Some("n"), vec![V]), "its own field"),
        (item(vec![]), "at least one word"),
        (item(vec![V.non_decreasing(), V.non_decreasing()]), "one ordered scalar"),
        (item(vec![V.array(2).non_decreasing()]), "one ordered scalar"),
        (item(vec![V.clamped(0.0, 1.0).non_decreasing()]), "is not clamped"),
        (item(vec![AT.non_decreasing()]), "is an F32"),
    ] {
        let message = refusal(desc);
        assert!(message.contains(reason), "`{message}` should mention `{reason}`");
    }
    FlatRecordDesc { header: Some(HEADER), ..item(vec![V]) }.rules();
}

#[test]
fn an_ordered_field_without_a_range_takes_every_finite_value() {
    const FIELDS: &[FlatRecordField] = &[FlatRecordField::f32("t", FloatConstraint::Finite).non_decreasing()];
    const SHAPES: &[FlatRecordShape] = &[FlatRecordShape {
        name: "Items",
        tag: 0,
        fields: &[FlatRecordField::u32_in("n", 0, 3)],
        tail: FlatRecordTail::List(FlatRecordList { name: "item", item: "Item", count: "n", offset: None, fields: FIELDS }),
    }];
    let desc = FlatRecordDesc { shapes: SHAPES, ..LIST };
    assert!(accepts(&desc, &[3, f(f32::MIN), f(-0.0), f(f32::MAX)]));
    assert!(!accepts(&desc, &[2, f(1.0), f(0.5)]));
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(!accepts(&desc, &[1, f(bad)]), "{bad}");
    }
}

#[test]
fn word_slices_validate_monotonic_ends_and_bounds() {
    use crate::flat::record::FlatRecordWordSlices;
    const SLICES: FlatRecordDesc = FlatRecordDesc {
        name: "Slices",
        kind_name: "nv.res.slices",
        header: Some(FlatRecordHeader { tag_bits: 4, fields: &[] }),
        shapes: &[FlatRecordShape {
            name: "Pack",
            tag: 1,
            fields: &[FlatRecordField::u32_in("flags", 0, 1), FlatRecordField::u32_in("n", 1, 4)],
            tail: FlatRecordTail::WordSlices(FlatRecordWordSlices {
                name: "part",
                count: "n",
                max_slice_words: 3,
            }),
        }],
        host_encoder: false,
    };

    // Header(1) + flags(0) + n(2) + ends[6, 9] + slice0[10] (at word 5..6) + slice1[20, 21, 22] (at word 6..9).
    assert!(accepts(&SLICES, &[1, 0, 2, 6, 9, 10, 20, 21, 22]));
    assert!(accepts(&SLICES, &[1, 1, 1, 5, 42]));
    // Zero-length slice (end == prev) rejected.
    assert!(!accepts(&SLICES, &[1, 0, 2, 5, 7, 10, 20]));
    assert!(!accepts(&SLICES, &[1, 0, 2, 6, 6, 10]));
    // Non-monotonic / backwards end rejected.
    assert!(!accepts(&SLICES, &[1, 0, 2, 7, 6, 10, 20]));
    // End inside header/table rejected.
    assert!(!accepts(&SLICES, &[1, 0, 1, 3, 42]));
    // End past total length rejected.
    assert!(!accepts(&SLICES, &[1, 0, 1, 6, 42]));
    assert!(!accepts(&SLICES, &[1, 0, 1, u32::MAX, 42]));
    // Trailing word not covered by last end rejected.
    assert!(!accepts(&SLICES, &[1, 0, 1, 5, 42, 99]));
    // Slice exceeding max_slice_words (4 > 3) rejected.
    assert!(!accepts(&SLICES, &[1, 0, 1, 8, 1, 2, 3, 4]));
    // Truncated end table rejected.
    assert!(!accepts(&SLICES, &[1, 0, 2, 6]));
    // Invalid fixed fields rejected.
    assert!(!accepts(&SLICES, &[1, 2, 1, 5, 42]));
    assert!(!accepts(&SLICES, &[1, 0, 0]));
    assert!(!accepts(&SLICES, &[1, 0, 5, 9, 10, 11, 12, 13, 1, 2, 3, 4, 5]));

    // Zero-count allowed when count range starts at 0.
    const ZERO_OK: FlatRecordDesc = FlatRecordDesc {
        shapes: &[FlatRecordShape {
            name: "Pack",
            tag: 1,
            fields: &[FlatRecordField::u32_in("n", 0, 2)],
            tail: FlatRecordTail::WordSlices(FlatRecordWordSlices {
                name: "part",
                count: "n",
                max_slice_words: 2,
            }),
        }],
        ..SLICES
    };
    assert!(accepts(&ZERO_OK, &[1, 0]));
    assert!(!accepts(&ZERO_OK, &[1, 0, 99]));

    // Invalid descriptor (max_slice_words == 0) refused at resolution.
    const BAD: FlatRecordDesc = FlatRecordDesc {
        shapes: &[FlatRecordShape {
            name: "Pack",
            tag: 1,
            fields: &[FlatRecordField::u32_in("n", 1, 2)],
            tail: FlatRecordTail::WordSlices(FlatRecordWordSlices {
                name: "part",
                count: "n",
                max_slice_words: 0,
            }),
        }],
        ..SLICES
    };
    assert!(refusal(BAD).contains("positive max_slice_words"));
}
