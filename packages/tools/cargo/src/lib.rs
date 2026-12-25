//! Small Cargo helpers shared by the `nv` CLI, repository tooling, and integration tests.
//!
//! - [`find_workspace_root`] walks up from a file or directory to the nearest `Cargo.toml` that
//!   declares `[workspace]`.
//! - [`artifact::parse_lib_artifact`], [`artifact::parse_cdylib_artifact`] and
//!   [`artifact::parse_bin_artifact`] read the stdout of a Cargo build run with
//!   `--message-format=json-render-diagnostics` and return the exact files Cargo reported, so
//!   callers never guess `target/<profile>/lib<name>.<ext>` paths.
//! - [`source_path`] names a file as `core::panic::Location` names it.
//! - [`SourceRoots`] finds the source files a running app reports, and only those.
//!
//! ```rust,no_run
//! use std::path::Path;
//! use std::process::Command;
//! use nativeview_cargo::artifact::{ArtifactOwner, parse_cdylib_artifact};
//!
//! let root = nativeview_cargo::find_workspace_root(Path::new(".")).expect("inside a Cargo workspace");
//! let out = Command::new("cargo")
//!     .current_dir(&root)
//!     .args(["build", "-p", "my-app", "--lib", "--message-format=json-render-diagnostics"])
//!     .output()?;
//! let dylib = parse_cdylib_artifact(&out.stdout, ArtifactOwner::Name("my-app"), std::env::consts::DLL_SUFFIX)?;
//! println!("{}", dylib.display());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

pub mod artifact;
mod paths;
mod source;

pub use paths::{canonicalize_preserving_missing, source_path};
pub use source::SourceRoots;

use std::path::{Path, PathBuf};

/// Walks up from `start` (a file or directory, which need not exist) to the nearest directory
/// whose `Cargo.toml` declares a `[workspace]` table.
///
/// Returns the directory as found on the ancestor chain (not canonicalized), or `None` when no
/// ancestor is a Cargo workspace root.
#[must_use]
pub fn find_workspace_root(start: &Path) -> Option<PathBuf> {
    let start = if start.is_file() { start.parent()? } else { start };
    start
        .ancestors()
        .find(|dir| is_workspace_manifest_dir(dir))
        .map(Path::to_path_buf)
}

fn is_workspace_manifest_dir(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("Cargo.toml"))
        .is_ok_and(|manifest| manifest.lines().any(|line| line.trim() == "[workspace]"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_tree(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("nv_cargo_ws_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("ws/crates/member/src")).expect("mkdir tree");
        std::fs::write(
            root.join("ws/Cargo.toml"),
            "[workspace]\nmembers = [\"crates/member\"]\n\n[workspace.dependencies]\n",
        )
        .expect("write workspace manifest");
        std::fs::write(
            root.join("ws/crates/member/Cargo.toml"),
            "[package]\nname = \"member\"\n# not a [workspace] root\n\n[lints]\nworkspace = true\n",
        )
        .expect("write member manifest");
        std::fs::write(root.join("ws/crates/member/src/lib.rs"), "").expect("write lib.rs");
        root
    }

    #[test]
    fn finds_nearest_workspace_from_files_dirs_and_missing_paths() {
        let root = temp_tree("find");
        let ws = root.join("ws");
        assert_eq!(find_workspace_root(&ws), Some(ws.clone()));
        assert_eq!(find_workspace_root(&ws.join("crates/member")), Some(ws.clone()));
        assert_eq!(find_workspace_root(&ws.join("crates/member/src/lib.rs")), Some(ws.clone()));
        assert_eq!(
            find_workspace_root(&ws.join("target/not/yet/created")),
            Some(ws.clone()),
            "missing paths resolve through their existing ancestors"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn ignores_manifests_that_only_mention_workspace_keys() {
        let root = temp_tree("mention");
        let member = root.join("ws/crates/member");
        assert_ne!(find_workspace_root(&member), Some(member.clone()));
        std::fs::remove_file(root.join("ws/Cargo.toml")).expect("drop workspace manifest");
        let found = find_workspace_root(&member);
        assert!(
            found.as_ref().is_none_or(|dir| !dir.starts_with(&root)),
            "no workspace inside the temp tree once the root manifest is gone: {found:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn resolves_this_repository_root() {
        let root = find_workspace_root(Path::new(env!("CARGO_MANIFEST_DIR"))).expect("repo root");
        assert!(root.join("packages/tools/cargo/Cargo.toml").is_file(), "{}", root.display());
    }
}
