//! Typed `Row` struct + `decode(table, row)` codegen across Swift, Java, Dart, TypeScript, and
//! C/C++: covers `bool`, `u32`, `i32`, `f32`, `Enum`, `Resource`, `Str`, and `Option<T>`
//! (`PlusOne`, `Bit0Present`, `ZeroNiche`, `WideBit`), plus `javac` and C++20 runtime checks.

use crate::common;
use crate::common::table_desc::{compile_and_run_c_check, compile_java_table_sources};

use std::path::Path;

use nativeview_abi::table::{
    FieldDesc, FieldKind, NO_VAL_WORD, OptEncoding, Storage, TableDesc, ValueSetDesc,
};
use nativeview_codegen::{
    generate_abi_files, generate_dart_module_table_file, generate_java_module_table_file,
    generate_module_table_header, generate_swift_module_table_file, generate_ts_module_table_file,
};
use nativeview_hash::Key64;

static DEMO_MODE: ValueSetDesc = ValueSetDesc {
    name: "DemoRowMode",
    flags: false,
    values: &[("Idle", 0), ("Active", 1), ("Paused", 2)],
};

const fn req(
    name: &'static str,
    kind: FieldKind,
    word: u8,
    shift: u8,
    bits: u8,
    values: Option<&'static ValueSetDesc>,
) -> FieldDesc {
    FieldDesc {
        name,
        kind,
        opt_encoding: OptEncoding::Required,
        word,
        shift,
        bits,
        effects: 4,
        val_word: NO_VAL_WORD,
        no_inherit: false,
        values,
    }
}

const fn opt(
    name: &'static str,
    kind: FieldKind,
    opt_encoding: OptEncoding,
    word: u8,
    shift: u8,
    bits: u8,
    val_word: u8,
) -> FieldDesc {
    FieldDesc {
        name,
        kind,
        opt_encoding,
        word,
        shift,
        bits,
        effects: 4,
        val_word,
        no_inherit: false,
        values: None,
    }
}

// Word 0 bits:
//   [0]      playing      = true            (1)
//   [1..3]   mode         = 1 (Active)      (1 << 1)
//   [3..5]   opt_flag     = Some(false)     (PlusOne: 1 -> false => 1 << 3)
//   [5..13]  opt_signed   = Some(-5)        (Bit0Present 8b: (-5 & 0x7F)<<1 | 1 = 0xF7 => 0xF7 << 5)
//   [13]     opt_wide_u32 = None            (0)
//   [14]     opt_wide_f32 = Some(2.5)       (1 << 14, val_word = 7)
const WORD0_DEFAULT: u32 = 1 | (1 << 1) | (1 << 3) | (0xF7 << 5) | (1 << 14);

static ROW_DEMO: TableDesc = TableDesc {
    key: Key64::of("nv.row_demo"),
    name: "nv.row_demo",
    schema_hash: 0x1234_5678_9ABC_DEF0,
    storage: Storage::Sparse,
    flags: 2,
    realization_priority: 0,
    semantic_role: None,
    defaults: &[
        WORD0_DEFAULT,
        42,
        (-12i32) as u32,
        (-1.5f32).to_bits(),
        0,
        0,
        0,
        (2.5f32).to_bits(),
        0,
        0,
    ],
    word_effects: &[4; 10],
    str_words: 1 << 8,
    resource_words: 1 << 4,
    events_word: NO_VAL_WORD,
    events: None,
    inherited: false,
    fields: &[
        req("playing", FieldKind::Bool, 0, 0, 1, None),
        req("mode", FieldKind::Enum, 0, 1, 2, Some(&DEMO_MODE)),
        opt("opt_flag", FieldKind::Bool, OptEncoding::PlusOne, 0, 3, 2, NO_VAL_WORD),
        opt("opt_signed", FieldKind::I32, OptEncoding::Bit0Present, 0, 5, 8, NO_VAL_WORD),
        opt("opt_wide_u32", FieldKind::U32, OptEncoding::WideBit, 0, 13, 1, 6),
        opt("opt_wide_f32", FieldKind::F32, OptEncoding::WideBit, 0, 14, 1, 7),
        req("count", FieldKind::U32, 1, 0, 32, None),
        req("delta", FieldKind::I32, 2, 0, 32, None),
        req("speed", FieldKind::F32, 3, 0, 32, None),
        req("asset", FieldKind::Resource, 4, 0, 32, None),
        opt("target", FieldKind::Node, OptEncoding::ZeroNiche, 5, 0, 32, NO_VAL_WORD),
        req("label", FieldKind::Str, 8, 0, 64, None),
    ],
    resource_kinds: &[(4, Key64::of("nv.res.demo"))],
};

