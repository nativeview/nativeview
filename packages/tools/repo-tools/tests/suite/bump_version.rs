//! `nv-repo release bump` / `release check-versions`.

use std::collections::BTreeMap;
use std::path::Path;

use crate::common::{get, nv_repo, put, repo_root, snapshot, tmp, Run};
use nativeview_repo_tools::release::{bump, manifests};

fn bump_run(args: &[&str]) -> Run {
    let mut a = vec!["release", "bump"];
    a.extend_from_slice(args);
    nv_repo(&a, None)
}

fn bump_at(root: &Path, version: &str, extra: &[&str]) -> Run {
    let r = root.to_str().expect("utf8");
    let mut a = vec!["--version", version, "--repo-root", r];
    a.extend_from_slice(extra);
    bump_run(&a)
}

fn strict_check(root: &Path, version: &str) -> Run {
    nv_repo(
        &["release", "check-versions", "--version", version, "--repo-root", root.to_str().expect("utf8"), "--strict"],
        None,
    )
}

fn without_changelogs(snap: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    snap.iter().filter(|(k, _)| !k.ends_with("/CHANGELOG.md")).map(|(k, v)| (k.clone(), v.clone())).collect()
}

const UNPUBLISHED_PUB: &str = "packages/modules/storage/dart/pubspec.yaml";
const HOST_DART_PUB: &str = "packages/core/host-dart/pubspec.yaml";

