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

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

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

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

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

/// Parsed `[package]` and `[package.metadata.nativeview]` metadata for one spec crate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpecCrateMetadata {
    /// Cargo package name (e.g. `"nativeview-clipboard"`).
    pub package_name: String,
    /// Relative path to the spec file inside the crate (default `"src/spec.rs"`).
    pub spec_rel: String,
    /// Optional `[package.metadata.nativeview] swift_target` (required when `apple/` is present).
    pub swift_target: Option<String>,
    /// Optional `[package.metadata.nativeview] java_package`.
    pub java_package: Option<String>,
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

/// Parses `[package]` and `[package.metadata.nativeview]` from a spec crate's `Cargo.toml`.
pub fn parse_spec_crate_metadata(manifest_path: &Path) -> Result<SpecCrateMetadata, CodegenError> {
    let text =
        std::fs::read_to_string(manifest_path).map_err(|e| CodegenError::io_path(manifest_path, e))?;
    let table: toml::Table = text
        .parse()
        .map_err(|e| CodegenError::io_path(manifest_path, e))?;
    let pkg = table
        .get("package")
        .and_then(toml::Value::as_table)
        .ok_or_else(|| {
            CodegenError::validation(format!(
                "{}: missing `[package]` table",
                manifest_path.display()
            ))
        })?;
    let package_name = pkg
        .get("name")
        .and_then(toml::Value::as_str)
        .ok_or_else(|| {
            CodegenError::validation(format!(
                "{}: missing `[package] name`",
                manifest_path.display()
            ))
        })?
        .to_owned();
    let nv = pkg
        .get("metadata")
        .and_then(|m| m.get("nativeview"))
        .and_then(toml::Value::as_table);

    let spec_rel = match nv.and_then(|n| n.get("spec")) {
        Some(v) => v
            .as_str()
            .ok_or_else(|| {
                CodegenError::validation(format!(
                    "{}: `[package.metadata.nativeview] spec` must be a string path",
                    manifest_path.display()
                ))
            })?
            .to_owned(),
        None => "src/spec.rs".to_owned(),
    };

    let swift_target = match nv.and_then(|n| n.get("swift_target")) {
        Some(v) => {
            let s = v.as_str().ok_or_else(|| {
                CodegenError::validation(format!(
                    "{}: `[package.metadata.nativeview] swift_target` must be a string",
                    manifest_path.display()
                ))
            })?;
            validate_swift_target(s, manifest_path)?;
            Some(s.to_owned())
        }
        None => None,
    };

    let java_package = match nv.and_then(|n| n.get("java_package")) {
        Some(v) => {
            let s = v.as_str().ok_or_else(|| {
                CodegenError::validation(format!(
                    "{}: `[package.metadata.nativeview] java_package` must be a string",
                    manifest_path.display()
                ))
            })?;
            validate_java_package(s, manifest_path)?;
            Some(s.to_owned())
        }
        None => None,
    };

    Ok(SpecCrateMetadata {
        package_name,
        spec_rel,
        swift_target,
        java_package,
    })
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

    // 4. Prune (or flag in check mode) stale spec-generated files in this crate's present leaves.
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

fn leaf_dir_for_file(
    target: HybridTarget,
    file_name: &str,
    stem: &str,
    meta: &SpecCrateMetadata,
    manifest_path: &Path,
    crate_dir: &Path,
) -> Result<(&'static str, String), CodegenError> {
    match target {
        HybridTarget::Cpp => Ok(("cxx", format!("cxx/include/nv/{stem}"))),
        HybridTarget::Swift => {
            if !crate_dir.join("apple").is_dir() {
                return Ok(("apple", String::new()));
            }
            let swift_target = meta.swift_target.as_deref().ok_or_else(|| {
                CodegenError::validation(format!(
                    "{}: crate has `apple/` leaf but lacks `[package.metadata.nativeview] swift_target = \"NativeView<Pascal>Apple\"`",
                    manifest_path.display()
                ))
            })?;
            Ok(("apple", format!("apple/Sources/{swift_target}")))
        }
        HybridTarget::Kotlin if file_name.ends_with(".kt") => {
            Ok(("android", "android/src/main/kotlin/io/github/nativeview/hybrid".to_owned()))
        }
        HybridTarget::Kotlin => Ok(("android", "android/jni".to_owned())),
        HybridTarget::TypeScript => Ok(("web", "web/ts".to_owned())),
        HybridTarget::Dart => Ok(("dart", "dart/lib/src".to_owned())),
    }
}

fn collect_crate_stale_spec_files(
    crate_dir: &Path,
    expected: &BTreeSet<PathBuf>,
    read_only_leaves: &BTreeSet<&'static str>,
) -> Vec<PathBuf> {
    let mut stale = BTreeSet::new();

    if !read_only_leaves.contains("cxx") {
        // Scan every `cxx/include/nv/<stem>/` subdir so renaming a spec namespace cleans up old
        // headers cleanly.
        let nv_inc = crate_dir.join("cxx/include/nv");
        scan_subdirs_for_stale(&nv_inc, expected, &mut stale);
    }
    if !read_only_leaves.contains("apple") {
        // Scan every `apple/Sources/<Target>/` subdir so renaming `swift_target` cleans up old
        // Swift specs cleanly.
        let apple_sources = crate_dir.join("apple/Sources");
        scan_subdirs_for_stale(&apple_sources, expected, &mut stale);
    }
    if !read_only_leaves.contains("android") {
        scan_dir_for_stale(
            &crate_dir.join("android/src/main/kotlin/io/github/nativeview/hybrid"),
            expected,
            &mut stale,
        );
        scan_dir_for_stale(&crate_dir.join("android/jni"), expected, &mut stale);
    }
    if !read_only_leaves.contains("web") {
        scan_dir_for_stale(&crate_dir.join("web/ts"), expected, &mut stale);
    }
    if !read_only_leaves.contains("dart") {
        scan_dir_for_stale(&crate_dir.join("dart/lib/src"), expected, &mut stale);
    }

    stale.into_iter().collect()
}

fn scan_subdirs_for_stale(parent: &Path, expected: &BTreeSet<PathBuf>, stale: &mut BTreeSet<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            scan_dir_for_stale(&entry.path(), expected, stale);
        }
    }
}

