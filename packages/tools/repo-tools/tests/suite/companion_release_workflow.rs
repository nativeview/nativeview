//! Structural invariants of `.github/workflows/companion-release.yml`.

use std::collections::BTreeSet;

use regex::Regex;
use serde_json::Value;

use crate::common::{get, repo_root};

fn text() -> String {
    get(&repo_root(), ".github/workflows/companion-release.yml")
}

fn workflow() -> Value {
    serde_yaml_ng::from_str(&text()).expect("companion-release.yml parses")
}

fn job<'a>(wf: &'a Value, name: &str) -> &'a Value {
    wf["jobs"].get(name).expect(name)
}

fn steps(job: &Value) -> &[Value] {
    job["steps"].as_array().map_or(&[], |s| s.as_slice())
}

fn uses(step: &Value) -> &str {
    step["uses"].as_str().unwrap_or("")
}

fn run_text(job: &Value) -> String {
    steps(job).iter().filter_map(|s| s["run"].as_str()).collect::<Vec<_>>().join("\n")
}

fn needs(job: &Value) -> BTreeSet<String> {
    match &job["needs"] {
        Value::String(s) => [s.clone()].into(),
        Value::Array(a) => a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
        _ => BTreeSet::new(),
    }
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn run_blocks(wf: &str) -> Vec<String> {
    let head = Regex::new(r"^(\s*)run:\s*(.*)$").expect("re");
    let lines: Vec<&str> = wf.lines().collect();
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let Some(c) = head.captures(lines[i]) else {
            i += 1;
            continue;
        };
        let indent = c[1].len();
        let rest = c[2].trim().to_string();
        i += 1;
        if !["|", "|-", "|+", ">", ">-", ">+"].contains(&rest.as_str()) {
            blocks.push(rest);
            continue;
        }
        let mut body = Vec::new();
        while i < lines.len() {
            let l = lines[i];
            if !l.trim().is_empty() && l.len() - l.trim_start_matches(' ').len() <= indent {
                break;
            }
            body.push(l);
            i += 1;
        }
        blocks.push(body.join("\n"));
    }
    blocks
}

#[test]
fn companion_release_workflow_permissions_triggers_and_no_shell_injection() {
    let t = text();
    let wf = workflow();

    assert_eq!(wf["permissions"], serde_json::json!({}));
    let tags = wf["on"]["push"]["tags"].as_array().expect("push.tags");
    assert_eq!(tags, &vec![serde_json::json!("companion-v[0-9]*.[0-9]*.[0-9]*")]);
    assert_eq!(wf["on"]["workflow_dispatch"]["inputs"]["version"]["required"], true);
    assert_eq!(wf["on"]["workflow_dispatch"]["inputs"]["dry_run"]["default"], true);
    let concurrency_group = wf["concurrency"]["group"].as_str().expect("concurrency.group");
    assert!(
        concurrency_group.contains("startsWith(inputs.version, 'companion-v')"),
        "concurrency group must preserve companion-v* tags: {concurrency_group}"
    );

    let blocks = run_blocks(&t);
    assert!(blocks.len() >= 10);
    for b in &blocks {
        assert!(!b.contains("${{"), "direct GitHub expression in run block:\n{b}");
    }

    let jobs = wf["jobs"].as_object().expect("jobs");
    for (name, j) in jobs {
        if name == "publish-release" {
            assert_eq!(j["environment"], "release");
            assert_eq!(j["permissions"]["contents"], "write");
            assert_eq!(j["permissions"]["id-token"], "write");
            assert_eq!(j["permissions"]["attestations"], "write");
        } else {
            assert_eq!(j["permissions"]["contents"], "read", "job {name} must use contents: read");
            assert!(j["permissions"].get("attestations").is_none());
            assert!(j["permissions"].get("id-token").is_none());
        }
        for s in steps(j).iter().filter(|s| uses(s).starts_with("actions/upload-artifact@")) {
            assert_eq!(s["with"]["overwrite"], true, "{name} upload missing overwrite: true");
            assert_eq!(
                s["with"]["if-no-files-found"], "error",
                "{name} upload missing if-no-files-found: error"
            );
        }
    }
}