/// A synthetic repository with every manifest kind the bump rewrites, at `version`.
fn synthetic_repo(root: &Path, version: &str) {
    let numeric = version.split('-').next().expect("core");
    put(
        root,
        "Cargo.toml",
        format!(
            r#"[workspace]
resolver = "2"
members = [
    "packages/core/hash",
    "packages/core/view",
    "packages/tools/test-support",
]

[workspace.package]
version = "{version}"
edition = "2024"

[workspace.dependencies]
nativeview = {{ version = "={version}", path = "packages/nativeview" }}
nativeview-test-support = {{ path = "packages/tools/test-support" }}
nativeview-hash = {{ version = "={version}", path = "packages/core/hash" }}
nativeview-view = {{ version = "={version}", path = "packages/core/view", default-features = false }}
serde = "1.0.229"
"#
        ),
    );
    put(root, "packages/core/hash/Cargo.toml", "[package]\nname = \"nativeview-hash\"\nversion.workspace = true\n");
    put(
        root,
        "packages/core/view/Cargo.toml",
        format!(
            r#"[package]
name = "nativeview-view"
version.workspace = true

[dependencies]
nativeview-hash = {{ version = "={version}", path = "../hash", default-features = false }}

[dev-dependencies]
nativeview-test-support = {{ path = "../../tools/test-support" }}
"#
        ),
    );
    put(
        root,
        "packages/tools/test-support/Cargo.toml",
        "[package]\nname = \"nativeview-test-support\"\nversion.workspace = true\npublish = false\n",
    );

    for rel in manifests::WAVE1_NPM_MANIFESTS {
        let mut obj = serde_json::json!({ "name": "@nativeview/test", "version": version });
        if *rel == "packages/tools/cli-npm/package.json" {
            obj["name"] = "@nativeview/cli".into();
            obj["optionalDependencies"] =
                serde_json::json!({ "@nativeview/cli-darwin-arm64": version, "@nativeview/cli-linux-x64": version });
        } else if *rel != "packages/core/host-ts/package.json" {
            obj["dependencies"] = serde_json::json!({ "@nativeview/host": version, "external-lib": "^1.2.3" });
        }
        put(root, rel, serde_json::to_string_pretty(&obj).expect("json") + "\n");
    }
    put(root, "hosts/rn-kit/src/index.ts", format!("export const NV_REACT_NATIVE_KIT_VERSION = '{version}';\n"));
    put(root, "hosts/nitro-ui-kit/src/index.ts", format!("export const NV_NITRO_UI_KIT_VERSION = '{version}';\n"));
    put(
        root,
        "hosts/nitro-ui-kit/cpp/HybridNvRuntime.hpp",
        format!("struct HybridNvRuntimeKit {{\n  static std::string getKitVersion() {{\n    return \"{version}\";\n  }}\n}};\n"),
    );

    put(root, "gradle/gradle.properties", format!("# Release version\nnativeviewVersion={version}\norg.gradle.parallel=true\n"));
    put(
        root,
        "gradle/publish-settings.gradle.kts",
        "val wave1Artifacts = linkedMapOf(\n    \"nativeview-host-java\" to \"packages/core/host-java\",\n    \"nativeview-charts-android\" to \"packages/modules/charts/android\",\n)\n",
    );
    put(
        root,
        "gradle/publish-build.gradle.kts",
        format!("val nvVersion = providers.gradleProperty(\"nativeviewVersion\").getOrElse(\"{version}\")\n"),
    );
    put(
        root,
        "packages/core/host-java/build.gradle.kts",
        format!("version = providers.gradleProperty(\"nativeviewVersion\").getOrElse(\"{version}\")\n"),
    );
    put(root, "packages/modules/charts/android/build.gradle.kts", format!("group = \"io.github.nativeview\"\nversion = \"{version}\"\n"));
    put(
        root,
        "hosts/rn-kit/android/build.gradle",
        format!(
            "dependencies {{\n  api(\"io.github.nativeview:nativeview-host-java:{version}\")\n  api(\"io.github.nativeview:nativeview-backend-android:${{nvVersion}}\")\n}}\n"
        ),
    );
    put(
        root,
        "hosts/nitro-ui-kit/android/build.gradle",
        format!("dependencies {{\n  api(\"io.github.nativeview:nativeview-android-runtime:{version}\")\n}}\n"),
    );
    put(
        root,
        "packages/modules/camera/flutter/android/build.gradle",
        format!("dependencies {{\n  implementation(\"io.github.nativeview:nativeview-camera-android:{version}\")\n}}\n"),
    );

    for rel in manifests::PODSPEC_MANIFESTS {
        let stem = rel.rsplit('/').next().unwrap_or("pod").trim_end_matches(".podspec");
        put(root, rel, format!("Pod::Spec.new do |s|\n  s.name    = '{stem}'\n  s.version = '{version}'\nend\n"));
    }
    put(
        root,
        "packages/modules/camera/apple/NativeViewCameraAppleCore.podspec",
        format!("Pod::Spec.new do |s|\n  s.name    = 'NativeViewCameraAppleCore'\n  s.version = '{version}'\nend\n"),
    );
    put(
        root,
        "hosts/rn-kit/NativeViewReactNative.podspec",
        "Pod::Spec.new do |s|\n  s.name    = \"NativeViewReactNative\"\n  s.version = package[\"version\"]\nend\n",
    );

    put(
        root,
        "CMakeLists.txt",
        format!(
            "cmake_minimum_required(VERSION 3.24)\nset(_nv_project_version \"{numeric}\")\nproject(nativeview VERSION ${{_nv_project_version}} LANGUAGES C CXX)\n"
        ),
    );

    let pubs: Vec<&str> = manifests::WAVE1_PUB_MANIFESTS.iter().copied().chain([UNPUBLISHED_PUB]).collect();
    let ws: String = pubs.iter().map(|rel| format!("  - {}\n", rel.trim_end_matches("/pubspec.yaml"))).collect();
    put(root, "pubspec.yaml", format!("name: _nativeview_workspace\npublish_to: none\n\nenvironment:\n  sdk: ^3.6.0\n\nworkspace:\n{ws}"));
    for rel in pubs {
        let name = format!("nativeview_{}", rel.trim_end_matches("/pubspec.yaml").replace(['/', '-'], "_"));
        let publish = if rel == UNPUBLISHED_PUB { "publish_to: none\n" } else { "" };
        let mut body = format!(
            "name: {name}\ndescription: >-\n  Built on nativeview_host: ^0.1.0 prose that must stay intact.\nversion: {version}\n{publish}resolution: workspace\n"
        );
        if rel != HOST_DART_PUB {
            body += &format!(
                "\ndependencies:\n  nativeview_host: ^{version}\n  meta: ^1.15.0\n\ndev_dependencies:\n  nativeview_flutter_test_support: ^{version}\n"
            );
        }
        put(root, rel, body);
        if rel != UNPUBLISHED_PUB {
            let cl = if rel == HOST_DART_PUB {
                format!("# Changelog\n\n## {version}\n\n- Initial release.\n")
            } else {
                format!("## {version}\n\n- Initial release.\n")
            };
            put(root, &rel.replace("pubspec.yaml", "CHANGELOG.md"), cl);
        }
    }
}

