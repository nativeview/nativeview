//! Filesystem helpers, leaf path mapping, stale-file scanning, and atomic writes for
//! per-crate `build.rs` spec binding generation.

use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::CodegenError;
use crate::schema::hybrid::HybridTarget;

use super::is_spec_generated_filename;
use super::workspace::SpecCrateMetadata;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WriteOutcome {
    Written,
    Unchanged,
}

pub(super) fn leaf_dir_for_file(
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
        HybridTarget::TypeScript => {
            if crate_dir.join("web").is_dir() {
                Ok(("web", "web/ts".to_owned()))
            } else if crate_dir.join("js").is_dir() {
                Ok(("js", "js".to_owned()))
            } else if crate_dir.join("ts").is_dir() {
                Ok(("ts", "ts".to_owned()))
            } else {
                Ok(("web", "web/ts".to_owned()))
            }
        }
        HybridTarget::Dart => Ok(("dart", "dart/lib/src".to_owned())),
    }
}

pub(super) fn collect_crate_stale_spec_files(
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
    if !read_only_leaves.contains("js") {
        scan_dir_for_stale(&crate_dir.join("js"), expected, &mut stale);
    }
    if !read_only_leaves.contains("ts") {
        scan_dir_for_stale(&crate_dir.join("ts"), expected, &mut stale);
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

pub(super) fn write_if_changed_strict(path: &Path, content: &[u8]) -> Result<WriteOutcome, CodegenError> {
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
pub(super) fn write_if_changed_optional(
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

pub(super) fn is_readonly_err(e: &std::io::Error) -> bool {
    matches!(e.kind(), ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem)
}

pub(super) fn env_flag_enabled(key: &str) -> bool {
    std::env::var(key)
        .ok()
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes" | "YES"))
}

pub(super) fn display_rel(base: &Path, path: &Path) -> String {
    path.strip_prefix(base)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}
