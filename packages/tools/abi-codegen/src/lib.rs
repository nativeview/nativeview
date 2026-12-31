//! Lean ABI, module table, `nv_policy!`, Direct-FFI, CMake catalog, and conformance vector
//! generator for `native-view-engine`.
//!
//! Kept separate from `nativeview-xtask` so `ensure_sdk_abi_headers` and `cargo xtask codegen abi`
//! never depend on `nativeview-cli`, Skia, Web, or async networking crates.
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

mod flat_record;
mod host_conformance;
mod linking_contract;
mod module_build;
pub mod module;
pub mod policy_registry;
mod press_focus;
mod scroll_snap;
mod top_layer;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Marks the root of an NV source checkout.
pub const CODEGEN_TEMPLATES_REL: &str = "packages/core/codegen/templates";

/// Workspace-relative roots whose `*.generated.*` and `**/generated/*.java` files are owned
/// exclusively by `nv codegen abi` (excluding [`OWNED_ROOT_SKIP_DIRS`]). Core ABI roots only:
/// per-crate spec bindings under `packages/modules/` or `packages/framework/` are generated and
/// pruned by each crate's own `build.rs` via `nativeview_codegen::build::emit_spec_bindings()`.
pub const OWNED_GENERATED_ROOTS: &[&str] = &[
    "packages/core/host-cxx",
    "packages/core/host-swift",
    "packages/core/host-java",
    "packages/core/host-dart",
    "packages/core/host-ts",
    "cxx/cmake",
];

/// Subdirectory names skipped when recursively scanning [`OWNED_GENERATED_ROOTS`]:
/// build/tool caches, VCS metadata, and example/fixture trees that other generators may use.
pub const OWNED_ROOT_SKIP_DIRS: &[&str] = &[
    ".build",
    ".dart_tool",
    ".git",
    ".gradle",
    ".pub-cache",
    ".swiftpm",
    "DerivedData",
    "Pods",
    "build",
    "dist",
    "example",
    "examples",
    "fixtures",
    "node_modules",
    "pkg",
    "target",
];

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
    for stale in stale_generated_files(files, out_root) {
        let rel = stale.strip_prefix(out_root).unwrap_or(&stale).display().to_string();
        if check {
            drifted.push(format!("{rel} (stale: no generator produces it any more)"));
        } else {
            std::fs::remove_file(&stale).map_err(|e| format!("remove stale {rel}: {e}"))?;
            println!("Removed stale generated file {rel}");
        }
    }
    if !check {
        module_build::prune_empty_mirror_dirs(out_root)?;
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

/// Generated files (the `.gitignore` patterns `*.generated.*` and `**/generated/*.java`) under
/// [`OWNED_GENERATED_ROOTS`] or any directory `files` writes into that none of `files` is:
/// leftovers of a renamed, moved, or removed output (including directories codegen no longer
/// writes to at all, such as retired `packages/core/host-dart/lib/nv_old_*.generated.dart` layouts).
/// The core header mirror of `nativeview-module-build` is generated as a whole, so every other
/// file below it counts too (`module_build::stale_mirror_files`).
fn stale_generated_files(
    files: &[nativeview_codegen::GeneratedFile],
    out_root: &Path,
) -> Vec<PathBuf> {
    let expected: BTreeSet<PathBuf> =
        files.iter().map(|f| out_root.join(&f.relative_path)).collect();
    let mut stale = BTreeSet::new();
    for root in OWNED_GENERATED_ROOTS {
        collect_stale_under(&out_root.join(root), &expected, &mut stale);
    }
    let dirs: BTreeSet<&Path> = expected.iter().filter_map(|p| p.parent()).collect();
    for dir in dirs {
        collect_stale_in_dir(dir, &expected, &mut stale);
    }
    stale.extend(module_build::stale_mirror_files(&expected, out_root));
    stale.into_iter().collect()
}

fn is_generated_filename(name: &str, java_package_dir: bool) -> bool {
    if nativeview_codegen::build::is_spec_generated_filename(name) {
        return false;
    }
    name.contains(".generated.") || (java_package_dir && name.ends_with(".java"))
}

fn collect_stale_in_dir(
    dir: &Path,
    expected: &BTreeSet<PathBuf>,
    stale: &mut BTreeSet<PathBuf>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let java_package_dir = dir.file_name().is_some_and(|n| n == "generated");
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if !ft.is_file() {
            continue;
        }
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if is_generated_filename(name, java_package_dir) && !expected.contains(&path) {
            stale.insert(path);
        }
    }
}

