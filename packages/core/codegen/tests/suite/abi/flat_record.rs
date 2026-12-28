//! Flat record readers (`generate_flat_record_files`): every descriptor a template could not render
//! into correct code is refused, and the core records' readers compile and keep their contract.

use nativeview_codec::{
    FlatHeaderField, FlatOpFieldType, FlatRecordDesc, FlatRecordField, FlatRecordHeader,
    FlatRecordList, FlatRecordShape, FlatRecordStr, FlatRecordTail, FlatRecordWordSlices,
    FloatConstraint,
};
use nativeview_codegen::{
    FlatRecordSamples, flat_record_vectors, generate_flat_record_files,
    generate_flat_record_vector_files,
};
use nativeview_tables::tables::CORE_FLAT_RECORDS;

const COUNT: FlatRecordField = FlatRecordField::u32_in("item_count", 0, 8);
const ITEMS: FlatRecordList = FlatRecordList {
    name: "item",
    item: "Item",
    count: "item_count",
    offset: None,
    fields: &[FlatRecordField::color("color")],
};
const SHAPE: FlatRecordShape =
    FlatRecordShape { name: "Only", tag: 0, fields: &[COUNT], tail: FlatRecordTail::List(ITEMS) };
const GOOD: FlatRecordDesc =
    FlatRecordDesc { name: "Good", kind_name: "nv.res.good", header: None, shapes: &[SHAPE], host_encoder: false };
const F: FloatConstraint = FloatConstraint::Finite;
const HEADER: FlatRecordHeader = FlatRecordHeader { tag_bits: 8, fields: &[] };

/// A `'static` field list (constructor calls are not promoted on their own).
macro_rules! fields {
    ($($field:expr),* $(,)?) => {{
        const FIELDS: &[FlatRecordField] = &[$($field),*];
        FIELDS
    }};
}

fn error(desc: FlatRecordDesc) -> String {
    generate_flat_record_files(&[Box::leak(Box::new(desc))]).expect_err("must be refused").to_string()
}

fn with_fields(fields: &'static [FlatRecordField]) -> FlatRecordDesc {
    with_shape(FlatRecordShape { fields, tail: FlatRecordTail::None, ..SHAPE })
}

fn with_shape(shape: FlatRecordShape) -> FlatRecordDesc {
    FlatRecordDesc { shapes: Box::leak(Box::new([shape])), ..GOOD }
}

fn with_list(list: FlatRecordList) -> FlatRecordDesc {
    with_shape(FlatRecordShape { tail: FlatRecordTail::List(list), ..SHAPE })
}

fn with_header(header: FlatRecordHeader) -> FlatRecordDesc {
    FlatRecordDesc { header: Some(header), ..GOOD }
}

