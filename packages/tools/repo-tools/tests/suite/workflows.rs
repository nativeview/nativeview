//! Structural invariants across all `.github/workflows/*.yml` and `.github/actions/*/action.yml`.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::common::{repo_root, SETUP_RUST};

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
