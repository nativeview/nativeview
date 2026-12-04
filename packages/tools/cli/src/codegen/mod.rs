//! `nv codegen` — host ABI data, hybrid FFI specs, React Native import, and multi-target export.

mod linking_contract;
mod top_layer;

use std::path::{Path, PathBuf};

use clap::Subcommand;
use nativeview_codegen::{ExportTarget, HybridTarget};

#[derive(Subcommand)]
pub(crate) enum CodegenAction {
    /// Regenerate (or check for drift in) the host ABI, word-table, and XXH64 vector files of
    /// `packages/core/host-*`.
    Abi {
        /// Verify checked-in artifacts match generated output byte-for-byte without writing files.
        #[arg(long, default_value_t = false)]
        check: bool,
        /// Workspace root directory where relative artifact paths are resolved.
        #[arg(long, default_value = ".")]
        out: PathBuf,
    },
    /// Parse a declarative Rust `#[nv_hybrid_*]` spec file and emit binary FFI bindings.
    Hybrid {
        /// Path to the declarative Rust `#[nativeview_hybrid_spec]` spec file (`.rs`).
        spec: PathBuf,
        /// Target language(s): `rust`, `cpp`, `swift`, `kotlin`, `dart`, `ts`, or `all` (comma-separated allowed).
        #[arg(long, default_value = "all")]
        target: String,
        /// Output root directory (each target writes into `<out>/<target>/`).
        #[arg(long, default_value = "generated/hybrid")]
        out: PathBuf,
    },
    /// Parse a React Native `*NativeComponent.{ts,js}` or `Native*.{ts,js}` spec and emit zero-JS Rust bindings (plus a C++20 host interface for TurboModules).
    ImportRn {
        /// Path to the React Native TypeScript/Flow spec file.
        spec: PathBuf,
        /// Output directory for the generated files.
        #[arg(long, default_value = "generated/import-rn")]
        out: PathBuf,
    },
    /// Export `#[nv_hybrid_view]` declarations from a Rust `#[nativeview_hybrid_spec]` file into native wrappers.
    Export {
        /// Path to the declarative Rust `#[nativeview_hybrid_spec]` spec file (`.rs`).
        spec: PathBuf,
        /// Target framework(s): `rn`, `nitro-ui`, `web`, `swiftui`, `compose`, `flutter`, or `all` (comma-separated allowed).
        #[arg(long, default_value = "all")]
        target: String,
        /// Output root directory (each target writes into `<out>/<target>/`).
        #[arg(long, default_value = "generated/export")]
        out: PathBuf,
    },
}

pub(crate) fn parse_export_targets(target: &str) -> Result<Vec<ExportTarget>, String> {
    if target.trim().eq_ignore_ascii_case("all") {
        return Ok(ExportTarget::ALL.to_vec());
    }
    let mut out = Vec::new();
    for part in target.split(',') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            return Err("empty target name in comma-separated list".into());
        }
        let parsed = ExportTarget::from_name(trimmed)
            .map_err(|e| format!("invalid target '{trimmed}': {e}"))?;
        out.push(parsed);
    }
    Ok(out)
}

pub(crate) fn parse_hybrid_targets(target: &str) -> Result<Vec<HybridTarget>, String> {
    if target.trim().eq_ignore_ascii_case("all") {
        return Ok(HybridTarget::ALL.to_vec());
    }
    let mut out = Vec::new();
    for part in target.split(',') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            return Err("empty hybrid target name in comma-separated list".into());
        }
        let parsed = HybridTarget::from_name(trimmed).ok_or_else(|| {
            format!(
                "invalid hybrid target '{trimmed}' (expected rust, cpp, swift, kotlin, dart, ts, or all)"
            )
        })?;
        out.push(parsed);
    }
    Ok(out)
}

fn write_or_check_generated(
    files: &[nativeview_codegen::GeneratedFile],
    out_root: &Path,
    check: bool,
    regen_hint: &str,
) -> Result<Vec<PathBuf>, String> {
    let mut drifted = Vec::new();
    let mut touched = Vec::with_capacity(files.len());

    for file in files {
        let full_path = out_root.join(&file.relative_path);
        if check {
            match std::fs::read_to_string(&full_path) {
                Ok(existing) if existing.replace("\r\n", "\n") == file.content => {
                    touched.push(full_path)
                }
                Ok(_) => drifted.push(format!("{} (content drifted)", file.relative_path)),
                Err(e) => drifted.push(format!("{} ({e})", file.relative_path)),
            }
        } else {
            // Unchanged files keep their mtime: a rewrite mid-build makes GCC's `#pragma once`
            // treat the header as a new file (redefinitions in concurrent builds) and forces
            // every dependent translation unit to recompile.
            let unchanged = std::fs::read(&full_path)
                .is_ok_and(|existing| existing == file.content.as_bytes());
            if !unchanged {
                if let Some(parent) = full_path.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
                }
                std::fs::write(&full_path, &file.content)
                    .map_err(|e| format!("write {}: {e}", full_path.display()))?;
            }
            touched.push(full_path);
        }
    }

    if !drifted.is_empty() {
        return Err(format!(
            "ABI drift detected in {} file(s):\n  - {}\nRun `{regen_hint}` to regenerate.",
            drifted.len(),
            drifted.join("\n  - ")
        ));
    }
    Ok(touched)
}