#[test]
fn invalid_descriptors_are_refused() {
    const UNIT: FlatRecordField = FlatRecordField::f32("u", F);
    const NINE_FLOATS: &[FlatRecordField] = &[
        FlatRecordField { name: "a", ..UNIT },
        FlatRecordField { name: "b", ..UNIT },
        FlatRecordField { name: "c", ..UNIT },
        FlatRecordField { name: "d", ..UNIT },
        FlatRecordField { name: "e", ..UNIT },
        FlatRecordField { name: "f", ..UNIT },
        FlatRecordField { name: "g", ..UNIT },
        FlatRecordField { name: "h", ..UNIT },
        FlatRecordField { name: "i", ..UNIT },
    ];
    const MODE: FlatHeaderField = FlatHeaderField { name: "mode", shift: 8, bits: 8, max: 1 };
    let cases: Vec<(FlatRecordDesc, &str)> = vec![
        (FlatRecordDesc { name: "good", ..GOOD }, "name must match"),
        (FlatRecordDesc { name: "Class", ..GOOD }, "reserved"),
        (FlatRecordDesc { kind_name: "nv.Res", ..GOOD }, "kind_name"),
        (FlatRecordDesc { shapes: &[], ..GOOD }, "at least one shape"),
        (FlatRecordDesc { shapes: &[SHAPE, SHAPE], ..GOOD }, "exactly one shape"),
        (with_shape(FlatRecordShape { tag: 1, ..SHAPE }), "exactly one shape"),
        (with_shape(FlatRecordShape { name: "only", ..SHAPE }), "shape `only`"),
        // Header
        (with_header(FlatRecordHeader { tag_bits: 0, ..HEADER }), "tag_bits"),
        (with_header(FlatRecordHeader { tag_bits: 32, ..HEADER }), "tag_bits"),
        (with_header(FlatRecordHeader { fields: &[FlatHeaderField { shift: 4, ..MODE }], ..HEADER }), "overlaps"),
        (with_header(FlatRecordHeader { fields: &[FlatHeaderField { shift: 30, ..MODE }], ..HEADER }), "does not fit"),
        (with_header(FlatRecordHeader { fields: &[FlatHeaderField { bits: 0, ..MODE }], ..HEADER }), "does not fit"),
        (with_header(FlatRecordHeader { fields: &[FlatHeaderField { max: 256, ..MODE }], ..HEADER }), "cannot hold its max"),
        (with_header(FlatRecordHeader { fields: &[FlatHeaderField { name: "item_count", ..MODE }], ..HEADER }), "collides"),
        (FlatRecordDesc { shapes: &[SHAPE, SHAPE], ..with_header(HEADER) }, "duplicate tag"),
        (FlatRecordDesc { header: Some(HEADER), ..with_shape(FlatRecordShape { tag: 256, ..SHAPE }) }, "does not fit the header"),
        // Fields
        (with_fields(fields![FlatRecordField::u32("Bad")]), "`Bad` must match"),
        (with_fields(fields![FlatRecordField::u32("class")]), "reserved"),
        (with_fields(fields![FlatRecordField::u32("tag")]), "collides"),
        (with_fields(fields![FlatRecordField::u32("a_b"), FlatRecordField::u32("aB")]), "must match"),
        (with_fields(fields![FlatRecordField::u32("a"), FlatRecordField::u32("a")]), "duplicate field"),
        (with_fields(fields![FlatRecordField::u32("a").array(2)]), "only list items"),
        (with_fields(fields![FlatRecordField::f32("a", F).non_decreasing()]), "only list items"),
        (with_fields(fields![FlatRecordField::u32("a").array(0)]), "1..=1024"),
        (with_fields(fields![FlatRecordField { ty: FlatOpFieldType::StrSlice { max_bytes: 4 }, ..COUNT }]), "must be U32"),
        (with_fields(fields![FlatRecordField { flag: true, ..FlatRecordField::color("a") }]), "flag"),
        (with_fields(fields![FlatRecordField::u32("a").rust_only()]), "for the hosts to check"),
        // Ranges
        (with_fields(fields![FlatRecordField::color("a").within(0.0, 1.0)]), "cannot have a range"),
        (with_fields(fields![FlatRecordField::u32("a").clamped(0.0, 1.0)]), "only F32"),
        (with_fields(fields![FlatRecordField::u32_in("a", 2, 1)]), "empty or not exact"),
        (with_fields(fields![FlatRecordField::u32_in("a", 0, 1 << 31)]), "empty or not exact"),
        (with_fields(fields![FlatRecordField::u32("a").within(0.0, 1.5)]), "empty or not exact"),
        (with_fields(fields![FlatRecordField::f32("a", F).within(0.0, 0.1)]), "empty or not exact"),
        (with_fields(fields![FlatRecordField::f32("a", F).within(0.0, f64::INFINITY)]), "empty or not exact"),
        (with_fields(fields![FlatRecordField::f32("a", FloatConstraint::NonNegative).within(-1.0, 1.0)]), "contradicts"),
        (with_fields(fields![FlatRecordField::f32("a", FloatConstraint::Positive).within(0.0, 1.0)]), "contradicts"),
        (with_fields(fields![FlatRecordField::f32("a", FloatConstraint::Positive).clamped(0.0, 1.0)]), "contradicts"),
        // Lists
        (with_list(FlatRecordList { count: "missing", ..ITEMS }), "needs a U32 field `missing`"),
        (with_list(FlatRecordList { offset: Some("missing"), ..ITEMS }), "needs a U32 field `missing`"),
        (with_list(FlatRecordList { offset: Some("item_count"), ..ITEMS }), "its own field"),
        (with_list(FlatRecordList { fields: &[], ..ITEMS }), "must have a field"),
        (with_list(FlatRecordList { item: "item", ..ITEMS }), "item type"),
        (with_list(FlatRecordList { fields: fields![FlatRecordField::color("c").non_decreasing()], ..ITEMS }), "one F32"),
        (with_shape(FlatRecordShape { fields: fields![FlatRecordField::u32("item_count")], ..SHAPE }), "needs a range"),
        (with_shape(FlatRecordShape { fields: fields![FlatRecordField::u32_in("item_count", 0, 1 << 28)], ..SHAPE }), "2^28"),
        (with_list(FlatRecordList { fields: fields![UNIT.clamped(0.0, 1.0).non_decreasing()], ..ITEMS }), "cannot be clamped"),
        (
            with_list(FlatRecordList {
                fields: fields![UNIT.non_decreasing(), FlatRecordField { name: "v", ..UNIT }.non_decreasing()],
                ..ITEMS
            }),
            "one ordered field",
        ),
        (with_list(FlatRecordList { fields: fields![FlatRecordField::u32_in("c", 0, 1).rust_only()], ..ITEMS }), "only fixed fields"),
        (with_shape(FlatRecordShape { fields: fields![COUNT.array(2)], ..SHAPE }), "only list items"),
        (with_shape(FlatRecordShape { fields: fields![COUNT.rust_only()], ..SHAPE }), "the hosts read it"),
        (with_fields(NINE_FLOATS), "at most 8 fields"),
        // Fields the views leave out still name a local of `decode`
        (with_fields(fields![FlatRecordField::u32_in("size", 0, 1).rust_only()]), "collides"),
        (
            with_shape(FlatRecordShape {
                fields: fields![COUNT, FlatRecordField::u32("header")],
                tail: FlatRecordTail::List(FlatRecordList { offset: Some("header"), ..ITEMS }),
                ..SHAPE
            }),
            "collides",
        ),
        // Encoders
        (FlatRecordDesc { host_encoder: true, ..with_header(HEADER) }, "host_encoder"),
        (FlatRecordDesc { host_encoder: true, ..with_fields(fields![FlatRecordField::u32("a")]) }, "host_encoder"),
        (
            FlatRecordDesc {
                host_encoder: true,
                ..with_list(FlatRecordList { fields: fields![FlatRecordField::color("c").array(2)], ..ITEMS })
            },
            "host_encoder",
        ),
        (
            FlatRecordDesc {
                host_encoder: true,
                ..with_shape(FlatRecordShape { fields: fields![COUNT, FlatRecordField::u32("a")], ..SHAPE })
            },
            "host_encoder",
        ),
        // Strings
        (
            with_shape(FlatRecordShape {
                fields: &[],
                tail: FlatRecordTail::Str(FlatRecordStr { name: "text", max_bytes: 0, policy: None }),
                ..SHAPE
            }),
            "max_bytes",
        ),
        // WordSlices
        (
            with_shape(FlatRecordShape {
                fields: &[COUNT],
                tail: FlatRecordTail::WordSlices(FlatRecordWordSlices {
                    name: "slice",
                    count: "item_count",
                    max_slice_words: 0,
                }),
                ..SHAPE
            }),
            "max_slice_words",
        ),
        (
            with_shape(FlatRecordShape {
                fields: &[COUNT],
                tail: FlatRecordTail::WordSlices(FlatRecordWordSlices {
                    name: "slice",
                    count: "missing",
                    max_slice_words: 16,
                }),
                ..SHAPE
            }),
            "needs a U32 field `missing`",
        ),
        (
            with_shape(FlatRecordShape {
                fields: fields![COUNT.rust_only()],
                tail: FlatRecordTail::WordSlices(FlatRecordWordSlices {
                    name: "slice",
                    count: "item_count",
                    max_slice_words: 16,
                }),
                ..SHAPE
            }),
            "places the word slices",
        ),
    ];
    for (desc, expected) in cases {
        let message = error(desc);
        assert!(message.contains(expected), "`{message}` should mention `{expected}`");
    }
    generate_flat_record_files(&[&GOOD]).expect("the base descriptor is valid");
}

