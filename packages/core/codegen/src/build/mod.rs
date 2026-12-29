//! Per-crate `build.rs` codegen helper for `#[nativeview_hybrid_spec]` crates.
//!
//! Every spec crate (capability module or framework crate, wherever it lives in the workspace)
//! generates its own Swift, Kotlin/JNI, Dart, C/C++, and TypeScript bindings plus its docs
//! [`crate::GeneratedApi`] inventory with a single line in its `build.rs`:
//!
//! ```no_run
//! nativeview_codegen::build::emit_spec_bindings();
//! ```
//!
//! ## Manifest metadata
//!
//! Spec crates declare their spec entry point (and optional Apple Swift target) in `Cargo.toml`:
//!
//! ```toml
//! [package.metadata.nativeview]
//! spec = "src/spec.rs"
//! swift_target = "NativeViewClipboardApple"
//! ```
//!
//! ## Published / read-only registry builds
//!
//! When a spec crate is compiled from a published source tarball (e.g. Cargo's read-only registry
//! cache under `~/.cargo/registry/src/...`), the foreign language leaf directories (`cxx/`,
//! `apple/`, `android/`, `web/`, `dart/`) are absent or read-only:
//!
//! - Any target whose top-level leaf directory does not exist in `CARGO_MANIFEST_DIR` is skipped
//!   without error (never created).
//! - If writing a leaf file fails with `PermissionDenied` or `ReadOnlyFilesystem` during a normal
//!   (non-check) build, leaf writes are skipped cleanly while `<OUT_DIR>/nv_spec_api.json` is still
//!   emitted.
//!
//! ## Incremental rebuilds & stale-file cleanup
//!
//! - Files are written atomically (sibling temporary file + rename) **only when content differs**,
//!   preserving mtimes for C/C++, Swift, Gradle, Dart, and Cargo builds.
//! - `cargo:rerun-if-changed` is emitted for `Cargo.toml`, the spec file, and every file pulled in
//!   via `include!(...)` inside the spec (e.g. `camera/src/schema/*.rs`), plus
//!   `cargo:rerun-if-env-changed=NV_CODEGEN_CHECK`.
//! - Stale files in this crate's own present leaf directories whose names match
//!   [`is_spec_generated_filename`] (`*Hybrid*.generated.*` / `*_hybrid*.generated.*`) are removed
//!   automatically without touching sibling `nv_*_tables.generated.*` or `nv_*_policy.generated.*`
//!   files owned by core ABI codegen.
//! - Setting `NV_CODEGEN_CHECK=1` (or calling [`check_spec_bindings_in`]) runs in read-only drift
//!   verification mode and fails on any missing, drifted, or stale generated leaf file.

mod api_json;
mod c_runtime;
mod io;
mod stamp;
mod workspace;

#[cfg(test)]
mod tests;

pub use c_runtime::{CORE_C_RUNTIME_DIRS, core_c_runtime_files};
pub use stamp::{
    SPEC_STAMP_FILE, current_id_scheme, render_spec_stamp, sha256_hex, verify_spec_stamp_in,
};
pub use workspace::{
    SpecCrateMetadata, is_spec_crate_manifest, parse_spec_crate_metadata,
    workspace_manifest_paths, workspace_spec_crates,
};
pub(crate) use workspace::{validate_java_package, validate_swift_target};
use io::{
    WriteOutcome, collect_crate_stale_spec_files, display_rel, env_flag_enabled, is_readonly_err,
    leaf_dir_for_file, write_if_changed_optional, write_if_changed_strict,
};
use workspace::workspace_rel_prefix;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::error::CodegenError;
use crate::frontend::parse_hybrid_rust_spec_file_with_includes;
use crate::schema::api::GeneratedApi;
use crate::schema::hybrid::HybridTarget;
use crate::targets::generate_hybrid_all;

/// File name written inside `OUT_DIR` containing the crate's multi-language [`GeneratedApi`] JSON.
pub const SPEC_API_OUT_FILE: &str = "nv_spec_api.json";

