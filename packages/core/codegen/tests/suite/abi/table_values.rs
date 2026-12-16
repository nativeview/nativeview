//! `nv_tables.generated.h` named field values (`word_enum!` variants, `#[values]` flag bits),
//! `NvTableDesc` aggregates, and capability-module table headers: complete, validated, and
//! compiling as C11 / C++20 with every `_DESC` equal to its Rust `TableDesc`.

use crate::common;

use std::path::Path;

use crate::common::table_desc::{
    compile_and_run_c_check, compile_c_and_cpp_cases, compile_java_table_sources, desc_check, event_table,
};
use nativeview_abi::table::{FieldDesc, FieldKind, NO_VAL_WORD, OptEncoding, Storage, TableDesc, ValueSetDesc};
use nativeview_abi::InteractionEvent;
use nativeview_codegen::abi::spell::screaming;
use nativeview_codegen::{CodegenError, generate_c_abi_header, generate_module_table_header, generate_table_files};
use nativeview_tables::tables::{AriaRole, CORE_TABLE_DESCS, CursorKind, Overflow, TextDecoration};

fn core_header() -> String {
    let files = generate_table_files(CORE_TABLE_DESCS).expect("core tables");
    files.into_iter().find(|f| f.relative_path.ends_with(".h")).expect("C header").content
}

fn module_header(tables: &[&TableDesc]) -> Result<String, CodegenError> {
    generate_module_table_header("demo_cap", tables, &[], &[], "demo/nv_demo_cap_tables.generated.h".into())
        .map(|f| f.content)
}

#[test]
fn every_named_field_value_is_mirrored_once() {
    let h = core_header();
    let mut sets = 0;
    for desc in CORE_TABLE_DESCS {
        if let Some(set) = desc.events {
            let banner = format!("/* `{}` bits. */", set.name);
            assert_eq!(h.matches(&banner).count(), 1, "{} emitted once", set.name);
            sets += 1;
            for (name, value) in set.values {
                let line = format!("#define NV_{}_{} {value}u\n", screaming(set.name), screaming(name));
                assert!(h.contains(&line), "missing `{line}`");
            }
        }
        for f in desc.fields {
            // Every `FieldKind::Enum` field names its variants (`#[derive(WordEnum)]`), so hosts
            // never hand-copy them (`GridLine` has its own `FieldKind::GridLine`).
            assert!(f.kind != FieldKind::Enum || f.values.is_some(), "{}.{}", desc.name, f.name);
            let Some(set) = f.values else { continue };
            let kind_word = if set.flags { "bits" } else { "values" };
            let banner = format!("/* `{}` {kind_word}. */", set.name);
            assert_eq!(h.matches(&banner).count(), 1, "{} emitted once", set.name);
            sets += 1;
            for (name, value) in set.values {
                let line = format!("#define NV_{}_{} {value}u\n", screaming(set.name), screaming(name));
                assert!(h.contains(&line), "missing `{line}`");
            }
        }
    }
    assert!(sets > 30, "{sets} value-carrying fields");
    assert!(h.contains(&format!("#define NV_ARIA_ROLE_SWITCH {}u", AriaRole::Switch.to_word())));
    assert!(h.contains(&format!("#define NV_CURSOR_KIND_NOT_ALLOWED {}u", CursorKind::NotAllowed.to_word())));
    assert!(h.contains(&format!("#define NV_TEXT_DECORATION_LINE_THROUGH {}u", TextDecoration::LINE_THROUGH.bits())));
    assert!(h.contains(&format!("#define NV_INTERACTION_EVENT_SET_PRESS {}u", InteractionEvent::Press.bit())));
    assert!(h.contains("#define NV_TABLE_TYPOGRAPHY_INHERITED 1"));
    assert!(h.contains("#define NV_TABLE_INTERACTION_EVENTS_WORD 0x00u"));
}