#[test]
fn shapes_of_one_record_must_agree() {
    const A: FlatRecordShape = FlatRecordShape { name: "A", tag: 1, ..SHAPE };
    const OTHER_ITEMS: FlatRecordShape = FlatRecordShape {
        name: "B",
        tag: 2,
        tail: FlatRecordTail::List(FlatRecordList { fields: &[FlatRecordField::u32("color")], ..ITEMS }),
        ..SHAPE
    };
    const OTHER_BOUNDS: FlatRecordShape =
        FlatRecordShape { name: "B", tag: 2, fields: &[FlatRecordField::u32_in("item_count", 0, 9)], ..SHAPE };
    const X: FlatRecordShape =
        FlatRecordShape { name: "A", tag: 1, fields: &[FlatRecordField::u32("x")], tail: FlatRecordTail::None };
    const X_COLOR: FlatRecordShape =
        FlatRecordShape { name: "B", tag: 2, fields: &[FlatRecordField::color("x")], tail: FlatRecordTail::None };
    let tagged = |shapes| FlatRecordDesc { header: Some(HEADER), shapes, ..GOOD };
    assert!(error(tagged(&[A, OTHER_ITEMS])).contains("same items and bounds"));
    assert!(error(tagged(&[A, OTHER_BOUNDS])).contains("same items and bounds"));
    assert!(error(tagged(&[X, X_COLOR])).contains("another type"));
    const X_HIDDEN: FlatRecordShape = FlatRecordShape {
        name: "B",
        tag: 2,
        fields: &[FlatRecordField::u32_in("x", 0, 1).rust_only()],
        tail: FlatRecordTail::None,
    };
    const X_HIDDEN_TOO: FlatRecordShape = FlatRecordShape { name: "C", tag: 3, ..X_HIDDEN };
    assert!(error(tagged(&[X, X_HIDDEN])).contains("collides"));
    assert!(error(tagged(&[X_HIDDEN, X])).contains("collides"));
    const HIDDEN: FlatRecordDesc =
        FlatRecordDesc { header: Some(HEADER), shapes: &[X_HIDDEN, X_HIDDEN_TOO], ..GOOD };
    generate_flat_record_files(&[&HIDDEN]).expect("both shapes hide `x`");
}