#[test]
fn rejects_invalid_semver_and_missing_repo_root() {
    for bad in ["v0.1.0", "0.1", "01.2.3", "0.1.0+build.1", "not-a-version"] {
        let r = bump_run(&["--version", bad, "--dry-run"]);
        assert_eq!(r.code, 2, "expected exit 2 for {bad:?}: {}", r.stderr);
    }
    assert_eq!(bump_run(&["--version", "0.1.0", "--repo-root", "/nonexistent/nv/path"]).code, 2);
}

#[test]
fn synthetic_round_trip_with_strict_version_check() {
    let dir = tmp();
    let root = dir.path();
    synthetic_repo(root, "0.1.0");
    let initial = snapshot(root);
    assert_eq!(bump_at(root, "0.1.0", &["--check"]).code, 0);
    assert_eq!(strict_check(root, "0.1.0").code, 0);

    for (v, cmake_v) in [("0.1.0-rc.1", "0.1.0"), ("0.2.0", "0.2.0"), ("0.1.0", "0.1.0")] {
        let b = bump_at(root, v, &[]);
        assert_eq!(b.code, 0, "bump to {v} failed:\n{}", b.all());
        let c = strict_check(root, v);
        assert_eq!(c.code, 0, "strict check failed for {v}:\n{}", c.all());
        assert_eq!(bump_at(root, v, &["--check"]).code, 0);

        // Cargo: publish=false dev-only crates never gain a version; release-coupled internal edges pin `={v}`.
        let cargo = get(root, "Cargo.toml");
        assert!(cargo.contains(&format!("version = \"{v}\"")));
        assert!(cargo.contains("nativeview-test-support = { path = \"packages/tools/test-support\" }"));
        assert!(cargo.contains(&format!("nativeview-hash = {{ version = \"={v}\", path = \"packages/core/hash\" }}")));
        assert!(cargo.contains("serde = \"1.0.229\""));
        let member = get(root, "packages/core/view/Cargo.toml");
        assert!(member.contains(&format!("nativeview-hash = {{ version = \"={v}\", path = \"../hash\", default-features = false }}")));
        assert!(member.contains("nativeview-test-support = { path = \"../../tools/test-support\" }"));

        // npm: version and internal pins move, external pins stay.
        let cli: serde_json::Value = serde_json::from_str(&get(root, "packages/tools/cli-npm/package.json")).expect("json");
        assert_eq!(cli["version"], v);
        assert_eq!(cli["optionalDependencies"]["@nativeview/cli-darwin-arm64"], v);
        let web: serde_json::Value = serde_json::from_str(&get(root, "hosts/web-kit/package.json")).expect("json");
        assert_eq!(web["dependencies"]["@nativeview/host"], v);
        assert_eq!(web["dependencies"]["external-lib"], "^1.2.3");

        // Gradle and kit constants.
        assert!(get(root, "gradle/gradle.properties").contains(&format!("nativeviewVersion={v}")));
        let rn = get(root, "hosts/rn-kit/android/build.gradle");
        assert!(rn.contains(&format!("api(\"io.github.nativeview:nativeview-host-java:{v}\")")));
        assert!(rn.contains("api(\"io.github.nativeview:nativeview-backend-android:${nvVersion}\")"));
        assert!(get(root, "packages/modules/camera/flutter/android/build.gradle")
            .contains(&format!("implementation(\"io.github.nativeview:nativeview-camera-android:{v}\")")));

        // Podspecs: literal versions move, dynamic package["version"] stays.
        assert!(get(root, "packages/modules/camera/flutter/darwin/nativeview_camera_flutter.podspec")
            .contains(&format!("s.version = '{v}'")));
        assert!(get(root, "hosts/rn-kit/NativeViewReactNative.podspec").contains("s.version = package[\"version\"]"));

        // CMake: prerelease stripped.
        let cmake = get(root, "CMakeLists.txt");
        assert!(cmake.contains(&format!("set(_nv_project_version \"{cmake_v}\")")));
        assert!(!cmake.contains("-rc.1"));

        // Pubspecs: version and internal deps move; prose and external deps stay.
        let flutter = get(root, "packages/backends/flutter/pubspec.yaml");
        assert!(flutter.contains(&format!("version: {v}\n")));
        assert!(flutter.contains(&format!("  nativeview_host: ^{v}\n")));
        assert!(flutter.contains(&format!("  nativeview_flutter_test_support: ^{v}\n")));
        assert!(flutter.contains("  meta: ^1.15.0\n"));
        assert!(flutter.contains("  Built on nativeview_host: ^0.1.0 prose that must stay intact.\n"));

        // An unpublished workspace member moves too, without gaining a CHANGELOG.md.
        let unpub = get(root, UNPUBLISHED_PUB);
        assert!(unpub.contains(&format!("version: {v}\n")));
        assert!(unpub.contains(&format!("  nativeview_host: ^{v}\n")));
        assert!(!root.join("packages/modules/storage/dart/CHANGELOG.md").exists());

        let host_cl = get(root, "packages/core/host-dart/CHANGELOG.md");
        assert!(host_cl.starts_with("# Changelog\n\n"));
        assert!(host_cl.contains(&format!("## {v}\n")));
        assert!(get(root, "packages/backends/flutter/CHANGELOG.md").contains(&format!("## {v}\n")));
    }

    let fin = snapshot(root);
    assert_eq!(without_changelogs(&fin), without_changelogs(&initial));
    assert_eq!(
        fin["packages/core/host-dart/CHANGELOG.md"],
        "# Changelog\n\n## 0.2.0\n\n- Release 0.2.0.\n\n## 0.1.0-rc.1\n\n- Release 0.1.0-rc.1.\n\n## 0.1.0\n\n- Initial release.\n"
    );
}