/// Workspace `<target>` subdirectory where each spec crate's `build.rs` mirrors its
/// `<crate_name>.json` [`GeneratedApi`] inventory for `cargo nv docs api`.
pub const TARGET_DOCS_API_SUBDIR: &str = "nv-docs-api/generated";

/// Environment variable that switches [`emit_spec_bindings`] into read-only drift verification
/// mode (`1` or `true`).
pub const CHECK_ENV_VAR: &str = "NV_CODEGEN_CHECK";

/// Returns `true` for filenames emitted by the 5 hybrid spec target emitters (`*Hybrid*.generated.*`
/// and `*_hybrid*.generated.*`).
///
/// Disjoint from `NvTable`, `nv_policy!`, core ABI, and linking-contract filenames
/// (`nv_*_tables.generated.*`, `nv_*_policy.generated.*`, `nv_abi.generated.*`, etc.), allowing
/// per-crate `build.rs` and core `abi-codegen` to prune stale files independently even when both
/// write into the same leaf directory.
#[must_use]
pub fn is_spec_generated_filename(name: &str) -> bool {
    name.contains(".generated.") && (name.contains("Hybrid") || name.contains("_hybrid"))
}

/// Configuration for [`emit_spec_bindings_with`].
#[derive(Clone, Copy, Debug)]
pub struct EmitSpecOptions<'a> {
    /// Crate root directory (containing `Cargo.toml`).
    pub crate_dir: &'a Path,
    /// Optional Cargo `OUT_DIR` where `nv_spec_api.json` is written.
    pub out_dir: Option<&'a Path>,
    /// Optional shared docs API directory (`<target>/nv-docs-api/generated`) where
    /// `<package_name>.json` is mirrored for `cargo nv docs api`.
    pub target_docs_api_dir: Option<&'a Path>,
    /// Optional prefix prepended to `spec_rel` for the `source_file` field in [`GeneratedApi`]
    /// JSON (e.g. `"packages/modules/clipboard"` inside a workspace).
    pub source_file_prefix: Option<&'a str>,
    /// When `true`, verifies all present leaf files match byte-for-byte with zero stale spec
    /// files, without modifying the filesystem.
    pub check: bool,
    /// When `true`, prints `cargo:rerun-if-changed=...` and `cargo:rerun-if-env-changed=...`
    /// directives to stdout for Cargo.
    pub emit_cargo_directives: bool,
}

/// Summary returned by [`emit_spec_bindings_with`] and [`check_spec_bindings_in`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EmitSpecReport {
    /// Spec namespace/stem in `snake_case`.
    pub stem: String,
    /// Leaf files written (created or updated).
    pub written_files: Vec<PathBuf>,
    /// Leaf files already up-to-date on disk (mtime preserved).
    pub unchanged_files: Vec<PathBuf>,
    /// Stale spec-generated leaf files deleted.
    pub removed_stale_files: Vec<PathBuf>,
    /// Top-level leaf directory names skipped (absent or read-only).
    pub skipped_leaves: Vec<&'static str>,
    /// Paths where [`GeneratedApi`] JSON was written or verified up-to-date.
    pub api_json_paths: Vec<PathBuf>,
    /// Spec source files resolved via `include!(...)`.
    pub included_files: Vec<PathBuf>,
}

/// Derives Cargo's `<target>` root directory from `OUT_DIR` (handling host builds, cross-target
/// triples, and custom profiles via Cargo's `CACHEDIR.TAG` marker).
#[must_use]
pub fn target_dir_from_out_dir(out_dir: &Path) -> Option<PathBuf> {
    if let Some(env_target) = std::env::var_os("CARGO_TARGET_DIR")
        && !env_target.is_empty()
    {
        return Some(PathBuf::from(env_target));
    }
    for ancestor in out_dir.ancestors() {
        if ancestor.join("CACHEDIR.TAG").is_file() {
            return Some(ancestor.to_path_buf());
        }
    }
    // Fallback for synthetic test OUT_DIR layouts without `CACHEDIR.TAG`:
    // `<target>/<profile>/build/<pkg>-<hash>/out` -> 4 parents up.
    let mut cur = out_dir;
    for _ in 0..4 {
        cur = cur.parent()?;
    }
    Some(cur.to_path_buf())
}

