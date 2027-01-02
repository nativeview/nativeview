//! Structural invariants across all `.github/workflows/*.yml` and `.github/actions/*/action.yml`.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::common::{SETUP_RUST, get, job, repo_root, run_text, steps};

fn workflow(path: &str) -> Value {
    serde_yaml_ng::from_str(&get(&repo_root(), path)).expect("workflow YAML")
}

#[test]
fn cache_warms_daily_but_only_scans_ghcr_on_sunday_or_dispatch() {
    let wf = workflow(".github/workflows/warm-cache.yml");
    let events = &wf["on"];
    let schedule = events["schedule"].as_array().expect("warm schedule");
    let mut crons: Vec<_> = schedule
        .iter()
        .map(|s| s["cron"].as_str().expect("cron"))
        .collect();
    crons.sort_unstable();
    assert_eq!(crons, ["0 3 * * 0", "0 3 * * 1-6"]);
    assert!(events.get("workflow_dispatch").is_some());
    assert!(job(&wf, "warm").get("if").is_none());

    let prune = job(&wf, "prune-stale-oci-tags");
    assert_eq!(prune["needs"], serde_json::json!(["warm"]));
    assert_eq!(
        prune["if"],
        "always() && vars.KACHE_S3_BUCKET == '' && (github.event.schedule == '0 3 * * 0' || github.event_name == 'workflow_dispatch')"
    );
    assert!(run_text(prune).contains("30 days ago"));
}

#[test]
fn android_generates_and_checks_bindings_without_building_skia() {
    let wf = workflow(".github/workflows/ci.yml");
    let android = job(&wf, "android-compose");
    let commands = run_text(android);
    let cargo: Vec<_> = commands
        .lines()
        .map(str::trim)
        .filter(|s| s.starts_with("cargo "))
        .collect();
    assert_eq!(
        cargo,
        [
            "cargo run --locked -p nativeview-abi-codegen -- --quiet",
            "cargo run --locked -p nativeview-abi-codegen -- --check --quiet",
        ]
    );
    let (_, after_check) = commands.split_once(cargo[1]).expect("check bindings");
    assert!(after_check.contains("./scripts/test-android.sh"));
}

#[test]
fn web_bundles_reuse_bindings_generated_in_the_same_job() {
    let shell = "./hosts/web-shell/build.sh";
    for (file, name, consumer) in [
        (".github/workflows/ci.yml", "linux", shell),
        (
            ".github/workflows/ci.yml",
            "linux",
            "cargo run --locked -p nativeview-cli -- docs build",
        ),
        (
            ".github/workflows/benchmarks.yml",
            "deterministic-history",
            shell,
        ),
    ] {
        let wf = workflow(file);
        let steps = steps(job(&wf, name));
        let command = |needle: &str| {
            steps
                .iter()
                .position(|s| {
                    s["run"]
                        .as_str()
                        .is_some_and(|r| r.lines().any(|line| line.trim().starts_with(needle)))
                })
                .expect(needle)
        };
        let build = command(consumer);
        let generate = command("cargo run --locked -p nativeview-xtask -- codegen abi");
        assert!(generate < build, "{name}");
        let condition = steps[build]["if"].as_str().unwrap_or_default();
        let needs = format!("steps.{}.outcome == 'success'", steps[generate]["id"].as_str().unwrap_or_default());
        assert!(steps[build]["if"] == steps[generate]["if"] || condition.contains(&needs), "{name}: {condition}");
        assert_eq!(steps[build]["env"]["NV_SKIP_CODEGEN"], "1", "{name}");
    }
}

/// A failure that ends the job hides everything after it.
#[test]
fn ci_shows_every_failure_of_a_run() {
    let wf = workflow(".github/workflows/ci.yml");
    for name in ["linux", "macos", "windows"] {
        let steps = steps(job(&wf, name));
        let prepare = steps.iter().position(|s| s["id"] == "prepare").expect("the step `prepare`");
        for step in &steps[prepare + 1..] {
            let condition = step["if"].as_str().unwrap_or_default();
            assert!(condition.contains("!cancelled()") || condition.contains("always()"), "{name}: {step}");
        }
        for line in run_text(job(&wf, name)).lines().map(str::trim) {
            if line.contains("--workspace") && (line.starts_with("cargo test") || line.starts_with("cargo nextest")) {
                assert!(line.contains("--no-fail-fast"), "{name}: {line}");
            }
        }
    }
}

