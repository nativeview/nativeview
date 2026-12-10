//! Lean ABI, module table, `nv_policy!`, Direct-FFI, CMake catalog, and conformance vector
//! generator for `native-view-engine`.
//!
//! Kept separate from `nativeview-xtask` so `ensure_sdk_abi_headers` and `cargo xtask codegen abi`
//! never depend on `nativeview-cli`, Skia, Web, or async networking crates.
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

mod host_conformance;
mod linking_contract;
mod module_build;
pub mod module;
pub mod policy_registry;
mod top_layer;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Marks the root of an NV source checkout.
pub const CODEGEN_TEMPLATES_REL: &str = "packages/core/codegen/templates";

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

/// Generated files (the `.gitignore` patterns `*.generated.*` and `**/generated/*.java`) in the
/// directories `files` write into that none of `files` is: leftovers of a renamed or moved output.
/// The core header mirror of `nativeview-module-build` is generated as a whole, so every other
/// file below it counts too (`module_build::stale_mirror_files`).
fn stale_generated_files(
    files: &[nativeview_codegen::GeneratedFile],
    out_root: &Path,
) -> Vec<PathBuf> {
    let expected: BTreeSet<PathBuf> =
        files.iter().map(|f| out_root.join(&f.relative_path)).collect();
    let dirs: BTreeSet<&Path> = expected.iter().filter_map(|p| p.parent()).collect();
    let mut stale = BTreeSet::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else { continue };
        let java_package_dir = dir.file_name().is_some_and(|n| n == "generated");
        for path in entries.flatten().map(|e| e.path()) {
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
            let generated =
                name.contains(".generated.") || (java_package_dir && name.ends_with(".java"));
            if generated && path.is_file() && !expected.contains(&path) {
                stale.insert(path);
            }
        }
    }
    stale.extend(module_build::stale_mirror_files(&expected, out_root));
    stale.into_iter().collect()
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

/// The module specs `nv codegen abi` renders: the [`nv_checkout`]'s, overlaid by `out_root`'s.
pub fn discovered_specs(out_root: &Path) -> Result<Vec<nativeview_codegen::DirectSpec>, String> {
    let checkout = nv_checkout(out_root)?;
    let roots = discovery_roots(out_root, checkout.as_path());
    nativeview_codegen::discover_direct_specs_in(&roots)
        .map_err(|e| format!("Direct-FFI spec discovery failed: {e}"))
}

pub fn discovered_module_layouts(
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

/// The registry of every file `nv codegen abi` owns: core/runtime ABI, tables, JNI, codecs,
/// vectors, every registered `nv_policy!` family, the host bindings of every discovered
/// `packages/modules/*/src/spec.rs`, the linking contract vectors and the core C runtime header
/// mirror of `nativeview-module-build`.
pub fn abi_generated_files(
    out_root: &Path,
) -> Result<Vec<nativeview_codegen::GeneratedFile>, String> {
    use nativeview_tables::tables::CORE_TABLE_DESCS;
    let mut files = nativeview_codegen::generate_all_abi_files(CORE_TABLE_DESCS)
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
    let pack_direct_vectors = host_conformance::pack_direct_conformance_vectors();
    files.extend(
        nativeview_codegen::generate_pack_direct_conformance_files(&pack_direct_vectors)
            .map_err(|e| format!("pack direct conformance codegen failed: {e}"))?,
    );
    let specs = discovered_specs(out_root)?;
    let module_layouts = discovered_module_layouts(out_root, &specs)?;
    files.extend(
        nativeview_codegen::generate_policy_files(
            &policy_registry::rendered_policies(),
            &module_layouts,
        )
        .map_err(|e| format!("nv_policy codegen failed: {e}"))?,
    );
    let direct_files = nativeview_codegen::generate_direct_spec_host_files(&specs)
        .map_err(|e| format!("Direct-FFI spec codegen failed: {e}"))?;
    files.push(
        nativeview_codegen::generate_android_direct_jni_cmake(&specs, &direct_files)
            .map_err(|e| format!("Android Direct-FFI CMake manifest codegen failed: {e}"))?,
    );
    files.extend(direct_files);
    let catalog = discovered_catalog(out_root)?;
    files.push(
        nativeview_codegen::generate_cmake_module_catalog(&catalog)
            .map_err(|e| format!("CMake module catalog codegen failed: {e}"))?,
    );
    files.extend(linking_contract::linking_contract_files());
    let mirror = module_build::core_header_mirror(&files, &nv_checkout(out_root)?)?;
    files.extend(mirror);
    Ok(files)
}

/// Generates (or verifies with `check == true`) all host ABI, table, policy, and conformance files.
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