/// The count may sit at a different place in every shape.
#[test]
fn lists_may_start_anywhere() {
    const SHAPES: &[FlatRecordShape] = &[
        FlatRecordShape { name: "A", tag: 1, ..SHAPE },
        FlatRecordShape { name: "B", tag: 2, fields: &[FlatRecordField::u32("x"), COUNT], ..SHAPE },
    ];
    const DESC: FlatRecordDesc = FlatRecordDesc { header: Some(HEADER), shapes: SHAPES, ..GOOD };
    let samples = FlatRecordSamples { desc: &DESC, payloads: vec![("two", vec![2, 9, 2, 5, 6])], literals: vec![] };
    let vectors = flat_record_vectors(&samples).expect("vectors");
    assert_eq!(vectors[0].values.as_deref(), Some(&[2, 2, 9, 5, 6][..]), "tag, item_count, x, items");
    let mut names: Vec<_> = vectors.iter().map(|v| &v.name).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), vectors.len(), "names are unique");
}

#[test]
fn payloads_the_record_rejects_are_refused() {
    let samples = FlatRecordSamples { desc: &GOOD, payloads: vec![("bad", vec![9])], literals: vec![] };
    let message = generate_flat_record_vector_files(&[samples]).expect_err("invalid payload").to_string();
    assert!(message.contains("rejects its own payload: bad"), "{message}");
}

