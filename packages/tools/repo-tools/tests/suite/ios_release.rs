//! Runs the steps of the reusable workflow `.github/workflows/ios-release.yml` in a disposable
//! caller repository and without the network.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_yaml_ng::Value;
use tempfile::TempDir;

const SHA: &str = "1234abcd1234abcd1234abcd1234abcd1234abcd";

fn workflow() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.github/workflows/ios-release.yml");
    serde_yaml_ng::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

fn steps(doc: &Value) -> &Vec<Value> {
    doc["jobs"]["ios-release"]["steps"].as_sequence().unwrap()
}

fn step<'a>(doc: &'a Value, id: &str) -> &'a Value {
    steps(doc).iter().find(|s| s["id"].as_str() == Some(id)).unwrap()
}

fn text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        other => other.as_str().unwrap().to_owned(),
    }
}

/// The repository that calls the workflow.
struct Caller {
    _tmp: TempDir,
    doc: Value,
    root: PathBuf,
    repo: PathBuf,
    output: PathBuf,
    /// What every command sees besides the environment of the tests (without `GIT_*`).
    env: BTreeMap<String, String>,
}

impl Caller {
    fn new() -> Self {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let repo = root.join("caller");
        fs::create_dir(&repo).unwrap();
        let output = root.join("outputs");
        let env = BTreeMap::from([
            ("GITHUB_WORKSPACE".to_owned(), repo.display().to_string()),
            ("GITHUB_OUTPUT".to_owned(), output.display().to_string()),
        ]);
        let caller = Self { _tmp: tmp, doc: workflow(), root, repo, output, env };
        caller.git(&["init", "-q"]);
        caller
    }

    fn command(&self, program: &str) -> Command {
        let mut cmd = Command::new(program);
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("GIT_") {
                cmd.env_remove(key);
            }
        }
        cmd.current_dir(&self.repo).envs(&self.env).stdin(Stdio::null());
        cmd
    }

    fn git(&self, args: &[&str]) {
        assert!(self.command("git").args(args).status().unwrap().success(), "git {args:?}");
    }

    fn bash(&self, script: &str, cwd: &Path, env: &[(&str, &str)]) -> Output {
        fs::write(&self.output, "").unwrap();
        let mut cmd = self.command("bash");
        cmd.arg("-c").arg(script).current_dir(cwd).envs(env.iter().copied());
        cmd.output().unwrap()
    }

    fn run_resolver(&self, inputs: &[(&str, &str)]) -> Output {
        let resolver = step(&self.doc, "resolve");
        let defaults = &self.doc["on"]["workflow_call"]["inputs"];
        let mut env: BTreeMap<String, String> = BTreeMap::new();
        for (key, expression) in resolver["env"].as_mapping().unwrap() {
            let name = expression.as_str().unwrap();
            let name = name.strip_prefix("${{ inputs.").unwrap().strip_suffix(" }}").unwrap();
            env.insert(key.as_str().unwrap().to_owned(), text(&defaults[name]["default"]));
        }
        env.extend(inputs.iter().map(|&(k, v)| (k.to_owned(), v.to_owned())));
        let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        self.bash(resolver["run"].as_str().unwrap(), &self.repo, &env)
    }

    fn lines(&self) -> Vec<String> {
        fs::read_to_string(&self.output).unwrap().lines().map(str::to_owned).collect()
    }

    /// `(workspace, sdk-root, sdk-ref)` the resolver hands to the next steps.
    fn resolve(&self, inputs: &[(&str, &str)]) -> (String, String, String) {
        let out = self.run_resolver(inputs);
        assert!(out.status.success(), "{inputs:?}: {}", String::from_utf8_lossy(&out.stderr));
        let lines = self.lines();
        let value = |i: usize, key: &str| lines[i].strip_prefix(key).unwrap().to_owned();
        assert_eq!(lines.len(), 3, "{lines:?}");
        (value(0, "workspace="), value(1, "sdk-root="), value(2, "sdk-ref="))
    }

    fn rejects(&self, inputs: &[(&str, &str)]) {
        let out = self.run_resolver(inputs);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{inputs:?} must be rejected");
        assert!(self.lines().is_empty(), "{inputs:?} leaves no outputs");
        assert!(err.starts_with("::error::") && err.lines().count() == 1, "{inputs:?}: {err}");
    }

    fn write(&self, rel: &str, contents: &str) {
        let path = self.repo.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
}

#[test]
fn the_workspace_uses_the_revision_its_lock_resolved() {
    let c = Caller::new();
    c.write(
        "apps/ios/Cargo.lock",
        &format!(
            "[[package]]\nname = \"nativeview-ui\"\nsource = \
             \"git+https://github.com/nativeview/nativeview.git?rev=1234abcd#{SHA}\"\n"
        ),
    );
    assert_eq!(
        c.resolve(&[("INPUT_WORKSPACE_DIR", "./apps/ios/")]),
        ("apps/ios".into(), "vendor/nativeview".into(), SHA.into())
    );
}

