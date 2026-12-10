//! The core C runtime headers shipped in this crate's `include/` and the shared `cc::Build` seed
//! that puts them on every OS core's include path.

use std::path::{Path, PathBuf};

use crate::rerun_if_changed;

/// The `include/` directory of the portable C11 core runtime headers every module OS core may
/// include: `<nv/host/api.h>`, `<nv/host/xxh64.h>`, `<nv/generated/nv_abi.generated.h>`,
/// `<nv/generated/nv_wire_c11.generated.h>`, and the headers they include. The compile helpers
/// already pass it to the compiler (after the module's own include directories); it ships with
/// this crate, so a module never reaches outside its own crate root for them.
///
/// # Examples
///
/// ```rust
/// use nativeview_module_build::core_include_dir;
///
/// assert!(core_include_dir().ends_with("include"));
/// ```
#[must_use]
pub fn core_include_dir() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/include"))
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