/// The long jobs find a crate that needs a feature of its neighbours only after half an hour, or never.
#[test]
fn the_feature_combinations_have_a_job_that_waits_for_nothing() {
    let wf = workflow(".github/workflows/ci.yml");
    let features = job(&wf, "features");
    assert!(features.get("needs").is_none() && features.get("if").is_none(), "{features}");
    assert!(run_text(features).lines().any(|line| line.trim() == "suite_rust_feature_matrix"));
}

/// `cargo test` runs the tests of a crate in one process, without a time limit: one that waits for ever holds
/// up the job until GitHub ends it after six hours, and tests that count allocations count those of others.
#[test]
fn a_test_that_hangs_cannot_hold_up_ci() {
    let wf = workflow(".github/workflows/ci.yml");
    for name in ["linux", "macos", "windows"] {
        for line in run_text(job(&wf, name)).lines().map(str::trim).filter(|line| line.starts_with("cargo test")) {
            let is_allowed = line.contains(" --doc") || line.contains("-p nativeview-arch-invariants");
            assert!(is_allowed, "{name}: run `cargo nextest run --profile ci` instead of `{line}`");
        }
    }
    let root = repo_root();
    for path in github_yaml_files(&root).iter().filter(|path| path.to_string_lossy().contains("workflows")) {
        let wf: Value = serde_yaml_ng::from_str(&fs::read_to_string(path).expect("workflow")).expect("workflow YAML");
        for (name, job) in wf["jobs"].as_object().expect("jobs").iter().filter(|(_, job)| job.get("uses").is_none()) {
            let minutes = job["timeout-minutes"].as_u64();
            assert!(minutes.is_some_and(|minutes| minutes < 360), "{}: `{name}` needs `timeout-minutes`", path.display());
        }
    }
}

/// The features `nativeview-store` gets in a run over the workspace without `excluded`.
fn store_features(excluded: &[&str]) -> String {
    let mut cargo = std::process::Command::new(env!("CARGO"));
    cargo.current_dir(repo_root()).args(["tree", "--offline", "--locked", "--workspace", "--prefix", "none", "--depth", "1"]);
    cargo.args(["-e", "features", "-i", "nativeview-store"]);
    cargo.args(excluded.iter().flat_map(|package| ["--exclude", package]));
    let out = cargo.output().expect("cargo tree");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).expect("utf-8")
}

/// Cargo builds each crate once per run, with the features that any package in it asks for. With `origins` every
/// value remembers where it was written and allocates for it, so one dev-dependency that asks for it would hide
/// from all tests what an app allocates.
#[test]
fn the_workspace_run_tests_the_engine_as_apps_ship_it() {
    const ORIGINS: &str = "nativeview-store feature \"origins\"";
    let wf = workflow(".github/workflows/ci.yml");
    for name in ["linux", "macos", "windows"] {
        let run = run_text(job(&wf, name));
        let workspace = run.lines().find(|line| line.contains("nextest run --locked --workspace")).expect("workspace run");
        let words: Vec<&str> = workspace.split_whitespace().collect();
        let excluded: Vec<&str> = words.windows(2).filter(|pair| pair[0] == "--exclude").map(|pair| pair[1]).collect();
        assert!(!store_features(&excluded).contains(ORIGINS), "{name}: run what asks for `origins` apart: {workspace}");
        assert!(run.contains("-p nativeview-cli -p nativeview-app"), "{name}: the CLI needs a run of its own");
    }
    assert!(store_features(&[]).contains(ORIGINS), "nothing asks for it any more: `nativeview-cli` can join the others");
}

#[cfg(unix)]
#[test]
fn keep_going_runs_everything_and_fails_if_one_command_did() {
    let run = |script: &str| {
        let file = tempfile::NamedTempFile::new().expect("script");
        fs::write(file.path(), script).expect("write");
        let out = std::process::Command::new("bash")
            .arg(repo_root().join("scripts/keep-going.sh"))
            .arg(file.path())
            .output()
            .expect("bash");
        (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned())
    };
    assert_eq!(run("echo one\n# a comment\necho two\n"), (Some(0), "one\ntwo\n".to_owned()));
    let (code, out) = run("echo one\nbash -c 'exit 3'\necho two\nls /no/such/file 2>/dev/null");
    assert_eq!(code, Some(1));
    assert_eq!(out, "one\ntwo\n::error::failed: bash -c 'exit 3'\n::error::failed: ls /no/such/file 2> /dev/null\n");
    assert_eq!(run("if false; then echo no; fi\nfalse || echo handled\n"), (Some(0), "handled\n".to_owned()));
}

