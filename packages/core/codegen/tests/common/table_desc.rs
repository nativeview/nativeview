//! Minimal `TableDesc` / `FieldDesc` builders and C/C++ compile helpers for table codegen tests.

use std::path::Path;
use std::process::Command;

use nve_abi::table::{FieldDesc, FieldKind, NO_VAL_WORD, OptEncoding, Storage, TableDesc};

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
    let dir = std::env::temp_dir().join(format!("nve_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    super::copy_tree(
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
            compile_and_run_c_check(&dir, &src, compiler, std);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A C/C++ program returning the number of `_DESC` fields that differ from the Rust descriptors.
pub fn desc_check(tables: &[&TableDesc], include: &str) -> String {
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
        key: nve_hash::Key64::of(name),
        name,
        schema_hash: 1,
        storage: Storage::Sparse,
        flags: 0,
        realization_priority: 0,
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
