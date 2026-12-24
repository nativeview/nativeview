//! The core C runtime headers this crate provides and the shared `cc::Build` seed
//! that puts them on every OS core's include path.

use std::path::{Path, PathBuf};

use crate::rerun_if_changed;

/// The `include/` directory of the portable C11 core runtime headers every module OS core may
/// include: `<nv/host/api.h>`, `<nv/host/xxh64.h>`, `<nv/host/monotonic.h>`,
/// `<nv/generated/nv_abi.generated.h>`, `<nv/generated/nv_wire_c11.generated.h>`, and the headers
/// they include. The compile helpers
/// already pass it to the compiler (after the module's own include directories). In a checkout or a
/// Cargo `git` dependency this crate's `build.rs` collects them, the crates.io package ships them, so
/// a module never reaches outside its own crate root for them.
///
/// # Examples
///
/// ```rust
/// use nativeview_module_build::core_include_dir;
///
/// assert!(core_include_dir().join("nv/generated/nv_abi.generated.h").is_file());
/// ```
#[must_use]
pub fn core_include_dir() -> &'static Path {
    Path::new(concat!(env!("NV_CORE_C_RUNTIME"), "/include"))
}

/// A shared C / Objective-C core source this crate provides (`rel` relative to the core C runtime's
/// root, e.g. `"apple/fast_launch.m"`), compiled by the `build.rs` that needs it against
/// [`core_include_dir`]. Like the headers, it comes with this crate, so the caller never reaches
/// outside its own crate root.
///
/// # Examples
///
/// ```rust
/// use nativeview_module_build::core_source;
///
/// assert!(core_source("apple/fast_launch.m").is_file());
/// ```
#[must_use]
pub fn core_source(rel: &str) -> PathBuf {
    Path::new(env!("NV_CORE_C_RUNTIME")).join(rel)
}

/// A required header that does not exist yet. A module's own generated headers
/// (`*.generated.h`) are gitignored, so a fresh checkout has none until `cargo xtask codegen abi` writes them. `Debug` prints the
/// same message as `Display`, so `fn main() -> Result<(), _>` in a `build.rs` shows the hint.
#[derive(Clone, PartialEq, Eq)]
pub struct MissingHeader(pub PathBuf);

impl std::fmt::Debug for MissingHeader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}

impl std::fmt::Display for MissingHeader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "missing C header `{}`; run `cargo xtask codegen abi` in the repository first",
            self.0.display()
        )
    }
}

impl std::error::Error for MissingHeader {}

/// Watches every header in `headers` (`cargo:rerun-if-changed`) and returns the first one that
/// is missing, so a `build.rs` fails with the codegen hint instead of a compiler
/// `file not found` from deep inside an include chain.
///
/// # Examples
///
/// ```rust
/// use nativeview_module_build::{core_include_dir, require_headers};
///
/// let err = require_headers(["__no_such_dir__/nv.generated.h"]).unwrap_err();
/// assert!(err.to_string().contains("cargo xtask codegen abi"));
/// let _ = require_headers([core_include_dir().join("nv/host/xxh64.h")]);
/// ```
pub fn require_headers<P: AsRef<Path>>(
    headers: impl IntoIterator<Item = P>,
) -> Result<(), MissingHeader> {
    let mut missing = None;
    for header in headers {
        let header = header.as_ref();
        println!("cargo:rerun-if-changed={}", header.display());
        if missing.is_none() && !header.is_file() {
            missing = Some(MissingHeader(header.to_path_buf()));
        }
    }
    missing.map_or(Ok(()), Err)
}

/// `dir` and every directory and file below it, depth first in name order (empty when `dir` is
/// missing): watching directories too catches headers `nv codegen abi` adds or removes.
pub(crate) fn watch_paths(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if dir.is_dir() {
        collect(dir, &mut out);
    }
    out
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    out.push(dir.to_path_buf());
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// A `cc::Build` seeded with the source files, include directories (the module's, then
/// [`core_include_dir`]), and macro definitions every OS core shares; emits rebuild watches for
/// the sources and for every core header, so a regenerated header rebuilds the archive.
pub(crate) fn core_build(
    source: &str,
    header: &str,
    include_dir: &str,
    extra_files: &[&str],
    extra_includes: &[&Path],
    defines: &[(&str, &str)],
) -> cc::Build {
    rerun_if_changed(&[source, header]);
    rerun_if_changed(extra_files);
    for path in watch_paths(core_include_dir()) {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    let mut build = cc::Build::new();
    build.file(source).include(include_dir);
    build.files(extra_files);
    for &dir in extra_includes {
        build.include(dir);
    }
    build.include(core_include_dir());
    for &(k, v) in defines {
        build.define(k, v);
    }
    build
}

#[cfg(test)]
mod tests {
    use super::watch_paths;

    #[test]
    fn watches_every_directory_and_file_below_the_root() {
        let root =
            std::env::temp_dir().join(format!("nv_module_build_watch_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("nv/host")).expect("create dirs");
        std::fs::create_dir_all(root.join("nv/generated")).expect("create dirs");
        std::fs::write(root.join("nv/host/api.h"), "").expect("write");
        std::fs::write(root.join("nv/generated/nv_abi.generated.h"), "").expect("write");
        let rel: Vec<String> = watch_paths(&root)
            .iter()
            .map(|p| {
                p.strip_prefix(&root)
                    .expect("below root")
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(
            rel,
            [
                "",
                "nv",
                "nv/generated",
                "nv/generated/nv_abi.generated.h",
                "nv/host",
                "nv/host/api.h"
            ]
        );
        std::fs::remove_dir_all(&root).expect("clean up");
        assert!(
            watch_paths(&root).is_empty(),
            "a missing directory watches nothing"
        );
    }
}