fn scan_dir_for_stale(dir: &Path, expected: &BTreeSet<PathBuf>, stale: &mut BTreeSet<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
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
        if is_spec_generated_filename(name) && !expected.contains(&path) {
            stale.insert(path);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WriteOutcome {
    Written,
    Unchanged,
}

fn write_if_changed_strict(path: &Path, content: &[u8]) -> Result<WriteOutcome, CodegenError> {
    if std::fs::read(path).is_ok_and(|existing| existing == content) {
        return Ok(WriteOutcome::Unchanged);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| CodegenError::io_path(parent, e))?;
    }
    atomic_write(path, content).map_err(|e| CodegenError::io_path(path, e))?;
    Ok(WriteOutcome::Written)
}

/// Like [`write_if_changed_strict`], but returns `Ok(None)` when the target directory or file is
/// read-only (`PermissionDenied` / `ReadOnlyFilesystem`).
fn write_if_changed_optional(
    path: &Path,
    content: &[u8],
) -> Result<Option<WriteOutcome>, CodegenError> {
    if std::fs::read(path).is_ok_and(|existing| existing == content) {
        return Ok(Some(WriteOutcome::Unchanged));
    }
    if let Some(parent) = path.parent()
        && let Err(e) = std::fs::create_dir_all(parent)
    {
        if is_readonly_err(&e) {
            return Ok(None);
        }
        return Err(CodegenError::io_path(parent, e));
    }
    match atomic_write(path, content) {
        Ok(()) => Ok(Some(WriteOutcome::Written)),
        Err(e) if is_readonly_err(&e) => Ok(None),
        Err(e) => Err(CodegenError::io_path(path, e)),
    }
}

fn atomic_write(path: &Path, content: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".nv_codegen_tmp.{}.{seq}", std::process::id()));
    std::fs::write(&tmp, content)?;
    if let Err(err) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

fn is_readonly_err(e: &std::io::Error) -> bool {
    matches!(e.kind(), ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem)
}

fn env_flag_enabled(key: &str) -> bool {
    std::env::var(key)
        .ok()
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes" | "YES"))
}

fn workspace_rel_prefix(crate_dir: &Path) -> Option<String> {
    for ancestor in crate_dir.ancestors().skip(1) {
        let root_toml = ancestor.join("Cargo.toml");
        if root_toml.is_file()
            && std::fs::read_to_string(&root_toml)
                .ok()
                .is_some_and(|s| s.contains("[workspace]"))
        {
            return crate_dir
                .strip_prefix(ancestor)
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/"));
        }
    }
    None
}

fn display_rel(base: &Path, path: &Path) -> String {
    path.strip_prefix(base)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn validate_swift_target(target: &str, manifest: &Path) -> Result<(), CodegenError> {
    let valid = target.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && target.chars().all(|c| c.is_ascii_alphanumeric());
    if !valid {
        return Err(CodegenError::validation(format!(
            "{}: swift_target `{target}` must be a PascalCase Swift target name",
            manifest.display()
        )));
    }
    Ok(())
}

fn validate_java_package(pkg: &str, manifest: &Path) -> Result<(), CodegenError> {
    let valid = !pkg.is_empty()
        && pkg.split('.').all(|seg| {
            !seg.is_empty()
                && seg
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && seg.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        });
    if !valid {
        return Err(CodegenError::validation(format!(
            "{}: java_package `{pkg}` must be a dot-separated Java package identifier",
            manifest.display()
        )));
    }
    Ok(())
}