/// Single-line `build.rs` entry point for any crate shipping a `#[nativeview_hybrid_spec]` file.
///
/// Reads `CARGO_MANIFEST_DIR`, `OUT_DIR`, and `NV_CODEGEN_CHECK`, generates all 5 language SDK
/// bindings into this crate's present leaf directories, mirrors [`GeneratedApi`] JSON to
/// `<OUT_DIR>/nv_spec_api.json` and `<target>/nv-docs-api/generated/<crate>.json`, and removes
/// stale spec-generated files belonging to this crate.
///
/// Exits the build script with status 1 and a diagnostic on stderr if parsing, codegen, or
/// check-mode verification fails.
pub fn emit_spec_bindings() {
    let Some(manifest_os) = std::env::var_os("CARGO_MANIFEST_DIR") else {
        eprintln!("error: CARGO_MANIFEST_DIR must be set when running emit_spec_bindings()");
        std::process::exit(1);
    };
    let manifest_dir = PathBuf::from(manifest_os);
    let out_dir = std::env::var_os("OUT_DIR").map(PathBuf::from);
    let target_docs_api_dir = out_dir
        .as_deref()
        .and_then(target_dir_from_out_dir)
        .map(|target| target.join(TARGET_DOCS_API_SUBDIR));
    let source_file_prefix = workspace_rel_prefix(&manifest_dir);
    let check = env_flag_enabled(CHECK_ENV_VAR);

    let opts = EmitSpecOptions {
        crate_dir: &manifest_dir,
        out_dir: out_dir.as_deref(),
        target_docs_api_dir: target_docs_api_dir.as_deref(),
        source_file_prefix: source_file_prefix.as_deref(),
        check,
        emit_cargo_directives: true,
    };
    if let Err(err) = emit_spec_bindings_with(&opts) {
        eprintln!(
            "error: nativeview-codegen build helper failed for {}: {err}",
            manifest_dir.display()
        );
        std::process::exit(1);
    }
}

/// Verifies (without writing) that every present language leaf in `crate_dir` matches the freshly
/// generated output of its spec byte-for-byte with zero stale spec-generated files.
pub fn check_spec_bindings_in(crate_dir: &Path) -> Result<EmitSpecReport, CodegenError> {
    emit_spec_bindings_with(&EmitSpecOptions {
        crate_dir,
        out_dir: None,
        target_docs_api_dir: None,
        source_file_prefix: None,
        check: true,
        emit_cargo_directives: false,
    })
}

/// Returns `true` when `crate_dir` is an extracted `.crate` tarball (either during
/// `cargo package` / `cargo publish` verification or inside Cargo's registry cache).
///
/// Cargo writes `Cargo.toml.orig` (and `.cargo_vcs_info.json` when packaged from git) into every
/// `.crate` archive. Build scripts must never modify files inside `CARGO_MANIFEST_DIR` during
/// packaged builds.
#[must_use]
pub fn is_packaged_crate_dir(crate_dir: &Path) -> bool {
    crate_dir.join("Cargo.toml.orig").is_file() || crate_dir.join(".cargo_vcs_info.json").is_file()
}