fn collect_stale_under(
    dir: &Path,
    expected: &BTreeSet<PathBuf>,
    stale: &mut BTreeSet<PathBuf>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let java_package_dir = dir.file_name().is_some_and(|n| n == "generated");
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if ft.is_dir() {
            if !OWNED_ROOT_SKIP_DIRS.contains(&name) {
                collect_stale_under(&path, expected, stale);
            }
        } else if ft.is_file()
            && is_generated_filename(name, java_package_dir)
            && !expected.contains(&path)
        {
            stale.insert(path);
        }
    }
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

/// The NV checkout `nv codegen abi` runs for: the nearest ancestor of `out_root`, else of the
/// working directory, that holds the `nativeview-codegen` templates.
pub fn nv_checkout(out_root: &Path) -> Result<PathBuf, String> {
    let starts = [std::path::absolute(out_root).ok(), std::env::current_dir().ok()];
    find_nv_checkout(starts.iter().flatten()).ok_or_else(|| {
        format!(
            "nv codegen abi runs inside an NV checkout: no {CODEGEN_TEMPLATES_REL} above --out {} or the working directory",
            out_root.display()
        )
    })
}

pub fn find_nv_checkout<'a>(starts: impl IntoIterator<Item = &'a PathBuf>) -> Option<PathBuf> {
    starts.into_iter().find_map(|start| {
        start
            .ancestors()
            .find(|dir| dir.join(CODEGEN_TEMPLATES_REL).is_dir())
            .map(Path::to_path_buf)
    })
}

/// Workspace spec crates enumerated from Cargo metadata (`[package.metadata.nativeview] spec`
/// or `[build-dependencies] nativeview-codegen`).
pub fn workspace_specs(out_root: &Path) -> Result<Vec<nativeview_codegen::SpecCrate>, String> {
    let checkout = nv_checkout(out_root)?;
    nativeview_codegen::build::workspace_spec_crates(&checkout)
        .map_err(|e| format!("workspace spec enumeration failed: {e}"))
}

pub fn workspace_module_layouts(
    out_root: &Path,
    specs: &[nativeview_codegen::SpecCrate],
) -> Result<Vec<nativeview_codegen::ModuleLayout>, String> {
    let checkout = nv_checkout(out_root)?;
    let manifests = nativeview_codegen::build::workspace_manifest_paths(&checkout)
        .map_err(|e| format!("workspace manifest enumeration failed: {e}"))?;
    nativeview_codegen::module_layouts_from_manifests(&checkout, &manifests, specs)
        .map_err(|e| format!("module layout resolution failed: {e}"))
}

fn discovered_catalog(out_root: &Path) -> Result<nativeview_codegen::ModuleCatalog, String> {
    let checkout = nv_checkout(out_root)?;
    let roots = discovery_roots(out_root, checkout.as_path());
    nativeview_codegen::discover_module_catalog_in(&roots)
        .map_err(|e| format!("CMake module catalog discovery failed: {e}"))
}

