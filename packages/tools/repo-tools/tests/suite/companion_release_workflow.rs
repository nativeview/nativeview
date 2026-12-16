//! Structural invariants of the Companion release and delivery workflows.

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
    let toolchain: toml::Value = toml::from_str(&get(&repo_root(), "rust-toolchain.toml"))
        .expect("workspace toolchain parses");
    let channel = toolchain["toolchain"]["channel"].as_str().expect("toolchain.channel");
    let rust_action = format!("dtolnay/rust-toolchain@{channel}");

    // Rust targets explicitly installed across all 5 OS jobs.
    const MACOS_WORKFLOW: &str = ".github/workflows/companion-macos.yml";
    let macos_text = get(&repo_root(), MACOS_WORKFLOW);
    let macos_wf: Value = serde_yaml_ng::from_str(&macos_text).expect("macOS workflow parses");
    for block in run_blocks(&macos_text) {
        assert!(!block.contains("${{"), "direct GitHub expression in macOS run block:\n{block}");
    }
    let targets_for_job = |j: &Value, label: &str| -> BTreeSet<String> {
        let tc = steps(j)
            .iter()
            .find(|s| uses(s) == rust_action)
            .unwrap_or_else(|| panic!("{label} must install the workspace toolchain: {rust_action}"));
        tc["with"]["targets"]
            .as_str()
            .expect("targets")
            .split(',')
            .map(|s| s.trim().to_owned())
            .collect()
    };
    let targets_for = |job_name: &str| -> BTreeSet<String> {
        targets_for_job(job(&wf, job_name), job_name)
    };
    assert_eq!(
        targets_for_job(job(&macos_wf, "build"), "companion-macos.build"),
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
    let mac_run = run_text(job(&macos_wf, "build"));
    assert!(mac_run.contains("lipo -create"));
    assert!(mac_run.contains("NV_SIGN_APPLE_NOTARIZE=1"));
    assert!(mac_run.contains("ad-hoc unsigned fallback"));
    assert!(mac_run.contains("-DNV_ENABLE_COMPANION=ON"));
    assert!(mac_run.contains("build examples/companion --companion --release -t macos"));
    assert!(mac_run.contains("umask 077"));

    // Automatic macOS runner failover (macos-15 -> macos-15-intel) with no manual runner toggle.
    assert!(wf["on"]["workflow_dispatch"]["inputs"].get("macos_intel_runner").is_none());
    let mac_call = job(&wf, "build-macos");
    let mac_fb = job(&wf, "build-macos-fallback");
    assert_eq!(mac_call["uses"], format!("./{MACOS_WORKFLOW}"));
    assert_eq!(mac_call["with"]["runner"], "macos-15");
    assert_eq!(mac_fb["uses"], format!("./{MACOS_WORKFLOW}"));
    assert_eq!(mac_fb["with"]["runner"], "macos-15-intel");
    assert_eq!(needs(mac_fb), set(&["verify-and-codegen", "build-macos"]));
    let fb_if = mac_fb["if"].as_str().expect("fallback if");
    assert!(fb_if.contains("needs.build-macos.result != 'success'"));
    assert!(fb_if.contains("needs.build-macos.outputs.started != 'true'"));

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

    // Stage 3 publish job depends on all 5 OS jobs, computes SHA256SUMS-companion.txt,
    // guards v* releases against racing release.yml, and attests SLSA L3.
    let pub_job = job(&wf, "publish-release");
    assert_eq!(
        needs(pub_job),
        set(&[
            "verify-and-codegen",
            "build-macos",
            "build-macos-fallback",
            "build-ios",
            "build-android",
            "build-windows",
            "build-linux",
        ])
    );
    let pub_run = run_text(pub_job);
    assert!(pub_run.contains("GPG_SIGNING_KEY unset; publishing Linux .AppImage artifacts without .asc signatures"));
    assert!(pub_run.contains("--detach-sign"));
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

#[test]
fn testflight_retry_uses_the_published_tag_and_only_builds_ios() {
    let wf = workflow();
    let input = &wf["on"]["workflow_dispatch"]["inputs"]["testflight_only"];
    assert_eq!(input["type"], "boolean");
    assert_eq!(input["default"], false);
    let verify = job(&wf, "verify-and-codegen");
    let verify_run = run_text(verify);
    assert!(verify_run.contains("refs/tags/${TAG}^{commit}"));
    assert!(verify_run.contains(".isDraft | not"));
    assert!(verify_run.contains("commit=$(git rev-parse HEAD)"));
    for name in [
        "build-macos",
        "build-macos-fallback",
        "build-android",
        "build-windows",
        "build-linux",
        "publish-release",
    ] {
        assert!(
            job(&wf, name)["if"].as_str().is_some_and(|s| s.contains("!inputs.testflight_only")),
            "{name} must be skipped on a TestFlight-only retry"
        );
    }

    let ios = job(&wf, "build-ios");
    let checkout = steps(ios)
        .iter()
        .find(|s| uses(s).starts_with("actions/checkout@"))
        .expect("iOS checkout");
    assert_eq!(checkout["with"]["ref"], "${{ needs.verify-and-codegen.outputs.commit }}");
    assert!(
        ios["env"]["DEVELOPER_DIR"].as_str()
            .and_then(|path| path.strip_prefix("/Applications/Xcode_"))
            .and_then(|version| version.split('.').next())
            .and_then(|major| major.parse::<u32>().ok())
            .is_some_and(|major| major >= 26),
        "iOS must use an Xcode image eligible for App Store Connect"
    );
    let ios_run = run_text(ios);
    assert!(ios_run.contains("xcrun --sdk iphoneos --show-sdk-version"));
    assert!(ios_run.contains("TestFlight-only runs require distribution signing and App Store Connect credentials"));
}

#[test]
fn macos_repair_and_rebuild_only_upload_macos_artifacts() {
    let wf = workflow();
    let inputs = &wf["on"]["workflow_dispatch"]["inputs"];
    assert_eq!(inputs["macos_repair_sha256"]["type"], "string");
    assert_eq!(inputs["macos_rebuild"]["type"], "boolean");
    assert_eq!(inputs["macos_rebuild"]["default"], false);
    for name in ["build-ios", "build-android", "build-windows", "build-linux", "publish-release"] {
        assert!(
            job(&wf, name)["if"]
                .as_str()
                .is_some_and(|s| s.contains("needs.verify-and-codegen.outputs.macos_mode == 'release'")),
            "{name} must be skipped on a macOS repair or rebuild"
        );
    }

    let verify = job(&wf, "verify-and-codegen");
    let (meta, codegen_steps) = steps(verify).split_at(2);
    let validation = meta[1]["run"].as_str().expect("release validation");
    for required in ["^[0-9a-f]{64}$", "refs/tags/${TAG}^{commit}", ".isDraft | not"] {
        assert!(validation.contains(required), "missing validation: {required}");
    }
    assert!(
        codegen_steps
            .iter()
            .all(|step| step["if"] == "${{ steps.meta.outputs.macos_mode == 'release' }}")
    );

    const MACOS_WORKFLOW: &str = ".github/workflows/companion-macos.yml";
    let macos_wf: Value =
        serde_yaml_ng::from_str(&get(&repo_root(), MACOS_WORKFLOW)).expect("macOS workflow parses");
    let mac = job(&macos_wf, "build");
    assert_eq!(mac["permissions"]["contents"], "read");
    let mac_steps = steps(mac);
    let checkout = mac_steps
        .iter()
        .find(|step| uses(step).starts_with("actions/checkout@"))
        .expect("macOS checkout");
    assert_eq!(checkout["with"]["ref"], "${{ inputs.commit }}");
    let find_step = |name| mac_steps.iter().find(|step| step["name"] == name).expect(name);
    let extract = find_step("Extract the verified published macOS executable");
    assert_eq!(extract["if"], "${{ inputs.macos_mode == 'resign' }}");
    let source = extract["run"].as_str().expect("DMG source script");
    let (download_and_verify, mount) = source.split_once("hdiutil attach").expect("mount command");
    assert!(download_and_verify.contains("gh release download \"$TAG\""));
    assert!(download_and_verify.contains("shasum -a 256 -c -"));
    assert!(mount.starts_with(" -readonly "));
    assert!(mount.contains("lipo -archs \"$SOURCE_BIN\""));
    assert!(mount.contains("'x86_64 arm64'|'arm64 x86_64'"));
    assert!(mount.contains("\"$SOURCE_BIN\" \"$NV_COMPANION_PREBUILT_SHELL_BIN\""));

    assert_eq!(
        find_step("Build universal macOS Companion executable")["if"],
        "${{ inputs.macos_mode != 'resign' }}"
    );
    assert_eq!(
        find_step("Generate ABI files for the macOS rebuild")["if"],
        "${{ inputs.macos_mode == 'rebuild' }}"
    );
    let package = find_step("Package universal macOS Companion .app and .dmg");
    assert!(package.get("if").is_none());
    let package_run = package["run"].as_str().expect("macOS packaging script");
    assert!(package_run.contains("[ \"$SIGNED\" != \"true\" ] || [ \"$NOTARIZE\" != \"true\" ]"));
    assert!(package_run.contains("xcrun stapler validate \"$DMG\""));
    assert!(package_run.contains("ARTIFACT=companion-macos-rebuild"));
    assert!(package_run.contains("ARTIFACT=companion-macos-repair"));
    assert!(package_run.contains("-rebuild-${SOURCE_COMMIT:0:12}.dmg"));
    assert!(package_run.contains("shasum -a 256 \"$REBUILD_DMG\""));
    assert!(package_run.contains("--arg source_commit \"$SOURCE_COMMIT\""));
    let uploads: Vec<_> = mac_steps
        .iter()
        .filter(|step| uses(step).starts_with("actions/upload-artifact@"))
        .collect();
    assert_eq!(uploads.len(), 1);
    assert_eq!(uploads[0]["with"]["name"], "${{ steps.package.outputs.artifact }}");
    assert!(uploads[0]["with"]["path"].as_str().unwrap().contains("*-rebuild-*.json"));
}

#[test]
fn store_retry_is_independent_and_submits_the_verified_msix() {
    const STORE_WORKFLOW: &str = ".github/workflows/companion-store.yml";
    let wf = workflow();
    let store_call = job(&wf, "submit-windows-store");
    assert_eq!(store_call["uses"], format!("./{STORE_WORKFLOW}"));
    assert_eq!(needs(store_call), set(&["verify-and-codegen", "build-windows"]));
    assert_eq!(store_call["if"], "${{ needs.verify-and-codegen.outputs.dry_run != 'true' }}");
    assert!(!needs(job(&wf, "publish-release")).contains("submit-windows-store"));
    assert!(
        steps(job(&wf, "build-windows")).iter().any(|s| {
            uses(s).starts_with("actions/upload-artifact@") && s["with"]["name"] == "companion-windows"
        })
    );

    let store_text = get(&repo_root(), STORE_WORKFLOW);
    let store_wf: Value = serde_yaml_ng::from_str(&store_text).expect("Store workflow parses");
    assert_eq!(store_wf["on"]["workflow_dispatch"]["inputs"]["release_tag"]["required"], true);
    assert_eq!(store_wf["permissions"], serde_json::json!({"contents": "read"}));
    for block in run_blocks(&store_text) {
        assert!(!block.contains("${{"), "direct GitHub expression in Store run block:\n{block}");
    }
    let submit = job(&store_wf, "submit");
    let source = steps(submit)
        .iter()
        .find(|s| uses(s).starts_with("actions/download-artifact@"))
        .expect("Windows build artifact download");
    assert_eq!(source["with"]["name"], "companion-windows");
    let submit_run = run_text(submit);
    assert!(submit_run.contains("SHA256SUMS-companion.txt"));
    assert!(submit_run.contains("Get-FileHash"));
    assert!(submit_run.contains("\"publish\",\n  $msix.FullName,"));
    assert!(!submit_run.contains("--inputFile"));
}
