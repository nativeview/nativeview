//! `nve_tables.generated.h` named field values (`word_enum!` variants, `#[values]` flag bits),
//! `NveTableDesc` aggregates, and capability-module table headers: complete, validated, and
//! compiling as C11 / C++20 with every `_DESC` equal to its Rust `TableDesc`.

mod common;

use std::path::Path;
use std::process::Command;

use nve_abi::table::{FieldDesc, FieldKind, NO_VAL_WORD, OptEncoding, Storage, TableDesc, ValueSetDesc};
use nve_abi::InteractionEvent;
use nve_codegen::abi::spell::screaming;
use nve_codegen::{CodegenError, generate_module_table_header, generate_table_files};
use nve_tables::tables::{AriaRole, CORE_TABLE_DESCS, CursorKind, TextDecoration};

fn core_header() -> String {
    let files = generate_table_files(CORE_TABLE_DESCS).expect("core tables");
    files.into_iter().find(|f| f.relative_path.ends_with(".h")).expect("C header").content
}

fn module_header(tables: &[&TableDesc]) -> Result<String, CodegenError> {
    generate_module_table_header("demo_cap", tables, &[], &[], "demo/nve_demo_cap_tables.generated.h".into())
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
                let line = format!("#define NVE_{}_{} {value}u\n", screaming(set.name), screaming(name));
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
                let line = format!("#define NVE_{}_{} {value}u\n", screaming(set.name), screaming(name));
                assert!(h.contains(&line), "missing `{line}`");
            }
        }
    }
    assert!(sets > 30, "{sets} value-carrying fields");
    assert!(h.contains(&format!("#define NVE_ARIA_ROLE_SWITCH {}u", AriaRole::Switch.to_word())));
    assert!(h.contains(&format!("#define NVE_CURSOR_KIND_NOT_ALLOWED {}u", CursorKind::NotAllowed.to_word())));
    assert!(h.contains(&format!("#define NVE_TEXT_DECORATION_LINE_THROUGH {}u", TextDecoration::LINE_THROUGH.bits())));
    assert!(h.contains(&format!("#define NVE_INTERACTION_EVENT_SET_PRESS {}u", InteractionEvent::Press.bit())));
    assert!(h.contains("#define NVE_TABLE_TYPOGRAPHY_INHERITED 1"));
    assert!(h.contains("#define NVE_TABLE_INTERACTION_EVENTS_WORD 0x00u"));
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
// (`NVE_ESC_DEFAULT`, `NVE_ESC_DEFAULT_VALUE`), one Dart constant.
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
        key: nve_hash::Key64::of(name),
        name,
        schema_hash: 7,
        storage: Storage::Sparse,
        flags: 2,
        realization_priority: 0,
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

static SAME_TWICE: TableDesc = table("nve.same", &[field("a", 0, 2, &ROLE), field("b", 2, 2, &ROLE)]);
static CONFLICT: TableDesc = table("nve.conflict", &[field("a", 0, 2, &ROLE), field("b", 2, 2, &ROLE_OTHER)]);
static TOO_WIDE: TableDesc = table("nve.too_wide", &[field("a", 0, 2, &WIDE)]);
static DUPLICATE: TableDesc = table("nve.duplicate", &[field("a", 0, 2, &DUP)]);
static ACROSS: TableDesc = table("nve.across", &[field("a", 0, 2, &ARIA), field("b", 2, 2, &ARIA_ROLE)]);
static TABLE_NS: TableDesc = table("nve.table_ns", &[field("a", 0, 2, &TABLE_SET)]);
static NO_VALUES: TableDesc = table("nve.no_values", &[field("a", 0, 2, &EMPTY)]);
// The narrow field reuses a set the wide field already emitted: it must still be checked.
static NARROW_REUSE: TableDesc = table("nve.narrow_reuse", &[field("wide", 0, 2, &TRI), field("narrow", 2, 1, &TRI)]);
static NOT_A_FLAG: TableDesc = table("nve.not_a_flag", &[field("a", 0, 2, &MULTI_BIT)]);
static TWIN: TableDesc = table("nve.twin", &[field("a", 0, 2, &SAME_VALUE)]);
static ESCAPE_CLASH: TableDesc = table("nve.escape_clash", &[field("a", 0, 2, &ESCAPED)]);

