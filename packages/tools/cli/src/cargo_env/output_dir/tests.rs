use super::*;
use crate::cargo_env::{build_artifact, ArtifactKind, BuildArtifactSpec, BuildProfile};

fn os_args(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

fn write_tiny_crate(dir: &Path) {
    fs::create_dir_all(dir.join("src")).expect("src");
    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"tiny\"\nversion = \"0.0.0\"\nedition = \"2024\"\n[workspace]\n",
    )
    .expect("manifest");
    fs::write(dir.join("src/lib.rs"), "").expect("lib");
}

fn target_dir_arg(cmd: &ProcessCommand) -> Option<PathBuf> {
    let mut iter = cmd.get_args();
    while let Some(arg) = iter.next() {
        if arg == "--target-dir" {
            return iter.next().map(PathBuf::from);
        }
    }
    None
}

fn cmd_env_value(cmd: &ProcessCommand, key: &str) -> Option<Option<PathBuf>> {
    cmd.get_envs()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v.map(PathBuf::from))
}

#[test]
fn other_arguments_have_another_directory_and_the_same_ones_keep_theirs() {
    let env = BTreeMap::new();
    let explicit = BTreeSet::new();
    let of = |list: &[&str]| {
        output_dir_key(
            OsStr::new("cargo"),
            Path::new("/w"),
            &os_args(list),
            &[],
            &env,
            &explicit,
            Some("rustc 1.93"),
        )
    };
    assert_eq!(of(&["build", "--features", "web"]), of(&["build", "--features", "web"]));
    assert_ne!(of(&["build", "--features", "web"]), of(&["build", "--features", "guest"]));
    assert_ne!(of(&["a", "b"]), of(&["ab"]), "where one argument ends counts");
    assert!(is_output_key_dir(&of(&["build"])));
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

#[test]
fn preserved_cargo_target_dir_on_cmd_is_used_and_never_overwritten() {
    let dir = tempfile::tempdir().expect("tempdir");
    let app_dir = dir.path().join("app");
    let caller_cache = dir.path().join("cache");
    write_tiny_crate(&app_dir);

    let mut cmd = ProcessCommand::new("cargo");
    cmd.current_dir(&app_dir)
        .env("CARGO_TARGET_DIR", &caller_cache)
        .args(["build"]);
    give_own_output_dir(&mut cmd, &app_dir, None, &[]);

    assert_eq!(
        cmd_env_value(&cmd, "CARGO_TARGET_DIR"),
        Some(Some(caller_cache.clone())),
        "caller's preserved CARGO_TARGET_DIR must not be overwritten"
    );
    let out = target_dir_arg(&cmd).expect("--target-dir");
    let expected_base = canonicalize_best_effort(&caller_cache).join(ARTIFACTS_SUBDIR);
    assert!(
        out.starts_with(&expected_base) || out.starts_with(caller_cache.join(ARTIFACTS_SUBDIR)),
        "expected output under caller cache {}, got {}",
        caller_cache.display(),
        out.display()
    );
}

#[test]
fn inherited_relative_cargo_target_dir_resolves_against_process_cwd_without_touching_cmd() {
    let dir = tempfile::tempdir().expect("tempdir");
    let process_cwd = canonicalize_best_effort(dir.path());
    let app_dir = process_cwd.join("app");
    write_tiny_crate(&app_dir);

    let mut cmd = ProcessCommand::new("cargo");
    cmd.current_dir(&app_dir).args(["build"]);
    let inherited = vec![(OsString::from("CARGO_TARGET_DIR"), OsString::from("cache"))];
    give_own_output_dir_with_env(&mut cmd, &app_dir, None, &[], &inherited, Some(&process_cwd));

    assert_eq!(
        cmd_env_value(&cmd, "CARGO_TARGET_DIR"),
        None,
        "cmd must keep caller's inherited CARGO_TARGET_DIR untouched"
    );
    let out = target_dir_arg(&cmd).expect("--target-dir");
    let expected = process_cwd.join("cache").join(ARTIFACTS_SUBDIR);
    assert!(
        out.starts_with(&expected),
        "expected {}, got {} (must not resolve under app/cache)",
        expected.display(),
        out.display()
    );
}

#[test]
fn explicit_manifest_path_outside_working_dir_resolves_output_dir() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = canonicalize_best_effort(dir.path());
    let empty_dir = root.join("empty");
    let app_dir = root.join("app");
    fs::create_dir_all(&empty_dir).expect("empty");
    write_tiny_crate(&app_dir);
    let manifest = app_dir.join("Cargo.toml");

    let mut cmd = ProcessCommand::new("cargo");
    cmd.current_dir(&empty_dir)
        .args(["build", "--manifest-path"])
        .arg(&manifest);
    give_own_output_dir(&mut cmd, &empty_dir, None, &[]);

    let out = target_dir_arg(&cmd).expect("--target-dir via --manifest-path");
    let expected = app_dir.join("target").join(ARTIFACTS_SUBDIR);
    assert!(out.starts_with(&expected), "expected {}, got {}", expected.display(), out.display());
}

