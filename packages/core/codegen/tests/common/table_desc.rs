//! Minimal `TableDesc` / `FieldDesc` builders and C/C++ compile helpers for table codegen tests.

use std::path::Path;
use std::process::Command;

use nativeview_abi::table::{
    FieldDesc, FieldKind, NO_VAL_WORD, OptEncoding, Storage, TableDesc, ValueSetDesc, table_flags,
};

pub const fn event_table(
    name: &'static str,
    events: &'static ValueSetDesc,
    fields: &'static [FieldDesc],
) -> TableDesc {
    TableDesc {
        key: nativeview_hash::Key64::of(name),
        name,
        schema_hash: 99,
        storage: Storage::Sparse,
        flags: table_flags::PUBLISH_TO_SCENE | table_flags::HAS_EVENTS,
        realization_priority: 40,
        semantic_role: None,
        defaults: &[0, 0],
        word_effects: &[0x40, 0x04],
        str_words: 0,
        resource_words: 0,
        events_word: 0,
        events: Some(events),
        inherited: false,
        fields,
        resource_kinds: &[],
    }
}

/// Compiles generated Java table/value sources against the static `host-java` primitives using
/// `javac -Xlint:all -Werror` when `javac` is available.
pub fn compile_java_table_sources(tag: &str, sources: &[(&str, &str)]) {
    if !super::require_tool("javac") {
        return;
    }
    let dir = std::env::temp_dir().join(format!("nv_java_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let host_src = super::workspace_root().join("packages/core/host-java/src/main/java/io/github/nativeview/host");
    let host_dst = dir.join("io/github/nativeview/host");
    super::copy_tree(&host_src, &host_dst);
    for file in nativeview_codegen::generate_all_abi_files(nativeview_tables::tables::CORE_TABLE_DESCS, nativeview_tables::tables::CORE_FLAT_RECORDS)
        .expect("generate host-java ABI files")
    {
        if let Some(rel) = file.relative_path.strip_prefix("packages/core/host-java/src/main/java/") {
            let dst = dir.join(rel);
            std::fs::create_dir_all(dst.parent().expect("java generated parent")).expect("mkdir generated");
            std::fs::write(&dst, file.content).expect("write generated java");
        }
    }
    let mut files = Vec::new();
    for &(rel, body) in sources {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().expect("java parent")).expect("mkdir java parent");
        std::fs::write(&p, body).expect("write java source");
        files.push(p);
    }
    let out_dir = dir.join("classes");
    std::fs::create_dir_all(&out_dir).expect("mkdir classes");
    let mut cmd = Command::new("javac");
    cmd.args(["-Xlint:all", "-Werror", "-sourcepath"])
        .arg(&dir)
        .arg("-d")
        .arg(&out_dir);
    for f in &files {
        cmd.arg(f);
    }
    let out = cmd.output().expect("spawn javac");
    assert!(
        out.status.success(),
        "javac failed for {tag}:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

pub fn compile_and_run_c_check(dir: &Path, src: &str, compiler: &str, std: &str) {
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

pub fn compile_c_and_cpp_cases(tag: &str, headers: &[(&str, &str)], programs: &[(&str, &str)]) {
    if !super::require_tool("clang") || !super::require_tool("clang++") {
        return;
    }
    let dir = std::env::temp_dir().join(format!("nv_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    super::copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../host-cxx/include/nv/host"),
        &dir.join("nv/host"),
    );
    // `nv/host/table_word.h` includes `../generated/nv_abi.generated.h` for Length sub-tag masks.
    std::fs::create_dir_all(dir.join("nv/generated")).expect("mkdir nv/generated");
    std::fs::write(
        dir.join("nv/generated/nv_abi.generated.h"),
        nativeview_codegen::generate_c_abi_header().expect("core abi header"),
    )
    .expect("write core abi header");
    for &(rel, body) in headers {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().expect("header parent")).expect("mkdir");
        std::fs::write(p, body).expect("write header");
    }
    for &(name, program) in programs {
        for (ext, compiler, std) in [("c", "clang", "-std=c11"), ("cpp", "clang++", "-std=c++20")] {
            let src = format!("{name}.{ext}");
            std::fs::write(dir.join(&src), program).expect("write test source");
            compile_and_run_c_check(&dir, &src, compiler, std);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A C/C++ program returning the number of `_DESC` fields that differ from the Rust descriptors.
pub fn desc_check(tables: &[&TableDesc], include: &str) -> String {
    let mut body = format!("#include {include}\n#include <stdio.h>\nint main(void) {{\n  int bad = 0;\n");
    for d in tables {
        let t = d.name.trim_start_matches("nv.").replace('.', "_").to_ascii_uppercase();
        let last = d.word_effects.len() - 1;
        body.push_str(&format!(
            "  bad += NV_TABLE_{t}_DESC.key != {}ULL || NV_TABLE_{t}_DESC.schema_hash != {}ULL\n    \
             || NV_TABLE_{t}_DESC.name_len != {}u || NV_TABLE_{t}_DESC.name[0] != 'n'\n    \
             || NV_TABLE_{t}_DESC.storage != {}u || NV_TABLE_{t}_DESC.flags != {}u\n    \
             || NV_TABLE_{t}_DESC.words != {}u || NV_TABLE_{t}_DESC.str_words != {}u\n    \
             || NV_TABLE_{t}_DESC.resource_words != {}u || NV_TABLE_{t}_DESC.defaults[{last}] != {}u\n    \
             || NV_TABLE_{t}_DESC.word_effects[{last}] != {}u;\n",
            d.key.0, d.schema_hash, d.name.len(), d.storage as u8, d.flags, d.words(),
            d.str_words, d.resource_words, d.defaults[last], d.word_effects[last],
        ));
    }
    body.push_str("  printf(\"bad %d\\n\", bad);\n  return bad;\n}\n");
    body
}

pub const fn field(name: &'static str, kind: FieldKind, word: u8, shift: u8, bits: u8) -> FieldDesc {
    FieldDesc {
        name,
        kind,
        opt_encoding: OptEncoding::Required,
        word,
        shift,
        bits,
        effects: 0,
        val_word: NO_VAL_WORD,
        no_inherit: false,
        values: None,
    }
}

pub const fn table(
    name: &'static str,
    words: &'static [u32],
    fields: &'static [FieldDesc],
) -> TableDesc {
    TableDesc {
        key: nativeview_hash::Key64::of(name),
        name,
        schema_hash: 1,
        storage: Storage::Sparse,
        flags: 0,
        realization_priority: 0,
        semantic_role: None,
        defaults: words,
        word_effects: &[0, 0, 0],
        str_words: 0,
        resource_words: 0,
        events_word: NO_VAL_WORD,
        events: None,
        inherited: false,
        fields,
        resource_kinds: &[],
    }
}
