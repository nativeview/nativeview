//! npm tarball hygiene and native-kit staging, pub.dev helpers, the release smoke script and
//! final-layer visibility waits.

use std::path::Path;

use crate::common::{get, nv_repo, put, repo_root, script, tmp, Run};
use serde_json::json;

fn s(p: &Path) -> &str {
    p.to_str().expect("utf8")
}

fn tgz(dest: &Path, files: &[(&str, &str)]) {
    let gz = flate2::write::GzEncoder::new(std::fs::File::create(dest).expect("create"), flate2::Compression::default());
    let mut b = tar::Builder::new(gz);
    for (name, body) in files {
        let mut h = tar::Header::new_gnu();
        h.set_size(body.len() as u64);
        h.set_mode(0o644);
        h.set_cksum();
        b.append_data(&mut h, name, body.as_bytes()).expect("append");
    }
    b.into_inner().expect("tar").finish().expect("gz");
}

fn verify(tgz_path: &Path) -> Run {
    nv_repo(&["npm", "verify-tarball", s(tgz_path), "--version", "0.1.0"], None)
}

fn pkg_json(name: &str) -> String {
    json!({ "name": name, "version": "0.1.0", "exports": { ".": "./dist/index.js" } }).to_string()
}

#[test]
fn npm_tarball_hygiene_rejects_relative_escapes_and_accepts_clean() {
    let d = tmp();
    let web = pkg_json("@nativeview/web");
    let clean = d.path().join("clean.tgz");
    tgz(&clean, &[("package/package.json", &web), ("package/dist/index.js", "export * from '@nativeview/host';\n")]);
    let ok = verify(&clean);
    assert_eq!(ok.code, 0, "{}", ok.stderr);

    let bad = d.path().join("bad.tgz");
    tgz(
        &bad,
        &[("package/package.json", &web), ("package/dist/index.js", "export * from '../../../packages/core/host-ts/src/codecs.js';\n")],
    );
    let r = verify(&bad);
    assert_ne!(r.code, 0);
    assert!(r.stderr.contains("../../"), "{}", r.stderr);

    // A `nativeviewLocalDev`-guarded Gradle block may escape; unguarded or else-branch escapes may not.
    let nitro = pkg_json("@nativeview/nitro-ui");
    let gradle_cases = [
        (
            "guarded",
            "if (findProperty(\"nativeviewLocalDev\")?.toString()?.toBoolean()) {\n  def nvRepoRoot = new File(buildscript.sourceFile.parentFile, \"../../..\").canonicalFile\n  android.sourceSets.main.java.srcDirs(new File(nvRepoRoot, \"packages/core/host-java/src/main/java\"))\n} else {\n  dependencies { api(\"io.github.nativeview:nativeview-host-java:0.1.0\") }\n}\n",
            true,
        ),
        ("unguarded", "def nvRepoRoot = new File(buildscript.sourceFile.parentFile, \"../../..\").canonicalFile\n", false),
        (
            "else-escape",
            "if (findProperty(\"nativeviewLocalDev\")?.toString()?.toBoolean()) {\n  println(\"dev\")\n} else {\n  def badRoot = new File(buildscript.sourceFile.parentFile, \"../../..\").canonicalFile\n}\n",
            false,
        ),
    ];
    for (name, gradle, accepted) in gradle_cases {
        let p = d.path().join(format!("{name}.tgz"));
        tgz(
            &p,
            &[("package/package.json", &nitro), ("package/dist/index.js", "export const ok = true;\n"), ("package/android/build.gradle", gradle)],
        );
        let r = verify(&p);
        assert_eq!(r.code == 0, accepted, "{name}: {}", r.stderr);
        if !accepted {
            assert!(r.stderr.contains("../../"), "{name}: {}", r.stderr);
        }
    }
}