#[test]
fn failed_metadata_discovery_is_not_cached_for_the_process() {
    let dir = tempfile::tempdir().expect("tempdir");
    let crate_dir = dir.path().join("late");
    fs::create_dir_all(&crate_dir).expect("late");

    let mut before = ProcessCommand::new("cargo");
    before.current_dir(&crate_dir).args(["build"]);
    give_own_output_dir(&mut before, &crate_dir, None, &[]);
    assert!(target_dir_arg(&before).is_none());

    write_tiny_crate(&crate_dir);
    let mut after = ProcessCommand::new("cargo");
    after.current_dir(&crate_dir).args(["build"]);
    give_own_output_dir(&mut after, &crate_dir, None, &[]);
    assert!(
        target_dir_arg(&after).is_some(),
        "metadata discovery must retry after a previous failure"
    );
}

#[test]
fn inherited_and_explicit_build_affecting_env_vars_produce_distinct_output_dirs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let app_dir = canonicalize_best_effort(&dir.path().join("app"));
    let td = canonicalize_best_effort(dir.path()).join("target");
    write_tiny_crate(&app_dir);

    let out_for_inherited = |pairs: &[(&str, &str)]| {
        let mut cmd = ProcessCommand::new("cargo");
        cmd.current_dir(&app_dir).args(["build"]);
        let inherited: Vec<(OsString, OsString)> =
            pairs.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))).collect();
        give_own_output_dir_with_env(&mut cmd, &app_dir, Some(&td), &[], &inherited, None);
        target_dir_arg(&cmd).expect("--target-dir")
    };

    assert_ne!(out_for_inherited(&[("RUSTFLAGS", "--cfg=a")]), out_for_inherited(&[("RUSTFLAGS", "--cfg=b")]));
    assert_ne!(
        out_for_inherited(&[("CARGO_ENCODED_RUSTFLAGS", "--cfg=a")]),
        out_for_inherited(&[("CARGO_ENCODED_RUSTFLAGS", "--cfg=b")])
    );
    assert_ne!(
        out_for_inherited(&[("CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS", "-Copt-level=s")]),
        out_for_inherited(&[("CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS", "-Copt-level=z")])
    );
    assert_ne!(
        out_for_inherited(&[("CARGO_PROFILE_DEV_OPT_LEVEL", "0")]),
        out_for_inherited(&[("CARGO_PROFILE_DEV_OPT_LEVEL", "2")])
    );
    assert_ne!(
        out_for_inherited(&[("CARGO_BUILD_RUSTFLAGS", "-Cdebuginfo=0")]),
        out_for_inherited(&[("CARGO_BUILD_RUSTFLAGS", "-Cdebuginfo=2")])
    );
    assert_ne!(out_for_inherited(&[("CC", "clang")]), out_for_inherited(&[("CC", "gcc")]));

    // Toolchain selection (`RUSTUP_TOOLCHAIN`, `RUSTC`, `+toolchain`, and `rustc -vV` fingerprint).
    let key_for = |extra_args: &[&str], pairs: &[(&str, &str)], fp: Option<&str>| {
        let env: BTreeMap<OsString, OsString> =
            pairs.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))).collect();
        output_dir_key(
            OsStr::new("cargo"),
            &app_dir,
            &os_args(extra_args),
            &[],
            &env,
            &BTreeSet::new(),
            fp,
        )
    };
    assert_ne!(
        key_for(&["build"], &[("RUSTUP_TOOLCHAIN", "stable")], None),
        key_for(&["build"], &[("RUSTUP_TOOLCHAIN", "nightly")], None)
    );
    assert_ne!(
        key_for(&["build"], &[("RUSTC", "/a/rustc")], None),
        key_for(&["build"], &[("RUSTC", "/b/rustc")], None)
    );
    assert_ne!(
        key_for(&["+stable", "build"], &[], None),
        key_for(&["+nightly", "build"], &[], None)
    );
    assert_ne!(
        key_for(&["build"], &[], Some("rustc 1.93.0 (aaa)")),
        key_for(&["build"], &[], Some("rustc 1.93.0 (bbb)"))
    );

    // Non-output env vars must not cause churn.
    assert_eq!(
        out_for_inherited(&[("CARGO_BUILD_JOBS", "2"), ("TERM", "xterm")]),
        out_for_inherited(&[("CARGO_BUILD_JOBS", "16"), ("TERM", "dumb")])
    );

    // Removing an inherited build var on `cmd` changes the output dir back to unset.
    let mut removed = ProcessCommand::new("cargo");
    removed.current_dir(&app_dir).env_remove("RUSTFLAGS").args(["build"]);
    let inherited = vec![(OsString::from("RUSTFLAGS"), OsString::from("--cfg=a"))];
    give_own_output_dir_with_env(&mut removed, &app_dir, Some(&td), &[], &inherited, None);
    assert_eq!(target_dir_arg(&removed).unwrap(), out_for_inherited(&[]));
}