// Auto-generated module table & flat-op codec registry from `packages/tools/cli/build.rs`.
//
// Compile-time vs `--out` overlay semantics:
//   - `TableDesc` and `FlatOpStreamDesc` are Rust `const` values compiled into `nativeview-cli` from the
//     checkout it was built in (`build.rs` scans `packages/modules/*/Cargo.toml` for
//     `[package.metadata.nativeview.{tables,codecs}]`). `nv codegen abi --out <dir>` writes all compiled
//     table/codec mirrors under `<dir>`.
//   - Source-parsed inputs (`src/spec.rs` Direct-FFI specs and `Cargo.toml` CMake catalog metadata)
//     overlay `<out>` on top of the checkout at runtime so scaffold probes work without rebuilding.
include!(concat!(env!("OUT_DIR"), "/module_registry.generated.rs"));

/// Cross-module shared value sets (e.g. `nativeview-media-fit`: `ImageFit`, `ImageSampling`) emitted
/// once per owning module across C/C++, Swift, Java, Dart, and TypeScript.
fn shared_value_set_files() -> Result<Vec<nativeview_codegen::GeneratedFile>, nativeview_codegen::CodegenError> {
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
) -> Result<Vec<nativeview_codegen::GeneratedFile>, nativeview_codegen::CodegenError> {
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

/// Overlay root list for source-parsed discovery (`--out` Cargo workspace overlaid on checkout).
fn discovery_roots<'a>(out_root: &'a Path, checkout: &'a Path) -> Vec<&'a Path> {
    let mut roots = Vec::with_capacity(2);
    if out_root.join("Cargo.toml").is_file() {
        roots.push(out_root);
    }
    roots.push(checkout);
    roots
}

/// The module specs `nv codegen abi` renders: the [`nv_checkout`]'s, overlaid by `out_root`'s
/// when `--out` names another Cargo workspace (e.g. the scaffold probe, which holds only its
/// new module).
fn discovered_specs(out_root: &Path) -> Result<Vec<nativeview_codegen::DirectSpec>, String> {
    let checkout = nv_checkout(out_root)?;
    let roots = discovery_roots(out_root, checkout.as_path());
    nativeview_codegen::discover_direct_specs_in(&roots).map_err(|e| format!("Direct-FFI spec discovery failed: {e}"))
}

fn discovered_module_layouts(
    out_root: &Path,
    specs: &[nativeview_codegen::DirectSpec],
) -> Result<Vec<nativeview_codegen::ModuleLayout>, String> {
    let checkout = nv_checkout(out_root)?;
    let roots = discovery_roots(out_root, checkout.as_path());
    nativeview_codegen::discover_module_layouts_in(&roots, specs)
        .map_err(|e| format!("module layout discovery failed: {e}"))
}

fn discovered_catalog(out_root: &Path) -> Result<nativeview_codegen::ModuleCatalog, String> {
    let checkout = nv_checkout(out_root)?;
    let roots = discovery_roots(out_root, checkout.as_path());
    nativeview_codegen::discover_module_catalog_in(&roots)
        .map_err(|e| format!("CMake module catalog discovery failed: {e}"))
}

/// Standalone C11/C++20 (and Java when `java_package` is set) module ABI files generated from
/// `#[derive(NvAbi)]` descriptors declared under `[package.metadata.nativeview.c_abi_headers]`.
fn module_c_abi_files() -> Result<Vec<nativeview_codegen::GeneratedFile>, nativeview_codegen::CodegenError> {
    let mut out = Vec::with_capacity(REGISTERED_MODULE_C_ABI.len() * 2);
    for entry in REGISTERED_MODULE_C_ABI {
        out.push(nativeview_codegen::generate_module_c_abi_header(
            entry.desc,
            entry.header_stem,
            format!(
                "packages/modules/{}/cxx/include/nv/{}/nv_{}_abi.generated.h",
                entry.cap_dir, entry.mod_stem, entry.header_stem
            ),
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

pub(crate) fn run_codegen_abi(out_root: &Path, check: bool) -> Result<Vec<PathBuf>, String> {
    let templates = nv_checkout(out_root)?.join(CODEGEN_TEMPLATES_REL);
    nativeview_codegen::verify_embedded_templates(&templates).map_err(|e| e.to_string())?;
    write_or_check_generated(&abi_generated_files(out_root)?, out_root, check, "cargo nv codegen abi")
}

/// Marks the root of an NV source checkout.
const CODEGEN_TEMPLATES_REL: &str = "packages/core/codegen/templates";

/// The NV checkout `nv codegen abi` runs for: the nearest ancestor of `out_root`, else of the
/// working directory, that holds the `nativeview-codegen` templates. Its templates and module specs are
/// the sources codegen reads. Never `CARGO_MANIFEST_DIR`: a cached build of another worktree
/// carries that worktree's path, and reading its templates or specs would silently render (and
/// `--check`) the other worktree's files.
fn nv_checkout(out_root: &Path) -> Result<PathBuf, String> {
    let starts = [std::path::absolute(out_root).ok(), std::env::current_dir().ok()];
    find_nv_checkout(starts.iter().flatten()).ok_or_else(|| {
        format!(
            "nv codegen abi runs inside an NV checkout: no {CODEGEN_TEMPLATES_REL} above --out {} or the working directory",
            out_root.display()
        )
    })
}

fn find_nv_checkout<'a>(starts: impl IntoIterator<Item = &'a PathBuf>) -> Option<PathBuf> {
    starts
        .into_iter()
        .find_map(|start| start.ancestors().find(|dir| dir.join(CODEGEN_TEMPLATES_REL).is_dir()).map(Path::to_path_buf))
}

/// The registry of every file `nv codegen abi` owns: core/runtime ABI, tables, JNI, codecs,
/// vectors, every registered `nv_policy!` family, the host bindings of every discovered
/// `packages/modules/*/src/spec.rs` and the linking contract vectors.
pub(crate) fn abi_generated_files(out_root: &Path) -> Result<Vec<nativeview_codegen::GeneratedFile>, String> {
    use nativeview_tables::tables::CORE_TABLE_DESCS;
    let mut files = nativeview_codegen::generate_all_abi_files(CORE_TABLE_DESCS)
        .map_err(|e| format!("ABI codegen failed: {e}"))?;
    let all_shared_sets: Vec<&'static nativeview_abi::table::ValueSetDesc> = REGISTERED_SHARED_VALUE_SETS
        .iter()
        .flat_map(|s| s.sets.iter().copied())
        .collect();
    nativeview_codegen::validate_merged_shared_value_sets(CORE_TABLE_DESCS, &all_shared_sets)
        .map_err(|e| format!("shared value-set validation failed: {e}"))?;
    files.extend(
        shared_value_set_files()
            .map_err(|e| format!("shared value-set codegen failed: {e}"))?,
    );
    files.extend(
        module_table_files(CORE_TABLE_DESCS, &all_shared_sets)
            .map_err(|e| format!("module table codegen failed: {e}"))?,
    );
    files.extend(
        module_c_abi_files()
            .map_err(|e| format!("module C ABI codegen failed: {e}"))?,
    );
    files.extend(
        nativeview_codegen::generate_java_host_files()
            .map_err(|e| format!("Java host codegen failed: {e}"))?,
    );
    for codec in REGISTERED_FLAT_OP_CODECS {
        files.extend(
            nativeview_codegen::generate_flat_op_codec_files_for_module(
                codec.desc,
                codec.cap_dir,
                codec.swift_target,
                codec.java_package,
            )
            .map_err(|e| format!("{} flat-op codec codegen failed: {e}", codec.label))?,
        );
    }
    files.extend(
        nativeview_codegen::generate_top_layer_vector_files(&top_layer::top_layer_vectors())
            .map_err(|e| format!("top-layer vector codegen failed: {e}"))?,
    );
    let specs = discovered_specs(out_root)?;
    let module_layouts = discovered_module_layouts(out_root, &specs)?;
    files.extend(
        nativeview_codegen::generate_policy_files(nativeview_cli::policy_registry::POLICIES, &module_layouts)
            .map_err(|e| format!("nv_policy codegen failed: {e}"))?,
    );
    files.extend(
        nativeview_codegen::generate_direct_spec_host_files(&specs)
            .map_err(|e| format!("Direct-FFI spec codegen failed: {e}"))?,
    );
    let catalog = discovered_catalog(out_root)?;
    files.push(
        nativeview_codegen::generate_cmake_module_catalog(&catalog)
            .map_err(|e| format!("CMake module catalog codegen failed: {e}"))?,
    );
    files.extend(linking_contract::linking_contract_files());
    Ok(files)
}

pub(crate) fn run_codegen_export(
    spec_path: &Path,
    target: &str,
    out_root: &Path,
) -> Result<Vec<(ExportTarget, PathBuf, Vec<PathBuf>)>, String> {
    let targets = parse_export_targets(target)?;
    let spec = nativeview_codegen::parse_hybrid_rust_spec_file(spec_path)
        .map_err(|e| format!("hybrid spec parse failed for {}: {e}", spec_path.display()))?;
    if spec.views.is_empty() {
        return Err(format!(
            "export failed for {}: spec declares no #[nv_hybrid_view] traits",
            spec_path.display()
        ));
    }
    let bundles = nativeview_codegen::export_all_targets(&spec, &targets)
        .map_err(|e| format!("export failed for {}: {e}", spec_path.display()))?;

    let mut summary = Vec::with_capacity(bundles.len());
    for bundle in bundles {
        let target_dir = out_root.join(bundle.target.dir_name());
        let written = bundle
            .write_to_dir(&target_dir)
            .map_err(|e| format!("failed writing {} output: {e}", bundle.target.dir_name()))?;
        summary.push((bundle.target, target_dir, written));
    }
    Ok(summary)
}

pub(crate) fn run_codegen_hybrid(
    spec_path: &Path,
    target: &str,
    out_root: &Path,
) -> Result<Vec<(HybridTarget, PathBuf, Vec<PathBuf>)>, String> {
    let targets = parse_hybrid_targets(target)?;
    let spec = nativeview_codegen::parse_hybrid_rust_spec_file(spec_path)
        .map_err(|e| format!("hybrid spec parse failed for {}: {e}", spec_path.display()))?;
    let outputs = nativeview_codegen::generate_hybrid_all(&spec, &targets)
        .map_err(|e| format!("hybrid codegen failed for {}: {e}", spec_path.display()))?;

    let mut summary = Vec::with_capacity(outputs.len());
    for bundle in outputs {
        let target_dir = out_root.join(bundle.target.dir_name());
        let written = bundle
            .write_to_dir(&target_dir)
            .map_err(|e| format!("failed writing {} output: {e}", bundle.target.dir_name()))?;
        summary.push((bundle.target, target_dir, written));
    }
    Ok(summary)
}

pub(crate) fn cmd_codegen(action: CodegenAction) {
    match action {
        CodegenAction::Abi { check, out } => match run_codegen_abi(&out, check) {
            Ok(paths) => {
                let verb = if check { "Verified" } else { "Generated" };
                println!(
                    "{verb} {} host ABI / table / XXH64 vector file(s) in {} (core_hash=0x{:016X}, runtime_hash=0x{:016X}){}",
                    paths.len(),
                    out.display(),
                    nativeview_abi::NV_CORE_ABI_SCHEMA_HASH,
                    nativeview_abi::NV_RUNTIME_SCHEMA_HASH,
                    if check { "." } else { ":" }
                );
                if !check {
                    for path in paths {
                        println!("  - {}", path.display());
                    }
                }
            }
            Err(err) => {
                eprintln!("{err}");
                std::process::exit(1);
            }
        },
        CodegenAction::Hybrid { spec, target, out } => {
            let summary = run_codegen_hybrid(&spec, &target, &out).unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(1);
            });
            for (tgt, target_dir, written) in summary {
                println!(
                    "[{}] wrote {} file(s) -> {}",
                    tgt.dir_name(),
                    written.len(),
                    target_dir.display()
                );
                for path in written {
                    println!("  - {}", path.display());
                }
            }
        }
        CodegenAction::ImportRn { spec, out } => {
            let generated = nativeview_codegen::import_rn_file(&spec).unwrap_or_else(|e| {
                eprintln!("import-rn failed for {}: {e}", spec.display());
                std::process::exit(1);
            });
            let written = generated.write_to_dir(&out).unwrap_or_else(|e| {
                eprintln!("failed writing output to {}: {e}", out.display());
                std::process::exit(1);
            });
            println!("Generated {} files in {}:", written.len(), out.display());
            for path in written {
                println!("  - {}", path.display());
            }
        }
        CodegenAction::Export { spec, target, out } => {
            let summary = run_codegen_export(&spec, &target, &out).unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(1);
            });
            for (tgt, target_dir, written) in summary {
                println!(
                    "[{}] wrote {} file(s) -> {}",
                    tgt.dir_name(),
                    written.len(),
                    target_dir.display()
                );
                for path in written {
                    println!("  - {}", path.display());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