fn kit_repo(root: &Path) {
    for (rel, body) in [
        ("packages/backends/apple/include/nv/apple/uikit_surface_view.h", "#pragma once\n"),
        ("packages/backends/apple/include/nv/apple/component_view_base.h", "#pragma once\n"),
        ("packages/backends/apple/include/nv/apple/appkit_surface_view.h", "#pragma once\n"),
        ("packages/backends/apple/Sources/NativeViewAppleCore/text.m", "// ok\n"),
        ("hosts/ios-shell/RCTNvComponentView.h", "#pragma once\n"),
        ("hosts/ios-shell/RCTNvComponentView.mm", "// ok\n"),
        ("packages/core/host-cxx/include/nv/host/api.h", "#pragma once\n"),
        ("packages/core/host-cxx/include/nv/generated/nv_abi.generated.h", "#pragma once\n"),
        ("packages/core/host-cxx/include/nv/generated/nv_runtime_abi.generated.h", "#pragma once\n"),
        ("packages/core/host-swift/Sources/NativeViewHost/SceneReader.swift", "public enum SceneReader {}\n"),
        ("packages/modules/canvas/cxx/include/nv/canvas/excluded.h", "// L1 excluded\n"),
    ] {
        put(root, rel, body);
    }
}

fn stage_kit(repo: &Path, name: &str, src: &Path, dst: &Path, sha: &str) -> Run {
    nv_repo(
        &["npm", "stage-kit", "--repo-root", s(repo), "--name", name, "--src", s(src), "--dst", s(dst), "--version", "0.1.0", "--xcframework-sha256", sha],
        None,
    )
}

#[test]
fn npm_stamps_xcframework_sha_in_staging_copy_only() {
    assert!(get(&repo_root(), "scripts/publish-npm.sh").contains("npx --yes -p typescript@5.8 tsc"));
    let sha = "a1b2c3d4".repeat(8);
    let d = tmp();
    let t = d.path();
    let repo = t.join("repo");
    kit_repo(&repo);

    let nitro_src = t.join("nitro-src");
    let swift = "// swift-tools-version: 6.0\n// Comment mentioning .binaryTarget(name: \"NvRuntime\", url:checksum:) must NOT match.\nvar targets: [Target] = [\n  .binaryTarget(name: \"NvRuntime\", path: \"ios/NvRuntime.xcframework\"),\n]\n";
    put(&nitro_src, "Package.swift", swift);
    let nitro_dst = t.join("nitro-staged");
    let r = stage_kit(&repo, "@nativeview/nitro-ui", &nitro_src, &nitro_dst, &sha);
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert_eq!(get(&nitro_src, "Package.swift"), swift, "source tree mutated");
    let staged = get(&nitro_dst, "Package.swift");
    assert!(!staged.contains("path: \"ios/NvRuntime.xcframework\""));
    assert!(staged.contains("url: \"https://github.com/nativeview/nativeview/releases/download/v0.1.0/NvRuntime.xcframework.zip\""));
    assert!(staged.contains(&format!("checksum: \"{sha}\"")));
    assert!(staged.contains("// Comment mentioning .binaryTarget(name: \"NvRuntime\", url:checksum:) must NOT match."));
    assert!(nitro_dst.join("ios/nv-host/public-headers/RCTNvComponentView.h").is_file());
    assert!(nitro_dst.join("ios/nv-host/public-headers/nv/apple/uikit_surface_view.h").is_file());
    assert!(nitro_dst.join("ios/nv-host/public-headers/nv/apple/component_view_base.h").is_file());
    assert!(!nitro_dst.join("ios/nv-host/apple/include/nv/apple/uikit_surface_view.h").exists());
    assert!(!nitro_dst.join("ios/nv-host/apple/include/nv/apple/appkit_surface_view.h").exists());
    assert!(nitro_dst.join("ios/nv-host/host-swift/SceneReader.swift").is_file());
    assert!(!nitro_dst.join("ios/nv-host/include/nv/canvas/excluded.h").exists());

    let rn_src = t.join("rn-src");
    let podspec = "NV_XCFRAMEWORK_SHA256 = \"<NV_XCFRAMEWORK_SHA256>\"\n";
    put(&rn_src, "NativeViewReactNative.podspec", podspec);
    let rn_dst = t.join("rn-staged");
    let r = stage_kit(&repo, "@nativeview/rn", &rn_src, &rn_dst, &sha);
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert_eq!(get(&rn_src, "NativeViewReactNative.podspec"), podspec);
    assert_eq!(get(&rn_dst, "NativeViewReactNative.podspec"), format!("NV_XCFRAMEWORK_SHA256 = \"{sha}\"\n"));
    assert!(rn_dst.join("ios/nv-host/ios-shell/RCTNvComponentView.h").is_file());
    assert!(rn_dst.join("ios/nv-host/include/nv/generated/nv_abi.generated.h").is_file());
    assert!(!rn_dst.join("ios/nv-host/include/nv/canvas/excluded.h").exists());

    // The tool itself rejects a malformed checksum (e.g. a `shasum` line with the file name).
    let bad = stage_kit(&repo, "@nativeview/nitro-ui", &nitro_src, &t.join("bad-dst"), &format!("{sha}  NvRuntime.xcframework.zip"));
    assert_ne!(bad.code, 0);
    assert!(bad.stderr.contains("invalid NV_XCFRAMEWORK_SHA256"), "{}", bad.stderr);
    assert!(!t.join("bad-dst").exists());

    // publish-npm.sh rejects a malformed checksum even in --dry-run, and a missing one when live,
    // before it stages or packs anything.
    let r = script(
        "scripts/publish-npm.sh",
        &["--version", "0.1.0", "--dry-run", "--repo-root", s(&repo), "--xcframework-sha256", &format!("{sha}  NvRuntime.xcframework.zip")],
        &[],
    );
    assert_ne!(r.code, 0);
    assert!(r.stderr.contains("invalid NV_XCFRAMEWORK_SHA256"), "{}", r.stderr);
    let r = script("scripts/publish-npm.sh", &["--version", "0.1.0", "--repo-root", s(&repo)], &[("NV_XCFRAMEWORK_SHA256", "")]);
    assert_ne!(r.code, 0);
    assert!(r.stderr.contains("NV_XCFRAMEWORK_SHA256"), "{}", r.stderr);
}