#[test]
fn dart_changelog_heading_prepend_idempotency_and_check() {
    let dir = tmp();
    let root = dir.path();
    synthetic_repo(root, "0.1.0");
    let missing = root.join("packages/modules/media-fit/dart/CHANGELOG.md");
    std::fs::remove_file(&missing).expect("rm");

    let r = bump_at(root, "0.1.0", &["--check"]);
    assert_eq!(r.code, 1);
    assert!(r.stderr.contains("packages/modules/media-fit/dart/CHANGELOG.md"), "{}", r.stderr);

    let fix = bump_at(root, "0.1.0", &[]);
    assert_eq!(fix.code, 0, "{}", fix.all());
    assert_eq!(std::fs::read_to_string(&missing).expect("cl"), "## 0.1.0\n\n- Release 0.1.0.\n");
    assert_eq!(bump_at(root, "0.1.0", &["--check"]).code, 0);

    // A prerelease heading matches neither its base version nor vice versa.
    let rc = bump_at(root, "0.1.0-rc.1", &["--check"]);
    assert_eq!(rc.code, 1);
    assert!(rc.stderr.contains("packages/core/host-dart/CHANGELOG.md"));

    let r1 = bump_at(root, "0.1.0-rc.1", &[]);
    assert_eq!(r1.code, 0, "{}", r1.all());
    let first = snapshot(root);
    let r2 = bump_at(root, "0.1.0-rc.1", &[]);
    assert_eq!(r2.code, 0, "{}", r2.all());
    assert_eq!(snapshot(root), first);
    assert_eq!(first["packages/core/host-dart/CHANGELOG.md"].matches("## 0.1.0-rc.1").count(), 1);
    assert_eq!(first["packages/backends/flutter/CHANGELOG.md"].matches("## 0.1.0-rc.1").count(), 1);
    assert!(!root.join("packages/modules/storage/dart/CHANGELOG.md").exists());
}