#[test]
fn value_sets_are_deduplicated_and_validated() {
    let h = module_header(&[&SAME_TWICE]).expect("shared set");
    assert_eq!(h.matches("#define NVE_MODE_ON 1u").count(), 1);
    for (t, why) in [
        (&CONFLICT, "defined twice differently"),
        (&TOO_WIDE, "exceeds field"),
        (&DUPLICATE, "duplicate name"),
        (&ACROSS, "NVE_ARIA_ROLE_SWITCH"),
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
    let swift = text("NveTables.generated.swift");
    let dart = text("nve_tables.generated.dart");
    for desc in CORE_TABLE_DESCS {
        for set in desc.events.into_iter().chain(desc.fields.iter().filter_map(|f| f.values)) {
            let head = if set.flags {
                format!("public enum Nve{} {{\n", set.name)
            } else {
                format!("public enum Nve{}: UInt32, Sendable, CaseIterable {{\n", set.name)
            };
            assert_eq!(swift.matches(&head).count(), 1, "Swift {}", set.name);
            assert_eq!(dart.matches(&format!("abstract final class Nve{} {{", set.name)).count(), 1, "Dart {}", set.name);
        }
    }
    for set in [
        "CursorKind",
        "StreamSlotRole",
        "BoxSizing",
        "Direction",
        "InputMode",
        "InteractionEventSet",
        "TextInputEventSet",
        "ScrollEventSet",
        "LayoutEventSet",
        "TextDecoration",
    ] {
        assert!(swift.contains(&format!("public enum Nve{set}")), "Swift {set}");
    }
    assert!(swift.contains("case none_ = 3") && swift.contains("case scaleDown = 4"), "escaped + camel");
    assert!(swift.contains("public enum NveTextDecoration {\n    public static let underline: UInt32 = 0x1\n"));
}

#[test]
fn module_header_mirrors_only_the_given_tables() {
    let visual = CORE_TABLE_DESCS.iter().find(|d| d.name == "nve.visual").unwrap();
    let h = module_header(&[visual]).expect("module header");
    assert!(h.contains("#ifndef NVE_DEMO_CAP_TABLES_GENERATED_H"));
    assert!(h.contains("#include <nve/host/table_word.h>"));
    assert!(h.contains("NVE_TABLE_CONST NveTableDesc NVE_TABLE_VISUAL_DESC = {"));
    assert!(!h.contains("NVE_TABLE_LAYOUT_KEY"), "only the given tables");
    assert!(!h.contains("NVE_TABLE_COUNT") && !h.contains("NVE_TABLE_LIST"), "core-only lists");
}

/// A program returning the number of `_DESC` fields that differ from the Rust descriptors.
fn desc_check(tables: &[&TableDesc], include: &str) -> String {
    let mut body = format!("#include {include}\n#include <stdio.h>\nint main(void) {{\n  int bad = 0;\n");
    for d in tables {
        let t = d.name.trim_start_matches("nve.").replace('.', "_").to_ascii_uppercase();
        let last = d.word_effects.len() - 1;
        body.push_str(&format!(
            "  bad += NVE_TABLE_{t}_DESC.key != {}ULL || NVE_TABLE_{t}_DESC.schema_hash != {}ULL\n    \
             || NVE_TABLE_{t}_DESC.name_len != {}u || NVE_TABLE_{t}_DESC.name[0] != 'n'\n    \
             || NVE_TABLE_{t}_DESC.storage != {}u || NVE_TABLE_{t}_DESC.flags != {}u\n    \
             || NVE_TABLE_{t}_DESC.words != {}u || NVE_TABLE_{t}_DESC.str_words != {}u\n    \
             || NVE_TABLE_{t}_DESC.resource_words != {}u || NVE_TABLE_{t}_DESC.defaults[{last}] != {}u\n    \
             || NVE_TABLE_{t}_DESC.word_effects[{last}] != {}u;\n",
            d.key.0,
            d.schema_hash,
            d.name.len(),
            d.storage as u8,
            d.flags,
            d.words(),
            d.str_words,
            d.resource_words,
            d.defaults[last],
            d.word_effects[last],
        ));
    }
    body.push_str("  printf(\"bad %d\\n\", bad);\n  return bad;\n}\n");
    body
}

fn compile_and_run(dir: &Path, src: &str, compiler: &str, std: &str) {
    let bin = dir.join(format!("{src}.{compiler}.bin"));
    let out = Command::new(compiler)
        .current_dir(dir)
        .args([std, "-Wall", "-Wextra", "-Werror", "-pedantic", "-I.", src, "-o"])
        .arg(&bin)
        .output()
        .expect("spawn compiler");
    assert!(out.status.success(), "{compiler} {src}:\n{}", String::from_utf8_lossy(&out.stderr));
    let run = Command::new(&bin).output().expect("run check");
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "bad 0", "{compiler} {src}");
}