#[test]
fn pub_tool_selection_and_50_wave1_packages() {
    let d = tmp();
    let dart = d.path().join("pure_dart");
    put(&dart, "pubspec.yaml", "name: nativeview_host\nversion: 0.1.0\nenvironment:\n  sdk: ^3.6.0\n");
    let flutter = d.path().join("flutter_pkg");
    put(&flutter, "pubspec.yaml", "name: nativeview_image_flutter\nversion: 0.1.0\ndependencies:\n  flutter:\n    sdk: flutter\n");
    assert_eq!(nv_repo(&["pub", "tool", s(&dart)], None).stdout.trim(), "dart");
    assert_eq!(nv_repo(&["pub", "tool", s(&flutter)], None).stdout.trim(), "flutter");
    assert_ne!(nv_repo(&["pub", "tool", s(d.path())], None).code, 0, "missing pubspec.yaml must fail");

    let text = get(&repo_root(), "scripts/publish-pub.sh");
    assert!(text.contains("50 packages across 5 layers"));
    for p in [
        "nativeview_media_fit_dart",
        "nativeview_flutter_test_support",
        "nativeview_button_dart",
        "nativeview_charts_dart",
        "nativeview_checkbox_dart",
        "nativeview_color_picker_dart",
        "nativeview_date_picker_dart",
        "nativeview_date_text_dart",
        "nativeview_gauge_dart",
        "nativeview_image_dart",
        "nativeview_notifications_dart",
        "nativeview_progress_dart",
        "nativeview_segmented_control_dart",
        "nativeview_select_dart",
        "nativeview_share_dart",
        "nativeview_slider_dart",
        "nativeview_stepper_dart",
        "nativeview_text_input_dart",
        "nativeview_time_picker_dart",
        "nativeview_toggle_dart",
        "nativeview_button_flutter",
        "nativeview_charts_flutter",
        "nativeview_checkbox_flutter",
        "nativeview_clipboard_flutter",
        "nativeview_color_picker_flutter",
        "nativeview_date_picker_flutter",
        "nativeview_date_text_flutter",
        "nativeview_gauge_flutter",
        "nativeview_image_flutter",
        "nativeview_progress_flutter",
        "nativeview_segmented_control_flutter",
        "nativeview_select_flutter",
        "nativeview_slider_flutter",
        "nativeview_stepper_flutter",
        "nativeview_text_input_flutter",
        "nativeview_time_picker_flutter",
        "nativeview_toggle_flutter",
    ] {
        assert!(text.contains(&format!("\"{p}:")), "{p}");
    }
}

