//! Capability-module codegen registry of `cargo xtask codegen abi`: the table mirrors, shared value
//! sets, module C ABI headers, and flat-op codec decoders every `packages/modules/*/Cargo.toml`
//! declares under `[package.metadata.nativeview]` (discovered by `build.rs`). Each lands in its own
//! module's language leaves, never in a core `packages/core/host-*` runtime
//! ([INV:core-generated-core-only], checked by `nativeview-arch-invariants`).

use nativeview_codegen::{CodegenError, GeneratedFile};

// Auto-generated module table & flat-op codec registry from `packages/tools/xtask/build.rs`.
//
// Compile-time vs `--out` overlay semantics:
//   - `TableDesc` and `FlatOpStreamDesc` are Rust `const` values compiled into `nativeview-xtask` from the
//     checkout it was built in (`build.rs` scans `packages/modules/*/Cargo.toml` for
//     `[package.metadata.nativeview.{tables,codecs}]`). `nv codegen abi --out <dir>` writes all compiled
//     table/codec mirrors under `<dir>`.
//   - Source-parsed inputs (`src/spec.rs` Direct-FFI specs and `Cargo.toml` CMake catalog metadata)
//     overlay `<out>` on top of the checkout at runtime so scaffold probes work without rebuilding.
include!(concat!(env!("OUT_DIR"), "/module_registry.generated.rs"));

/// Cross-module shared value sets (e.g. `nativeview-media-fit`: `ImageFit`, `ImageSampling`) emitted
/// once per owning module across C/C++, Swift, Java, Dart, and TypeScript.
fn shared_value_set_files() -> Result<Vec<GeneratedFile>, CodegenError> {
    let mut out = Vec::with_capacity(REGISTERED_SHARED_VALUE_SETS.len() * 5);
    for s in REGISTERED_SHARED_VALUE_SETS {
        out.push(nativeview_codegen::generate_shared_value_sets_c(
            s.stem,
            s.sets,
            format!(
                "packages/modules/{}/cxx/include/nv/{}/nv_{}_values.generated.h",
                s.cap_dir, s.stem, s.stem
            ),
        )?);
        if let Some(swift_target) = s.swift_target {
            out.push(nativeview_codegen::generate_shared_value_sets_swift(
                s.sets,
                format!(
                    "packages/modules/{}/apple/Sources/{}/Nv{}Values.generated.swift",
                    s.cap_dir, swift_target, s.pascal
                ),
            )?);
        }
        if let Some(java_pkg) = s.java_package {
            let pkg_path = java_pkg.replace('.', "/");
            out.push(nativeview_codegen::generate_shared_value_sets_java(
                &format!("{java_pkg}.generated"),
                &format!("Nv{}Values", s.pascal),
                s.sets,
                format!(
                    "packages/modules/{}/android/src/main/java/{pkg_path}/generated/Nv{}Values.java",
                    s.cap_dir, s.pascal
                ),
            )?);
        }
        out.push(nativeview_codegen::generate_shared_value_sets_dart(
            s.sets,
            format!(
                "packages/modules/{}/dart/lib/src/nv_{}_values.generated.dart",
                s.cap_dir, s.stem
            ),
        )?);
        out.push(nativeview_codegen::generate_shared_value_sets_ts(
            s.sets,
            format!(
                "packages/modules/{}/ts/nv_{}_values.generated.ts",
                s.cap_dir, s.stem
            ),
        )?);
    }
    Ok(out)
}

