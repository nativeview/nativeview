//! Drift-detection, schema-integrity, and real C11/C++20 compiler verification tests for
//! `nve_codegen::core_abi_schema`.

use std::path::Path;
use std::process::Command;

use nve_codegen::core_abi_schema::{
    compute_core_abi_schema_hash, generate_all_core_abi_files, generate_c_core_abi_h,
    generate_dart_core_abi, generate_java_core_abi, generate_ts_core_abi,
    CORE_ABI_GENERATED_HEADER, CORE_CONSTANTS, CORE_DATA_COMPOSITES, CORE_ENUMS,
    CORE_FABRIC_HOST_FNS, CORE_INTERFACE_TABLES, NVE_CORE_ABI_SCHEMA_HASH,
};

fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
}

fn assert_balanced_delimiters(path: &str, src: &str) {
    let mut stack = Vec::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escape = false;
    for ch in src.chars() {
        if escape {
            escape = false;
            continue;
        }
        if in_single {
            if ch == '\\' {
                escape = true;
            } else if ch == '\'' {
                in_single = false;
            }
            continue;
        }
        if in_double {
            if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_double = false;
            }
            continue;
        }
        match ch {
            '\'' => in_single = true,
            '"' => in_double = true,
            '(' | '{' | '[' => stack.push(ch),
            ')' => assert_eq!(stack.pop(), Some('('), "unbalanced `)` in {path}"),
            '}' => assert_eq!(stack.pop(), Some('{'), "unbalanced `}}` in {path}"),
            ']' => assert_eq!(stack.pop(), Some('['), "unbalanced `]` in {path}"),
            _ => {}
        }
    }
    assert!(
        stack.is_empty(),
        "unclosed delimiters {:?} in {path}",
        stack
    );
}

#[test]
fn core_abi_generated_files_match_checked_in_artifacts_byte_for_byte() {
    let root = repo_root();
    let generated = generate_all_core_abi_files();
    assert_eq!(generated.len(), 5);
    assert_ne!(NVE_CORE_ABI_SCHEMA_HASH, 0);
    assert_eq!(NVE_CORE_ABI_SCHEMA_HASH, compute_core_abi_schema_hash());

    let update_mode = std::env::var("NVE_UPDATE_CORE_ABI").is_ok();
    for file in &generated {
        assert!(
            file.content.starts_with(CORE_ABI_GENERATED_HEADER),
            "{} must start with canonical generated banner",
            file.relative_path
        );
        let full_path = root.join(&file.relative_path);
        if update_mode {
            if let Some(parent) = full_path.parent() {
                std::fs::create_dir_all(parent).expect("create parent dirs");
            }
            std::fs::write(&full_path, &file.content).expect("write generated core ABI file");
        }
        let on_disk = std::fs::read_to_string(&full_path).unwrap_or_else(|e| {
            panic!(
                "missing generated core ABI file {}: {e}",
                full_path.display()
            )
        });
        assert_eq!(
            on_disk, file.content,
            "Core ABI schema drift detected in {}! Re-run with NVE_UPDATE_CORE_ABI=1 or `cargo nve codegen abi` to regenerate.",
            file.relative_path
        );
    }

    // C++ and Swift copies must be byte-for-byte identical.
    assert_eq!(
        generated[0].content, generated[1].content,
        "C++ and Swift nve_abi.h copies must be byte-for-byte identical"
    );
}