static ROLE: ValueSetDesc = ValueSetDesc { name: "Mode", flags: false, values: &[("Off", 0), ("On", 1)] };
static ROLE_OTHER: ValueSetDesc = ValueSetDesc { name: "Mode", flags: false, values: &[("Off", 0), ("Auto", 1)] };
static WIDE: ValueSetDesc = ValueSetDesc { name: "Wide", flags: false, values: &[("Big", 4)] };
static DUP: ValueSetDesc = ValueSetDesc { name: "Dup", flags: false, values: &[("FooBar", 0), ("foo_bar", 1)] };
static ARIA: ValueSetDesc = ValueSetDesc { name: "Aria", flags: false, values: &[("RoleSwitch", 0)] };
static ARIA_ROLE: ValueSetDesc = ValueSetDesc { name: "AriaRole", flags: false, values: &[("Switch", 0)] };
static TABLE_SET: ValueSetDesc = ValueSetDesc { name: "TableVisual", flags: false, values: &[("Key", 0)] };
static EMPTY: ValueSetDesc = ValueSetDesc { name: "Empty", flags: false, values: &[] };
static TRI: ValueSetDesc = ValueSetDesc { name: "Tri", flags: false, values: &[("Off", 0), ("Max", 3)] };
static MULTI_BIT: ValueSetDesc = ValueSetDesc { name: "Bits", flags: true, values: &[("Both", 3)] };
static SAME_VALUE: ValueSetDesc = ValueSetDesc { name: "Twin", flags: false, values: &[("A", 1), ("B", 1)] };
// Dart escapes `Default` to `defaultValue`, which `DefaultValue` already is: distinct C names
// (`NV_ESC_DEFAULT`, `NV_ESC_DEFAULT_VALUE`), one Dart constant.
static ESCAPED: ValueSetDesc =
    ValueSetDesc { name: "Esc", flags: false, values: &[("Default", 0), ("DefaultValue", 1)] };

const fn field(name: &'static str, shift: u8, bits: u8, values: &'static ValueSetDesc) -> FieldDesc {
    FieldDesc {
        name,
        kind: FieldKind::Enum,
        opt_encoding: OptEncoding::Required,
        word: 0,
        shift,
        bits,
        effects: 0,
        val_word: NO_VAL_WORD,
        no_inherit: false,
        values: Some(values),
    }
}

const fn table(name: &'static str, fields: &'static [FieldDesc]) -> TableDesc {
    TableDesc {
        key: nativeview_hash::Key64::of(name),
        name,
        schema_hash: 7,
        storage: Storage::Sparse,
        flags: 2,
        realization_priority: 0,
        semantic_role: None,
        defaults: &[0],
        word_effects: &[4],
        str_words: 0,
        resource_words: 0,
        events_word: NO_VAL_WORD,
        events: None,
        inherited: false,
        fields,
        resource_kinds: &[],
    }
}

static SAME_TWICE: TableDesc = table("nv.same", &[field("a", 0, 2, &ROLE), field("b", 2, 2, &ROLE)]);
static CONFLICT: TableDesc = table("nv.conflict", &[field("a", 0, 2, &ROLE), field("b", 2, 2, &ROLE_OTHER)]);
static TOO_WIDE: TableDesc = table("nv.too_wide", &[field("a", 0, 2, &WIDE)]);
static DUPLICATE: TableDesc = table("nv.duplicate", &[field("a", 0, 2, &DUP)]);
static ACROSS: TableDesc = table("nv.across", &[field("a", 0, 2, &ARIA), field("b", 2, 2, &ARIA_ROLE)]);
static TABLE_NS: TableDesc = table("nv.table_ns", &[field("a", 0, 2, &TABLE_SET)]);
static NO_VALUES: TableDesc = table("nv.no_values", &[field("a", 0, 2, &EMPTY)]);
// The narrow field reuses a set the wide field already emitted: it must still be checked.
static NARROW_REUSE: TableDesc = table("nv.narrow_reuse", &[field("wide", 0, 2, &TRI), field("narrow", 2, 1, &TRI)]);
static NOT_A_FLAG: TableDesc = table("nv.not_a_flag", &[field("a", 0, 2, &MULTI_BIT)]);
static TWIN: TableDesc = table("nv.twin", &[field("a", 0, 2, &SAME_VALUE)]);
static ESCAPE_CLASH: TableDesc = table("nv.escape_clash", &[field("a", 0, 2, &ESCAPED)]);

#[test]
fn value_sets_are_deduplicated_and_validated() {
    let h = module_header(&[&SAME_TWICE]).expect("shared set");
    assert_eq!(h.matches("#define NV_MODE_ON 1u").count(), 1);
    for (t, why) in [
        (&CONFLICT, "defined twice differently"),
        (&TOO_WIDE, "exceeds field"),
        (&DUPLICATE, "duplicate name"),
        (&ACROSS, "NV_ARIA_ROLE_SWITCH"),
        (&TABLE_NS, "outside `TABLE*`"),
        (&NO_VALUES, "at least one value"),
        (&NARROW_REUSE, "exceeds field `narrow`"),
        (&NOT_A_FLAG, "not a single bit"),
        (&TWIN, "duplicate value 1"),
        (&ESCAPE_CLASH, "collides with another member once escaped"),
    ] {
        match module_header(&[t]) {
            Err(CodegenError::Validation(m)) => assert!(m.contains(why), "{}: {m}", t.name),
            other => panic!("{}: expected `{why}`, got {other:?}", t.name),
        }
    }
}

