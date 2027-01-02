//! A place of its own for what a Cargo build leaves behind.
//!
//! Cargo puts the finished file of a crate at `target/<triple>/<profile>/<name>`, whatever its features are. So
//! `nv build -t web` beside `nv dev`, or a Companion guest beside a web build, replace each other's file between the end of
//! one build and the moment its file is read. Here each set of arguments gets a target directory of its own, which Cargo
//! fills while it still holds its lock. What it compiles on the way stays in the shared build directory, so nothing is
//! compiled twice, and the file is a hard link.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::sync::{Mutex, PoisonError};

use nativeview_hash::xxh64;

/// Has `cmd`, which builds into `target_dir` (or Cargo's resolved `target_directory` when `None`),
/// leave its files in a directory for `identity` alone: everything that decides what comes out,
/// such as the arguments and `RUSTFLAGS`. Call it before anything that follows `--`.
///
/// Changes nothing with a Cargo before 1.91, which has no build directory apart from the target directory.
pub fn give_own_output_dir(
    cmd: &mut ProcessCommand,
    working_dir: &Path,
    target_dir: Option<&Path>,
    identity: &[String],
) {
    let Some((resolved_target_dir, build_dir)) = cargo_directories(working_dir, target_dir) else {
        return;
    };
    if target_dir.is_none() {
        cmd.env("CARGO_TARGET_DIR", &resolved_target_dir);
    }
    cmd.env("CARGO_BUILD_BUILD_DIR", build_dir)
        .arg("--target-dir")
        .arg(own_output_dir(&resolved_target_dir, identity));
}

fn own_output_dir(target_dir: &Path, identity: &[String]) -> PathBuf {
    let key = xxh64(identity.join("\0").as_bytes(), 0);
    target_dir.join("nv-artifacts").join(format!("{key:016x}"))
}

/// Where Cargo places finished outputs and compiled intermediates for a build in `working_dir`.
fn cargo_directories(working_dir: &Path, target_dir: Option<&Path>) -> Option<(PathBuf, PathBuf)> {
    static KNOWN: Mutex<BTreeMap<(PathBuf, Option<PathBuf>), Option<(PathBuf, PathBuf)>>> =
        Mutex::new(BTreeMap::new());
    KNOWN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry((working_dir.to_owned(), target_dir.map(Path::to_path_buf)))
        .or_insert_with(|| {
            let mut cmd = ProcessCommand::new("cargo");
            cmd.args(["metadata", "--no-deps", "--format-version", "1"])
                .current_dir(working_dir);
            if let Some(td) = target_dir {
                cmd.env("CARGO_TARGET_DIR", td);
            }
            let out = cmd.output().ok()?;
            cargo_directories_in(&out.stdout)
        })
        .clone()
}

fn cargo_directories_in(metadata: &[u8]) -> Option<(PathBuf, PathBuf)> {
    let metadata: serde_json::Value = serde_json::from_slice(metadata).ok()?;
    let target = metadata["target_directory"].as_str().map(PathBuf::from)?;
    let build = metadata["build_directory"].as_str().map(PathBuf::from)?;
    Some((target, build))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cargo_env::{build_artifact, ArtifactKind, BuildArtifactSpec, BuildProfile};

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|&s| s.to_owned()).collect()
    }

    #[test]
    fn other_arguments_have_another_directory_and_the_same_ones_keep_theirs() {
        let of = |list: &[&str]| own_output_dir(Path::new("/t"), &args(list));
        assert_eq!(of(&["build", "--features", "web"]), of(&["build", "--features", "web"]));
        assert_ne!(of(&["build", "--features", "web"]), of(&["build", "--features", "guest"]));
        assert_ne!(of(&["a", "b"]), of(&["ab"]), "where one argument ends counts");
        assert!(of(&["build"]).starts_with("/t/nv-artifacts"));
    }

    #[test]
    fn an_older_cargo_keeps_the_usual_place() {
        assert_eq!(cargo_directories_in(br#"{"target_directory":"/t"}"#), None);
        assert_eq!(cargo_directories_in(b"error: no manifest"), None);
        assert_eq!(
            cargo_directories_in(br#"{"target_directory":"/t","build_directory":"/b"}"#),
            Some(("/t".into(), "/b".into()))
        );
    }

    /// The same library with two features, as `nv build` and `nv dev` build it side by side.
    #[test]
    fn a_second_build_with_other_features_leaves_the_file_of_the_first() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path();
        std::fs::create_dir(root.join("src")).expect("src");
        std::fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"two-ways\"\nversion = \"0.0.0\"\nedition = \"2024\"\n[workspace]\n[lib]\ncrate-type = [\"cdylib\"]\n[features]\none = []\ntwo = []\n",
        )
        .expect("manifest");
        std::fs::write(
            root.join("src/lib.rs"),
            "#[cfg(feature = \"one\")]\n#[unsafe(no_mangle)]\npub extern \"C\" fn only_in_the_first() {}\n#[cfg(feature = \"two\")]\n#[unsafe(no_mangle)]\npub extern \"C\" fn only_in_the_second() {}\n",
        )
        .expect("source");
        let build = |feature: &str, target_dir: Option<PathBuf>| {
            build_artifact(&BuildArtifactSpec {
                manifest_path: None,
                working_dir: root.to_owned(),
                package: "two-ways".to_owned(),
                package_id: String::new(),
                artifact_name: "two_ways".to_owned(),
                kind: ArtifactKind::Cdylib,
                crate_type_override: None,
                target_triple: None,
                no_default_features: false,
                features: vec![feature.to_owned()],
                profile: BuildProfile::Debug,
                custom_profile: None,
                locked: false,
                target_dir,
                env: BTreeMap::new(),
                expected_suffix: std::env::consts::DLL_SUFFIX.to_owned(),
            })
            .expect("build")
        };
        let has = |file: &Path, name: &str| {
            let bytes = std::fs::read(file).expect("library");
            bytes.windows(name.len()).any(|part| part == name.as_bytes())
        };
        let td = Some(root.join("target"));
        let first = build("one", td.clone());
        let second = build("two", td.clone());
        assert!(has(&first, "only_in_the_first") && !has(&first, "only_in_the_second"), "{}", first.display());
        assert!(has(&second, "only_in_the_second") && !has(&second, "only_in_the_first"), "{}", second.display());
        assert_eq!(build("one", td), first, "the same build has the same place");

        // Also when `target_dir` is `None` (resolved via `cargo metadata`), distinct features stay isolated.
        let implicit_first = build("one", None);
        let implicit_second = build("two", None);
        assert_ne!(implicit_first, implicit_second);
        assert!(has(&implicit_first, "only_in_the_first") && !has(&implicit_first, "only_in_the_second"));
        assert!(has(&implicit_second, "only_in_the_second") && !has(&implicit_second, "only_in_the_first"));
    }
}