#[test]
fn generated_row_structs_and_decoders_match_every_host_language() {
    // Swift
    let swift = generate_swift_module_table_file(
        "NvRowDemoTables",
        &[&ROW_DEMO],
        &[],
        &[],
        "demo/NvRowDemoTables.generated.swift".into(),
    )
    .expect("swift")
    .content;
    for needle in [
        "public struct Row: Equatable, Sendable {",
        "public let playing: Bool",
        "public let mode: UInt32",
        "public let optFlag: Bool?",
        "public let optSigned: Int32?",
        "public let optWideU32: UInt32?",
        "public let optWideF32: Float?",
        "public let count: UInt32",
        "public let delta: Int32",
        "public let speed: Float",
        "public let asset: UInt32",
        "public let target: UInt32?",
        "public let label: StrSpan",
        "playing: Bool = true,",
        "mode: UInt32 = 1,",
        "optFlag: Bool? = false,",
        "optSigned: Int32? = -5,",
        "optWideU32: UInt32? = nil,",
        "optWideF32: Float? = 2.5,",
        "count: UInt32 = 42,",
        "delta: Int32 = -12,",
        "speed: Float = -1.5,",
        "asset: UInt32 = 0,",
        "target: UInt32? = nil,",
        "label: StrSpan = StrSpan(offset: 0, len: 0)",
        "public static func decode(table: TableReader, row: Int) -> Row {",
        "playing: table.bool(row, RowDemo.playing) ?? true,",
        "optSigned: table.i32(row, RowDemo.optSigned),",
        "optWideU32: table.u32(row, RowDemo.optWideU32),",
        "asset: table.resource(row, RowDemo.asset) ?? 0,",
        "target: table.node(row, RowDemo.target),",
        "label: table.str(row, RowDemo.label) ?? StrSpan(offset: 0, len: 0)",
    ] {
        assert!(swift.contains(needle), "Swift missing `{needle}`:\n{swift}");
    }

    // Java (+ real javac compile check)
    let java = generate_java_module_table_file(
        "io.github.nativeview.modules.rowdemo.generated",
        "NvRowDemoTables",
        &[&ROW_DEMO],
        &[],
        &[],
        "demo/NvRowDemoTables.java".into(),
    )
    .expect("java")
    .content;
    for needle in [
        "import io.github.nativeview.host.TableReader;",
        "public static final class Row {",
        "public final boolean playing;",
        "public final Boolean optFlag;",
        "public final Integer optSigned;",
        "public final Integer optWideU32;",
        "public final Float optWideF32;",
        "public final int count;",
        "public final int delta;",
        "public final float speed;",
        "public final int asset;",
        "public final Integer target;",
        "public final int labelOffset;",
        "public final int labelLen;",
        "-5,",
        "null,",
        "2.5f,",
        "42,",
        "-12,",
        "-1.5f,",
        "public static Row decode(TableReader table, int row) {",
        "table.isPresent(row, OPT_SIGNED) ? table.i32(row, OPT_SIGNED) : null,",
        "table.strOffset(row, LABEL),",
        "table.strLen(row, LABEL)",
    ] {
        assert!(java.contains(needle), "Java missing `{needle}`:\n{java}");
    }
    compile_java_table_sources(
        "row_demo_tables",
        &[("io/github/nativeview/modules/rowdemo/generated/NvRowDemoTables.java", &java)],
    );

    // Dart
    let dart = generate_dart_module_table_file(
        "NvRowDemoTables",
        "nvRowDemoTables",
        &[&ROW_DEMO],
        &[],
        &[],
        "demo/nv_row_demo_tables.generated.dart".into(),
    )
    .expect("dart")
    .content;
    for needle in [
        "show FieldKind, FieldSpec, Key64, NvTableInfo, OptEncoding, TableReader;",
        "final class RowDemoRow {",
        "const RowDemoRow({",
        "this.playing = true,",
        "this.mode = 1,",
        "this.optFlag = false,",
        "this.optSigned = -5,",
        "this.optWideU32 = null,",
        "this.optWideF32 = 2.5,",
        "this.count = 42,",
        "this.delta = -12,",
        "this.speed = -1.5,",
        "this.asset = 0,",
        "this.target = null,",
        "this.label = (0, 0),",
        "final (int offset, int len) label;",
        "factory RowDemoRow.decode(TableReader table, int row) => RowDemoRow(",
        "playing: table.boolean(row, RowDemoTable.playing),",
        "optFlag: table.optBoolean(row, RowDemoTable.optFlag),",
        "optSigned: table.optI32(row, RowDemoTable.optSigned),",
        "optWideU32: table.optU32(row, RowDemoTable.optWideU32),",
        "optWideF32: table.optF32(row, RowDemoTable.optWideF32),",
        "asset: table.resource(row, RowDemoTable.asset),",
        "target: table.optNode(row, RowDemoTable.target),",
        "label: table.str(row, RowDemoTable.label),",
    ] {
        assert!(dart.contains(needle), "Dart missing `{needle}`:\n{dart}");
    }

    // TypeScript
    let ts = generate_ts_module_table_file(
        "NV_ROW_DEMO_TABLES",
        &[&ROW_DEMO],
        &[],
        &[],
        "demo/nv_row_demo_tables.generated.ts".into(),
    )
    .expect("ts")
    .content;
    for needle in [
        "import type { NvTableInfo, TableReader } from '@nativeview/host';",
        "export interface RowDemoRow {",
        "readonly playing: boolean;",
        "readonly optFlag: boolean | null;",
        "readonly optSigned: number | null;",
        "readonly optWideU32: number | null;",
        "readonly optWideF32: number | null;",
        "readonly target: number | null;",
        "readonly label: { readonly offset: number; readonly len: number };",
        "export function decodeRowDemoRow(table: TableReader, row: number): RowDemoRow {",
        "playing: table.bool(row, RowDemoTable.fields.playing),",
        "optFlag: table.optBool(row, RowDemoTable.fields.optFlag),",
        "optSigned: table.optI32(row, RowDemoTable.fields.optSigned),",
        "optWideU32: table.optU32(row, RowDemoTable.fields.optWideU32),",
        "optWideF32: table.optF32(row, RowDemoTable.fields.optWideF32),",
        "asset: table.resource(row, RowDemoTable.fields.asset),",
        "target: table.optNode(row, RowDemoTable.fields.target),",
        "label: table.str(row, RowDemoTable.fields.label),",
    ] {
        assert!(ts.contains(needle), "TS missing `{needle}`:\n{ts}");
    }

    // C / C++ (+ real C++20 runtime decode check via nv::host::TableReader)
    let c_hdr = generate_module_table_header(
        "row_demo",
        &[&ROW_DEMO],
        &[],
        &[],
        "demo/nv_row_demo_tables.generated.h".into(),
    )
    .expect("c")
    .content;
    for needle in [
        "typedef struct NvRowDemoRow {",
        "bool playing;",
        "uint32_t mode;",
        "bool opt_flag;",
        "bool has_opt_flag;",
        "int32_t opt_signed;",
        "bool has_opt_signed;",
        "uint32_t label_offset;",
        "uint32_t label_len;",
        "inline NvRowDemoRow nv_decode_row_demo_row(const TableReaderT& table, uint32_t row) noexcept {",
    ] {
        assert!(c_hdr.contains(needle), "C/C++ missing `{needle}`:\n{c_hdr}");
    }

    if !common::require_tool("clang++") {
        return;
    }
    let dir = std::env::temp_dir().join(format!("nv_table_rows_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    common::copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../host-cxx/include/nv/host"),
        &dir.join("nv/host"),
    );
    std::fs::create_dir_all(dir.join("nv/generated")).unwrap();
    std::fs::create_dir_all(dir.join("demo")).unwrap();
    for f in generate_abi_files().expect("core abi files") {
        if let Some(name) = f.relative_path.strip_prefix("packages/core/host-cxx/include/nv/generated/") {
            std::fs::write(dir.join("nv/generated").join(name), f.content).unwrap();
        }
    }
    std::fs::write(dir.join("demo/nv_row_demo_tables.generated.h"), &c_hdr).unwrap();

    let driver = r#"
#include <nv/host/table_reader.hpp>
#include <demo/nv_row_demo_tables.generated.h>
#include <cstdio>

int main() {
  uint32_t words[NV_TABLE_ROW_DEMO_WORDS];
  for (uint32_t i = 0; i < NV_TABLE_ROW_DEMO_WORDS; ++i) words[i] = NV_TABLE_ROW_DEMO_DEFAULTS[i];
  words[8] = 100u;
  words[9] = 12u;
  auto reader = nv::host::TableReader::make(
      nv::host::Key64{NV_TABLE_ROW_DEMO_KEY}, 0u, NV_TABLE_ROW_DEMO_WORDS, 1u,
      words, {}, {});
  if (!reader) return 1;
  const NvRowDemoRow r = nv_decode_row_demo_row(*reader, 0u);
  int bad = 0;
  bad += (r.playing != true);
  bad += (r.mode != 1u);
  bad += (!r.has_opt_flag || r.opt_flag != false);
  bad += (!r.has_opt_signed || r.opt_signed != -5);
  bad += (r.has_opt_wide_u32 != false);
  bad += (!r.has_opt_wide_f32 || r.opt_wide_f32 != 2.5f);
  bad += (r.count != 42u);
  bad += (r.delta != -12);
  bad += (r.speed != -1.5f);
  bad += (r.asset != 0u);
  bad += (r.has_target != false);
  bad += (r.label_offset != 100u || r.label_len != 12u);
  std::printf("bad %d\n", bad);
  return bad;
}
"#;
    std::fs::write(dir.join("check.cpp"), driver).unwrap();
    compile_and_run_c_check(&dir, "check.cpp", "clang++", "-std=c++20");
    let _ = std::fs::remove_dir_all(&dir);
}