#[test]
fn ci_fails_on_a_failed_lint_or_native_command() {
    let wf = workflow(".github/workflows/ci.yml");
    let linux = run_text(job(&wf, "linux"));
    // Bash's errexit does not apply to the left side of an && list.
    for lint in ["ast-grep test", "ast-grep scan"] {
        assert!(linux.lines().any(|line| line.trim() == lint));
    }

    // GitHub sets ErrorActionPreference to Stop, but pwsh otherwise only returns
    // the last external process's exit code to the runner.
    let windows = steps(job(&wf, "windows"));
    let scripts: Vec<&str> = windows
        .iter()
        .filter_map(|s| s["run"].as_str())
        .filter(|r| r.lines().any(|line| line.starts_with("cargo") || line.starts_with("cmake")))
        .collect();
    assert!(scripts.len() > 2, "{scripts:?}");
    for script in scripts {
        let first = script
            .lines()
            .map(str::trim)
            .find(|s| !s.is_empty() && !s.starts_with('#'));
        assert_eq!(
            first,
            Some("$PSNativeCommandUseErrorActionPreference = $true")
        );
    }
}

/// [`SETUP_RUST`]'s definition: the only file that may install Rust directly.
const SETUP_RUST_ACTION_FILE: &str = ".github/actions/setup-rust/action.yml";

fn github_yaml_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let workflows_dir = root.join(".github/workflows");
    if workflows_dir.is_dir() {
        for entry in fs::read_dir(&workflows_dir).expect("read .github/workflows") {
            let path = entry.expect("entry").path();
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if path.is_file() && matches!(ext, "yml" | "yaml") {
                files.push(path);
            }
        }
    }
    let actions_dir = root.join(".github/actions");
    if actions_dir.is_dir() {
        for entry in fs::read_dir(&actions_dir).expect("read .github/actions") {
            let dir = entry.expect("entry").path();
            if !dir.is_dir() {
                continue;
            }
            for name in ["action.yml", "action.yaml"] {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    files.push(candidate);
                }
            }
        }
    }
    files.sort();
    files
}

/// Every step list in a workflow (`jobs.*.steps`) or composite action (`runs.steps`).
fn step_groups(doc: &Value) -> Vec<(String, &[Value])> {
    let mut groups: Vec<(String, &[Value])> = Vec::new();
    if let Some(jobs) = doc.get("jobs").and_then(Value::as_object) {
        for (job_name, job) in jobs {
            if let Some(steps) = job.get("steps").and_then(Value::as_array) {
                groups.push((format!("job `{job_name}`"), steps.as_slice()));
            }
        }
    }
    if let Some(steps) = doc.get("runs").and_then(|r| r.get("steps")).and_then(Value::as_array) {
        groups.push(("composite action".to_owned(), steps.as_slice()));
    }
    groups
}

/// Steps that install Rust without going through [`SETUP_RUST`]. Only the action itself
/// may call `dtolnay/rust-toolchain`.
fn validate_rust_toolchain_steps(rel_path: &str, doc: &Value) -> Vec<String> {
    if rel_path == SETUP_RUST_ACTION_FILE {
        return Vec::new();
    }
    let mut errors = Vec::new();
    for (scope, steps) in step_groups(doc) {
        for (idx, step) in steps.iter().enumerate() {
            let Some(uses) = step.get("uses").and_then(Value::as_str).map(str::trim) else {
                continue;
            };
            if !uses.starts_with("dtolnay/rust-toolchain@") {
                continue;
            }
            let label = step
                .get("name")
                .and_then(Value::as_str)
                .map_or_else(|| format!("step #{}", idx + 1), |n| format!("step `{n}`"));
            errors.push(format!(
                "{rel_path} ({scope}, {label}): `{uses}` installs Rust directly; use \
                 `uses: {SETUP_RUST}` (extra targets/components via `with:`) so the \
                 channel comes from rust-toolchain.toml"
            ));
        }
    }
    errors
}