#[test]
fn pub_pubspec_and_version_checks() {
    let d = tmp();
    let dir = d.path();
    put(dir, "pubspec.yaml", "name: nativeview_host\nversion: 0.1.0\n");
    let ok = nv_repo(&["pub", "check-pubspec", s(dir), "--name", "nativeview_host", "--version", "0.1.0"], None);
    assert_eq!(ok.code, 0, "{}", ok.stderr);
    let wrong = nv_repo(&["pub", "check-pubspec", s(dir), "--name", "nativeview_host", "--version", "0.2.0"], None);
    assert_ne!(wrong.code, 0);
    assert!(wrong.stderr.contains("0.2.0"), "{}", wrong.stderr);
    put(dir, "pubspec.yaml", "name: nativeview_host\nversion: 0.1.0\npublish_to: none\n");
    let unpublishable = nv_repo(&["pub", "check-pubspec", s(dir), "--name", "nativeview_host", "--version", "0.1.0"], None);
    assert_ne!(unpublishable.code, 0);

    let api = json!({ "versions": [{ "version": "0.1.0" }, { "version": "0.2.0-rc.1" }] }).to_string();
    assert_eq!(nv_repo(&["pub", "has-version", "0.2.0-rc.1"], Some(&api)).code, 0);
    assert_eq!(nv_repo(&["pub", "has-version", "0.2.0"], Some(&api)).code, 1);
    assert_eq!(nv_repo(&["pub", "has-version", "0.1.0"], Some("")).code, 1);
}

#[test]
fn pubignore_validator_blocks_generated_ignores_outside_test() {
    let d = tmp();
    let ok = d.path().join("ok_pkg");
    put(&ok, ".pubignore", "build/\n.dart_tool/\ntest/**/*.generated.dart\ntest/goldens/\n");
    let r = nv_repo(&["pub", "check-pubignore", s(&ok)], None);
    assert_eq!(r.code, 0, "{}", r.stderr);
    let bad = d.path().join("bad_pkg");
    put(&bad, ".pubignore", "*.generated.*\nbuild/\n");
    let r = nv_repo(&["pub", "check-pubignore", s(&bad)], None);
    assert_ne!(r.code, 0);
    assert!(r.stderr.contains("*.generated.*"), "{}", r.stderr);
    let r = nv_repo(&["pub", "check-pubignore", s(d.path())], None);
    assert_ne!(r.code, 0, "a missing .pubignore must fail");
}

#[test]
fn smoke_release_dry_run_covers_all_seven_channels() {
    let r = script("scripts/smoke-release.sh", &["--version", "0.1.0", "--channel", "all", "--dry-run"], &[]);
    assert_eq!(r.code, 0, "{}", r.stderr);
    for ch in ["crates", "npm", "swift", "maven", "pub", "cmake", "homebrew"] {
        assert!(r.stdout.contains(&format!("[channel: {ch}]")), "{ch}");
    }
    let text = get(&repo_root(), "scripts/smoke-release.sh");
    assert!(text.contains("print(SceneReader);"));
    assert!(!text.contains("NvSceneReader"));
    assert!(text.contains("-DNV_RUNTIME_SKIP_CARGO=ON"));
    assert!(text.contains(r#"sub(/^\*/, "", file)"#));
}

#[test]
fn publish_scripts_wait_for_final_layer_visibility() {
    let root = repo_root();
    let crates = get(&root, "scripts/publish-crates.sh");
    assert!(!crates.contains("[ $(( idx + 1 )) -lt \"$LAYER_COUNT\" ]"));
    assert!(crates.contains("wait_for_sparse_index \"$crate\" \"$VERSION\""));
    let npm = get(&root, "scripts/publish-npm.sh");
    let tail = &npm[npm.find("# Layer 2:").expect("Layer 2 marker")..];
    assert!(tail.contains("wait_for_npm_visibility"));
    for p in ["@nativeview/cli", "@nativeview/rn", "@nativeview/nitro-ui"] {
        assert!(tail.contains(&format!("\"{p}\"")), "{p}");
    }
    let pub_text = get(&root, "scripts/publish-pub.sh");
    // CI fails fast instead of blocking on an interactive login for a never-published package.
    assert!(pub_text.contains("[ \"${GITHUB_ACTIONS:-}\" = \"true\" ] && ! pub_package_exists \"$pkg_name\""));
    assert!(!pub_text.contains("[ \"$layer_num\" -lt 4 ]"));
    assert!(pub_text.contains("wait_for_pub_visibility \"$pkg_name\" \"$VERSION\""));
}