/// Capability-module table mirrors (C++, Swift, Java, Dart, TypeScript) emitted into each module's
/// own language leaves.
fn module_table_files(
    core_tables: &[&nativeview_store::TableDesc],
    shared_sets: &[&'static nativeview_abi::table::ValueSetDesc],
) -> Result<Vec<GeneratedFile>, CodegenError> {
    let mut out = Vec::with_capacity(REGISTERED_MODULE_TABLES.len() * 5);
    for m in REGISTERED_MODULE_TABLES {
        // C/C++ per-module table header.
        out.push(nativeview_codegen::generate_module_table_header(
            m.stem,
            m.tables,
            core_tables,
            shared_sets,
            format!("packages/modules/{}/cxx/include/nv/{}/nv_{}_tables.generated.h", m.cap_dir, m.stem, m.stem),
        )?);
        // Swift per-module table mirror (for modules with a Swift target linking `NativeViewHost`).
        if let Some(swift_target) = m.swift_tables_target {
            out.push(nativeview_codegen::generate_swift_module_table_file(
                &format!("Nv{}Tables", m.pascal),
                m.tables,
                core_tables,
                shared_sets,
                format!(
                    "packages/modules/{}/apple/Sources/{}/Nv{}Tables.generated.swift",
                    m.cap_dir, swift_target, m.pascal
                ),
            )?);
        }
        // Java per-module table mirror (for modules with an Android/JVM leaf).
        if let Some(java_pkg) = m.java_package {
            let pkg_path = java_pkg.replace('.', "/");
            out.push(nativeview_codegen::generate_java_module_table_file(
                &format!("{java_pkg}.generated"),
                &format!("Nv{}Tables", m.pascal),
                m.tables,
                core_tables,
                shared_sets,
                format!(
                    "packages/modules/{}/android/src/main/java/{pkg_path}/generated/Nv{}Tables.java",
                    m.cap_dir, m.pascal
                ),
            )?);
        }
        // Dart per-module table mirror.
        out.push(nativeview_codegen::generate_dart_module_table_file(
            &format!("Nv{}Tables", m.pascal),
            &format!("nv{}Tables", m.pascal),
            m.tables,
            core_tables,
            shared_sets,
            format!("packages/modules/{}/dart/lib/src/nv_{}_tables.generated.dart", m.cap_dir, m.stem),
        )?);
        // TypeScript per-module table mirror.
        out.push(nativeview_codegen::generate_ts_module_table_file(
            &format!("NV_{}_TABLES", m.stem.to_ascii_uppercase()),
            m.tables,
            core_tables,
            shared_sets,
            format!("packages/modules/{}/ts/nv_{}_tables.generated.ts", m.cap_dir, m.stem),
        )?);
    }
    Ok(out)
}

/// Standalone C11/C++20 (and Java when `java_package` is set) module ABI files generated from
/// `#[derive(NvAbi)]` descriptors declared under `[package.metadata.nativeview.c_abi_headers]`.
fn module_c_abi_files() -> Result<Vec<GeneratedFile>, CodegenError> {
    let mut out = Vec::with_capacity(REGISTERED_MODULE_C_ABI.len() * 2);
    for entry in REGISTERED_MODULE_C_ABI {
        let header_path = match entry.c_abi_include_dir {
            Some(dir) => format!(
                "packages/modules/{}/{}/nv_{}_abi.generated.h",
                entry.cap_dir, dir, entry.header_stem
            ),
            None => format!(
                "packages/modules/{}/cxx/include/nv/{}/nv_{}_abi.generated.h",
                entry.cap_dir, entry.mod_stem, entry.header_stem
            ),
        };
        out.push(nativeview_codegen::generate_module_c_abi_header(
            entry.desc,
            entry.header_stem,
            header_path,
        )?);
        if let Some(java_pkg) = entry.java_package {
            let pkg_path = java_pkg.replace('.', "/");
            out.push(nativeview_codegen::generate_module_java_abi_file(
                &format!("{java_pkg}.generated"),
                &format!("Nv{}Abi", entry.header_pascal),
                entry.desc,
                format!(
                    "packages/modules/{}/android/src/main/java/{pkg_path}/generated/Nv{}Abi.java",
                    entry.cap_dir, entry.header_pascal
                ),
            )?);
        }
    }
    Ok(out)
}

/// Flat word-op stream decoders (C++, Swift, Java, Dart, TypeScript) of every registered codec.
fn flat_op_codec_files() -> Result<Vec<GeneratedFile>, String> {
    let mut out = Vec::with_capacity(REGISTERED_FLAT_OP_CODECS.len() * 5);
    for codec in REGISTERED_FLAT_OP_CODECS {
        let module = nativeview_codegen::FlatOpModule {
            cap_dir: codec.cap_dir,
            swift_target: codec.swift_target,
            java_package: codec.java_package,
        };
        out.extend(
            nativeview_codegen::generate_flat_op_codec_files(codec.desc, module)
                .map_err(|e| format!("{} flat-op codec codegen failed: {e}", codec.label))?,
        );
    }
    Ok(out)
}

/// Every module-owned file `cargo xtask codegen abi` renders from the compiled module registry.
pub fn module_generated_files() -> Result<Vec<GeneratedFile>, String> {
    use nativeview_tables::tables::CORE_TABLE_DESCS;
    let all_shared_sets: Vec<&'static nativeview_abi::table::ValueSetDesc> =
        REGISTERED_SHARED_VALUE_SETS.iter().flat_map(|s| s.sets.iter().copied()).collect();
    nativeview_codegen::validate_merged_shared_value_sets(CORE_TABLE_DESCS, &all_shared_sets)
        .map_err(|e| format!("shared value-set validation failed: {e}"))?;
    let mut files = shared_value_set_files().map_err(|e| format!("shared value-set codegen failed: {e}"))?;
    files.extend(
        module_table_files(CORE_TABLE_DESCS, &all_shared_sets)
            .map_err(|e| format!("module table codegen failed: {e}"))?,
    );
    files.extend(module_c_abi_files().map_err(|e| format!("module C ABI codegen failed: {e}"))?);
    files.extend(flat_op_codec_files()?);
    Ok(files)
}