/// A literal is written by hand, so it also catches a wrong descriptor.
#[test]
fn literals_the_reader_disagrees_with_are_refused() {
    for (words, values) in [(vec![1, 5], None), (vec![9], Some(vec![9])), (vec![1, 5], Some(vec![1, 6]))] {
        let samples = FlatRecordSamples { desc: &GOOD, payloads: vec![], literals: vec![("one", words, values)] };
        let message = flat_record_vectors(&samples).expect_err("wrong literal").to_string();
        assert!(message.contains("literal: one"), "{message}");
    }
}

/// Hosts check a field only Rust reads but neither expose nor encode it.
#[test]
fn rust_only_fields_are_checked_and_left_out() {
    const DESC: FlatRecordDesc = FlatRecordDesc {
        shapes: &[FlatRecordShape { fields: &[FlatRecordField::u32_in("hidden", 0, 3).rust_only(), COUNT], ..SHAPE }],
        ..GOOD
    };
    let samples = FlatRecordSamples { desc: &DESC, payloads: vec![("one", vec![2, 1, 5])], literals: vec![] };
    let vectors = flat_record_vectors(&samples).expect("vectors");
    assert_eq!(vectors[0].values.as_deref(), Some(&[1, 5][..]), "item_count, items");
    assert!(vectors.iter().any(|v| v.name.contains("hidden above") && v.values.is_none()));
    for file in generate_flat_record_files(&[&DESC]).expect("readers") {
        assert!(!file.content.contains("out.hidden") && !file.content.contains("this.hidden"), "{}", file.relative_path);
        assert!(file.content.contains("hidden > 3"), "{} checks it", file.relative_path);
        assert!(!file.content.contains("ncode"), "{} has no encoder", file.relative_path);
    }
}

#[test]
fn core_readers_are_generated_for_five_languages() {
    let files = generate_flat_record_files(CORE_FLAT_RECORDS).expect("core readers");
    assert_eq!(files.len(), CORE_FLAT_RECORDS.len() * 5);
    assert_eq!(files, generate_flat_record_files(CORE_FLAT_RECORDS).expect("core readers"), "deterministic");
    for file in &files {
        assert!(file.content.contains("DO NOT EDIT"), "{}", file.relative_path);
        assert!(
            file.relative_path.contains(".generated.") || file.relative_path.contains("/generated/"),
            "{} is not covered by .gitignore",
            file.relative_path
        );
    }
}

