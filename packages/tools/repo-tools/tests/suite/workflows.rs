//! Structural invariants across all `.github/workflows/*.yml` and `.github/actions/*/action.yml`.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::common::repo_root;

fn pinned_rust_channel(root: &Path) -> String {
    let raw = fs::read_to_string(root.join("rust-toolchain.toml")).expect("read rust-toolchain.toml");
    let doc: toml::Value = toml::from_str(&raw).expect("parse rust-toolchain.toml");
    doc.get("toolchain")
        .and_then(|t| t.get("channel"))
        .and_then(toml::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .expect("rust-toolchain.toml [toolchain].channel")
        .to_owned()
}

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

fn is_numeric_rust_version(spec: &str) -> bool {
    let Some(rest) = spec.strip_prefix("1.") else {
        return false;
    };
    !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit() || b == b'.')
}

fn validate_rust_toolchain_steps(
    rel_path: &str,
    doc: &Value,
    pinned_channel: &str,
) -> Vec<String> {
    let mut errors = Vec::new();
    let mut step_groups: Vec<(String, &[Value])> = Vec::new();

    if let Some(jobs) = doc.get("jobs").and_then(Value::as_object) {
        for (job_name, job) in jobs {
            if let Some(steps) = job.get("steps").and_then(Value::as_array) {
                step_groups.push((format!("job `{job_name}`"), steps.as_slice()));
            }
        }
    }
    if let Some(steps) = doc
        .get("runs")
        .and_then(|r| r.get("steps"))
        .and_then(Value::as_array)
    {
        step_groups.push(("composite action".to_owned(), steps.as_slice()));
    }

    for (scope, steps) in step_groups {
        for (idx, step) in steps.iter().enumerate() {
            let Some(uses) = step.get("uses").and_then(Value::as_str) else {
                continue;
            };
            let Some(git_ref) = uses.trim().strip_prefix("dtolnay/rust-toolchain@") else {
                continue;
            };
            let step_label = step
                .get("name")
                .and_then(Value::as_str)
                .map_or_else(|| format!("step #{}", idx + 1), |n| format!("step `{n}`"));
            let input_toolchain = step
                .get("with")
                .and_then(|w| w.get("toolchain"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());

            if matches!(git_ref, "master" | "main") && input_toolchain.is_none() {
                errors.push(format!(
                    "{rel_path} ({scope}, {step_label}): `{uses}` requires an explicit \
                     `with.toolchain` input (or pin `dtolnay/rust-toolchain@{pinned_channel}`); \
                     without it, dtolnay/rust-toolchain exits immediately with \
                     `'toolchain' is a required input`"
                ));
                continue;
            }

            if is_numeric_rust_version(git_ref) && git_ref != pinned_channel {
                errors.push(format!(
                    "{rel_path} ({scope}, {step_label}): `{uses}` drifts from \
                     rust-toolchain.toml channel `{pinned_channel}`"
                ));
            }
            if let Some(tc) = input_toolchain
                && is_numeric_rust_version(tc)
                && tc != pinned_channel
            {
                errors.push(format!(
                    "{rel_path} ({scope}, {step_label}): `with.toolchain: {tc}` drifts from \
                     rust-toolchain.toml channel `{pinned_channel}`"
                ));
            }
        }
    }

    errors
}

#[test]
fn github_workflows_configure_dtolnay_rust_toolchain_validly() {
    let root = repo_root();
    let pinned = pinned_rust_channel(&root);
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
        errors.extend(validate_rust_toolchain_steps(&rel, &doc, &pinned));
    }

    assert!(
        errors.is_empty(),
        "GitHub workflow Rust toolchain configuration errors:\n- {}",
        errors.join("\n- ")
    );
}

#[test]
fn rust_toolchain_validator_catches_master_without_input_and_version_drift() {
    let bad_master: Value = serde_yaml_ng::from_str(
        r#"
jobs:
  build:
    steps:
      - name: Setup Rust
        uses: dtolnay/rust-toolchain@master
        with:
          targets: wasm32-unknown-unknown
"#,
    )
    .expect("yaml");
    let errs = validate_rust_toolchain_steps("docs.yml", &bad_master, "1.98.1");
    assert_eq!(errs.len(), 1, "expected missing toolchain error: {errs:?}");
    assert!(errs[0].contains("requires an explicit `with.toolchain` input"));

    let bad_drift: Value = serde_yaml_ng::from_str(
        r#"
jobs:
  build:
    steps:
      - uses: dtolnay/rust-toolchain@1.97.0
      - uses: dtolnay/rust-toolchain@master
        with:
          toolchain: "1.97.0"
"#,
    )
    .expect("yaml");
    let errs = validate_rust_toolchain_steps("ci.yml", &bad_drift, "1.98.1");
    assert_eq!(errs.len(), 2, "expected two drift errors: {errs:?}");

    let valid: Value = serde_yaml_ng::from_str(
        r#"
jobs:
  build:
    steps:
      - uses: dtolnay/rust-toolchain@1.98.1
      - uses: dtolnay/rust-toolchain@stable
      - uses: dtolnay/rust-toolchain@master
        with:
          toolchain: "1.98.1"
"#,
    )
    .expect("yaml");
    let errs = validate_rust_toolchain_steps("ok.yml", &valid, "1.98.1");
    assert!(errs.is_empty(), "expected no errors: {errs:?}");
}