/// The registry of every file `nv codegen abi` owns: core/runtime ABI, tables, JNI, codecs,
/// vectors, every registered `nv_policy!` family, the host bindings of every discovered
/// `packages/modules/*/src/spec.rs`, the linking contract vectors and the core C runtime header
/// mirror of `nativeview-module-build`.
pub fn abi_generated_files(
    out_root: &Path,
) -> Result<Vec<nativeview_codegen::GeneratedFile>, String> {
    use nativeview_tables::tables::{CORE_FLAT_RECORDS, CORE_TABLE_DESCS};
    let mut files = nativeview_codegen::generate_all_abi_files(CORE_TABLE_DESCS, CORE_FLAT_RECORDS)
        .map_err(|e| format!("ABI codegen failed: {e}"))?;
    files.extend(module::module_generated_files()?);
    files.extend(
        nativeview_codegen::generate_java_host_files()
            .map_err(|e| format!("Java host codegen failed: {e}"))?,
    );
    files.extend(
        nativeview_codegen::generate_top_layer_vector_files(&top_layer::top_layer_vectors())
            .map_err(|e| format!("top-layer vector codegen failed: {e}"))?,
    );
    files.extend(
        nativeview_codegen::generate_scroll_snap_vector_files(&scroll_snap::scroll_snap_vectors())
            .map_err(|e| format!("scroll-snap vector codegen failed: {e}"))?,
    );
    files.extend(
        nativeview_codegen::generate_press_focus_vector_files(
            &press_focus::focus_target_vectors(),
            &press_focus::focus_press_vectors(),
        )
        .map_err(|e| format!("press-focus vector codegen failed: {e}"))?,
    );
    files.extend(
        nativeview_codegen::generate_flat_record_vector_files(&flat_record::flat_record_samples())
            .map_err(|e| format!("flat record vector codegen failed: {e}"))?,
    );
    let conformance_vectors = host_conformance::host_conformance_vectors()?;
    files.extend(
        nativeview_codegen::generate_host_conformance_files(&conformance_vectors)
            .map_err(|e| format!("host conformance codegen failed: {e}"))?,
    );
    let pack_vectors = host_conformance::pack_conformance_vectors()?;
    files.extend(
        nativeview_codegen::generate_pack_conformance_files(&pack_vectors)
            .map_err(|e| format!("pack conformance codegen failed: {e}"))?,
    );
    let specs = workspace_specs(out_root)?;
    let module_layouts = workspace_module_layouts(out_root, &specs)?;
    files.extend(
        nativeview_codegen::generate_policy_files(
            &policy_registry::rendered_policies(),
            &module_layouts,
        )
        .map_err(|e| format!("nv_policy codegen failed: {e}"))?,
    );
    files.extend(host_conformance::pack_direct_files(&specs)?);
    files.push(
        nativeview_codegen::generate_android_direct_jni_cmake(&specs)
            .map_err(|e| format!("Android Direct-FFI CMake manifest codegen failed: {e}"))?,
    );
    let catalog = discovered_catalog(out_root)?;
    files.push(
        nativeview_codegen::generate_cmake_module_catalog(&catalog)
            .map_err(|e| format!("CMake module catalog codegen failed: {e}"))?,
    );
    files.extend(linking_contract::linking_contract_files());
    let mirror = module_build::core_header_mirror(&nv_checkout(out_root)?)?;
    files.extend(mirror);
    Ok(files)
}

/// Generates (or verifies with `check == true`) all core host ABI, table, policy, CMake, and
/// conformance files. Per-crate spec bindings are owned by each spec crate's `build.rs`
/// (`run_codegen_specs`).
pub fn run_codegen_abi(out_root: &Path, check: bool) -> Result<Vec<PathBuf>, String> {
    let templates = nv_checkout(out_root)?.join(CODEGEN_TEMPLATES_REL);
    nativeview_codegen::verify_embedded_templates(&templates).map_err(|e| e.to_string())?;
    write_or_check_generated(
        &abi_generated_files(out_root)?,
        out_root,
        check,
        "cargo xtask codegen abi",
    )
}