#[test]
fn an_explicit_ref_wins_and_never_cleans_the_caller() {
    let c = Caller::new();
    c.write("Cargo.toml", "");
    c.write("Cargo.lock", "invalid");
    for wanted in [SHA, "main", "release/1.2-rc.3", "refs/tags/v1.0", "test_branch"] {
        let (_, sdk, resolved) = c.resolve(&[("INPUT_SDK_REF", wanted), ("INPUT_SDK_ROOT", ".")]);
        assert_eq!((sdk.as_str(), resolved.as_str()), (".nv-ios-sdk", wanted));
    }
    fs::create_dir(c.repo.join(".nv-ios-sdk")).unwrap();
    c.rejects(&[("INPUT_SDK_REF", "main"), ("INPUT_SDK_ROOT", ".")]);
}

#[test]
fn a_checkout_in_the_caller_is_used_and_foreign_submodules_are_ignored() {
    let c = Caller::new();
    c.write(".gitmodules", "[submodule \"other\"]\npath = other\n");
    c.write("vendor/nativeview/Cargo.toml", "");
    for initialize in ["true", "false"] {
        assert_eq!(
            c.resolve(&[("INPUT_INIT_SUBMODULE", initialize)]),
            (".".into(), "vendor/nativeview".into(), String::new())
        );
    }
    fs::remove_file(c.repo.join("vendor/nativeview/Cargo.toml")).unwrap();
    c.write(
        "Cargo.lock",
        &format!(
            "version = 4\n\n[[package]]\nname = \"nativeview\"\nversion = \"1.0.0\"\nsource = \
             \"git+ssh://git@github.com/nativeview/nativeview#{SHA}\"\ndependencies = [\n \"a\",\n]\n\n\
             [[package]]\nname = \"nativeview-view\"\nsource = \
             \"git+https://github.com/nativeview/nativeview#{}\"\n",
            SHA.to_uppercase()
        ),
    );
    assert_eq!(c.resolve(&[]).2, SHA);
}

#[test]
fn a_submodule_is_initialized_by_its_gitlink_alone() {
    let mut c = Caller::new();
    // A synthetic index entry, and a stub for the one network operation.
    c.git(&["update-index", "--add", "--cacheinfo", &format!("160000,{SHA},vendor/nativeview")]);
    let stub = c.root.join("git");
    fs::write(
        &stub,
        "#!/bin/sh\nif [ \"$1\" = submodule ]; then echo \"$@\" > init; else PATH=\"${PATH#*:}\" exec git \"$@\"; fi\n",
    )
    .unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", c.root.display(), std::env::var("PATH").unwrap());
    c.env.insert("PATH".to_owned(), path);

    assert_eq!(c.resolve(&[("INPUT_SDK_REF", SHA)]).2, SHA);
    c.rejects(&[("INPUT_INIT_SUBMODULE", "false")]);
    let init = c.repo.join("init");
    assert!(!init.exists());
    for populated in [false, true] {
        if populated {
            c.write("vendor/nativeview/Cargo.toml", "");
        }
        assert_eq!(c.resolve(&[]).2, "");
        assert_eq!(
            fs::read_to_string(&init).unwrap().trim(),
            "submodule update --init --depth 1 -- vendor/nativeview"
        );
        fs::remove_file(&init).unwrap();
    }
}

#[test]
fn a_missing_foreign_conflicting_or_malformed_pin_is_never_guessed() {
    let c = Caller::new();
    c.rejects(&[]);
    let source = "git+https://github.com/nativeview/nativeview";
    let package = |name: &str, source: &str| format!("[[package]]\nname = \"{name}\"\nsource = \"{source}\"\n");
    let pinned = format!("{source}#{SHA}");
    for lock in [
        String::new(),
        "bad TOML".to_owned(),
        package("nativeview", &format!("{source}#abc")),
        package("nativeview", &format!("{source}?rev={SHA}")),
        package("nativeview", &format!("{source}-fork#{SHA}")),
        package("nativeview", &format!("https://example.com/?x={source}#{SHA}")),
        package("nativeviewer", &pinned),
        package("other", &pinned),
        package("nativeview", &pinned) + &package("nativeview", &format!("{source}#{}", "f".repeat(40))),
        // The name of one package never vouches for the source of the next.
        format!("[[package]]\nname = \"nativeview\"\n\n[[package]]\nsource = \"{pinned}\"\n"),
        // Cargo lists a patch here that nothing uses.
        package("nativeview", &pinned).replace("[[package]]", "[[patch.unused]]"),
        "package = 1".to_owned(),
        "[package]\nname = 'nativeview'".to_owned(),
        "package = [42]".to_owned(),
        "[[package]]".to_owned(),
        "[[package]]\nname = 1".to_owned(),
        "[[package]]\nname = \"nativeview\"\nsource = []".to_owned(),
    ] {
        c.write("Cargo.lock", &lock);
        c.rejects(&[]);
    }
    let unused = package("nativeview", &format!("{source}#{}", "f".repeat(40))).replace("[[package]]", "[[patch.unused]]");
    c.write("Cargo.lock", &(package("nativeview", &pinned) + &unused));
    assert_eq!(c.resolve(&[]).2, SHA, "an unused patch does not count beside the package");
    fs::remove_file(c.repo.join("Cargo.lock")).unwrap();
    fs::write(c.root.join("lock"), package("nativeview", &pinned)).unwrap();
    symlink(c.root.join("lock"), c.repo.join("Cargo.lock")).unwrap();
    c.rejects(&[]);
}