/// Swift and Dart mirror the same value sets as C: every enum field set (including ones no
/// hand-kept list named, like `CursorKind`) and every flag set, keyword-escaped.
#[test]
fn value_sets_reach_swift_and_dart() {
    let files = generate_table_files(CORE_TABLE_DESCS).expect("core tables");
    let text = |suffix: &str| &files.iter().find(|f| f.relative_path.ends_with(suffix)).expect(suffix).content;
    let swift = text("NvTables.generated.swift");
    let dart = text("nv_tables.generated.dart");
    for desc in CORE_TABLE_DESCS {
        for set in desc.events.into_iter().chain(desc.fields.iter().filter_map(|f| f.values)) {
            let head = if set.flags {
                format!("public enum Nv{} {{\n", set.name)
            } else {
                format!("public enum Nv{}: UInt32, Sendable, CaseIterable {{\n", set.name)
            };
            assert_eq!(swift.matches(&head).count(), 1, "Swift {}", set.name);
            assert_eq!(dart.matches(&format!("abstract final class Nv{} {{", set.name)).count(), 1, "Dart {}", set.name);
        }
    }
    for set in [
        "CursorKind",
        "BoxSizing",
        "Direction",
        "InteractionEventSet",
        "ScrollEventSet",
        "LayoutEventSet",
        "TextDecoration",
    ] {
        assert!(swift.contains(&format!("public enum Nv{set}")), "Swift {set}");
    }
    assert!(swift.contains("case none_ = 1") && swift.contains("case wrapReverse = 2"), "escaped + camel");
    assert!(swift.contains("public enum NvTextDecoration {\n    public static let underline: UInt32 = 0x1\n"));
}

#[test]
fn module_header_mirrors_only_the_given_tables() {
    let visual = CORE_TABLE_DESCS.iter().find(|d| d.name == "nv.visual").unwrap();
    let h = module_header(&[visual]).expect("module header");
    assert!(h.contains("#ifndef NV_DEMO_CAP_TABLES_GENERATED_H"));
    assert!(h.contains("#include <nv/host/table_word.h>"));
    assert!(h.contains("NV_TABLE_CONST NvTableDesc NV_TABLE_VISUAL_DESC = {"));
    assert!(!h.contains("NV_TABLE_LAYOUT_KEY"), "only the given tables");
    assert!(!h.contains("NV_TABLE_COUNT") && !h.contains("NV_TABLE_LIST"), "core-only lists");
}

