//! `nve codegen` — host ABI data, hybrid FFI specs, React Native import, and multi-target export.

use std::path::{Path, PathBuf};

use clap::Subcommand;
use nve_codegen::{ExportTarget, HybridTarget};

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
    /// Parse a declarative Rust `#[nve_hybrid_*]` spec file and emit binary FFI bindings.
    Hybrid {
        /// Path to the declarative Rust `#[nve_hybrid_spec]` spec file (`.rs`).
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
    /// Export `#[nve_hybrid_view]` declarations from a Rust `#[nve_hybrid_spec]` file into native wrappers.
    Export {
        /// Path to the declarative Rust `#[nve_hybrid_spec]` spec file (`.rs`).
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
    files: &[nve_codegen::GeneratedFile],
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
//   - `TableDesc` and `FlatOpStreamDesc` are Rust `const` values compiled into `nve-cli` from the
//     checkout it was built in (`build.rs` scans `packages/modules/*/Cargo.toml` for
//     `[package.metadata.nve.{tables,codecs}]`). `nve codegen abi --out <dir>` writes all compiled
//     table/codec mirrors under `<dir>`.
//   - Source-parsed inputs (`src/spec.rs` Direct-FFI specs and `Cargo.toml` CMake catalog metadata)
//     overlay `<out>` on top of the checkout at runtime so scaffold probes work without rebuilding.
include!(concat!(env!("OUT_DIR"), "/module_registry.generated.rs"));

/// Capability-module table mirrors (C++, Swift, Java, Dart, TypeScript) emitted into each module's
/// own language leaves, plus transitional `NveModuleTables` mirrors in `host-{swift,dart}` until
/// M4 deletes them atomically.
fn module_table_files(
    core_tables: &[&nve_store::TableDesc],
) -> Result<Vec<nve_codegen::GeneratedFile>, nve_codegen::CodegenError> {
    let mut out = Vec::with_capacity(REGISTERED_MODULE_TABLES.len() * 5 + 2);
    for m in REGISTERED_MODULE_TABLES {
        // C/C++ per-module table header.
        out.push(nve_codegen::generate_module_table_header(
            m.stem,
            m.tables,
            core_tables,
            format!("packages/modules/{}/cxx/include/nve/{}/nve_{}_tables.generated.h", m.cap_dir, m.stem, m.stem),
        )?);
        // Swift per-module table mirror (for modules with a Swift target linking `NveHost`).
        if let Some(swift_target) = m.swift_tables_target {
            out.push(nve_codegen::generate_swift_module_table_file(
                &format!("Nve{}Tables", m.pascal),
                m.tables,
                core_tables,
                format!(
                    "packages/modules/{}/apple/Sources/{}/Nve{}Tables.generated.swift",
                    m.cap_dir, swift_target, m.pascal
                ),
            )?);
        }
        // Java per-module table mirror (for modules with an Android/JVM leaf).
        if let Some(java_pkg) = m.java_package {
            let pkg_path = java_pkg.replace('.', "/");
            out.push(nve_codegen::generate_java_module_table_file(
                &format!("{java_pkg}.generated"),
                &format!("Nve{}Tables", m.pascal),
                m.tables,
                core_tables,
                format!(
                    "packages/modules/{}/android/src/main/java/{pkg_path}/generated/Nve{}Tables.java",
                    m.cap_dir, m.pascal
                ),
            )?);
        }
        // Dart per-module table mirror.
        out.push(nve_codegen::generate_dart_module_table_file(
            &format!("Nve{}Tables", m.pascal),
            &format!("nve{}Tables", m.pascal),
            m.tables,
            core_tables,
            format!("packages/modules/{}/dart/lib/src/nve_{}_tables.generated.dart", m.cap_dir, m.stem),
        )?);
        // TypeScript per-module table mirror.
        out.push(nve_codegen::generate_ts_module_table_file(
            &format!("NVE_{}_TABLES", m.stem.to_ascii_uppercase()),
            m.tables,
            core_tables,
            format!("packages/modules/{}/ts/nve_{}_tables.generated.ts", m.cap_dir, m.stem),
        )?);
    }
    // Transitional monolithic mirrors kept intact for M3b hosts (`swiftui-kit`, `flutter-plugin`)
    // until M4 deletes them atomically.
    out.push(nve_codegen::generate_swift_module_tables(ALL_MODULE_TABLES, core_tables)?);
    out.push(nve_codegen::generate_dart_module_tables(ALL_MODULE_TABLES, core_tables)?);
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

/// The module specs `nve codegen abi` renders: the [`nve_checkout`]'s, overlaid by `out_root`'s
/// when `--out` names another Cargo workspace (e.g. the scaffold probe, which holds only its
/// new module).
fn discovered_specs(out_root: &Path) -> Result<Vec<nve_codegen::DirectSpec>, String> {
    let checkout = nve_checkout(out_root)?;
    let roots = discovery_roots(out_root, checkout.as_path());
    nve_codegen::discover_direct_specs_in(&roots).map_err(|e| format!("Direct-FFI spec discovery failed: {e}"))
}

fn discovered_catalog(out_root: &Path) -> Result<nve_codegen::ModuleCatalog, String> {
    let checkout = nve_checkout(out_root)?;
    let roots = discovery_roots(out_root, checkout.as_path());
    nve_codegen::discover_module_catalog_in(&roots)
        .map_err(|e| format!("CMake module catalog discovery failed: {e}"))
}

pub(crate) fn run_codegen_abi(out_root: &Path, check: bool) -> Result<Vec<PathBuf>, String> {
    let templates = nve_checkout(out_root)?.join(CODEGEN_TEMPLATES_REL);
    nve_codegen::verify_embedded_templates(&templates).map_err(|e| e.to_string())?;
    write_or_check_generated(&abi_generated_files(out_root)?, out_root, check, "cargo nve codegen abi")
}

/// Marks the root of an NVE source checkout.
const CODEGEN_TEMPLATES_REL: &str = "packages/core/codegen/templates";

/// The NVE checkout `nve codegen abi` runs for: the nearest ancestor of `out_root`, else of the
/// working directory, that holds the `nve-codegen` templates. Its templates and module specs are
/// the sources codegen reads. Never `CARGO_MANIFEST_DIR`: a cached build of another worktree
/// carries that worktree's path, and reading its templates or specs would silently render (and
/// `--check`) the other worktree's files.
fn nve_checkout(out_root: &Path) -> Result<PathBuf, String> {
    let starts = [std::path::absolute(out_root).ok(), std::env::current_dir().ok()];
    find_nve_checkout(starts.iter().flatten()).ok_or_else(|| {
        format!(
            "nve codegen abi runs inside an NVE checkout: no {CODEGEN_TEMPLATES_REL} above --out {} or the working directory",
            out_root.display()
        )
    })
}

fn find_nve_checkout<'a>(starts: impl IntoIterator<Item = &'a PathBuf>) -> Option<PathBuf> {
    starts
        .into_iter()
        .find_map(|start| start.ancestors().find(|dir| dir.join(CODEGEN_TEMPLATES_REL).is_dir()).map(Path::to_path_buf))
}

/// The registry of every file `nve codegen abi` owns: core/runtime ABI, tables, JNI, codecs,
/// vectors, every registered `nve_policy!` family, the host bindings of every discovered
/// `packages/modules/*/src/spec.rs` and the linking contract vectors.
pub(crate) fn abi_generated_files(out_root: &Path) -> Result<Vec<nve_codegen::GeneratedFile>, String> {
    use nve_tables::tables::CORE_TABLE_DESCS;
    let mut files = nve_codegen::generate_all_abi_files(CORE_TABLE_DESCS)
        .map_err(|e| format!("ABI codegen failed: {e}"))?;
    files.extend(
        module_table_files(CORE_TABLE_DESCS)
            .map_err(|e| format!("module table codegen failed: {e}"))?,
    );
    files.extend(
        nve_codegen::generate_java_host_files(ALL_MODULE_TABLES, CORE_TABLE_DESCS)
            .map_err(|e| format!("Java host codegen failed: {e}"))?,
    );
    for &(label, desc) in REGISTERED_FLAT_OP_CODECS {
        files.extend(
            nve_codegen::generate_flat_op_codec_files(desc)
                .map_err(|e| format!("{label} flat-op codec codegen failed: {e}"))?,
        );
    }
    files.extend(
        nve_codegen::generate_top_layer_vector_files(&crate::codegen_top_layer::top_layer_vectors())
            .map_err(|e| format!("top-layer vector codegen failed: {e}"))?,
    );
    let specs = discovered_specs(out_root)?;
    files.extend(
        nve_codegen::generate_policy_files(nve_cli::policy_registry::POLICIES, &specs)
            .map_err(|e| format!("nve_policy codegen failed: {e}"))?,
    );
    files.extend(
        nve_codegen::generate_direct_spec_host_files(&specs)
            .map_err(|e| format!("Direct-FFI spec codegen failed: {e}"))?,
    );
    let catalog = discovered_catalog(out_root)?;
    files.push(
        nve_codegen::generate_cmake_module_catalog(&catalog)
            .map_err(|e| format!("CMake module catalog codegen failed: {e}"))?,
    );
    files.extend(crate::codegen_linking_contract::linking_contract_files());
    Ok(files)
}

pub(crate) fn run_codegen_export(
    spec_path: &Path,
    target: &str,
    out_root: &Path,
) -> Result<Vec<(ExportTarget, PathBuf, Vec<PathBuf>)>, String> {
    let targets = parse_export_targets(target)?;
    let spec = nve_codegen::parse_hybrid_rust_spec_file(spec_path)
        .map_err(|e| format!("hybrid spec parse failed for {}: {e}", spec_path.display()))?;
    if spec.views.is_empty() {
        return Err(format!(
            "export failed for {}: spec declares no #[nve_hybrid_view] traits",
            spec_path.display()
        ));
    }
    let bundles = nve_codegen::export_all_targets(&spec, &targets)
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
    let spec = nve_codegen::parse_hybrid_rust_spec_file(spec_path)
        .map_err(|e| format!("hybrid spec parse failed for {}: {e}", spec_path.display()))?;
    let outputs = nve_codegen::generate_hybrid_all(&spec, &targets)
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
                    nve_abi::NVE_CORE_ABI_SCHEMA_HASH,
                    nve_abi::NVE_RUNTIME_SCHEMA_HASH,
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
            let generated = nve_codegen::import_rn_file(&spec).unwrap_or_else(|e| {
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
mod tests {
    use super::*;

    #[test]
    fn codegen_reads_the_checkout_of_out_or_cwd_not_the_build() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap();
        let same = |found: Result<PathBuf, String>| found.unwrap().canonicalize().unwrap() == repo;
        // Out root inside the checkout (any depth), relative or absolute.
        assert!(same(nve_checkout(Path::new("."))));
        assert!(same(nve_checkout(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"))));
        // Out root outside any checkout: the working directory's checkout (cargo test runs in it).
        assert!(same(nve_checkout(&std::env::temp_dir().join("nve-no-checkout"))));

        // Another checkout (a replayed build's own would be this repo): its specs, not this repo's.
        let other = std::env::temp_dir().join(format!("nve_cli_other_checkout_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&other);
        std::fs::create_dir_all(other.join(CODEGEN_TEMPLATES_REL)).unwrap();
        let out = other.join("packages/core/host-cxx");
        std::fs::create_dir_all(&out).unwrap();
        assert_eq!(nve_checkout(&out).unwrap(), other);
        assert_eq!(discovered_specs(&out).unwrap(), [], "the other checkout has no module specs");
        // The out root wins over the working directory; no start inside a checkout is an error.
        assert_eq!(find_nve_checkout([&out, &repo]), Some(other.clone()));
        let outside = std::env::temp_dir().join("nve-no-checkout");
        assert_eq!(find_nve_checkout([&outside, &std::env::temp_dir()]), None);
        std::fs::remove_dir_all(&other).unwrap();
    }

    #[test]
    fn codegen_target_parsers_and_abi_hybrid_end_to_end() {
        assert_eq!(parse_export_targets("all").unwrap(), ExportTarget::ALL);
        assert_eq!(parse_export_targets(" ALL ").unwrap(), ExportTarget::ALL);
        assert_eq!(
            parse_export_targets("rn, nitro-ui, flutter , web").unwrap(),
            vec![
                ExportTarget::ReactNative,
                ExportTarget::NitroUi,
                ExportTarget::Flutter,
                ExportTarget::WebComponent,
            ]
        );
        assert!(parse_export_targets("unknown-framework").is_err());
        assert!(parse_export_targets("rn,").is_err());

        assert_eq!(parse_hybrid_targets("all").unwrap(), HybridTarget::ALL);
        assert_eq!(parse_hybrid_targets(" ALL ").unwrap(), HybridTarget::ALL);
        assert_eq!(
            parse_hybrid_targets("rust,cpp,swift,kotlin,dart,ts").unwrap(),
            HybridTarget::ALL
        );
        assert!(parse_hybrid_targets("unknown-target").is_err());
        assert!(parse_hybrid_targets("rust,").is_err());

        let tmp = std::env::temp_dir().join(format!(
            "nve_cli_codegen_e2e_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        assert!(run_codegen_abi(&tmp, true).is_err());
        let written = run_codegen_abi(&tmp, false).expect("write every host ABI file");
        // The written set is exactly the registry's (no file skipped, none written twice), so
        // adding a generated file never needs a hand-maintained count here.
        let registry = abi_generated_files(&tmp).expect("codegen registry");
        let expected: std::collections::BTreeSet<PathBuf> =
            registry.iter().map(|f| tmp.join(&f.relative_path)).collect();
        assert_eq!(expected.len(), registry.len(), "two generators claim the same output path");
        assert_eq!(written.iter().cloned().collect::<std::collections::BTreeSet<_>>(), expected);
        assert_eq!(written.len(), expected.len());
        assert!(written.iter().all(|p| p.is_file()), "every registered file is written");
        let specs = discovered_specs(&tmp).expect("discover specs");
        assert!(specs.len() >= 8, "every built-in module spec is discovered: {specs:?}");
        for spec in &specs {
            let per_spec = registry
                .iter()
                .filter(|f| f.relative_path.starts_with(&format!("packages/modules/{}/", spec.cap_dir)))
                .filter(|f| f.relative_path.contains("Hybrid") || f.relative_path.contains("_hybrid"))
                .count();
            assert_eq!(per_spec, 8, "{} must emit 8 host bindings (C ABI, C11 wire, C++, Swift, Kotlin, JNI, TS, Dart)", spec.stem);
        }
        assert!(tmp.join("packages/core/host-cxx/include/nve/generated/nve_wire_c11.generated.h").exists());
        for vectors in [
            "packages/modules/linking/cxx/tests/linking_contract_vectors.generated.hpp",
            "packages/modules/linking/apple/Tests/NveLinkingAppleTests/LinkingContractVectors.generated.swift",
            "packages/modules/linking/dart/test/src/linking_contract_vectors.generated.dart",
        ] {
            assert!(tmp.join(vectors).is_file(), "missing {vectors}");
        }
        assert!(tmp.join("packages/core/host-swift/Sources/NveHost/NveModuleTables.generated.swift").exists());
        assert!(tmp.join("packages/core/host-dart/lib/src/generated/nve_module_tables.generated.dart").exists());
        assert!(tmp.join("packages/modules/charts/apple/Sources/NveChartsApple/NveChartsTables.generated.swift").exists());
        assert!(tmp.join("packages/modules/charts/android/src/main/java/dev/nve/modules/charts/generated/NveChartsTables.java").exists());
        assert!(tmp.join("packages/modules/charts/dart/lib/src/nve_charts_tables.generated.dart").exists());
        assert!(tmp.join("packages/modules/charts/ts/nve_charts_tables.generated.ts").exists());
        assert!(tmp.join("packages/modules/widgets/apple/Sources/NveWidgetsProviderApple/NveWidgetsTables.generated.swift").exists());
        assert!(tmp.join("packages/modules/camera/android/src/main/java/dev/nve/camera/generated/NveCameraTables.java").exists());
        assert!(tmp.join("cxx/cmake/NveModuleCatalog.generated.cmake").exists());
        assert!(tmp.join("packages/core/host-swift/Sources/NveHost/NveImageCachePolicy.generated.swift").exists());
        assert!(tmp.join("packages/core/host-cxx/include/nve/generated/nve_image_cache_policy.generated.h").exists());
        assert!(tmp.join("packages/core/host-java/src/main/java/dev/nve/host/generated/NveImageCachePolicy.java").exists());
        assert!(tmp.join("packages/modules/linking/cxx/include/nve/linking/nve_deep_link_policy.generated.h").exists());
        assert!(tmp.join("packages/modules/linking/apple/Sources/NveLinkingApple/NveDeepLinkPolicy.generated.swift").exists());
        assert!(tmp.join("packages/modules/linking/dart/lib/src/nve_deep_link_policy.generated.dart").exists());
        assert!(tmp.join("packages/modules/desktop-menu/cxx/include/nve/desktop_menu/DesktopMenuHybridAbi.generated.h").exists());
        assert!(tmp.join("packages/modules/desktop-menu/cxx/include/nve/desktop_menu/DesktopMenuHybridSpec.generated.hpp").exists());
        assert!(tmp.join("packages/modules/desktop-menu/cxx/include/nve/desktop_menu/DesktopMenuHybridWire.generated.h").exists());
        assert!(tmp.join("packages/modules/desktop-menu/apple/Sources/NveDesktopMenuApple/DesktopMenuHybridSpec.generated.swift").exists());
        assert!(tmp.join("packages/modules/camera/cxx/include/nve/camera/CameraHybridWire.generated.h").exists());
        assert!(tmp.join("packages/modules/clipboard/cxx/include/nve/clipboard/ClipboardHybridAbi.generated.h").exists());
        assert!(tmp.join("packages/modules/clipboard/cxx/include/nve/clipboard/ClipboardHybridSpec.generated.hpp").exists());
        assert!(tmp.join("packages/modules/clipboard/cxx/include/nve/clipboard/ClipboardHybridWire.generated.h").exists());
        assert!(tmp.join("packages/modules/clipboard/apple/Sources/NveClipboardApple/ClipboardHybridSpec.generated.swift").exists());
        assert!(tmp.join("packages/modules/clipboard/android/src/main/kotlin/dev/nve/hybrid/ClipboardHybridSpec.generated.kt").exists());
        assert!(tmp.join("packages/modules/clipboard/android/jni/ClipboardHybridJni.generated.cpp").exists());
        assert!(tmp.join("packages/modules/clipboard/web/ts/clipboard_hybrid.generated.ts").exists());
        assert!(tmp.join("packages/modules/clipboard/dart/lib/src/clipboard_hybrid.generated.dart").exists());
        assert!(run_codegen_abi(&tmp, true).is_ok());

        let target_file = tmp.join("packages/core/host-ts/src/generated/nve_abi.generated.ts");
        std::fs::write(&target_file, "// drifted\n").unwrap();
        let drift_err = run_codegen_abi(&tmp, true).unwrap_err();
        assert!(drift_err.contains("packages/core/host-ts/src/generated/nve_abi.generated.ts"));

        // `codegen export` from `#[nve_hybrid_spec]` `.rs`: exports all 6 targets and refuses specs with no views.
        let view_spec_file = tmp.join("counter_card.rs");
        std::fs::write(
            &view_spec_file,
            r#"
#[nve_hybrid_spec(namespace = "dev.nve.components")]
pub mod counter_card {
    #[nve_hybrid_view(name = "NveCounterCard", symbol = "nve_get_interface_counter_card")]
    pub trait NveCounterCardSpec {
        #[prop(default = 0)]
        fn initial_count(&self) -> i32;
        #[event]
        fn on_count_change(&self, count: i32);
        fn set_count(&self, value: i32);
    }
}
"#,
        )
        .unwrap();
        let export_out = tmp.join("export_out");
        let export_summary = run_codegen_export(&view_spec_file, "all", &export_out).expect("export all targets");
        assert_eq!(export_summary.len(), 6);
        assert!(export_out.join("react-native/NveCounterCardNativeComponent.generated.ts").exists());
        assert!(export_out.join("react-native/NveCounterCardComponentView.generated.mm").exists());
        assert!(export_out.join("react-native/NveCounterCardViewManager.generated.kt").exists());
        assert!(export_out.join("react-native/NveCounterCardReactPackage.generated.kt").exists());
        assert!(export_out.join("react-native/NveCounterCardRnwComponentView.generated.hpp").exists());
        assert!(export_out.join("nitro-ui/src/specs/NativeNveCounterCard.nitro.ts").exists());
        assert!(export_out.join("nitro-ui/src/NveCounterCard.ts").exists());
        assert!(export_out.join("nitro-ui/ios/HybridNativeNveCounterCard.swift").exists());
        assert!(export_out.join("nitro-ui/android/src/main/java/com/margelo/nitro/dev/nve/components/HybridNativeNveCounterCard.kt").exists());
        assert!(export_out.join("nitro-ui/nitro.json").exists());
        assert!(export_out.join("web-component/nve-counter-card.generated.js").exists());
        assert!(export_out.join("web-component/nve-counter-card.generated.d.ts").exists());
        assert!(export_out.join("web-component/NveCounterCard.generated.tsx").exists());
        assert!(export_out.join("swiftui/NveCounterCardView.generated.swift").exists());
        assert!(export_out.join("compose/NveCounterCardComposable.generated.kt").exists());
        assert!(export_out.join("flutter/nve_counter_card.generated.dart").exists());
        assert!(run_codegen_export(&tmp.join("missing.rs"), "all", &export_out).is_err());

        let spec_file = tmp.join("greeter.rs");
        std::fs::write(
            &spec_file,
            r#"
#[nve_hybrid_spec]
pub mod ffi {
    #[nve_hybrid_module(name = "Greeter")]
    pub trait GreeterSpec {
        fn hello(&self, name: &str) -> String;
    }
}
"#,
        )
        .unwrap();
        let hybrid_out = tmp.join("hybrid_out");
        let summary = run_codegen_hybrid(&spec_file, "all", &hybrid_out).expect("hybrid gen");
        assert_eq!(summary.len(), 6);
        assert!(hybrid_out.join("rust/greeter_hybrid.generated.rs").exists());
        assert!(hybrid_out.join("cpp/GreeterHybridAbi.generated.h").exists());
        assert!(hybrid_out.join("cpp/GreeterHybridSpec.generated.hpp").exists());
        assert!(hybrid_out.join("cpp/GreeterHybridWire.generated.h").exists());
        assert!(hybrid_out.join("swift/GreeterHybridSpec.generated.swift").exists());
        assert!(hybrid_out.join("kotlin/GreeterHybridSpec.generated.kt").exists());
        assert!(hybrid_out.join("kotlin/GreeterHybridJni.generated.cpp").exists());
        assert!(hybrid_out.join("dart/greeter_hybrid.generated.dart").exists());
        assert!(hybrid_out.join("ts/greeter_hybrid.generated.ts").exists());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