#[test]
fn companion_release_workflow_covers_all_5_os_targets_fallbacks_and_slsa_provenance() {
    let wf = workflow();

    // Rust targets explicitly installed across all 5 OS jobs.
    let targets_for = |job_name: &str| -> BTreeSet<String> {
        let tc = steps(job(&wf, job_name))
            .iter()
            .find(|s| uses(s) == "dtolnay/rust-toolchain@stable")
            .expect("rust-toolchain step");
        tc["with"]["targets"]
            .as_str()
            .expect("targets")
            .split(',')
            .map(|s| s.trim().to_owned())
            .collect()
    };
    assert_eq!(
        targets_for("build-macos"),
        set(&["aarch64-apple-darwin", "x86_64-apple-darwin"])
    );
    assert_eq!(
        targets_for("build-ios"),
        set(&["aarch64-apple-ios", "aarch64-apple-ios-sim"])
    );
    assert_eq!(
        targets_for("build-android"),
        set(&["aarch64-linux-android", "x86_64-linux-android"])
    );
    assert_eq!(targets_for("build-windows"), set(&["x86_64-pc-windows-msvc"]));

    // Linux matrix builds both x86_64 and aarch64 AppImages on Ubuntu 24.04 (for libwebkitgtk-6.0-dev).
    let linux = job(&wf, "build-linux");
    let linux_matrix = linux["strategy"]["matrix"]["include"].as_array().expect("linux matrix");
    let linux_arches: BTreeSet<String> = linux_matrix
        .iter()
        .filter_map(|e| e["arch"].as_str().map(str::to_owned))
        .collect();
    let linux_oses: BTreeSet<String> = linux_matrix
        .iter()
        .filter_map(|e| e["os"].as_str().map(str::to_owned))
        .collect();
    assert_eq!(linux_arches, set(&["x86_64", "aarch64"]));
    assert_eq!(linux_oses, set(&["ubuntu-24.04", "ubuntu-24.04-arm"]));

    // Stage 1 checks workspace version parity and preserves companion-v* tags on dispatch.
    let verify_run = run_text(job(&wf, "verify-and-codegen"));
    assert!(verify_run.contains("companion-v*) TAG=\"$INPUT_VERSION\""));
    assert!(verify_run.contains("Cargo.toml"));

    // Signing secrets + graceful unsigned/ad-hoc fallback on every OS job.
    let mac_run = run_text(job(&wf, "build-macos"));
    assert!(mac_run.contains("lipo -create"));
    assert!(mac_run.contains("NV_SIGN_APPLE_NOTARIZE=1"));
    assert!(mac_run.contains("ad-hoc unsigned fallback"));
    assert!(mac_run.contains("-DNV_ENABLE_COMPANION=ON"));
    assert!(mac_run.contains("build examples/companion --companion --release -t macos"));
    assert!(mac_run.contains("umask 077"));

    let ios_run = run_text(job(&wf, "build-ios"));
    assert!(ios_run.contains("ios-sim .app.zip fallback"));
    assert!(ios_run.contains("altool --upload-app"));
    assert!(ios_run.contains("API_PRIVATE_KEYS_DIR="));
    assert!(ios_run.contains("NV_SIGN_APPLE_PROVISIONING_PROFILE_SPECIFIER="));
    assert!(ios_run.contains("NV_IOS_INSTALLED_PROFILE_PATH="));
    assert!(ios_run.contains("rm -f \"$NV_IOS_INSTALLED_PROFILE_PATH\""));
    assert!(ios_run.contains("umask 077"));

    let android_run = run_text(job(&wf, "build-android"));
    assert!(!text().contains("android-actions/setup-android"));
    assert!(android_run.contains("platforms;android-36"));
    assert!(android_run.contains("build-tools;36.0.0"));
    assert!(android_run.contains("debug-signed multi-ABI .apk fallback"));

    let win_run = run_text(job(&wf, "build-windows"));
    assert!(win_run.contains("$PSNativeCommandUseErrorActionPreference = $true"));
    assert!(win_run.contains("unsigned .msix + portable .zip fallback"));

    let linux_run = run_text(linux);
    assert!(linux_run.contains("appimagetool"));
    assert!(!linux_run.contains("/releases/download/continuous/"));
    assert!(linux_run.contains("sha256sum -c -"));
    assert!(linux_run.contains("unsigned Linux .AppImage fallback"));

    // Stage 3 publish job depends on all 5 OS jobs, computes SHA256SUMS-companion.txt,
    // guards v* releases against racing release.yml, and attests SLSA L3.
    let pub_job = job(&wf, "publish-release");
    assert_eq!(
        needs(pub_job),
        set(&[
            "verify-and-codegen",
            "build-macos",
            "build-ios",
            "build-android",
            "build-windows",
            "build-linux",
        ])
    );
    let pub_run = run_text(pub_job);
    assert!(pub_run.contains("! -name 'SHA256SUMS-companion.txt'"));
    assert!(pub_run.contains("mv SHA256SUMS-companion.txt release-assets/SHA256SUMS-companion.txt"));
    assert!(pub_run.contains("sha256sum -c SHA256SUMS-companion.txt"));
    assert!(pub_run.contains("OWNS_RELEASE=\"true\""));
    assert!(
        steps(pub_job)
            .iter()
            .any(|s| uses(s) == "actions/attest-build-provenance@v2"),
        "publish-release must attest SLSA provenance"
    );
}