#[test]
fn symlink_loops_are_rejected_at_the_target_and_above_it() {
    let c = Caller::new();
    symlink("loop", c.repo.join("loop")).unwrap();
    for path in ["loop", "loop/child"] {
        for key in ["INPUT_WORKSPACE_DIR", "INPUT_APP_DIR", "INPUT_SDK_ROOT"] {
            c.rejects(&[("INPUT_SDK_REF", SHA), (key, path)]);
        }
    }
}

#[test]
fn unsafe_paths_and_refs_are_rejected() {
    let c = Caller::new();
    symlink(&c.root, c.repo.join("escape")).unwrap();
    let bad = ["../", "a/../b", "/tmp", "a\\b", "foo:bar", "a\nsdk-root=x", "$(id)", "a;id", "-x", "a*"];
    let paths = ["", "escape", ".git", ".GIT/x", "run|id", "./ spaced/", "./-x", "vendor/../vendor", "vendor/ /sdk"];
    for path in bad.iter().chain(&paths) {
        c.rejects(&[("INPUT_WORKSPACE_DIR", path), ("INPUT_SDK_REF", SHA)]);
        c.rejects(&[("INPUT_SDK_ROOT", path), ("INPUT_SDK_REF", SHA)]);
    }
    for wanted in bad.iter().chain(&["a..b", "a//b", "v.lock", "with spaces", "refs/tags/", "v^", "a@{1}"]) {
        c.rejects(&[("INPUT_SDK_REF", wanted)]);
    }
    fs::create_dir(c.repo.join("apps")).unwrap();
    for path in ["../other", "escape", "/tmp", "--upload"] {
        let workspace = if path == "escape" { "." } else { "apps" };
        c.rejects(&[("INPUT_WORKSPACE_DIR", workspace), ("INPUT_APP_DIR", path), ("INPUT_SDK_REF", SHA)]);
    }
}