#[test]
fn github_workflows_install_rust_only_through_the_setup_rust_action() {
    let root = repo_root();
    let files = github_yaml_files(&root);
    assert!(!files.is_empty(), "expected at least one workflow under .github/workflows");

    let mut errors = Vec::new();
    for path in files {
        let rel = path
            .strip_prefix(&root)
            .expect("relative path")
            .to_string_lossy()
            .replace('\\', "/");
        let raw = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {rel}: {e}"));
        let doc: Value =
            serde_yaml_ng::from_str(&raw).unwrap_or_else(|e| panic!("parse {rel}: {e}"));
        errors.extend(validate_rust_toolchain_steps(&rel, &doc));
    }

    assert!(
        errors.is_empty(),
        "GitHub workflow Rust toolchain configuration errors:\n- {}",
        errors.join("\n- ")
    );
}

#[test]
fn setup_rust_action_installs_the_rust_toolchain_toml_channel() {
    let root = repo_root();
    let raw = fs::read_to_string(root.join(SETUP_RUST_ACTION_FILE)).expect("read setup-rust action");
    let doc: Value = serde_yaml_ng::from_str(&raw).expect("parse setup-rust action");
    let steps = doc["runs"]["steps"].as_array().expect("composite steps");
    let pin = steps.iter().find(|s| s["id"] == "pin").expect("`pin` step");
    assert!(
        pin["run"].as_str().is_some_and(|r| r.contains("rust-toolchain.toml")),
        "the `pin` step must read the channel from rust-toolchain.toml"
    );
    let install = steps
        .iter()
        .find(|s| s["uses"].as_str().is_some_and(|u| u.starts_with("dtolnay/rust-toolchain@")))
        .expect("dtolnay/rust-toolchain step");
    assert_eq!(install["with"]["toolchain"], "${{ steps.pin.outputs.channel }}");
    for input in ["targets", "components"] {
        assert_eq!(install["with"][input], format!("${{{{ inputs.{input} }}}}"));
    }
}

#[test]
fn rust_toolchain_validator_rejects_direct_dtolnay_steps_outside_the_action() {
    let direct: Value = serde_yaml_ng::from_str(
        r#"
jobs:
  build:
    steps:
      - name: Setup Rust
        uses: dtolnay/rust-toolchain@master
        with:
          toolchain: nightly-2026-12-17
      - uses: dtolnay/rust-toolchain@stable
      - uses: ./.github/actions/setup-rust
        with:
          targets: wasm32-unknown-unknown
"#,
    )
    .expect("yaml");
    let errs = validate_rust_toolchain_steps(".github/workflows/ci.yml", &direct);
    assert_eq!(errs.len(), 2, "expected one error per direct step: {errs:?}");
    assert!(errs[0].contains("step `Setup Rust`") && errs[1].contains("step #2"), "{errs:?}");

    let composite: Value = serde_yaml_ng::from_str(
        r#"
runs:
  using: composite
  steps:
    - uses: dtolnay/rust-toolchain@master
"#,
    )
    .expect("yaml");
    let errs = validate_rust_toolchain_steps(".github/actions/other/action.yml", &composite);
    assert_eq!(errs.len(), 1, "another composite action must not install Rust: {errs:?}");
    assert!(validate_rust_toolchain_steps(SETUP_RUST_ACTION_FILE, &composite).is_empty());
}

/// `NV_E2E_ONLY` runs one suite of the web shell, CI runs all of them in one go. A suite that only has a name never runs there.
#[test]
fn every_named_web_suite_is_part_of_the_full_run() {
    fn sources(dir: &Path, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).expect("e2e directory") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "mjs")
                && !path.ends_with("only_suites.mjs")
            {
                out.push(fs::read_to_string(&path).expect("suite"));
            }
        }
    }
    let e2e = repo_root().join("hosts/web-shell/e2e");
    let named = fs::read_to_string(e2e.join("only_suites.mjs")).expect("only_suites.mjs");
    let mut others = Vec::new();
    sources(&e2e, &mut others);

    let suites: std::collections::BTreeSet<&str> = named
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| word.starts_with("run") && word[3..].starts_with(|c: char| c.is_ascii_uppercase()))
        .collect();
    assert!(suites.len() > 20, "the suites were found: {suites:?}");
    let is_called = |suite: &str| {
        others.iter().flat_map(|source| source.lines()).any(|line| {
            let line = line.trim_start();
            !line.starts_with(['*', '/'])
                && line.contains(&format!("{suite}("))
                && !line.contains(&format!("function {suite}("))
        })
    };
    let forgotten: Vec<_> = suites.into_iter().filter(|suite| !is_called(suite)).collect();
    assert!(forgotten.is_empty(), "call these in `run.mjs` or in a suite that it calls: {forgotten:?}");
}