#[test]
fn desc_aggregates_match_rust_in_c11_and_cxx20() {
    if !common::require_tool("clang") || !common::require_tool("clang++") {
        return;
    }
    let dir = std::env::temp_dir().join(format!("nve_table_values_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    common::copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../host-cxx/include/nve/host"),
        &dir.join("nve/host"),
    );
    std::fs::create_dir_all(dir.join("nve/generated")).unwrap();
    std::fs::write(dir.join("nve/generated/nve_tables.generated.h"), core_header()).unwrap();
    let visual = CORE_TABLE_DESCS.iter().find(|d| d.name == "nve.visual").unwrap();
    std::fs::create_dir_all(dir.join("demo")).unwrap();
    std::fs::write(dir.join("demo/nve_demo_cap_tables.generated.h"), module_header(&[visual]).unwrap()).unwrap();
    let core = desc_check(CORE_TABLE_DESCS, "<nve/generated/nve_tables.generated.h>");
    let module = desc_check(&[visual], "<demo/nve_demo_cap_tables.generated.h>");
    for (name, program) in [("core", core), ("module", module)] {
        for (ext, compiler, std) in [("c", "clang", "-std=c11"), ("cpp", "clang++", "-std=c++20")] {
            let src = format!("{name}.{ext}");
            std::fs::write(dir.join(&src), &program).unwrap();
            compile_and_run(&dir, &src, compiler, std);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

static SHARED_SAMPLING: ValueSetDesc = ValueSetDesc {
    name: "ImageSampling",
    flags: false,
    values: &[("Auto", 0), ("Nearest", 1), ("Linear", 2), ("High", 3)],
};
static CONFLICTING_SAMPLING: ValueSetDesc = ValueSetDesc {
    name: "ImageSampling",
    flags: false,
    values: &[("Auto", 0), ("Nearest", 1), ("Linear", 2), ("Cubic", 3)],
};
static MOD_ONLY: ValueSetDesc = ValueSetDesc {
    name: "ModOnlyMode",
    flags: false,
    values: &[("Alpha", 0), ("Beta", 1)],
};
static MOD_USING_CORE_SET: TableDesc = table(
    "nve.demo.media",
    &[
        field("sampling", 0, 2, &SHARED_SAMPLING),
        field("mode", 2, 2, &MOD_ONLY),
    ],
);
static MOD_USING_CORE_SET_B: TableDesc = table(
    "nve.demo.media_b",
    &[field("sampling", 0, 2, &SHARED_SAMPLING)],
);
static MOD_CONFLICTING_CORE_SET: TableDesc = table(
    "nve.demo.bad_media",
    &[field("sampling", 0, 2, &CONFLICTING_SAMPLING)],
);

#[test]
fn core_and_module_shared_word_enum_deduplicates_across_all_targets() {
    // 1. Swift: `NveTables.generated.swift` defines `NveImageSampling`; per-module Swift table file omits it.
    let swift_mod = nve_codegen::generate_swift_module_table_file(
        "NveDemoTables",
        &[&MOD_USING_CORE_SET],
        CORE_TABLE_DESCS,
        &[],
        "demo/NveDemoTables.generated.swift".into(),
    )
    .expect("swift module tables");
    assert!(
        !swift_mod.content.contains("enum ImageSampling") && !swift_mod.content.contains("enum NveImageSampling"),
        "Swift module tables must omit core-shared ImageSampling"
    );
    assert!(
        swift_mod.content.contains("public enum ModOnlyMode: UInt32"),
        "Swift module tables must keep module-only value sets"
    );

    // 2. Dart: `nve_tables.generated.dart` defines `NveImageSampling`; per-module Dart tables omit it.
    let dart_mod = nve_codegen::generate_dart_module_table_file(
        "NveDemoTables",
        "nveDemoTables",
        &[&MOD_USING_CORE_SET],
        CORE_TABLE_DESCS,
        &[],
        "packages/modules/demo/dart/lib/src/nve_demo_tables.generated.dart".into(),
    )
    .expect("dart module tables");
    assert!(
        !dart_mod.content.contains("class NveImageSampling"),
        "Dart module tables must omit core-shared NveImageSampling"
    );
    assert!(
        dart_mod.content.contains("abstract final class NveModOnlyMode"),
        "Dart module tables must keep module-only value sets"
    );

    // 3. Java: `NveTables.java` defines `Values.ImageSampling`; per-module Java tables omit it.
    let java_mod = nve_codegen::generate_java_module_table_file(
        "dev.nve.modules.demo.generated",
        "NveDemoTables",
        &[&MOD_USING_CORE_SET],
        CORE_TABLE_DESCS,
        &[],
        "demo/NveDemoTables.java".into(),
    )
    .expect("java module tables")
    .content;
    assert!(
        !java_mod.contains("class ImageSampling"),
        "Java module tables must omit core-shared Values.ImageSampling"
    );
    assert!(
        java_mod.contains("public static final class ModOnlyMode"),
        "Java module tables must keep module-only value sets"
    );

    // 4. C/C++: module headers guard `#define NVE_IMAGE_SAMPLING_*` with `#ifndef` so standalone
    //    AND combined inclusion (in either order) compiles cleanly under `-Wall -Wextra -Werror -pedantic`.
    let c_mod_a = generate_module_table_header(
        "demo_a",
        &[&MOD_USING_CORE_SET],
        CORE_TABLE_DESCS,
        &[],
        "demo/a.generated.h".into(),
    )
    .expect("c module header a")
    .content;
    let c_mod_b = generate_module_table_header(
        "demo_b",
        &[&MOD_USING_CORE_SET_B],
        CORE_TABLE_DESCS,
        &[],
        "demo/b.generated.h".into(),
    )
    .expect("c module header b")
    .content;
    assert!(c_mod_a.contains("#ifndef NVE_IMAGE_SAMPLING_NEAREST\n#define NVE_IMAGE_SAMPLING_NEAREST 1u\n#endif\n"));
    assert!(c_mod_b.contains("#ifndef NVE_IMAGE_SAMPLING_HIGH\n#define NVE_IMAGE_SAMPLING_HIGH 3u\n#endif\n"));

    // 5. Conflicting definition against core must be rejected across every target!
    for (label, res) in [
        ("c", generate_module_table_header("bad", &[&MOD_CONFLICTING_CORE_SET], CORE_TABLE_DESCS, &[], "bad.h".into()).map(|_| ())),
        (
            "swift",
            nve_codegen::generate_swift_module_table_file(
                "NveBadTables",
                &[&MOD_CONFLICTING_CORE_SET],
                CORE_TABLE_DESCS,
                &[],
                "bad/NveBadTables.generated.swift".into(),
            )
            .map(|_| ()),
        ),
        (
            "dart",
            nve_codegen::generate_dart_module_table_file(
                "NveBadTables",
                "nveBadTables",
                &[&MOD_CONFLICTING_CORE_SET],
                CORE_TABLE_DESCS,
                &[],
                "bad.generated.dart".into(),
            )
            .map(|_| ()),
        ),
        (
            "java",
            nve_codegen::generate_java_module_table_file(
                "dev.nve.modules.bad.generated",
                "NveBadTables",
                &[&MOD_CONFLICTING_CORE_SET],
                CORE_TABLE_DESCS,
                &[],
                "bad/NveBadTables.java".into(),
            )
            .map(|_| ()),
        ),
    ] {
        match res {
            Err(CodegenError::Validation(m)) => assert!(
                m.contains("defined twice differently"),
                "{label}: unexpected validation error: {m}"
            ),
            other => panic!("{label}: expected conflict error, got {other:?}"),
        }
    }

    // 6. Compile combined core + module headers in both include orders in C11 and C++20.
    let core_h = core_header();
    compile_c_and_cpp_cases(
        "shared_enum",
        &[
            ("nve/generated/nve_tables.generated.h", &core_h),
            ("demo/a.generated.h", &c_mod_a),
            ("demo/b.generated.h", &c_mod_b),
        ],
        &[
            ("core_first", "#include <nve/generated/nve_tables.generated.h>\n#include <demo/a.generated.h>\n#include <demo/b.generated.h>\n#include <stdio.h>\nint main(void) { int bad = (NVE_IMAGE_SAMPLING_NEAREST != 1u) + (NVE_IMAGE_SAMPLING_HIGH != 3u) + (NVE_MOD_ONLY_MODE_BETA != 1u); printf(\"bad %d\\n\", bad); return bad; }\n"),
            ("mod_first", "#include <demo/a.generated.h>\n#include <demo/b.generated.h>\n#include <nve/generated/nve_tables.generated.h>\n#include <stdio.h>\nint main(void) { int bad = (NVE_IMAGE_SAMPLING_NEAREST != 1u) + (NVE_IMAGE_SAMPLING_HIGH != 3u) + (NVE_MOD_ONLY_MODE_BETA != 1u); printf(\"bad %d\\n\", bad); return bad; }\n"),
            ("standalone", "#include <demo/a.generated.h>\n#include <stdio.h>\nint main(void) { int bad = (NVE_IMAGE_SAMPLING_NEAREST != 1u) + (NVE_IMAGE_SAMPLING_HIGH != 3u); printf(\"bad %d\\n\", bad); return bad; }\n"),
        ],
    );
}

fn compile_c_and_cpp_cases(tag: &str, headers: &[(&str, &str)], programs: &[(&str, &str)]) {
    if !common::require_tool("clang") || !common::require_tool("clang++") {
        return;
    }
    let dir = std::env::temp_dir().join(format!("nve_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    common::copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../host-cxx/include/nve/host"),
        &dir.join("nve/host"),
    );
    for &(rel, body) in headers {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().expect("header parent")).expect("mkdir");
        std::fs::write(p, body).expect("write header");
    }
    for &(name, program) in programs {
        for (ext, compiler, std) in [("c", "clang", "-std=c11"), ("cpp", "clang++", "-std=c++20")] {
            let src = format!("{name}.{ext}");
            std::fs::write(dir.join(&src), program).expect("write test source");
            compile_and_run(&dir, &src, compiler, std);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cross_module_shared_value_sets_emit_once_and_omit_in_consumers() {
    let shared: &[&ValueSetDesc] = &[&SHARED_SAMPLING];

    // Shared-module emitters render the value set once in every host language.
    let c_shared = nve_codegen::generate_shared_value_sets_c(
        "media_fit",
        shared,
        "media_fit/nve_media_fit_values.generated.h".into(),
    )
    .expect("c shared values")
    .content;
    assert!(c_shared.contains("#ifndef NVE_MEDIA_FIT_VALUES_GENERATED_H"));
    assert!(c_shared.contains("#ifndef NVE_IMAGE_SAMPLING_HIGH\n#define NVE_IMAGE_SAMPLING_HIGH 3u\n#endif\n"));

    let swift_shared = nve_codegen::generate_shared_value_sets_swift(
        shared,
        "media_fit/NveMediaFitValues.generated.swift".into(),
    )
    .expect("swift shared values")
    .content;
    assert!(swift_shared.contains("public enum NveImageSampling: UInt32, Sendable, CaseIterable"));
    assert!(swift_shared.contains("case high = 3"));

    let java_shared = nve_codegen::generate_shared_value_sets_java(
        "dev.nve.mediafit.generated",
        "NveMediaFitValues",
        shared,
        "media_fit/NveMediaFitValues.java".into(),
    )
    .expect("java shared values")
    .content;
    assert!(java_shared.contains("package dev.nve.mediafit.generated;"));
    assert!(java_shared.contains("public static final class ImageSampling"));
    assert!(java_shared.contains("public static final int HIGH = 3;"));

    let dart_shared = nve_codegen::generate_shared_value_sets_dart(
        shared,
        "media_fit/nve_media_fit_values.generated.dart".into(),
    )
    .expect("dart shared values")
    .content;
    assert!(dart_shared.contains("abstract final class NveImageSampling"));
    assert!(dart_shared.contains("static const int high = 3;"));

    let ts_shared = nve_codegen::generate_shared_value_sets_ts(
        shared,
        "media_fit/nve_media_fit_values.generated.ts".into(),
    )
    .expect("ts shared values")
    .content;
    assert!(ts_shared.contains("export const NveImageSampling = Object.freeze({"));
    assert!(ts_shared.contains("HIGH: 3,"));

    // Consumer modules omit shared value sets even when `core_tables` is empty (post-M6-1f state).
    let swift_consumer = nve_codegen::generate_swift_module_table_file(
        "NveDemoTables",
        &[&MOD_USING_CORE_SET],
        &[],
        shared,
        "demo/NveDemoTables.generated.swift".into(),
    )
    .expect("swift consumer")
    .content;
    assert!(!swift_consumer.contains("ImageSampling"));
    assert!(swift_consumer.contains("public enum ModOnlyMode: UInt32"));

    let java_consumer = nve_codegen::generate_java_module_table_file(
        "dev.nve.modules.demo.generated",
        "NveDemoTables",
        &[&MOD_USING_CORE_SET],
        &[],
        shared,
        "demo/NveDemoTables.java".into(),
    )
    .expect("java consumer")
    .content;
    assert!(!java_consumer.contains("class ImageSampling"));
    assert!(java_consumer.contains("public static final class ModOnlyMode"));

    let dart_consumer = nve_codegen::generate_dart_module_table_file(
        "NveDemoTables",
        "nveDemoTables",
        &[&MOD_USING_CORE_SET],
        &[],
        shared,
        "demo/nve_demo_tables.generated.dart".into(),
    )
    .expect("dart consumer")
    .content;
    assert!(!dart_consumer.contains("class NveImageSampling"));
    assert!(dart_consumer.contains("abstract final class NveModOnlyMode"));

    let ts_consumer = nve_codegen::generate_ts_module_table_file(
        "NVE_DEMO_TABLES",
        &[&MOD_USING_CORE_SET],
        &[],
        shared,
        "demo/nve_demo_tables.generated.ts".into(),
    )
    .expect("ts consumer")
    .content;
    assert!(!ts_consumer.contains("NveImageSampling"));
    assert!(ts_consumer.contains("export const NveModOnlyMode"));

    // Conflicting definition between consumer and shared module is rejected.
    let conflict = nve_codegen::generate_dart_module_table_file(
        "NveBadTables",
        "nveBadTables",
        &[&MOD_CONFLICTING_CORE_SET],
        &[],
        shared,
        "bad.generated.dart".into(),
    );
    assert!(matches!(conflict, Err(CodegenError::Validation(m)) if m.contains("defined twice differently")));

    // C shared header + TWO consumer module headers compile cleanly in multiple include orders,
    // and core + module headers defining the same transitional table compile cleanly in both orders.
    let c_consumer_a = generate_module_table_header(
        "demo_a",
        &[&MOD_USING_CORE_SET],
        &[],
        shared,
        "demo/a.generated.h".into(),
    )
    .expect("c consumer a")
    .content;
    let c_consumer_b = generate_module_table_header(
        "demo_b",
        &[&MOD_USING_CORE_SET_B],
        &[],
        shared,
        "demo/b.generated.h".into(),
    )
    .expect("c consumer b")
    .content;
    let c_dup_core = core_header();
    let dup_image = CORE_TABLE_DESCS.iter().find(|d| d.name == "nve.image").expect("core nve.image");
    let c_dup_mod = generate_module_table_header(
        "image",
        &[dup_image],
        CORE_TABLE_DESCS,
        shared,
        "nve/image/nve_image_tables.generated.h".into(),
    )
    .expect("c transitional dup")
    .content;
    assert!(c_dup_mod.contains("#ifndef NVE_TABLE_IMAGE_DEFINED"));
    compile_c_and_cpp_cases(
        "shared_mod_values",
        &[
            ("media_fit/nve_media_fit_values.generated.h", &c_shared),
            ("demo/a.generated.h", &c_consumer_a),
            ("demo/b.generated.h", &c_consumer_b),
            ("nve/generated/nve_tables.generated.h", &c_dup_core),
            ("nve/image/nve_image_tables.generated.h", &c_dup_mod),
        ],
        &[
            ("shared_a_b", "#include <media_fit/nve_media_fit_values.generated.h>\n#include <demo/a.generated.h>\n#include <demo/b.generated.h>\n#include <stdio.h>\nint main(void) { int bad = (NVE_IMAGE_SAMPLING_HIGH != 3u) + (NVE_MOD_ONLY_MODE_BETA != 1u) + (NVE_TABLE_DEMO_MEDIA_B_WORDS != 1u); printf(\"bad %d\\n\", bad); return bad; }\n"),
            ("a_shared_b", "#include <demo/a.generated.h>\n#include <media_fit/nve_media_fit_values.generated.h>\n#include <demo/b.generated.h>\n#include <stdio.h>\nint main(void) { int bad = (NVE_IMAGE_SAMPLING_HIGH != 3u) + (NVE_MOD_ONLY_MODE_BETA != 1u) + (NVE_TABLE_DEMO_MEDIA_B_WORDS != 1u); printf(\"bad %d\\n\", bad); return bad; }\n"),
            ("b_a_shared", "#include <demo/b.generated.h>\n#include <demo/a.generated.h>\n#include <media_fit/nve_media_fit_values.generated.h>\n#include <stdio.h>\nint main(void) { int bad = (NVE_IMAGE_SAMPLING_HIGH != 3u) + (NVE_MOD_ONLY_MODE_BETA != 1u) + (NVE_TABLE_DEMO_MEDIA_B_WORDS != 1u); printf(\"bad %d\\n\", bad); return bad; }\n"),
            ("dup_core_first", "#include <nve/generated/nve_tables.generated.h>\n#include <nve/image/nve_image_tables.generated.h>\n#include <stdio.h>\nint main(void) { int bad = (NVE_TABLE_IMAGE_DESC.words != NVE_TABLE_IMAGE_WORDS) + (NVE_TABLE_IMAGE_WORD_EFFECTS[0] != NVE_TABLE_IMAGE_DESC.word_effects[0]); printf(\"bad %d\\n\", bad); return bad; }\n"),
            ("dup_mod_first", "#include <nve/image/nve_image_tables.generated.h>\n#include <nve/generated/nve_tables.generated.h>\n#include <stdio.h>\nint main(void) { int bad = (NVE_TABLE_IMAGE_DESC.words != NVE_TABLE_IMAGE_WORDS) + (NVE_TABLE_IMAGE_WORD_EFFECTS[0] != NVE_TABLE_IMAGE_DESC.word_effects[0]); printf(\"bad %d\\n\", bad); return bad; }\n"),
        ],
    );
}