#[test]
fn word_slices_generates_readers_and_vectors_for_all_five_languages() {
    const SLICE_COUNT: FlatRecordField = FlatRecordField::u32_in("slice_count", 1, 4);
    const PACK: FlatRecordShape = FlatRecordShape {
        name: "Pack",
        tag: 1,
        fields: &[FlatRecordField::u32_in("flags", 0, 1), SLICE_COUNT],
        tail: FlatRecordTail::WordSlices(FlatRecordWordSlices {
            name: "part",
            count: "slice_count",
            max_slice_words: 8,
        }),
    };
    const DESC: FlatRecordDesc = FlatRecordDesc {
        name: "WordSliceRec",
        kind_name: "nv.res.word_slice_rec",
        header: Some(HEADER),
        shapes: &[PACK],
        host_encoder: false,
    };
    let files = generate_flat_record_files(&[&DESC]).expect("word slice readers");
    assert_eq!(files.len(), 5);
    assert!(files[0].content.contains("part_bytes("));
    assert!(files[1].content.contains("partBytes(int i)"));
    assert!(files[2].content.contains("partBytes(int i)"));
    assert!(files[3].content.contains("partBytes(_ i: Int)"));
    assert!(files[4].content.contains("partBytes(i: number)"));

    let samples = FlatRecordSamples {
        desc: &DESC,
        payloads: vec![("two parts", vec![1, 1, 2, 6, 8, 10, 20, 30])],
        literals: vec![(
            "two parts literal",
            vec![1, 0, 2, 6, 8, 11, 22, 33],
            Some(vec![1, 0, 2, 1, 11, 2, 22, 33]),
        )],
    };
    let vectors = flat_record_vectors(&samples).expect("vectors");
    assert_eq!(vectors[0].values.as_deref(), Some(&[1, 1, 2, 1, 10, 2, 20, 30][..]));
    assert!(vectors.iter().any(|v| v.name.contains("empty") && v.values.is_none()));
    assert!(vectors.iter().any(|v| v.name.contains("backwards") && v.values.is_none()));
    assert!(vectors.iter().any(|v| v.name.contains("over max words") && v.values.is_none()));
    let vec_files = generate_flat_record_vector_files(&[samples]).expect("vector files");
    assert_eq!(vec_files.len(), 5);
}

#[test]
fn word_slices_hardening_rejects_shared_list_count_and_pads_min_gt_one_probes() {
    // One shape using Tail::List and another using Tail::WordSlices with the same count field must fail.
    const LIST_SHAPE: FlatRecordShape = FlatRecordShape { name: "AsList", tag: 1, ..SHAPE };
    const SLICES_SHAPE: FlatRecordShape = FlatRecordShape {
        name: "AsSlices",
        tag: 2,
        fields: &[COUNT],
        tail: FlatRecordTail::WordSlices(FlatRecordWordSlices {
            name: "slice",
            count: "item_count",
            max_slice_words: 8,
        }),
    };
    let tagged = |shapes| FlatRecordDesc { header: Some(HEADER), shapes, ..GOOD };
    assert!(error(tagged(&[LIST_SHAPE, SLICES_SHAPE])).contains("cannot share its field"));
    assert!(error(tagged(&[SLICES_SHAPE, LIST_SHAPE])).contains("cannot share its field"));

    // When `count.min > 1`, `at max words` and `over max words` probes pad with `min - 1` slices
    // so `at max words` is accepted instead of rejected for having too few slices.
    const MIN2_COUNT: FlatRecordField = FlatRecordField::u32_in("part_count", 2, 4);
    const MIN2_SHAPE: FlatRecordShape = FlatRecordShape {
        name: "MinTwo",
        tag: 1,
        fields: &[MIN2_COUNT],
        tail: FlatRecordTail::WordSlices(FlatRecordWordSlices {
            name: "part",
            count: "part_count",
            max_slice_words: 4,
        }),
    };
    const MIN2_DESC: FlatRecordDesc = FlatRecordDesc {
        name: "MinTwoSlices",
        kind_name: "nv.res.min_two_slices",
        header: Some(HEADER),
        shapes: &[MIN2_SHAPE],
        host_encoder: false,
    };
    let samples = FlatRecordSamples { desc: &MIN2_DESC, payloads: vec![], literals: vec![] };
    let vectors = flat_record_vectors(&samples).expect("min-2 vectors");
    let at_max = vectors.iter().find(|v| v.name == "MinTwo: part at max words").expect("at max");
    assert!(at_max.values.is_some(), "min-2 at-max-words probe must be valid");
    let over_max = vectors.iter().find(|v| v.name == "MinTwo: part over max words").expect("over max");
    assert!(over_max.values.is_none(), "min-2 over-max-words probe must be rejected");
}