#[test]
fn the_build_runs_in_the_workspace_with_the_resolved_sdk() {
    let c = Caller::new();
    let build = step(&c.doc, "build");
    let work = c.repo.join("mobile app");
    fs::create_dir(&work).unwrap();
    c.write("vendor/nativeview/Cargo.toml", "");
    let sdk = c.repo.join("vendor/nativeview").display().to_string();
    let app = "apps/Clip/Cargo.toml";
    let (workspace, ..) = c.resolve(&[("INPUT_WORKSPACE_DIR", "mobile app"), ("INPUT_APP_DIR", app)]);
    assert_eq!(build["working-directory"], "${{ steps.resolve.outputs.workspace }}");
    assert_eq!(build["env"]["SDK_ABS"], "${{ steps.setup.outputs.sdk-root }}");
    let script = format!(
        "nv() {{ printf '%s\\n' \"$PWD\" \"$@\" > \"$GITHUB_OUTPUT\"; }}\n{}",
        build["run"].as_str().unwrap()
    );
    let base = [
        work.to_str().unwrap(), "build", app, "-p", "test", "--target", "ios", "--release",
        "--team", "TEAM", "--build-number", "8", "--sdk-root", &sdk,
    ];
    for bits in 0..8 {
        let flag = |bit: u8| if bits & bit == 0 { "false" } else { "true" };
        let (creds, upload, submit) = (flag(1), flag(2), flag(4));
        let out = c.bash(&script, &c.repo.join(&workspace), &[
            ("INPUT_APP_DIR", app), ("INPUT_PACKAGE", "test"), ("INPUT_TEAM_ID", "TEAM"),
            ("SDK_ABS", &sdk), ("DEFAULT_BUILD_NUM", "8"), ("INPUT_BUILD_NUMBER", ""),
            ("INPUT_UPLOAD", upload), ("INPUT_SUBMIT", submit), ("INPUT_EXTRA_ARGS", "--features app"),
            ("CREDS_AVAILABLE", creds),
        ]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let mode: &[&str] = match (creds, upload, submit) {
            ("false", ..) => &["--xcode-only"],
            (_, _, "true") => &["--archive", "--submit"],
            (_, "true", _) => &["--archive", "--upload"],
            _ => &["--archive", "--export", "app-store-connect"],
        };
        let expected = [&base[..], mode, &["--features", "app"]].concat();
        assert_eq!(c.lines(), expected, "{creds} {upload} {submit}");
    }
}

#[test]
fn the_toolchain_is_the_first_word_rustup_reports_or_nothing() {
    let c = Caller::new();
    let selection = steps(&c.doc)
        .iter()
        .find_map(|s| s["run"].as_str().filter(|run| run.contains("rustup show active-toolchain")))
        .unwrap();
    let script = format!("rustup() {{ printf '%s' \"$REPLY\"; return \"$STATUS\"; }}\n{selection}");
    let github_env = c.output.display().to_string();
    for (reply, status, expected) in [
        ("stable-aarch64-apple-darwin (default)\n", "0", Some("stable-aarch64-apple-darwin")),
        ("nightly\nUNRELATED=1\n", "0", Some("nightly")),
        ("", "0", None),
        ("\nnightly", "0", None),
        ("partial", "1", None),
    ] {
        let out = c.bash(&script, &c.repo, &[("GITHUB_ENV", &github_env), ("REPLY", reply), ("STATUS", status)]);
        assert_eq!(out.status.success(), expected.is_some(), "{reply:?}");
        let wanted: Vec<String> = expected.map(|t| format!("RUSTUP_TOOLCHAIN={t}")).into_iter().collect();
        assert_eq!(c.lines(), wanted, "{reply:?}");
    }
}

#[test]
fn the_cache_belongs_to_the_workspace() {
    let doc = workflow();
    let restore = &step(&doc, "restore-app-cache")["with"];
    let save = &steps(&doc).iter().find(|s| s["uses"] == "actions/cache/save@v4").unwrap()["with"];
    assert_eq!(save["path"], restore["path"]);
    for path in restore["path"].as_str().unwrap().lines().filter(|p| p.contains("target/")) {
        assert!(path.starts_with("${{ steps.resolve.outputs.workspace }}/target/"), "{path}");
    }
    assert!(text(&restore["key"]).contains("steps.resolve.outputs.workspace"));
    for name in ["key", "restore-keys"] {
        for pattern in [
            "'rust-toolchain.toml'",
            "'rust-toolchain'",
            "format('{0}/rust-toolchain', steps.resolve.outputs.workspace)",
            "format('{0}/rust-toolchain.toml', steps.resolve.outputs.workspace)",
            "format('{0}/Cargo.lock', steps.resolve.outputs.workspace)",
        ] {
            assert!(text(&restore[name]).contains(pattern), "{name}: {pattern}");
        }
    }
    assert!(text(&save["key"]).contains("restore-app-cache.outputs.cache-primary-key"));
}

#[test]
fn the_pinned_checkout_takes_only_resolved_values() {
    let doc = workflow();
    let pinned = steps(&doc).iter().find(|s| s["with"]["repository"] == "nativeview/nativeview").unwrap();
    assert_eq!(pinned["if"], "steps.resolve.outputs.sdk-ref != ''");
    assert_eq!(pinned["with"]["ref"], "${{ steps.resolve.outputs.sdk-ref }}");
    assert_eq!(pinned["with"]["path"], "${{ steps.resolve.outputs.sdk-root }}");
    assert_eq!(step(&doc, "setup")["with"]["sdk-root"], pinned["with"]["path"]);
}

#[test]
fn the_new_inputs_are_optional_and_every_script_parses_without_expressions() {
    let c = Caller::new();
    let inputs = &c.doc["on"]["workflow_call"]["inputs"];
    for (name, default) in [("workspace-dir", "."), ("sdk-ref", "")] {
        assert_eq!(text(&inputs[name]["default"]), default, "{name}");
        assert_eq!(inputs[name]["required"], false, "{name}");
    }
    for s in steps(&c.doc) {
        let Some(run) = s["run"].as_str() else { continue };
        assert!(!run.contains("${{"), "{:?} takes its inputs from the environment", s["name"]);
        let out = c.command("bash").args(["-n", "-c", run]).output().unwrap();
        assert!(out.status.success(), "{:?}: {}", s["name"], String::from_utf8_lossy(&out.stderr));
    }
}