/// Runs per-crate spec binding generation (or drift verification with `check == true`) across
/// every workspace spec crate enumerated from Cargo metadata (`[package.metadata.nativeview] spec`
/// or `[build-dependencies] nativeview-codegen`).
pub fn run_codegen_specs(workspace_root: &Path, check: bool) -> Result<Vec<PathBuf>, String> {
    let checkout = nv_checkout(workspace_root)?;
    let specs = nativeview_codegen::build::workspace_spec_crates(&checkout)
        .map_err(|e| format!("workspace spec enumeration failed: {e}"))?;
    let mut touched = Vec::new();
    let mut failures = Vec::new();
    for spec in &specs {
        let res = if check {
            nativeview_codegen::build::check_spec_bindings_in(&spec.crate_dir)
        } else {
            nativeview_codegen::build::emit_spec_bindings_with(
                &nativeview_codegen::build::EmitSpecOptions {
                    crate_dir: &spec.crate_dir,
                    out_dir: None,
                    target_docs_api_dir: None,
                    source_file_prefix: Some(&spec.crate_rel),
                    check: false,
                    emit_cargo_directives: false,
                },
            )
        };
        match res {
            Ok(report) => {
                touched.extend(report.written_files);
                touched.extend(report.unchanged_files);
            }
            Err(err) => failures.push(err.to_string()),
        }
    }
    if !failures.is_empty() {
        return Err(failures.join("\n"));
    }
    Ok(touched)
}

#[cfg(test)]
mod tests {
    use nativeview_codegen::GeneratedFile;

    use super::write_or_check_generated;

    #[test]
    fn owned_root_cleanup_removes_stale_in_abandoned_dirs_and_preserves_other_generators() {
        let root = std::env::temp_dir().join(format!(
            "nv_abi_codegen_stale_owned_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let write_file = |rel: &str, body: &str| {
            let p = root.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, body).unwrap();
        };

        let files = [GeneratedFile {
            relative_path: "packages/core/host-dart/lib/src/generated/nv_abi.generated.dart".into(),
            content: "// fresh\n".into(),
        }];
        write_or_check_generated(&files, &root, false, "regen").unwrap();

        let stale = [
            "packages/core/host-dart/lib/nv_old_legacy.generated.dart",
            "packages/core/host-dart/lib/src/generated/nv_removed.generated.dart",
            "cxx/cmake/Old.generated.cmake",
        ];
        for rel in stale {
            write_file(rel, "// stale\n");
        }

        let preserved = [
            "packages/core/host-dart/lib/nativeview_host.dart",
            "packages/core/host-dart/build/temp.generated.dart",
            "packages/modules/demo/dart/lib/src/demo_hybrid.generated.dart",
            "packages/modules/demo/example/foo.generated.dart",
            "packages/modules/demo/examples/bar.generated.dart",
            "packages/backends/flutter/test/generated/export.generated.dart",
            "generated/export/flutter/widget.generated.dart",
            "generated/hybrid/dart/mod_hybrid.generated.dart",
        ];
        for rel in preserved {
            write_file(rel, "// preserved\n");
        }

        #[cfg(unix)]
        {
            write_file("outside/secret.generated.dart", "// outside\n");
            std::os::unix::fs::symlink(
                root.join("outside"),
                root.join("packages/core/host-dart/lib/linked_outside"),
            )
            .unwrap();
        }

        let err = write_or_check_generated(&files, &root, true, "regen")
            .expect_err("stale files must fail --check");
        for rel in stale {
            assert!(err.contains(&format!("{rel} (stale")), "{rel} missing in: {err}");
            assert!(root.join(rel).is_file(), "--check must not delete {rel}");
        }
        for rel in preserved {
            assert!(!err.contains(rel), "must not flag {rel}: {err}");
        }
        #[cfg(unix)]
        assert!(!err.contains("secret.generated.dart"), "must not traverse symlinks: {err}");

        write_or_check_generated(&files, &root, false, "regen")
            .expect("write removes stale files");
        for rel in stale {
            assert!(!root.join(rel).exists(), "{rel} must be deleted");
        }
        for rel in preserved {
            assert!(root.join(rel).is_file(), "{rel} must stay");
        }
        #[cfg(unix)]
        assert!(root.join("outside/secret.generated.dart").is_file(), "symlink target untouched");
        assert!(root.join(&files[0].relative_path).is_file());
        write_or_check_generated(&files, &root, true, "regen").expect("clean after write");

        std::fs::remove_dir_all(&root).unwrap();
    }
}