#[test]
fn gradle_property_get_or_else_bump_and_check() {
    let dir = tmp();
    let root = dir.path();
    synthetic_repo(root, "0.1.0");
    let rel = "packages/modules/charts/android/build.gradle.kts";
    let drifted = "group = \"io.github.nativeview\"\nversion = providers.gradleProperty(\"nativeviewVersion\").getOrElse(\"0.1.0\")\n";
    put(root, rel, drifted);
    assert_eq!(strict_check(root, "0.1.0").code, 0);

    let b = bump_at(root, "0.3.0-rc.2", &[]);
    assert_eq!(b.code, 0, "{}", b.all());
    assert!(get(root, rel).contains("version = providers.gradleProperty(\"nativeviewVersion\").getOrElse(\"0.3.0-rc.2\")"));
    assert_eq!(strict_check(root, "0.3.0-rc.2").code, 0);

    // One module's stale getOrElse default fails both checks.
    put(root, rel, drifted);
    let c = bump_at(root, "0.3.0-rc.2", &["--check"]);
    assert_eq!(c.code, 1);
    assert!(c.stderr.contains(rel));
    let s = strict_check(root, "0.3.0-rc.2");
    assert_eq!(s.code, 1);
    assert!(s.all().contains(rel), "{}", s.all());
}

#[test]
fn cmake_literal_project_version_strips_prerelease() {
    let dir = tmp();
    let root = dir.path();
    put(root, "CMakeLists.txt", "cmake_minimum_required(VERSION 3.24)\nproject(nativeview VERSION 0.1.0 LANGUAGES C CXX)\n");
    let r = bump_at(root, "0.2.3-rc.2", &[]);
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert!(get(root, "CMakeLists.txt").contains("project(nativeview VERSION 0.2.3 LANGUAGES C CXX)"));
}

#[test]
fn dry_run_and_check_never_mutate_files() {
    let dir = tmp();
    let root = dir.path();
    synthetic_repo(root, "0.1.0");
    let before = snapshot(root);
    let dry = bump_at(root, "0.2.0", &["--dry-run"]);
    assert_eq!(dry.code, 0, "{}", dry.stderr);
    assert!(dry.stdout.contains("[dry-run]"));
    assert_eq!(snapshot(root), before);
    let c = bump_at(root, "0.2.0", &["--check"]);
    assert_eq!(c.code, 1);
    assert!(c.stderr.contains("out of sync"), "{}", c.stderr);
    assert_eq!(snapshot(root), before);
}

/// Copies every version-bearing manifest of the live repository and round-trips it.
#[test]
fn live_repo_manifest_copy_round_trip() {
    let live_root = repo_root();
    let live = manifests::cargo_workspace_version(&get(&live_root, "Cargo.toml")).expect("workspace version");
    let plans = bump::plan_updates(&live_root, &live).expect("plan");
    let dir = tmp();
    let root = dir.path();
    for rel in ["pubspec.yaml", manifests::GRADLE_PUBLISH_SETTINGS].into_iter().chain(plans.iter().map(|p| p.rel_path.as_str())) {
        if live_root.join(rel).is_file() {
            put(root, rel, std::fs::read(live_root.join(rel)).expect("read"));
        }
    }
    let initial = snapshot(root);
    let round_trip = ["9.9.9-rc.1", "9.9.9", live.as_str()];
    for v in round_trip {
        let b = bump_at(root, v, &[]);
        assert_eq!(b.code, 0, "{}", b.all());
        let c = strict_check(root, v);
        assert_eq!(c.code, 0, "{}", c.all());
    }
    let fin = snapshot(root);
    assert_eq!(without_changelogs(&fin), without_changelogs(&initial));
    for rel in manifests::WAVE1_PUB_MANIFESTS {
        let cl = fin.get(&rel.replace("pubspec.yaml", "CHANGELOG.md")).expect("changelog");
        for v in round_trip {
            assert!(cl.contains(&format!("## {v}")), "{rel}: missing {v}");
        }
    }
}