/// Core implementation of per-crate spec binding generation and drift verification.
pub fn emit_spec_bindings_with(opts: &EmitSpecOptions<'_>) -> Result<EmitSpecReport, CodegenError> {
    let manifest_path = opts.crate_dir.join("Cargo.toml");
    let meta = parse_spec_crate_metadata(&manifest_path)?;

    if opts.emit_cargo_directives {
        println!("cargo:rerun-if-changed=Cargo.toml");
        println!("cargo:rerun-if-changed={}", meta.spec_rel);
        println!("cargo:rerun-if-env-changed={CHECK_ENV_VAR}");
    }

    let spec_path = opts.crate_dir.join(&meta.spec_rel);
    let (spec, raw_includes) = parse_hybrid_rust_spec_file_with_includes(&spec_path)?;
    let spec_dir = spec_path.parent().unwrap_or(opts.crate_dir);
    let includes: Vec<PathBuf> = raw_includes.into_iter().map(|inc| spec_dir.join(inc)).collect();

    if opts.emit_cargo_directives {
        for inc in &includes {
            if let Ok(rel) = inc.strip_prefix(opts.crate_dir) {
                println!(
                    "cargo:rerun-if-changed={}",
                    rel.to_string_lossy().replace('\\', "/")
                );
            } else {
                println!("cargo:rerun-if-changed={}", inc.display());
            }
        }
    }

    let bundles = generate_hybrid_all(&spec, HybridTarget::ALL)?;
    let stem = spec.stem_snake();
    let source_file = match opts.source_file_prefix {
        Some(prefix) if !prefix.is_empty() => format!("{prefix}/{}", meta.spec_rel),
        _ => meta.spec_rel.clone(),
    };

    let mut report = EmitSpecReport {
        stem: stem.clone(),
        included_files: includes,
        ..EmitSpecReport::default()
    };

    // 1. Emit structured `GeneratedApi` JSON for `cargo nv docs api`.
    let api_refs: Vec<&GeneratedApi> = bundles.iter().map(|b| &b.api).collect();
    let api_json =
        api_json::serialize_generated_api_entries(&meta.package_name, &source_file, &api_refs);

    if !opts.check {
        if let Some(out_dir) = opts.out_dir {
            let path = out_dir.join(SPEC_API_OUT_FILE);
            write_if_changed_strict(&path, api_json.as_bytes())?;
            report.api_json_paths.push(path);
        }
        if let Some(target_api_dir) = opts.target_docs_api_dir {
            let path = target_api_dir.join(format!("{}.json", meta.package_name));
            if write_if_changed_optional(&path, api_json.as_bytes())?.is_some() {
                report.api_json_paths.push(path);
            }
        }
    }

    // Packaged `.crate` tarballs (`cargo publish` verification or `~/.cargo/registry/src/...`)
    // must never have files written into or deleted from `CARGO_MANIFEST_DIR`, even when the
    // tarball legitimately ships `apple/` or `cxx/` C/ObjC sources for `cc::Build`.
    if !opts.check && is_packaged_crate_dir(opts.crate_dir) {
        return Ok(report);
    }

    // 2. Plan target leaf writes for each present language leaf in this crate.
    let mut skipped_set: BTreeSet<&'static str> = BTreeSet::new();
    let mut expected_by_leaf: BTreeMap<&'static str, Vec<(PathBuf, String)>> = BTreeMap::new();

    for bundle in bundles {
        for file in bundle.files {
            let (top_leaf, rel_dir) =
                leaf_dir_for_file(bundle.target, &file.relative_path, &stem, &meta, &manifest_path, opts.crate_dir)?;
            if !opts.crate_dir.join(top_leaf).is_dir() {
                skipped_set.insert(top_leaf);
                continue;
            }
            let full_path = opts.crate_dir.join(&rel_dir).join(&file.relative_path);
            expected_by_leaf
                .entry(top_leaf)
                .or_default()
                .push((full_path, file.content));
        }
    }

    let mut drifted: Vec<String> = Vec::new();
    let mut read_only_leaves: BTreeSet<&'static str> = BTreeSet::new();

    // 3. Write or check expected leaf files.
    for (top_leaf, entries) in &expected_by_leaf {
        for (full_path, content) in entries {
            let rel_display = display_rel(opts.crate_dir, full_path);
            if opts.check {
                match std::fs::read_to_string(full_path) {
                    Ok(existing) if existing.replace("\r\n", "\n") == *content => {
                        report.unchanged_files.push(full_path.clone());
                    }
                    Ok(_) => drifted.push(format!("{rel_display} (content drifted)")),
                    Err(e) => drifted.push(format!("{rel_display} ({e})")),
                }
            } else {
                match write_if_changed_optional(full_path, content.as_bytes())? {
                    Some(WriteOutcome::Written) => report.written_files.push(full_path.clone()),
                    Some(WriteOutcome::Unchanged) => report.unchanged_files.push(full_path.clone()),
                    None => {
                        // Read-only source tree (e.g. Cargo registry cache): skip remaining writes
                        // in this leaf gracefully.
                        read_only_leaves.insert(*top_leaf);
                        skipped_set.insert(*top_leaf);
                        break;
                    }
                }
            }
        }
    }

    // 4. Write or verify the per-crate SHA-256 stamp (`nv_spec.generated.stamp`) when at least one
    //    writable leaf exists so Gradle, CMake, SwiftPM, Flutter, and npm builds fail on drift.
    let writable_leaf_exists = expected_by_leaf
        .keys()
        .any(|leaf| !read_only_leaves.contains(leaf));
    if writable_leaf_exists {
        let mut stamp_inputs: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        let spec_bytes =
            std::fs::read(&spec_path).map_err(|e| CodegenError::io_path(&spec_path, e))?;
        stamp_inputs.insert(meta.spec_rel.clone(), spec_bytes);
        for inc in &report.included_files {
            let inc_bytes = std::fs::read(inc).map_err(|e| CodegenError::io_path(inc, e))?;
            stamp_inputs.insert(display_rel(opts.crate_dir, inc), inc_bytes);
        }
        let mut stamp_outputs: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for (top_leaf, entries) in &expected_by_leaf {
            if read_only_leaves.contains(top_leaf) {
                continue;
            }
            for (full_path, content) in entries {
                stamp_outputs.insert(
                    display_rel(opts.crate_dir, full_path),
                    content.as_bytes().to_vec(),
                );
            }
        }
        let service_ids: Vec<(String, u32, u64)> = spec
            .modules
            .iter()
            .map(|m| (m.name.clone(), m.interface_id().0, m.schema_hash(&spec)))
            .collect();
        let stamp_content = stamp::render_spec_stamp(
            &meta.package_name,
            &meta.spec_rel,
            &service_ids,
            &stamp_inputs,
            &stamp_outputs,
        );
        let stamp_path = opts.crate_dir.join(stamp::SPEC_STAMP_FILE);
        if opts.check {
            match std::fs::read_to_string(&stamp_path) {
                Ok(existing) if existing.replace("\r\n", "\n") == stamp_content => {}
                Ok(_) => drifted.push(format!("{} (stamp drifted)", stamp::SPEC_STAMP_FILE)),
                Err(e) => drifted.push(format!("{} ({e})", stamp::SPEC_STAMP_FILE)),
            }
        } else {
            let outcome = write_if_changed_optional(&stamp_path, stamp_content.as_bytes())?;
            if outcome == Some(WriteOutcome::Unchanged)
                && let Ok(file) = std::fs::OpenOptions::new().write(true).open(&stamp_path)
            {
                let _ = file.set_modified(std::time::SystemTime::now());
            }
        }
    }

    // 5. Prune (or flag in check mode) stale spec-generated files in this crate's present leaves.
    let expected_paths: BTreeSet<PathBuf> = expected_by_leaf
        .values()
        .flat_map(|v| v.iter().map(|(p, _)| p.clone()))
        .collect();
    for stale in collect_crate_stale_spec_files(opts.crate_dir, &expected_paths, &read_only_leaves) {
        let rel_display = display_rel(opts.crate_dir, &stale);
        if opts.check {
            drifted.push(format!("{rel_display} (stale: no spec emitter produces it any more)"));
        } else {
            match std::fs::remove_file(&stale) {
                Ok(()) => report.removed_stale_files.push(stale),
                Err(e) if is_readonly_err(&e) => {}
                Err(e) => return Err(CodegenError::io_path(&stale, e)),
            }
        }
    }

    report.skipped_leaves = skipped_set.into_iter().collect();

    if !drifted.is_empty() {
        return Err(CodegenError::validation(format!(
            "spec binding drift in `{}` ({} file(s)):\n  - {}\nRun `cargo build -p {}` to regenerate.",
            meta.package_name,
            drifted.len(),
            drifted.join("\n  - "),
            meta.package_name,
        )));
    }

    Ok(report)
}
