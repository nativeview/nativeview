//! The crates.io mirror of the core C runtime in `nativeview-module-build`.
//!
//! A checkout compiles against the files `nativeview-module-build` collects in its `build.rs`; the
//! published crate has no checkout around it, so `cargo xtask codegen abi` writes
//! [`core_c_runtime_files`] into it before packaging ([INV:publish-closure-clean]). The mirrored
//! directories belong to this generator: any other file in them is stale.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use nativeview_codegen::GeneratedFile;
use nativeview_codegen::build::{CORE_C_RUNTIME_DIRS, core_c_runtime_files};

const MIRROR_ROOT: &str = "packages/tools/module-build";
#[cfg(test)]
const MIRROR_INCLUDE: &str = "packages/tools/module-build/include";

/// The core C runtime of `checkout` at its place in `nativeview-module-build`.
pub(crate) fn core_header_mirror(checkout: &Path) -> Result<Vec<GeneratedFile>, String> {
    let mut files = core_c_runtime_files(checkout).map_err(|e| e.to_string())?;
    for file in &mut files {
        file.relative_path = format!("{MIRROR_ROOT}/{}", file.relative_path);
    }
    Ok(files)
}

/// Files below the mirror directories of `out_root` that `expected` (absolute paths) does not list.
pub(crate) fn stale_mirror_files(expected: &BTreeSet<PathBuf>, out_root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for dir in CORE_C_RUNTIME_DIRS {
        collect_files(&out_root.join(MIRROR_ROOT).join(dir), &mut files);
    }
    files.retain(|f| !expected.contains(f));
    files
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for path in entries.flatten().map(|e| e.path()) {
        if path.is_dir() {
            collect_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// Removes the directories below the mirror directories of `out_root` that are (now) empty.
pub(crate) fn prune_empty_mirror_dirs(out_root: &Path) -> Result<(), String> {
    fn prune(dir: &Path) -> Result<bool, String> {
        let entries = std::fs::read_dir(dir).map_err(|e| format!("read {}: {e}", dir.display()))?;
        let mut empty = true;
        for path in entries.flatten().map(|e| e.path()) {
            if path.is_dir() && prune(&path)? {
                std::fs::remove_dir(&path)
                    .map_err(|e| format!("remove {}: {e}", path.display()))?;
            } else {
                empty = false;
            }
        }
        Ok(empty)
    }
    for dir in CORE_C_RUNTIME_DIRS {
        let root = out_root.join(MIRROR_ROOT).join(dir);
        if root.is_dir() {
            prune(&root)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    use nativeview_codegen::GeneratedFile;

    use super::{MIRROR_INCLUDE, stale_mirror_files};

    #[test]
    fn a_stray_mirror_header_is_stale_and_fails_check() {
        let root = std::env::temp_dir().join(format!("nv_mirror_stale_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mirror = root.join(MIRROR_INCLUDE);
        std::fs::create_dir_all(mirror.join("nv/host")).expect("create dirs");
        std::fs::create_dir_all(mirror.join("nv/old/empty")).expect("create dirs");
        std::fs::write(mirror.join("nv/host/api.h"), "api\n").expect("write");
        std::fs::write(mirror.join("nv/host/stray.h"), "stray\n").expect("write");
        let files = [GeneratedFile {
            relative_path: format!("{MIRROR_INCLUDE}/nv/host/api.h"),
            content: "api\n".into(),
        }];
        let expected: BTreeSet<PathBuf> =
            files.iter().map(|f| root.join(&f.relative_path)).collect();
        assert_eq!(
            stale_mirror_files(&expected, &root),
            [mirror.join("nv/host/stray.h")]
        );

        let err = crate::write_or_check_generated(&files, &root, true, "regen")
            .expect_err("stray header is drift");
        assert!(err.contains("nv/host/stray.h (stale"), "{err}");

        crate::write_or_check_generated(&files, &root, false, "regen").expect("write removes it");
        assert!(!mirror.join("nv/host/stray.h").exists());
        assert!(
            !mirror.join("nv/old").exists(),
            "empty leftover directories are pruned"
        );
        assert!(mirror.join("nv/host/api.h").is_file());
        crate::write_or_check_generated(&files, &root, true, "regen")
            .expect("clean after the write");
        std::fs::remove_dir_all(&root).expect("clean up");
    }
}