#[test]
fn desc_aggregates_match_rust_in_c11_and_cxx20() {
    if !common::require_tool("clang") || !common::require_tool("clang++") {
        return;
    }
    let dir = std::env::temp_dir().join(format!("nv_table_values_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    common::copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../host-cxx/include/nv/host"),
        &dir.join("nv/host"),
    );
    std::fs::create_dir_all(dir.join("nv/generated")).unwrap();
    std::fs::write(
        dir.join("nv/generated/nv_abi.generated.h"),
        generate_c_abi_header().expect("core abi"),
    )
    .unwrap();
    std::fs::write(dir.join("nv/generated/nv_tables.generated.h"), core_header()).unwrap();
    let visual = CORE_TABLE_DESCS.iter().find(|d| d.name == "nv.visual").unwrap();
    std::fs::create_dir_all(dir.join("demo")).unwrap();
    std::fs::write(dir.join("demo/nv_demo_cap_tables.generated.h"), module_header(&[visual]).unwrap()).unwrap();
    let core = desc_check(CORE_TABLE_DESCS, "<nv/generated/nv_tables.generated.h>");
    let module = desc_check(&[visual], "<demo/nv_demo_cap_tables.generated.h>");
    for (name, program) in [("core", core), ("module", module)] {
        for (ext, compiler, std) in [("c", "clang", "-std=c11"), ("cpp", "clang++", "-std=c++20")] {
            let src = format!("{name}.{ext}");
            std::fs::write(dir.join(&src), &program).unwrap();
            compile_and_run_c_check(&dir, &src, compiler, std);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

static SHARED_OVERFLOW: ValueSetDesc = Overflow::VALUE_SET;
static CONFLICTING_OVERFLOW: ValueSetDesc = ValueSetDesc {
    name: "Overflow",
    flags: false,
    values: &[("Visible", 0), ("Hidden", 1), ("Scroll", 2), ("Auto", 3), ("Clamp", 4)],
};
static MOD_ONLY: ValueSetDesc = ValueSetDesc {
    name: "ModOnlyMode",
    flags: false,
    values: &[("Alpha", 0), ("Beta", 1)],
};
static MOD_USING_CORE_SET: TableDesc = table(
    "nv.demo.media",
    &[
        field("overflow", 0, 3, &SHARED_OVERFLOW),
        field("mode", 3, 2, &MOD_ONLY),
    ],
);
static MOD_USING_CORE_SET_B: TableDesc = table(
    "nv.demo.media_b",
    &[field("overflow", 0, 3, &SHARED_OVERFLOW)],
);
static MOD_CONFLICTING_CORE_SET: TableDesc = table(
    "nv.demo.bad_media",
    &[field("overflow", 0, 3, &CONFLICTING_OVERFLOW)],
);

#[test]
fn core_and_module_shared_word_enum_deduplicates_across_all_targets() {
    let swift_mod = nativeview_codegen::generate_swift_module_table_file("NvDemoTables", &[&MOD_USING_CORE_SET], CORE_TABLE_DESCS, &[], "demo/NvDemoTables.generated.swift".into()).expect("swift module tables");
    assert!(!swift_mod.content.contains("enum Overflow") && !swift_mod.content.contains("enum NvOverflow"));
    assert!(swift_mod.content.contains("public enum ModOnlyMode: UInt32"));

    let dart_mod = nativeview_codegen::generate_dart_module_table_file("NvDemoTables", "nvDemoTables", &[&MOD_USING_CORE_SET], CORE_TABLE_DESCS, &[], "packages/modules/demo/dart/lib/src/nv_demo_tables.generated.dart".into()).expect("dart module tables");
    assert!(!dart_mod.content.contains("class NvOverflow") && dart_mod.content.contains("abstract final class NvModOnlyMode"));

    let java_mod = nativeview_codegen::generate_java_module_table_file("io.github.nativeview.modules.demo.generated", "NvDemoTables", &[&MOD_USING_CORE_SET], CORE_TABLE_DESCS, &[], "demo/NvDemoTables.java".into()).expect("java module tables").content;
    assert!(!java_mod.contains("class Overflow") && java_mod.contains("public static final class ModOnlyMode"));

    let c_mod_a = generate_module_table_header("demo_a", &[&MOD_USING_CORE_SET], CORE_TABLE_DESCS, &[], "demo/a.generated.h".into()).expect("c module header a").content;
    let c_mod_b = generate_module_table_header("demo_b", &[&MOD_USING_CORE_SET_B], CORE_TABLE_DESCS, &[], "demo/b.generated.h".into()).expect("c module header b").content;
    assert!(c_mod_a.contains("#ifndef NV_OVERFLOW_HIDDEN\n#define NV_OVERFLOW_HIDDEN 1u\n#endif\n"));
    assert!(c_mod_b.contains("#ifndef NV_OVERFLOW_AUTO\n#define NV_OVERFLOW_AUTO 3u\n#endif\n"));

    for (label, res) in [
        ("c", generate_module_table_header("bad", &[&MOD_CONFLICTING_CORE_SET], CORE_TABLE_DESCS, &[], "bad.h".into()).map(|_| ())),
        ("swift", nativeview_codegen::generate_swift_module_table_file("NvBadTables", &[&MOD_CONFLICTING_CORE_SET], CORE_TABLE_DESCS, &[], "bad/NvBadTables.generated.swift".into()).map(|_| ())),
        ("dart", nativeview_codegen::generate_dart_module_table_file("NvBadTables", "nvBadTables", &[&MOD_CONFLICTING_CORE_SET], CORE_TABLE_DESCS, &[], "bad.generated.dart".into()).map(|_| ())),
        ("java", nativeview_codegen::generate_java_module_table_file("io.github.nativeview.modules.bad.generated", "NvBadTables", &[&MOD_CONFLICTING_CORE_SET], CORE_TABLE_DESCS, &[], "bad/NvBadTables.java".into()).map(|_| ())),
    ] {
        match res {
            Err(CodegenError::Validation(m)) => assert!(m.contains("defined twice differently"), "{label}: unexpected validation error: {m}"),
            other => panic!("{label}: expected conflict error, got {other:?}"),
        }
    }

    let core_h = core_header();
    compile_c_and_cpp_cases(
        "shared_enum",
        &[("nv/generated/nv_tables.generated.h", &core_h), ("demo/a.generated.h", &c_mod_a), ("demo/b.generated.h", &c_mod_b)],
        &[
            ("core_first", "#include <nv/generated/nv_tables.generated.h>\n#include <demo/a.generated.h>\n#include <demo/b.generated.h>\n#include <stdio.h>\nint main(void) { int bad = (NV_OVERFLOW_HIDDEN != 1u) + (NV_OVERFLOW_AUTO != 3u) + (NV_MOD_ONLY_MODE_BETA != 1u); printf(\"bad %d\\n\", bad); return bad; }\n"),
            ("mod_first", "#include <demo/a.generated.h>\n#include <demo/b.generated.h>\n#include <nv/generated/nv_tables.generated.h>\n#include <stdio.h>\nint main(void) { int bad = (NV_OVERFLOW_HIDDEN != 1u) + (NV_OVERFLOW_AUTO != 3u) + (NV_MOD_ONLY_MODE_BETA != 1u); printf(\"bad %d\\n\", bad); return bad; }\n"),
            ("standalone", "#include <demo/a.generated.h>\n#include <stdio.h>\nint main(void) { int bad = (NV_OVERFLOW_HIDDEN != 1u) + (NV_OVERFLOW_AUTO != 3u); printf(\"bad %d\\n\", bad); return bad; }\n"),
        ],
    );
}

#[test]
fn cross_module_shared_value_sets_emit_once_and_omit_in_consumers() {
    let shared: &[&ValueSetDesc] = &[&SHARED_OVERFLOW];

    let c_shared = nativeview_codegen::generate_shared_value_sets_c("media_fit", shared, "media_fit/nv_media_fit_values.generated.h".into()).expect("c shared values").content;
    assert!(c_shared.contains("#ifndef NV_MEDIA_FIT_VALUES_GENERATED_H") && c_shared.contains("#ifndef NV_OVERFLOW_AUTO\n#define NV_OVERFLOW_AUTO 3u\n#endif\n"));

    let swift_shared = nativeview_codegen::generate_shared_value_sets_swift(shared, "media_fit/NvMediaFitValues.generated.swift".into()).expect("swift shared values").content;
    assert!(swift_shared.contains("public enum NvOverflow: UInt32, Sendable, CaseIterable") && swift_shared.contains("case auto = 3"));

    let java_shared = nativeview_codegen::generate_shared_value_sets_java("io.github.nativeview.mediafit.generated", "NvMediaFitValues", shared, "media_fit/NvMediaFitValues.java".into()).expect("java shared values").content;
    assert!(java_shared.contains("package io.github.nativeview.mediafit.generated;") && java_shared.contains("public static final class Overflow") && java_shared.contains("public static final int AUTO = 3;"));

    let dart_shared = nativeview_codegen::generate_shared_value_sets_dart(shared, "media_fit/nv_media_fit_values.generated.dart".into()).expect("dart shared values").content;
    assert!(dart_shared.contains("abstract final class NvOverflow") && dart_shared.contains("static const int auto = 3;"));

    let ts_shared = nativeview_codegen::generate_shared_value_sets_ts(shared, "media_fit/nv_media_fit_values.generated.ts".into()).expect("ts shared values").content;
    assert!(ts_shared.contains("export const NvOverflow = Object.freeze({") && ts_shared.contains("AUTO: 3,"));

    let swift_consumer = nativeview_codegen::generate_swift_module_table_file("NvDemoTables", &[&MOD_USING_CORE_SET], &[], shared, "demo/NvDemoTables.generated.swift".into()).expect("swift consumer").content;
    assert!(!swift_consumer.contains("Overflow") && swift_consumer.contains("public enum ModOnlyMode: UInt32"));

    let java_consumer = nativeview_codegen::generate_java_module_table_file("io.github.nativeview.modules.demo.generated", "NvDemoTables", &[&MOD_USING_CORE_SET], &[], shared, "demo/NvDemoTables.java".into()).expect("java consumer").content;
    assert!(!java_consumer.contains("class Overflow") && java_consumer.contains("public static final class ModOnlyMode"));

    let dart_consumer = nativeview_codegen::generate_dart_module_table_file("NvDemoTables", "nvDemoTables", &[&MOD_USING_CORE_SET], &[], shared, "demo/nv_demo_tables.generated.dart".into()).expect("dart consumer").content;
    assert!(!dart_consumer.contains("class NvOverflow") && dart_consumer.contains("abstract final class NvModOnlyMode"));

    let ts_consumer = nativeview_codegen::generate_ts_module_table_file("NV_DEMO_TABLES", &[&MOD_USING_CORE_SET], &[], shared, "demo/nv_demo_tables.generated.ts".into()).expect("ts consumer").content;
    assert!(!ts_consumer.contains("NvOverflow") && ts_consumer.contains("export const NvModOnlyMode"));

    let conflict = nativeview_codegen::generate_dart_module_table_file("NvBadTables", "nvBadTables", &[&MOD_CONFLICTING_CORE_SET], &[], shared, "bad.generated.dart".into());
    assert!(matches!(conflict, Err(CodegenError::Validation(m)) if m.contains("defined twice differently")));

    let c_consumer_a = generate_module_table_header("demo_a", &[&MOD_USING_CORE_SET], &[], shared, "demo/a.generated.h".into()).expect("c consumer a").content;
    let c_consumer_b = generate_module_table_header("demo_b", &[&MOD_USING_CORE_SET_B], &[], shared, "demo/b.generated.h".into()).expect("c consumer b").content;
    let c_dup_core = core_header();
    let dup_scroll = CORE_TABLE_DESCS.iter().find(|d| d.name == "nv.scroll").expect("core nv.scroll");
    let c_dup_mod = generate_module_table_header("scroll", &[dup_scroll], CORE_TABLE_DESCS, shared, "nv/scroll/nv_scroll_tables.generated.h".into()).expect("c transitional dup").content;
    assert!(c_dup_mod.contains("#ifndef NV_TABLE_SCROLL_DEFINED"));
    compile_c_and_cpp_cases(
        "shared_mod_values",
        &[
            ("media_fit/nv_media_fit_values.generated.h", &c_shared),
            ("demo/a.generated.h", &c_consumer_a),
            ("demo/b.generated.h", &c_consumer_b),
            ("nv/generated/nv_tables.generated.h", &c_dup_core),
            ("nv/scroll/nv_scroll_tables.generated.h", &c_dup_mod),
        ],
        &[
            ("shared_a_b", "#include <media_fit/nv_media_fit_values.generated.h>\n#include <demo/a.generated.h>\n#include <demo/b.generated.h>\n#include <stdio.h>\nint main(void) { int bad = (NV_OVERFLOW_AUTO != 3u) + (NV_MOD_ONLY_MODE_BETA != 1u) + (NV_TABLE_DEMO_MEDIA_B_WORDS != 1u); printf(\"bad %d\\n\", bad); return bad; }\n"),
            ("a_shared_b", "#include <demo/a.generated.h>\n#include <media_fit/nv_media_fit_values.generated.h>\n#include <demo/b.generated.h>\n#include <stdio.h>\nint main(void) { int bad = (NV_OVERFLOW_AUTO != 3u) + (NV_MOD_ONLY_MODE_BETA != 1u) + (NV_TABLE_DEMO_MEDIA_B_WORDS != 1u); printf(\"bad %d\\n\", bad); return bad; }\n"),
            ("b_a_shared", "#include <demo/b.generated.h>\n#include <demo/a.generated.h>\n#include <media_fit/nv_media_fit_values.generated.h>\n#include <stdio.h>\nint main(void) { int bad = (NV_OVERFLOW_AUTO != 3u) + (NV_MOD_ONLY_MODE_BETA != 1u) + (NV_TABLE_DEMO_MEDIA_B_WORDS != 1u); printf(\"bad %d\\n\", bad); return bad; }\n"),
            ("dup_core_first", "#include <nv/generated/nv_tables.generated.h>\n#include <nv/scroll/nv_scroll_tables.generated.h>\n#include <stdio.h>\nint main(void) { int bad = (NV_TABLE_SCROLL_DESC.words != NV_TABLE_SCROLL_WORDS) + (NV_TABLE_SCROLL_WORD_EFFECTS[0] != NV_TABLE_SCROLL_DESC.word_effects[0]); printf(\"bad %d\\n\", bad); return bad; }\n"),
            ("dup_mod_first", "#include <nv/scroll/nv_scroll_tables.generated.h>\n#include <nv/generated/nv_tables.generated.h>\n#include <stdio.h>\nint main(void) { int bad = (NV_TABLE_SCROLL_DESC.words != NV_TABLE_SCROLL_WORDS) + (NV_TABLE_SCROLL_WORD_EFFECTS[0] != NV_TABLE_SCROLL_DESC.word_effects[0]); printf(\"bad %d\\n\", bad); return bad; }\n"),
        ],
    );
}

static MOD_EVENTS: ValueSetDesc = ValueSetDesc {
    name: "ModInputEventSet",
    flags: true,
    values: &[("Change", 1), ("Submit", 2), ("CompositionEnd", 16)],
};
static MOD_EVENT_FIELDS: &[FieldDesc] = &[FieldDesc {
    name: "mode",
    kind: FieldKind::Enum,
    opt_encoding: OptEncoding::Required,
    word: 1,
    shift: 0,
    bits: 2,
    effects: 0x04,
    val_word: NO_VAL_WORD,
    no_inherit: false,
    values: Some(&MOD_ONLY),
}];
static MOD_EVENT_TABLE: TableDesc = event_table("nv.mod_input", &MOD_EVENTS, MOD_EVENT_FIELDS);

static BIT31_EVENTS: ValueSetDesc =
    ValueSetDesc { name: "NvHighBitEventSet", flags: true, values: &[("Low", 1), ("High", 1u32 << 31)] };
static BIT31_FLAGS: ValueSetDesc =
    ValueSetDesc { name: "HighBitFlags", flags: true, values: &[("A", 1), ("Top", 1u32 << 31)] };
static BIT31_TABLE: TableDesc = event_table(
    "nv.high_bit",
    &BIT31_EVENTS,
    &[FieldDesc {
        name: "mask",
        kind: FieldKind::U32,
        opt_encoding: OptEncoding::Required,
        word: 1,
        shift: 0,
        bits: 32,
        effects: 0x04,
        val_word: NO_VAL_WORD,
        no_inherit: false,
        values: Some(&BIT31_FLAGS),
    }],
);

static EV_EMPTY: ValueSetDesc = ValueSetDesc { name: "EmptyEventSet", flags: true, values: &[] };
static EV_ZERO: ValueSetDesc = ValueSetDesc { name: "ZeroBitEventSet", flags: true, values: &[("Bad", 0)] };
static EV_MULTI: ValueSetDesc = ValueSetDesc { name: "MultiBitEventSet", flags: true, values: &[("Bad", 3)] };
static EV_DUP_BIT: ValueSetDesc =
    ValueSetDesc { name: "DupBitEventSet", flags: true, values: &[("First", 2), ("Second", 2)] };
static EV_DUP_NAME: ValueSetDesc =
    ValueSetDesc { name: "DupNameEventSet", flags: true, values: &[("FooBar", 1), ("foo_bar", 2)] };
static EV_ESC_CLASH: ValueSetDesc =
    ValueSetDesc { name: "EscEventSet", flags: true, values: &[("Default", 1), ("DefaultValue", 2)] };

static T_EV_EMPTY: TableDesc = event_table("nv.ev_empty", &EV_EMPTY, &[]);
static T_EV_ZERO: TableDesc = event_table("nv.ev_zero", &EV_ZERO, &[]);
static T_EV_MULTI: TableDesc = event_table("nv.ev_multi", &EV_MULTI, &[]);
static T_EV_DUP_BIT: TableDesc = event_table("nv.ev_dup_bit", &EV_DUP_BIT, &[]);
static T_EV_DUP_NAME: TableDesc = event_table("nv.ev_dup_name", &EV_DUP_NAME, &[]);
static T_EV_ESC_CLASH: TableDesc = event_table("nv.ev_esc", &EV_ESC_CLASH, &[]);

#[test]
fn module_table_events_bit31_java_and_validation() {
    let c_mod = generate_module_table_header("mod_input", &[&MOD_EVENT_TABLE], CORE_TABLE_DESCS, &[], "mod/nv_mod_input_tables.generated.h".into())
        .expect("c mod events").content;
    assert!(c_mod.contains("#ifndef NV_TABLE_MOD_INPUT_DEFINED") && c_mod.contains("#ifndef NV_ENUM_NV_MOD_INPUT_EVENT_DEFINED"));
    assert!(c_mod.contains("NV_MOD_INPUT_EVENT_CHANGE = 0,") && c_mod.contains("NV_MOD_INPUT_EVENT_COMPOSITION_END = 4,"));
    assert!(c_mod.contains("#define NV_MOD_INPUT_EVENT_SET_CHANGE 1u") && c_mod.contains("#define NV_MOD_INPUT_EVENT_SET_COMPOSITION_END 16u"));

    let swift_mod = nativeview_codegen::generate_swift_module_table_file("NvModInputTables", &[&MOD_EVENT_TABLE], CORE_TABLE_DESCS, &[], "mod/NvModInputTables.generated.swift".into())
        .expect("swift mod events").content;
    assert!(swift_mod.contains("public enum Event: UInt32, Sendable, CaseIterable") && swift_mod.contains("case compositionEnd = 4"));
    assert!(swift_mod.contains("public enum Listeners") && swift_mod.contains("public static let compositionEnd: UInt32 = 0x10"));

    let java_mod = nativeview_codegen::generate_java_module_table_file("io.github.nativeview.modules.modinput.generated", "NvModInputTables", &[&MOD_EVENT_TABLE], CORE_TABLE_DESCS, &[], "mod/NvModInputTables.java".into())
        .expect("java mod events").content;
    assert!(java_mod.contains("public static final class Event") && java_mod.contains("public static final int COMPOSITION_END = 4;"));
    assert!(java_mod.contains("public static final class Listeners") && java_mod.contains("public static final int COMPOSITION_END = 0x00000010;"));

    let dart_mod = nativeview_codegen::generate_dart_module_table_file("NvModInputTables", "nvModInputTables", &[&MOD_EVENT_TABLE], CORE_TABLE_DESCS, &[], "mod/nv_mod_input_tables.generated.dart".into())
        .expect("dart mod events").content;
    assert!(dart_mod.contains("static const int eventCompositionEnd = 4;") && dart_mod.contains("static const int listenerCompositionEnd = 16;"));

    let ts_mod = nativeview_codegen::generate_ts_module_table_file("NV_MOD_INPUT_TABLES", &[&MOD_EVENT_TABLE], CORE_TABLE_DESCS, &[], "mod/nv_mod_input_tables.generated.ts".into())
        .expect("ts mod events").content;
    assert!(ts_mod.contains("COMPOSITION_END: 4,") && ts_mod.contains("COMPOSITION_END: 16,"));

    // Bit-31 hex literals in Java (`Listeners`, `Values`, `NvSharedValues`) + no `NvNv*` double prefix in C.
    let c_bit31 = generate_module_table_header("high_bit", &[&BIT31_TABLE], &[], &[], "mod/nv_high_bit.generated.h".into())
        .expect("c bit31").content;
    assert!(c_bit31.contains("#ifndef NV_ENUM_NV_HIGH_BIT_EVENT_DEFINED") && c_bit31.contains("typedef enum NvHighBitEvent {"));
    assert!(c_bit31.contains("NV_HIGH_BIT_EVENT_HIGH = 31,") && !c_bit31.contains("NvNv") && !c_bit31.contains("NV_ENUM_NV_NV_") && !c_bit31.contains("NV_NV_HIGH_BIT_EVENT_HIGH"));

    let java_bit31 = nativeview_codegen::generate_java_module_table_file("io.github.nativeview.modules.highbit.generated", "NvHighBitTables", &[&BIT31_TABLE], &[], &[], "mod/NvHighBitTables.java".into())
        .expect("java bit31").content;
    assert!(java_bit31.contains("public static final int HIGH = 0x80000000;") && java_bit31.contains("public static final int TOP = 0x80000000;"));
    let java_shared_bit31 = nativeview_codegen::generate_shared_value_sets_java("io.github.nativeview.modules.highbit.generated", "NvHighBitSharedValues", &[&BIT31_FLAGS], "mod/NvHighBitSharedValues.java".into())
        .expect("java shared bit31").content;
    assert!(java_shared_bit31.contains("public static final int TOP = 0x80000000;"));
    compile_java_table_sources("bit31_tables", &[
        ("io/github/nativeview/modules/highbit/generated/NvHighBitTables.java", &java_bit31),
        ("io/github/nativeview/modules/highbit/generated/NvHighBitSharedValues.java", &java_shared_bit31),
    ]);

    // Negative `event_enum_model` validation tests.
    for (t, why) in [
        (&T_EV_EMPTY, "at least one variant"),
        (&T_EV_ZERO, "not a single bit"),
        (&T_EV_MULTI, "not a single bit"),
        (&T_EV_DUP_BIT, "duplicate event bit mask"),
        (&T_EV_DUP_NAME, "duplicate event variant name"),
        (&T_EV_ESC_CLASH, "collides with another variant"),
    ] {
        match module_header(&[t]) {
            Err(CodegenError::Validation(m)) => assert!(m.contains(why), "{}: {m}", t.name),
            other => panic!("{}: expected `{why}`, got {other:?}", t.name),
        }
    }

    // C/C++ include-order coexistence between core headers and a module table header with events.
    let (core_abi, core_tbl) = (generate_c_abi_header().expect("core abi"), core_header());
    let body = "int main(void) { int bad = (NV_MOD_INPUT_EVENT_CHANGE != 0) + (NV_MOD_INPUT_EVENT_COMPOSITION_END != 4) + (NV_MOD_INPUT_EVENT_SET_COMPOSITION_END != 16u); printf(\"bad %d\\n\", bad); return bad; }\n";
    let abi_then_mod = format!("#include <nv/generated/nv_abi.generated.h>\n#include <nv/generated/nv_tables.generated.h>\n#include <mod/nv_mod_input_tables.generated.h>\n#include <stdio.h>\n{body}");
    let mod_then_abi = format!("#include <mod/nv_mod_input_tables.generated.h>\n#include <nv/generated/nv_abi.generated.h>\n#include <nv/generated/nv_tables.generated.h>\n#include <stdio.h>\n{body}");
    compile_c_and_cpp_cases(
        "mod_events_coexist",
        &[
            ("nv/generated/nv_abi.generated.h", &core_abi),
            ("nv/generated/nv_tables.generated.h", &core_tbl),
            ("mod/nv_mod_input_tables.generated.h", &c_mod),
        ],
        &[("abi_then_mod", &abi_then_mod), ("mod_then_abi", &mod_then_abi)],
    );
}
