//! Structural invariants of `.github/workflows/release.yml` (ported from the workflow half of
//! scripts/tests/test_release_bundle2.py).

mod common;

use std::collections::BTreeSet;

use common::{get, repo_root};
use regex::Regex;
use serde_json::Value;

fn text() -> String {
    get(&repo_root(), ".github/workflows/release.yml")
}

fn workflow() -> Value {
    serde_yaml_ng::from_str(&text()).expect("release.yml parses")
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

fn upload_names(job: &Value) -> BTreeSet<String> {
    steps(job)
        .iter()
        .filter(|s| uses(s).starts_with("actions/upload-artifact@"))
        .filter_map(|s| s["with"]["name"].as_str().map(str::to_string))
        .collect()
}

/// `run:` script bodies, read line-wise (independent of the YAML parser).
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
fn structural_workflow_invariants() {
    let t = text();
    assert!(t.contains("permissions: {}"));
    assert!(t.contains("'v[0-9]*.[0-9]*.[0-9]*'"));
    let blocks = run_blocks(&t);
    assert!(blocks.len() > 10);
    for b in &blocks {
        assert!(!b.contains("${{"), "direct GitHub expression in run block:\n{b}");
    }
    assert!(Regex::new(r"group:\s*release-\$\{\{.*startsWith\(inputs\.version,\s*'v'\)").expect("re").is_match(&t));
    assert!(t.contains("--artifacts-dir dist/prebuilt-inputs"));
    assert!(!t.contains("tr -d '[:space:]' < dist/xcframework/NvRuntime.xcframework.zip.sha256"));
    assert_eq!(t.matches("awk '{print $1}' < dist/xcframework/NvRuntime.xcframework.zip.sha256").count(), 2);
    assert!(t.matches("cargo rustc --locked --release -p nativeview-runtime").count() >= 3);
    assert!(t.contains("throw \"Missing expected Windows runtime binary: $src\""));
    assert!(t.contains("throw \"Missing expected Windows accessibility binary: $src\""));
    assert!(t.contains("! -name 'SHA256SUMS.txt'"));
    assert!(t.contains("mv SHA256SUMS.txt release-assets/SHA256SUMS.txt"));
    assert!(t.contains("sha256sum -c SHA256SUMS.txt"));
    assert!(t.matches("uses: subosito/flutter-action@v2").count() >= 2);
    assert!(t.matches("flutter pub get").count() >= 2);
    assert!(t.matches("npm ci --no-audit --no-fund").count() >= 3);
    assert!(t.contains("REF_TYPE: ${{ github.ref_type }}"));
    assert!(t.contains("[ \"$DRY_RUN\" != \"true\" ] && [ \"$REF_TYPE\" != \"tag\" ]"));
    assert!(!t.contains("name: release-checksums"));
    assert!(t.contains("name: checksums-manifest"));
    assert!(t.contains("--features skia-metal"));
    for f in ["skia-vulkan", "skia-d3d"] {
        assert!(t.contains(&format!("skia_feature: {f}")));
    }
    assert!(t.contains("\"$NV_REPO_TOOL\" release check-versions --version \"$VERSION\" --strict"));
    assert!(!t.contains("check-upstream-dioxus"));
    for coord in [
        "nativeview-host-java",
        "nativeview-android-runtime",
        "nativeview-backend-android",
        "nativeview-backend-compose",
        "nativeview-widgets-android",
        "nativeview-standard-android",
    ] {
        assert!(t.matches(coord).count() >= 2, "missing Maven probe for {coord}");
    }
    assert!(t.contains("MAX_SECONDS=2100"));
    assert!(t.contains("SKIP_MAVEN_UPLOAD"));
    assert!(t.contains("[ \"$LS_RC\" -ne 0 ] && [ \"$LS_RC\" -ne 2 ]"));
    assert!(t.contains("STAGED_TREE=\"$(git write-tree)\""));
    assert!(t.contains("REMOTE_TREE=\"$(git rev-parse \"refs/tags/${VERSION}^{tree}\")\""));
    assert!(t.contains("git push --atomic origin HEAD \"refs/tags/${VERSION}\""));
    assert!(!t.contains("name: npm-stage"));
    assert!(t.contains("cargo fetch --locked"));
    assert!(t.contains("nativeview-physics"));
    assert!(t.contains("crates_pace_seconds:"));
    assert!(t.contains("NV_CRATES_PACE_SECONDS: ${{ inputs.crates_pace_seconds || '0' }}"));
    assert!(t.contains("NPM_BOOTSTRAP_TOKEN: ${{ secrets.NPM_BOOTSTRAP_TOKEN }}"));
    assert!(t.contains("export NODE_AUTH_TOKEN=\"$NPM_BOOTSTRAP_TOKEN\""));
}

#[test]
fn triggers_use_valid_fnmatch_glob_and_workflow_dispatch() {
    let wf = workflow();
    let on = &wf["on"];
    assert_eq!(on["push"]["tags"], serde_json::json!(["v[0-9]*.[0-9]*.[0-9]*"]));
    let inputs = &on["workflow_dispatch"]["inputs"];
    assert_eq!(inputs["version"]["required"], true);
    assert_eq!(inputs["dry_run"]["default"], true);
    let pace = &inputs["crates_pace_seconds"]["default"];
    assert!(pace == "0" || pace == 0, "crates_pace_seconds default: {pace}");
}

#[test]
fn root_permissions_deny_all_and_oidc_strictly_isolated() {
    let wf = workflow();
    assert_eq!(wf["permissions"], serde_json::json!({}));
    let jobs = wf["jobs"].as_object().expect("jobs");
    let oidc: BTreeSet<String> =
        jobs.iter().filter(|(_, j)| j["permissions"]["id-token"] == "write").map(|(n, _)| n.clone()).collect();
    assert_eq!(oidc, set(&["github-release", "publish-crates", "publish-pub", "publish-npm"]));
    let gh = &jobs["github-release"]["permissions"];
    assert_eq!(gh["contents"], "write");
    assert_eq!(gh["attestations"], "write");
    for (name, j) in jobs.iter().filter(|(n, _)| *n != "github-release") {
        assert_eq!(j["permissions"]["contents"], "read", "job {name} must use contents: read");
        assert!(j["permissions"].get("attestations").is_none(), "job {name} requests attestations");
    }
}

const STAGE4: [&str; 6] =
    ["publish-crates", "publish-maven", "publish-swift-mirror", "publish-pub", "publish-npm", "publish-homebrew"];

#[test]
fn stage4_environment_and_ordering_gates() {
    let wf = workflow();
    assert_eq!(job(&wf, "github-release")["environment"], "release");
    for name in STAGE4 {
        assert_eq!(job(&wf, name)["environment"], "release", "{name} must be gated on environment: release");
    }
    let mut uploads = 0;
    for (name, j) in wf["jobs"].as_object().expect("jobs") {
        for s in steps(j).iter().filter(|s| uses(s).starts_with("actions/upload-artifact@")) {
            uploads += 1;
            assert_eq!(s["with"]["overwrite"], true, "{name} step {} missing overwrite: true", s["name"]);
        }
    }
    assert!(uploads >= 6);
    assert!(set(&["github-release", "publish-maven"]).is_subset(&needs(job(&wf, "publish-npm"))));
    let brew = needs(job(&wf, "publish-homebrew"));
    let mut required = set(&STAGE4[..5]);
    required.insert("github-release".into());
    assert!(required.is_subset(&brew), "publish-homebrew missing needs: {:?}", required.difference(&brew));
    assert!(set(&STAGE4).is_subset(&needs(job(&wf, "smoke-release"))));
}

#[test]
fn stage1_preflight_checks_present() {
    let wf = workflow();
    let s1 = run_text(job(&wf, "verify-and-codegen"));
    for needle in [
        "release check-versions",
        "cargo xtask codegen abi --check",
        "cargo fetch --locked",
        "cargo package --locked -p",
        "scripts/publish-npm.sh",
        "scripts/publish-pub.sh",
        "nativeview-abi-macros",
        "nativeview-hash",
        "nativeview-i18n",
        "nativeview-module-build",
        "nativeview-physics",
        "nativeview-timer",
    ] {
        assert!(s1.contains(needle), "stage 1 lacks {needle}");
    }
    assert!(!s1.contains("--no-verify"));
    assert!(text().contains("NV_CRATES_PACE_SECONDS"));
}

#[test]
fn android_sdk_and_stage3_to_5_hardening() {
    let t = text();
    assert!(!t.contains("android-actions/setup-android"));
    for (needle, min) in [
        ("SDK_ROOT=\"${ANDROID_HOME:-${ANDROID_SDK_ROOT:-/usr/local/lib/android/sdk}}\"", 2),
        ("echo \"ANDROID_HOME=${SDK_ROOT}\"", 2),
        ("echo \"ANDROID_SDK_ROOT=${SDK_ROOT}\"", 2),
        ("yes | \"$SDKMANAGER\" --licenses >/dev/null || true", 2),
    ] {
        assert!(t.matches(needle).count() >= min, "{needle}");
    }
    for needle in [
        "platforms;android-36",
        "build-tools;36.0.0",
        "cmake;3.22.1",
        "cargo rustc --locked --release -p nativeview-image --features c-api --target \"$target\" --lib --crate-type cdylib -- -C link-arg=-Wl,-soname,libnativeview_image.so",
        "-DNV_IMAGE_CACHE_PREBUILT_LIB=\"${PWD}/target/${target}/release/libnativeview_image.so\"",
        "cp \"target/${target}/release/libnativeview_image.so\" \"${STAGE}/jniLibs/${abi}/\"",
        "grep -v '_authToken'",
        "-----BEGIN PGP PRIVATE KEY BLOCK-----",
        "base64 --decode",
        "publishAndReleaseToMavenCentral --no-daemon --no-parallel",
    ] {
        assert!(t.contains(needle), "{needle}");
    }
    let gradle = get(&repo_root(), "gradle/android-runtime/build.gradle.kts");
    assert!(gradle.contains("libnv_android_shell.so"));
    assert!(gradle.contains("libnativeview_image.so"));
    assert!(!t.contains("registry-url: 'https://registry.npmjs.org'"));
    assert_eq!(t.matches("git symbolic-ref HEAD refs/heads/main").count(), 2);
    assert!(!t.contains("actions/setup-java@v4"));
    assert_eq!(t.matches("actions/setup-java@v5").count(), 3);

    let wf = workflow();
    let java = |j: &str, v: &str| {
        steps(job(&wf, j)).iter().any(|s| {
            uses(s) == "actions/setup-java@v5"
                && (s["with"]["java-version"] == v || s["with"]["java-version"].as_u64().is_some_and(|n| n.to_string() == v))
        })
    };
    assert!(java("build-runtimes", "17"));
    assert!(java("publish-maven", "21"));
    for s in steps(job(&wf, "publish-npm")).iter().filter(|s| uses(s) == "actions/setup-node@v4") {
        assert!(s["with"].get("registry-url").is_none());
    }
}

#[test]
fn stage2_runner_consolidation_abi_reuse_and_caching() {
    let t = text();
    for needle in [
        "name: generated-abi",
        "dist/generated-abi/generated-abi.tar.gz",
        "nv_abi.generated.h",
        "nv_runtime_abi.generated.h",
        "NvRuntimeAbi.java",
        "nv_wire_c11.generated.h",
        "--skip-codegen",
        "$PSNativeCommandUseErrorActionPreference = $true",
    ] {
        assert!(t.contains(needle), "{needle}");
    }
    let wf = workflow();
    let jobs = wf["jobs"].as_object().expect("jobs");
    for gone in ["build-cli", "build-xcframework"] {
        assert!(!jobs.contains_key(gone));
    }
    let apple = job(&wf, "build-apple");
    assert_eq!(apple["runs-on"], "macos-15");
    let apple_run = run_text(apple);
    assert!(apple_run.contains("scripts/build-xcframework.sh --out dist/xcframework"));
    assert!(!apple_run.contains("cargo rustc"), "build-apple must reuse libnv_runtime.a from build-xcframework.sh");
    assert!(apple_run.contains("cargo build --locked --release -p nativeview-cli -p nativeview-runtime-cdylib --target"));
    assert!(apple_run.contains("cargo build --locked --release -p nativeview-skia-shell --target \"$TARGET\" --features skia-metal"));
    assert!(!apple_run.contains("cargo xtask codegen abi"));
    let toolchain = steps(apple).iter().find(|s| uses(s) == "dtolnay/rust-toolchain@stable").expect("toolchain step");
    let targets: BTreeSet<String> =
        toolchain["with"]["targets"].as_str().expect("targets").split(',').map(|t| t.trim().to_string()).collect();
    assert_eq!(
        targets,
        set(&["aarch64-apple-ios", "aarch64-apple-ios-sim", "x86_64-apple-ios", "aarch64-apple-darwin", "x86_64-apple-darwin"])
    );
    let cache = steps(apple).iter().find(|s| uses(s) == "Swatinem/rust-cache@v2").expect("cache step");
    assert_eq!(cache["with"]["key"], "apple-all");
    assert_eq!(
        upload_names(apple),
        set(&[
            "release-xcframework",
            "release-cli-aarch64-apple-darwin",
            "release-cli-x86_64-apple-darwin",
            "cli-bin-aarch64-apple-darwin",
            "cli-bin-x86_64-apple-darwin",
            "release-runtimes-aarch64-apple-darwin",
            "release-runtimes-x86_64-apple-darwin",
        ])
    );

    let rt = job(&wf, "build-runtimes");
    let matrix: Vec<(String, String)> = rt["strategy"]["matrix"]["include"]
        .as_array()
        .expect("matrix")
        .iter()
        .map(|e| (e["target"].as_str().unwrap_or("").to_string(), e["os"].as_str().unwrap_or("").to_string()))
        .collect();
    let expected = [
        ("x86_64-unknown-linux-gnu", "ubuntu-22.04"),
        ("aarch64-unknown-linux-gnu", "ubuntu-22.04-arm"),
        ("x86_64-pc-windows-msvc", "windows-latest"),
        ("android-all", "ubuntu-22.04"),
    ]
    .map(|(a, b)| (a.to_string(), b.to_string()));
    assert_eq!(matrix, expected);
    let cli_upload = steps(rt)
        .iter()
        .find(|s| uses(s).starts_with("actions/upload-artifact@") && s["with"]["name"] == "cli-bin-${{ matrix.target }}")
        .expect("cli-bin upload");
    assert_eq!(cli_upload["if"], "matrix.kind != 'android'");
    assert!(upload_names(rt).contains("release-runtimes-${{ matrix.target }}"));

    let s1 = job(&wf, "verify-and-codegen");
    assert!(upload_names(s1).is_superset(&set(&["generated-abi", "repo-tools"])));
    for name in [
        "build-apple",
        "build-runtimes",
        "build-sdk",
        "build-npm-stage",
        "publish-maven",
        "publish-swift-mirror",
        "publish-pub",
        "publish-npm",
    ] {
        let j = job(&wf, name);
        assert!(
            steps(j).iter().any(|s| uses(s).starts_with("actions/download-artifact@") && s["with"]["name"] == "generated-abi"),
            "{name} must download generated-abi"
        );
        let r = run_text(j);
        assert!(r.contains("tar -xzf dist/generated-abi/generated-abi.tar.gz"), "{name}");
        assert!(!r.contains("cargo xtask codegen abi"), "{name}");
    }
    for name in ["build-sdk", "build-npm-stage", "publish-maven", "publish-swift-mirror", "publish-pub", "publish-npm"] {
        let u: Vec<&str> = steps(job(&wf, name)).iter().map(uses).collect();
        assert!(!u.iter().any(|u| u.starts_with("dtolnay/rust-toolchain")), "{name} installs Rust");
        assert!(!u.iter().any(|u| u.starts_with("Swatinem/rust-cache")), "{name} configures rust-cache");
    }
    assert!(run_text(job(&wf, "build-sdk")).contains(
        "scripts/package-sdk.sh --version \"$VERSION\" --out dist/sdk --artifacts-dir dist/prebuilt-inputs --skip-codegen"
    ));

    let save_if = "${{ github.ref == 'refs/heads/main' || startsWith(github.ref, 'refs/tags/v') || startsWith(github.ref, 'refs/heads/ci/') }}";
    let mut caches = 0;
    for (name, j) in jobs {
        for s in steps(j).iter().filter(|s| uses(s) == "Swatinem/rust-cache@v2") {
            caches += 1;
            assert_eq!(s["with"]["cache-on-failure"], true, "{name} missing cache-on-failure: true");
            assert_eq!(s["with"]["save-if"], save_if, "{name} save-if mismatch");
        }
    }
    assert_eq!(caches, 4);

    assert_eq!(needs(job(&wf, "build-sdk")), set(&["verify-and-codegen", "build-apple", "build-runtimes"]));
    assert_eq!(needs(job(&wf, "build-npm-stage")), set(&["verify-and-codegen", "build-apple", "build-runtimes"]));
    assert_eq!(
        needs(job(&wf, "github-release")),
        set(&["verify-and-codegen", "build-apple", "build-runtimes", "build-sdk", "build-npm-stage"])
    );
    assert_eq!(needs(job(&wf, "publish-swift-mirror")), set(&["verify-and-codegen", "github-release", "build-apple"]));
    assert_eq!(
        needs(job(&wf, "publish-npm")),
        set(&["verify-and-codegen", "github-release", "publish-maven", "build-apple", "build-runtimes"])
    );
}

/// Every job after Stage 1 that runs the repository tool (directly or through a script sourcing
/// `scripts/lib/repo-tool.sh`) installs the Stage 1 binary instead of building it again.
#[test]
fn repo_tool_consumers_install_the_stage1_binary() {
    let root = repo_root();
    let tool_scripts: Vec<String> = ["publish-npm.sh", "publish-pub.sh", "publish-crates.sh", "package-sdk.sh"]
        .iter()
        .filter(|s| get(&root, &format!("scripts/{s}")).contains("lib/repo-tool.sh"))
        .map(|s| format!("scripts/{s}"))
        .collect();
    assert_eq!(tool_scripts.len(), 4, "a release script stopped sourcing lib/repo-tool.sh: {tool_scripts:?}");
    let wf = workflow();
    for (name, j) in wf["jobs"].as_object().expect("jobs").iter().filter(|(n, _)| *n != "verify-and-codegen") {
        let r = run_text(j);
        if r.contains("$NV_REPO_TOOL") || tool_scripts.iter().any(|s| r.contains(s.as_str())) {
            assert!(
                steps(j).iter().any(|s| uses(s) == "./.github/actions/repo-tools"),
                "{name} runs the repository tool without ./.github/actions/repo-tools"
            );
        }
    }
}