#[test]
fn core_abi_schema_covers_all_constants_enums_composites_interfaces_and_hash() {
    let c_h = generate_c_core_abi_h();
    let dart = generate_dart_core_abi();
    let java = generate_java_core_abi();
    let ts = generate_ts_core_abi();

    let hex = format!("0x{NVE_CORE_ABI_SCHEMA_HASH:016X}");
    assert!(c_h.contains(&format!("#define NVE_CORE_ABI_SCHEMA_HASH {hex}ULL")));
    assert!(dart.contains(&format!(
        "const int nveCoreAbiSchemaHash = {};",
        NVE_CORE_ABI_SCHEMA_HASH as i64
    )));
    assert!(dart.contains(&format!("const String nveCoreAbiSchemaHashHex = '{hex}';")));
    assert!(java.contains(&format!(
        "public static final long NVE_CORE_ABI_SCHEMA_HASH = {hex}L;"
    )));
    assert!(ts.contains(&format!(
        "export const NVE_CORE_ABI_SCHEMA_HASH: bigint = {hex}n;"
    )));

    // Every scalar constant appears in C, Dart, Java, and TypeScript.
    for c in CORE_CONSTANTS {
        assert!(c_h.contains(c.c_name), "C missing {}", c.c_name);
        assert!(dart.contains(c.dart_name), "Dart missing {}", c.dart_name);
        assert!(java.contains(c.c_name), "Java missing {}", c.c_name);
        assert!(ts.contains(c.c_name), "TS missing {}", c.c_name);
    }

    // Every enum and every variant appears across all 4 language targets.
    for en in CORE_ENUMS {
        assert!(c_h.contains(en.name), "C missing enum {}", en.name);
        assert!(ts.contains(en.name), "TS missing enum {}", en.name);
        for var in en.variants {
            assert!(c_h.contains(var.c_name), "C missing variant {}", var.c_name);
            assert!(
                dart.contains(var.dart_name),
                "Dart missing variant {}",
                var.dart_name
            );
            assert!(
                java.contains(var.c_name),
                "Java missing variant {}",
                var.c_name
            );
            assert!(
                ts.contains(var.c_name),
                "TS missing variant {}",
                var.c_name
            );
        }
    }

    // Every struct/union & interface table appears in C and Dart.
    for comp in CORE_DATA_COMPOSITES {
        assert!(c_h.contains(comp.name), "C missing {}", comp.name);
        assert!(
            dart.contains(&format!("final class {} extends ffi.", comp.name)),
            "Dart missing {}",
            comp.name
        );
    }
    for tbl in CORE_INTERFACE_TABLES {
        assert!(c_h.contains(tbl.name), "C missing table {}", tbl.name);
        assert!(
            dart.contains(&format!("final class {} extends ffi.Struct", tbl.name)),
            "Dart missing table {}",
            tbl.name
        );
    }
    for f in CORE_FABRIC_HOST_FNS {
        assert!(c_h.contains(f.c_name), "C missing function {}", f.c_name);
    }
    assert!(c_h.contains("NVE_API const void* nve_get_interface(uint32_t interface_id);"));
    assert!(c_h.contains("static inline NveModule nve_resolve_module(NveGetInterfaceFn get_iface)"));

    // Balanced delimiters on Dart, Java, and TypeScript targets.
    assert_balanced_delimiters("nve_core_abi_gen.dart", &dart);
    assert_balanced_delimiters("NveCoreAbi.java", &java);
    assert_balanced_delimiters("nve_core_abi.ts", &ts);
}

#[test]
fn generated_nve_abi_header_compiles_cleanly_in_c11_and_cpp20_with_all_static_asserts() {
    let clang_ok = Command::new("clang")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    let clangxx_ok = Command::new("clang++")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !clang_ok || !clangxx_ok {
        return;
    }

    let header_path = repo_root().join("cxx/nve-fabric-bridge/include/nve_abi.h");
    let include_dir = header_path.parent().expect("include dir");

    // 1. Direct C11 strict syntax & _Static_assert check on nve_abi.h
    let c11 = Command::new("clang")
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-fsyntax-only"])
        .arg(&header_path)
        .output()
        .expect("run clang C11 check");
    assert!(
        c11.status.success(),
        "nve_abi.h failed strict C11 compile check:\n{}",
        String::from_utf8_lossy(&c11.stderr)
    );

    // 2. C++20 strict compile check via a real C++20 translation unit including nve_abi.h
    //    (verifies extern "C", static_assert, NVE_API, nve_resolve_module, and all enums/structs).
    let tmp = std::env::temp_dir().join(format!(
        "nve_core_abi_cpp20_check_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let cpp_tu = tmp.join("check_nve_abi.cpp");
    std::fs::write(
        &cpp_tu,
        r#"#include "nve_abi.h"
static_assert(NVE_CORE_ABI_SCHEMA_HASH != 0ULL, "schema hash must be non-zero");
static_assert(NVE_ABI_MAGIC == 0x3145564Eu, "magic mismatch");
static_assert(NVE_OP_COMMIT == 10, "opcode mismatch");
static_assert(NVE_COMP_CUSTOM == 0xFFFF, "comp kind mismatch");
static_assert(NVE_EVENT_CUSTOM == 8, "event kind mismatch");
static_assert(NVE_EVENT_PAYLOAD_CUSTOM == 5, "event payload tag mismatch");
NveModule probe_resolve(NveGetInterfaceFn fn) { return nve_resolve_module(fn); }
"#,
    )
    .unwrap();

    let cpp20 = Command::new("clang++")
        .args(["-std=c++20", "-Wall", "-Wextra", "-Werror", "-fsyntax-only"])
        .arg("-I")
        .arg(include_dir)
        .arg(&cpp_tu)
        .output()
        .expect("run clang++ C++20 check");
    let _ = std::fs::remove_dir_all(&tmp);

    assert!(
        cpp20.status.success(),
        "nve_abi.h failed strict C++20 compile check:\n{}",
        String::from_utf8_lossy(&cpp20.stderr)
    );
}