#[test]
fn give_own_output_dir_never_prunes_old_unmarked_or_active_directories() {
    use std::time::{Duration, SystemTime};

    let dir = tempfile::tempdir().expect("tempdir");
    let app_dir = canonicalize_best_effort(&dir.path().join("app"));
    let td = canonicalize_best_effort(dir.path()).join("target");
    write_tiny_crate(&app_dir);

    let root = td.join(ARTIFACTS_SUBDIR);
    fs::create_dir_all(&root).unwrap();
    let now = SystemTime::now();
    for i in 0u64..18 {
        let path = root.join(format!("{i:016x}"));
        fs::create_dir(&path).unwrap();
        if i == 0 {
            // Unmarked 16-hex directory holding an unrelated user file, aged past 30 min.
            fs::write(path.join("personal"), "user").unwrap();
            fs::File::open(&path)
                .unwrap()
                .set_modified(now - Duration::from_secs(5000))
                .unwrap();
        } else {
            let age = if i == 1 { 4000 } else { 10 };
            fs::File::create(path.join(".last-used"))
                .unwrap()
                .set_modified(now - Duration::from_secs(age))
                .unwrap();
        }
    }
    let unmarked = root.join("0000000000000000");
    let active = root.join("0000000000000001");
    let _active_writer = fs::File::create(active.join("building")).unwrap();

    let mut cmd = ProcessCommand::new("cargo");
    cmd.current_dir(&app_dir).args(["build"]);
    give_own_output_dir(&mut cmd, &app_dir, Some(&td), &[]);

    assert_eq!(
        fs::read_to_string(unmarked.join("personal")).ok().as_deref(),
        Some("user"),
        "unmarked hex-shaped directory must never be deleted automatically"
    );
    assert!(
        active.join("building").is_file(),
        "old active build directory with open writer must never be deleted automatically"
    );
}

/// The same library with two features or two `RUSTFLAGS` builds side by side without overwriting.
#[test]
fn a_second_build_with_other_features_or_rustflags_leaves_the_file_of_the_first() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = dir.path();
    fs::create_dir(root.join("src")).expect("src");
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"two-ways\"\nversion = \"0.0.0\"\nedition = \"2024\"\n[workspace]\n[lib]\ncrate-type = [\"cdylib\"]\n[features]\none = []\ntwo = []\n[lints.rust]\nunexpected_cfgs = { level = \"warn\", check-cfg = ['cfg(nv_flag_a)', 'cfg(nv_flag_b)'] }\n",
    )
    .expect("manifest");
    fs::write(
        root.join("src/lib.rs"),
        "#[cfg(feature = \"one\")]\n#[unsafe(no_mangle)]\npub extern \"C\" fn only_in_the_first() {}\n#[cfg(feature = \"two\")]\n#[unsafe(no_mangle)]\npub extern \"C\" fn only_in_the_second() {}\n#[cfg(nv_flag_a)]\n#[unsafe(no_mangle)]\npub extern \"C\" fn only_with_flag_a() {}\n#[cfg(nv_flag_b)]\n#[unsafe(no_mangle)]\npub extern \"C\" fn only_with_flag_b() {}\n",
    )
    .expect("source");
    let build = |feature: &str, target_dir: Option<PathBuf>, extra_env: &[(&str, &str)]| {
        let env: BTreeMap<String, String> =
            extra_env.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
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
            env,
            expected_suffix: std::env::consts::DLL_SUFFIX.to_owned(),
        })
        .expect("build")
    };
    let has = |file: &Path, name: &str| {
        let bytes = fs::read(file).expect("library");
        bytes.windows(name.len()).any(|part| part == name.as_bytes())
    };
    let td = Some(root.join("target"));
    let first = build("one", td.clone(), &[]);
    let second = build("two", td.clone(), &[]);
    assert!(has(&first, "only_in_the_first") && !has(&first, "only_in_the_second"), "{}", first.display());
    assert!(has(&second, "only_in_the_second") && !has(&second, "only_in_the_first"), "{}", second.display());
    assert_eq!(build("one", td.clone(), &[]), first, "the same build has the same place");

    // Same features, different RUSTFLAGS: both libraries coexist cleanly.
    let flag_a = build("one", td.clone(), &[("RUSTFLAGS", "--cfg=nv_flag_a")]);
    let flag_b = build("one", td, &[("RUSTFLAGS", "--cfg=nv_flag_b")]);
    assert_ne!(flag_a, flag_b);
    assert!(has(&flag_a, "only_with_flag_a") && !has(&flag_a, "only_with_flag_b"));
    assert!(has(&flag_b, "only_with_flag_b") && !has(&flag_b, "only_with_flag_a"));

    // Also when `target_dir` is `None` (resolved via `cargo metadata`), distinct features stay isolated.
    let implicit_first = build("one", None, &[]);
    let implicit_second = build("two", None, &[]);
    assert_ne!(implicit_first, implicit_second);
    assert!(has(&implicit_first, "only_in_the_first") && !has(&implicit_first, "only_in_the_second"));
    assert!(has(&implicit_second, "only_in_the_second") && !has(&implicit_second, "only_in_the_first"));
}
