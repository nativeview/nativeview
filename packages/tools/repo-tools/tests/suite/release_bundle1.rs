//! Homebrew formula, SwiftPM mirror, SDK packaging and installers.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;
use std::process::Command;

use crate::common::{get, nv_repo, put, repo_root, run_cmd, script, tmp, Run};
use nativeview_hash::sha256_hex;
use nativeview_repo_tools::release::swift_mirror::{
    target_specs, CNV_ABI_HEADERS, CNV_ABI_MODULE_HOST_HEADER, LIBRARY_PRODUCTS,
};
use regex::Regex;

fn has(bin: &str) -> bool {
    Command::new("sh").args(["-c", &format!("command -v {bin}")]).output().is_ok_and(|o| o.status.success())
}

fn s(p: &Path) -> &str {
    p.to_str().expect("utf8")
}

// ---------------------------------------------------------------- homebrew

fn checksums(dir: &Path, ext: &str, omit: &[&str]) -> std::path::PathBuf {
    let body: String = [
        ("aarch64-apple-darwin", 'a'),
        ("x86_64-apple-darwin", 'b'),
        ("aarch64-unknown-linux-gnu", 'c'),
        ("x86_64-unknown-linux-gnu", 'd'),
    ]
    .iter()
    .filter(|(t, _)| !omit.contains(t))
    .map(|(t, c)| format!("{}  nv-v0.1.0-{t}{ext}\n", c.to_string().repeat(64)))
    .collect();
    let p = dir.join("SHA256SUMS.txt");
    std::fs::write(&p, body).expect("write");
    p
}

fn homebrew(sums: &Path, out: &Path) -> Run {
    nv_repo(&["release", "homebrew", "--version", "0.1.0", "--checksums", s(sums), "--out", s(out)], None)
}

#[test]
fn homebrew_renders_all_four_platforms_and_is_idempotent() {
    let d = tmp();
    let sums = checksums(d.path(), ".tar.xz", &[]);
    let out = d.path().join("Formula/nativeview.rb");
    let r1 = homebrew(&sums, &out);
    assert_eq!(r1.code, 0, "{}", r1.stderr);
    let c1 = std::fs::read_to_string(&out).expect("formula");
    assert!(c1.contains("class Nativeview < Formula"));
    assert!(c1.contains("version \"0.1.0\""));
    assert!(c1.contains("license any_of: [\"MIT\", \"Apache-2.0\"]"));
    for (t, c) in [
        ("aarch64-apple-darwin", "a"),
        ("x86_64-apple-darwin", "b"),
        ("aarch64-unknown-linux-gnu", "c"),
        ("x86_64-unknown-linux-gnu", "d"),
    ] {
        assert!(c1.contains(&format!("nv-v0.1.0-{t}.tar.xz")));
        assert!(c1.contains(&format!("sha256 \"{}\"", c.repeat(64))));
    }
    assert!(c1.contains("bin.install \"nv\""));
    let r2 = homebrew(&sums, &out);
    assert_eq!(r2.code, 0, "{}", r2.stderr);
    assert!(r2.stdout.contains("up-to-date"), "{}", r2.stdout);
    assert_eq!(std::fs::read_to_string(&out).expect("formula"), c1);
}

#[test]
fn homebrew_accepts_tar_gz_archives() {
    let d = tmp();
    let out = d.path().join("Formula/nativeview.rb");
    let r = homebrew(&checksums(d.path(), ".tar.gz", &[]), &out);
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert!(std::fs::read_to_string(&out).expect("formula").contains("nv-v0.1.0-aarch64-apple-darwin.tar.gz"));
}

#[test]
fn homebrew_fails_loudly_when_checksum_missing() {
    let d = tmp();
    let out = d.path().join("Formula/nativeview.rb");
    let r = homebrew(&checksums(d.path(), ".tar.xz", &["aarch64-unknown-linux-gnu"]), &out);
    assert_ne!(r.code, 0);
    assert!(r.stderr.contains("aarch64-unknown-linux-gnu"), "{}", r.stderr);
    assert!(!out.exists());
}

// ---------------------------------------------------------------- swift mirror

/// Synthetic monorepo with every source tree and generated header the expanded SwiftPM mirror stages.
fn mock_swift_repo(root: &Path) {
    for h in CNV_ABI_HEADERS {
        put(root, &format!("packages/core/host-cxx/include/nv/generated/{h}"), "#pragma once\n#define NV_ABI_VERSION 1\n");
    }
    put(root, &format!("packages/core/host-cxx/include/{CNV_ABI_MODULE_HOST_HEADER}"), "#pragma once\n");
    for spec in target_specs() {
        if let Some(c) = &spec.c_headers {
            for h in c.headers.iter().chain(c.extra_modules.iter().flat_map(|m| m.headers.iter())) {
                put(root, &format!("{}/{h}", c.include_rel), "#pragma once\n#define NV_STUB 1u\n");
            }
            continue;
        }
        if !spec.source_entries.is_empty() {
            for rel in &spec.source_entries {
                if rel.ends_with(".mm") || rel.ends_with(".h") {
                    put(root, &format!("{}/{rel}", spec.source_rel), "// stub\n");
                } else if *rel == "include" {
                    put(root, &format!("{}/include/stub.h", spec.source_rel), "#pragma once\n");
                } else {
                    put(root, &format!("{}/{rel}/stub.mm", spec.source_rel), "// stub\n");
                }
            }
        } else if spec.public_headers_path.is_some() {
            put(root, &format!("{}/include/stub.h", spec.source_rel), "#pragma once\n");
            put(root, &format!("{}/stub.m", spec.source_rel), "#include \"stub.h\"\n");
        } else {
            put(root, &format!("{}/Stub.swift", spec.source_rel), "public enum Stub {}\n");
        }
        for (from, _, _) in &spec.extra_include_copy {
            put(root, &format!("{from}/stub.h"), "#pragma once\n");
        }
    }
    put(
        root,
        "packages/modules/linking/apple/Sources/NativeViewLinkingApple/LinkingHybridSpec.generated.swift",
        "public let nvLinkingServiceId: UInt32 = 0x0013\n",
    );
    put(root, "LICENSE.md", "MIT License\n");
}

fn transitive_deps(targets: &[serde_json::Value], start: &str) -> BTreeSet<String> {
    let by_name: BTreeMap<&str, Vec<&str>> = targets
        .iter()
        .filter_map(|t| {
            let name = t["name"].as_str()?;
            let deps = t["dependencies"]
                .as_array()
                .map(|a| a.iter().filter_map(|d| d["byName"][0].as_str()).collect())
                .unwrap_or_default();
            Some((name, deps))
        })
        .collect();
    let mut visited = BTreeSet::new();
    let mut stack = vec![start];
    while let Some(cur) = stack.pop() {
        for &dep in by_name.get(cur).into_iter().flatten() {
            if visited.insert(dep.to_string()) {
                stack.push(dep);
            }
        }
    }
    visited
}

const XCF_URL: &str = "https://github.com/nativeview/nativeview/releases/download/v0.1.0/NvRuntime.xcframework.zip";

fn swift_mirror(repo: &Path, out: &Path, version: &str, source: &[&str]) -> Run {
    let mut a = vec!["release", "swift-mirror", "--version", version, "--repo-root", s(repo), "--out", s(out)];
    a.extend_from_slice(source);
    nv_repo(&a, None)
}

fn modulemaps(dir: &Path, acc: &mut Vec<String>) {
    for e in std::fs::read_dir(dir).expect("dir").flatten() {
        let p = e.path();
        if p.is_dir() {
            modulemaps(&p, acc);
        } else if p.file_name().is_some_and(|n| n == "module.modulemap") {
            acc.push(std::fs::read_to_string(&p).expect("mm"));
        }
    }
}

#[test]
fn swift_mirror_with_explicit_url_and_checksum() {
    let d = tmp();
    let repo = d.path().join("repo");
    mock_swift_repo(&repo);
    let out = d.path().join("swift-mirror");
    let checksum = "e".repeat(64);
    let r = swift_mirror(&repo, &out, "0.1.0", &["--xcframework-url", XCF_URL, "--xcframework-checksum", &checksum]);
    assert_eq!(r.code, 0, "{}", r.stderr);

    let pkg = get(&out, "Package.swift");
    assert!(pkg.starts_with("// swift-tools-version: 6.0\n"));
    assert!(pkg.contains("platforms: [.iOS(.v16), .macOS(.v13)]"));
    assert!(!pkg.contains(".unsafeFlags("));
    let products: Vec<&str> = Regex::new(r#"\.library\(name:\s*"([^"]+)""#)
        .expect("re")
        .captures_iter(&pkg)
        .filter_map(|c| c.get(1).map(|m| m.as_str()))
        .collect();
    assert_eq!(products, LIBRARY_PRODUCTS);
    assert!(out.join("Sources/CameraHybridAbi/include/nv/camera/nv_camera_policy.generated.h").is_file());
    assert!(out.join("Sources/DesktopMenuHybridAbi/include/nv/desktop_menu/nv_desktop_menu_core_abi.generated.h").is_file());
    assert!(get(&out, "Sources/CameraHybridAbi/include/module.modulemap").contains("module CameraPolicyAbi"));
    assert!(get(&out, "Sources/NotificationsHybridAbi/include/module.modulemap").contains("module NotificationsPolicy"));

    assert_eq!(pkg.matches(".binaryTarget(").count(), 1);
    assert!(pkg.contains("name: \"NvRuntime\""));
    assert!(pkg.contains(&format!("url: \"{XCF_URL}\"")));
    assert!(pkg.contains(&format!("checksum: \"{checksum}\"")));

    let mm = get(&out, "Sources/CNvAbi/include/module.modulemap");
    assert!(mm.contains("module CNvAbi [system]"));
    for h in CNV_ABI_HEADERS {
        assert!(mm.contains(h));
        assert!(out.join("Sources/CNvAbi/include/nv/generated").join(h).is_file());
    }
    assert!(mm.contains(CNV_ABI_MODULE_HOST_HEADER));
    let mut maps = Vec::new();
    modulemaps(&out, &mut maps);
    let cnv = Regex::new(r"(?m)^\s*module\s+CNvAbi\b").expect("re");
    assert_eq!(maps.iter().filter(|m| cnv.is_match(m)).count(), 1);

    for included in [
        "NativeViewCanvasApple",
        "NativeViewVideoApple",
        "NativeViewWebViewApple",
        "NativeViewGlassApple",
        "NativeViewLottieApple",
        "NativeViewI18nDirect",
        "NativeViewAppleSurface",
        "NativeViewWidgetsChronoExperimentalApple",
    ] {
        assert!(products.contains(&included), "expected {included} in staged products");
    }
    assert!(out.join("Sources/NativeViewLinkingApple/LinkingHybridSpec.generated.swift").is_file());
    assert!(out.join("README.md").is_file());
    assert!(out.join("LICENSE").is_file());

    if has("swift") {
        let mut cmd = Command::new("swift");
        cmd.args(["package", "dump-package"]).current_dir(&out);
        let dump = run_cmd(cmd, None);
        assert_eq!(dump.code, 0, "{}", dump.stderr);
        let v: serde_json::Value = serde_json::from_str(&dump.stdout).expect("dump json");
        let dumped: Vec<&str> = v["products"].as_array().expect("products").iter().filter_map(|p| p["name"].as_str()).collect();
        assert_eq!(dumped, LIBRARY_PRODUCTS);
        let targets = v["targets"].as_array().expect("targets");
        let binaries: Vec<(&str, &str)> = targets
            .iter()
            .filter(|t| t["type"] == "binary")
            .filter_map(|t| Some((t["name"].as_str()?, t["checksum"].as_str()?)))
            .collect();
        assert_eq!(binaries, [("NvRuntime", checksum.as_str())]);
        let provider_deps = transitive_deps(targets, "NativeViewWidgetsProviderApple");
        assert!(provider_deps.contains("NativeViewLinkingTables"));
        for banned in ["NativeViewLinkingApple", "NativeViewWidgetsHostApple", "NvRuntime"] {
            assert!(!provider_deps.contains(banned), "provider transitively depends on {banned}");
        }
        let ext_deps = transitive_deps(targets, "NativeViewNotificationsExtensionApple");
        assert!(!ext_deps.contains("NvRuntime"), "notifications extension transitively depends on NvRuntime");
    }
}

#[test]
fn swift_mirror_covers_every_non_example_package_swift_library_in_repo() {
    let root = repo_root();
    let lib_re = Regex::new(r#"\.library\([^)]*name:\s*"([^"]+)""#).expect("re");
    let staged: BTreeSet<&str> = LIBRARY_PRODUCTS.iter().copied().collect();
    let mut stack = vec![root.join("packages")];
    let mut discovered = BTreeSet::new();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read_dir").flatten() {
            let p = entry.path();
            if p.is_dir() {
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if matches!(name, "examples" | "example" | "showcase-kit" | "test-support" | "templates" | ".build" | ".swiftpm") {
                    continue;
                }
                stack.push(p);
            } else if p.file_name().is_some_and(|n| n == "Package.swift") {
                let txt = std::fs::read_to_string(&p).expect("Package.swift");
                for cap in lib_re.captures_iter(&txt) {
                    discovered.insert(cap[1].to_string());
                }
            }
        }
    }
    let missing: Vec<&String> = discovered.iter().filter(|p| !staged.contains(p.as_str())).collect();
    assert!(missing.is_empty(), "Package.swift library products missing from swift_mirror::LIBRARY_PRODUCTS: {missing:?}");
}

#[test]
fn swift_mirror_with_xcframework_zip_auto_checksum_and_url() {
    let d = tmp();
    let repo = d.path().join("repo");
    mock_swift_repo(&repo);
    let zip = d.path().join("NvRuntime.xcframework.zip");
    let payload = b"deterministic-xcframework-zip-bytes";
    std::fs::write(&zip, payload).expect("zip");
    let out = d.path().join("swift-mirror-zip");
    let r = swift_mirror(&repo, &out, "0.2.0", &["--xcframework-zip", s(&zip)]);
    assert_eq!(r.code, 0, "{}", r.stderr);
    let pkg = get(&out, "Package.swift");
    assert!(pkg.contains("url: \"https://github.com/nativeview/nativeview/releases/download/v0.2.0/NvRuntime.xcframework.zip\""));
    assert!(pkg.contains(&format!("checksum: \"{}\"", sha256_hex(payload))));
}

#[test]
fn swift_mirror_fails_loudly_on_missing_required_hybrid_or_m6_targets() {
    let d = tmp();
    let repo = d.path().join("repo");
    mock_swift_repo(&repo);
    let sum = "a".repeat(64);
    let src = ["--xcframework-url", XCF_URL, "--xcframework-checksum", sum.as_str()];
    let cam = repo.join("packages/modules/camera/cxx/include/nv/camera/nv_camera_policy.generated.h");
    let scene = repo.join("packages/modules/widgets/include/nv/widgets/scene.h");

    std::fs::remove_file(&cam).expect("rm");
    let r1 = swift_mirror(&repo, &d.path().join("o1"), "0.1.0", &src);
    assert_ne!(r1.code, 0);
    assert!(r1.stderr.contains("nv_camera_policy.generated.h"), "{}", r1.stderr);

    std::fs::write(&cam, "#pragma once\n").expect("restore");
    std::fs::remove_file(&scene).expect("rm");
    let r2 = swift_mirror(&repo, &d.path().join("o2"), "0.1.0", &src);
    assert_ne!(r2.code, 0);
    assert!(r2.stderr.contains("CNvWidgetsScene"), "{}", r2.stderr);

    std::fs::write(&scene, "#pragma once\n").expect("restore");
    std::fs::remove_dir_all(repo.join("packages/modules/image/watchos/Sources/NativeViewImageWatchOS")).expect("rm");
    let r3 = swift_mirror(&repo, &d.path().join("o3"), "0.1.0", &src);
    assert_ne!(r3.code, 0);
    assert!(r3.stderr.contains("NativeViewImageWatchOS"), "{}", r3.stderr);
}

// ---------------------------------------------------------------- package-sdk + installers

/// Every entry of a `.tar.gz` (name -> bytes).
fn tar_gz_entries(path: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    let f = std::fs::File::open(path).expect("open tar.gz");
    let mut ar = tar::Archive::new(flate2::read::GzDecoder::new(f));
    let mut out = std::collections::BTreeMap::new();
    for e in ar.entries().expect("entries") {
        let mut e = e.expect("entry");
        let name = e.path().expect("path").to_string_lossy().trim_end_matches('/').to_string();
        let mut buf = Vec::new();
        e.read_to_end(&mut buf).expect("read entry");
        out.insert(name, buf);
    }
    out
}

const SDK_SHIPPED_MODULES: [&str; 10] = [
    "clipboard",
    "canvas",
    "video",
    "webview",
    "blur",
    "storage",
    "web-element",
    "layout-yoga",
    "proto-l0",
    "proto-l1",
];
const SDK_EXCLUDED_MODULES: [&str; 2] = ["deferred-mod", "audio"];

fn sample_progress_json() -> String {
    let mut modules = Vec::new();
    for (id, level, disp) in [
        ("blur", "L2", "keep-and-wire"),
        ("canvas", "L2", "keep-and-harden"),
        ("clipboard", "L2", "keep-and-harden"),
        ("deferred-mod", "L2", "defer"),
        ("layout-yoga", "L2", "keep"),
        ("proto-l0", "L0", "implement"),
        ("proto-l1", "L1", "keep-and-harden"),
        ("storage", "L3", "keep"),
        ("video", "L2", "keep-and-harden"),
        ("web-element", "L3", "keep"),
        ("webview", "L2", "keep-and-harden"),
    ] {
        modules.push(serde_json::json!({
            "id": id,
            "category": "system",
            "level": level,
            "direct_spec": false,
            "leaves": {},
            "disposition": disp,
            "summary": format!("{id} summary"),
        }));
    }
    let doc = serde_json::json!({
        "schema_version": 1,
        "updated": "2026-12-09",
        "rubric": {
            "L0": { "name": "L0", "definition": "stub" },
            "L1": { "name": "L1", "definition": "proto" },
            "L2": { "name": "L2", "definition": "core" },
            "L3": { "name": "L3", "definition": "prod" },
            "L4": { "name": "L4", "definition": "gold" }
        },
        "areas": {
            "core": [],
            "backends": [],
            "framework": [],
            "modules": modules,
            "tools": [],
            "hosts": [],
            "examples": []
        },
        "deferred_modules": [
            { "id": "audio", "reason": "Deleted L0 stub" }
        ],
        "ui_maturity": { "tiers": [], "traps": [] }
    });
    serde_json::to_string_pretty(&doc).expect("serialize progress json")
}

fn sdk_repo(root: &Path) {
    put(root, "cxx/cmake/nativeviewConfig.cmake", "# config\n");
    put(root, "packages/core/host-cxx/include/nv/generated/nv_abi.generated.h", "#pragma once\n");
    put(root, "packages/core/abi/src/runtime/mod.rs", "    pub const NV_RUNTIME_ABI_VERSION: u32 = 16;\n");
    put(root, "docs/progress.json", sample_progress_json());
}

fn package_sdk(args: &[&str], env: &[(&str, &str)]) -> Run {
    script("scripts/package-sdk.sh", args, env)
}

#[test]
fn package_sdk_skip_codegen_layout_exclusions_and_determinism() {
    if !has("zstd") {
        nativeview_test_support::skip("zstd", "zstd not installed");
        return;
    }
    let d = tmp();
    let repo = d.path().join("sdk-repo");
    sdk_repo(&repo);
    put(&repo, "hosts/macos-shell/CMakeLists.txt", "# macos\n");
    put(&repo, "hosts/skia-shell/Cargo.toml", "# excluded\n");
    put(&repo, "packages/backends/qt/CMakeLists.txt", "# qt\n");
    put(&repo, "packages/modules/clipboard/cxx/clip.generated.h", "#pragma once\n");
    put(&repo, "packages/modules/clipboard/e2e/skip.txt", "excluded\n");
    for shipped in SDK_SHIPPED_MODULES {
        put(&repo, &format!("packages/modules/{shipped}/shipped.txt"), "shipped\n");
    }
    for excluded in SDK_EXCLUDED_MODULES {
        put(&repo, &format!("packages/modules/{excluded}/excluded.txt"), "excluded\n");
    }
    let (o1, o2) = (d.path().join("sdk-out-1"), d.path().join("sdk-out-2"));
    for o in [&o1, &o2] {
        let r = package_sdk(
            &["--version", "0.1.0", "--out", s(o), "--repo-root", s(&repo), "--skip-codegen", "--git-sha", "0123456789abcdef"],
            &[],
        );
        assert_eq!(r.code, 0, "{}", r.all());
    }
    let gz = o1.join("nativeview-sdk-v0.1.0.tar.gz");
    assert!(gz.is_file() && o1.join("nativeview-sdk-v0.1.0.tar.zst").is_file());
    for side in ["nativeview-sdk-v0.1.0.tar.gz.sha256", "nativeview-sdk-v0.1.0.tar.zst.sha256"] {
        assert_eq!(get(&o1, side), get(&o2, side), "{side} not deterministic");
    }
    let entries = tar_gz_entries(&gz);
    assert!(entries.contains_key("nativeview-sdk-v0.1.0/sdk-manifest.json"));
    assert!(entries.contains_key("nativeview-sdk-v0.1.0/generated-files.sha256"));
    assert!(!entries.contains_key("nativeview-sdk-v0.1.0/hosts/skia-shell/Cargo.toml"));
    assert!(!entries.keys().any(|n| n.contains("/e2e/")));
    for shipped in SDK_SHIPPED_MODULES {
        assert!(
            entries.contains_key(&format!("nativeview-sdk-v0.1.0/packages/modules/{shipped}/shipped.txt")),
            "non-deferred module {shipped} must be staged"
        );
    }
    for excluded in SDK_EXCLUDED_MODULES {
        assert!(
            !entries.keys().any(|n| n.contains(&format!("packages/modules/{excluded}/"))),
            "deferred module {excluded} must be excluded"
        );
    }
    let m: serde_json::Value =
        serde_json::from_slice(&entries["nativeview-sdk-v0.1.0/sdk-manifest.json"]).expect("manifest");
    assert_eq!(m["schema_version"], 1);
    assert_eq!(m["version"], "0.1.0");
    assert_eq!(m["abi_version"], 16);
    assert_eq!(m["prebuilt_codegen"], true);
    assert_eq!(m["cmake_config"], "CMakeLists.txt");
    assert_eq!(m["generated_sha256_file"], "generated-files.sha256");
    assert_eq!(m["generated_files_manifest"], "generated-files.sha256");
}

#[test]
fn sdk_stage_fails_clearly_on_missing_or_corrupt_progress_json() {
    let d = tmp();
    let repo = d.path().join("sdk-bad-progress");
    sdk_repo(&repo);
    let stage = d.path().join("stage-missing");

    // 1. Missing docs/progress.json fails clearly.
    std::fs::remove_file(repo.join("docs/progress.json")).expect("rm progress.json");
    let r_missing = nv_repo(
        &[
            "release", "sdk-stage",
            "--repo-root", s(&repo),
            "--stage", s(&stage),
            "--version", "0.1.0",
            "--git-sha", "0123456789abcdef",
        ],
        None,
    );
    assert_ne!(r_missing.code, 0);
    assert!(
        r_missing.stderr.contains("docs/progress.json"),
        "expected missing docs/progress.json error, got: {}",
        r_missing.stderr
    );

    // 2. Corrupt docs/progress.json fails clearly.
    put(&repo, "docs/progress.json", "{ not valid json");
    let r_corrupt = nv_repo(
        &[
            "release", "sdk-stage",
            "--repo-root", s(&repo),
            "--stage", s(&d.path().join("stage-corrupt")),
            "--version", "0.1.0",
            "--git-sha", "0123456789abcdef",
        ],
        None,
    );
    assert_ne!(r_corrupt.code, 0);
    assert!(
        r_corrupt.stderr.contains("docs/progress.json"),
        "expected corrupt docs/progress.json error, got: {}",
        r_corrupt.stderr
    );

    // 3. Unlisted directory under packages/modules/ fails clearly instead of silently shipping.
    put(&repo, "docs/progress.json", sample_progress_json());
    put(&repo, "packages/modules/clipboard/shipped.txt", "shipped\n");
    put(&repo, "packages/modules/untracked-mystery/leak.txt", "must not ship\n");
    let unlisted_stage = d.path().join("stage-unlisted");
    let r_unlisted = nv_repo(
        &[
            "release", "sdk-stage",
            "--repo-root", s(&repo),
            "--stage", s(&unlisted_stage),
            "--version", "0.1.0",
            "--git-sha", "0123456789abcdef",
        ],
        None,
    );
    assert_ne!(r_unlisted.code, 0);
    assert!(
        r_unlisted.stderr.contains("untracked-mystery") && r_unlisted.stderr.contains("docs/progress.json"),
        "expected unlisted module error mentioning untracked-mystery and docs/progress.json, got: {}",
        r_unlisted.stderr
    );
    assert!(
        !unlisted_stage.join("packages/modules/untracked-mystery").exists(),
        "unlisted module must not be staged"
    );
}

#[test]
fn package_sdk_artifacts_dir_hashes_and_missing_failure() {
    if !has("zstd") {
        nativeview_test_support::skip("zstd", "zstd not installed");
        return;
    }
    let d = tmp();
    let repo = d.path().join("sdk-art-repo");
    sdk_repo(&repo);
    let v = "0.1.0";
    let files = [
        "NvRuntime.xcframework.zip".to_string(),
        format!("libnv_runtime-v{v}-aarch64-apple-darwin.tar.zst"),
        format!("libnv_runtime-v{v}-x86_64-apple-darwin.tar.zst"),
        format!("libnv_runtime-v{v}-x86_64-unknown-linux-gnu.tar.zst"),
        format!("libnv_runtime-v{v}-aarch64-unknown-linux-gnu.tar.zst"),
        format!("libnv_runtime-v{v}-x86_64-pc-windows-msvc.zip"),
        format!("libnv_runtime-v{v}-android-all.tar.zst"),
        format!("nv_accessibility_windows-v{v}-x86_64-pc-windows-msvc.zip"),
        format!("nv-skia-shell-v{v}-aarch64-apple-darwin.tar.zst"),
        format!("nv-skia-shell-v{v}-x86_64-apple-darwin.tar.zst"),
        format!("nv-skia-shell-v{v}-x86_64-unknown-linux-gnu.tar.zst"),
        format!("nv-skia-shell-v{v}-aarch64-unknown-linux-gnu.tar.zst"),
        format!("nv-skia-shell-v{v}-x86_64-pc-windows-msvc.zip"),
    ];
    let art = d.path().join("prebuilt-inputs");
    let mut hashes = std::collections::BTreeMap::new();
    for f in &files {
        let payload = format!("artifact:{f}");
        put(&art, f, &payload);
        hashes.insert(f.clone(), sha256_hex(payload.as_bytes()));
    }
    // A non-artifact sidecar is ignored.
    put(&art, "NvRuntime.xcframework.zip.sha256", "ignored\n");

    let ok = d.path().join("sdk-art-ok");
    let r = package_sdk(
        &["--version", v, "--out", s(&ok), "--repo-root", s(&repo), "--skip-codegen", "--git-sha", "deadbeef", "--artifacts-dir", s(&art)],
        &[],
    );
    assert_eq!(r.code, 0, "{}", r.all());
    let entries = tar_gz_entries(&ok.join(format!("nativeview-sdk-v{v}.tar.gz")));
    let m: serde_json::Value =
        serde_json::from_slice(&entries[&format!("nativeview-sdk-v{v}/sdk-manifest.json")]).expect("manifest");
    let a = &m["artifacts"];
    assert_eq!(a["xcframework"]["sha256"], hashes["NvRuntime.xcframework.zip"]);
    assert_eq!(a["runtime"]["android-all"]["sha256"], hashes[&format!("libnv_runtime-v{v}-android-all.tar.zst")]);
    assert_eq!(
        a["win_a11y"]["x86_64-pc-windows-msvc"]["sha256"],
        hashes[&format!("nv_accessibility_windows-v{v}-x86_64-pc-windows-msvc.zip")]
    );
    assert_eq!(
        a["skia_shell"]["aarch64-apple-darwin"]["sha256"],
        hashes[&format!("nv-skia-shell-v{v}-aarch64-apple-darwin.tar.zst")]
    );

    // One missing artifact fails loudly when NV_RELEASE_ARTIFACTS_DIR is set.
    let missing = format!("nv-skia-shell-v{v}-x86_64-pc-windows-msvc.zip");
    std::fs::remove_file(art.join(&missing)).expect("rm");
    let bad = d.path().join("sdk-art-bad");
    let r = package_sdk(
        &["--version", v, "--out", s(&bad), "--repo-root", s(&repo), "--skip-codegen", "--git-sha", "deadbeef"],
        &[("NV_RELEASE_ARTIFACTS_DIR", s(&art))],
    );
    assert_ne!(r.code, 0);
    assert!(r.stderr.contains(&missing), "{}", r.stderr);
}

fn host_triple() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some("aarch64-apple-darwin"),
        ("macos", "x86_64") => Some("x86_64-apple-darwin"),
        ("linux", "x86_64") => Some("x86_64-unknown-linux-gnu"),
        ("linux", "aarch64") => Some("aarch64-unknown-linux-gnu"),
        _ => None,
    }
}

#[test]
fn installer_local_file_install_and_checksum_failure() {
    let Some(triple) = host_triple() else {
        nativeview_test_support::skip(
            "posix_installer",
            "unsupported host platform for installer test",
        );
        return;
    };
    let d = tmp();
    let rel_dir = d.path().join("releases/v0.1.0");
    let archive_name = format!("nv-v0.1.0-{triple}.tar.gz");
    let archive = rel_dir.join(&archive_name);
    std::fs::create_dir_all(&rel_dir).expect("mkdir");
    {
        let gz = flate2::write::GzEncoder::new(std::fs::File::create(&archive).expect("create"), flate2::Compression::default());
        let mut b = tar::Builder::new(gz);
        let body = b"#!/bin/sh\necho nv 0.1.0\n";
        let mut h = tar::Header::new_gnu();
        h.set_size(body.len() as u64);
        h.set_mode(0o755);
        h.set_cksum();
        b.append_data(&mut h, "nv", &body[..]).expect("append");
        b.into_inner().expect("tar").finish().expect("gz");
    }
    let good = sha256_hex(&std::fs::read(&archive).expect("read"));
    put(&rel_dir, "SHA256SUMS.txt", format!("{good}  {archive_name}\n"));
    let base = format!("file://{}", s(&d.path().join("releases")));
    let bin = d.path().join("bin");
    let r = script("scripts/installers/install.sh", &["--version", "0.1.0", "--install-dir", s(&bin), "--base-url", &base], &[]);
    assert_eq!(r.code, 0, "{}", r.all());
    let out = run_cmd(Command::new(bin.join("nv")), None);
    assert_eq!(out.stdout.trim(), "nv 0.1.0");

    put(&rel_dir, "SHA256SUMS.txt", format!("{}  {archive_name}\n", "0".repeat(64)));
    let bad = script(
        "scripts/installers/install.sh",
        &["--version", "0.1.0", "--install-dir", s(&d.path().join("bin-bad")), "--base-url", &base],
        &[],
    );
    assert_ne!(bad.code, 0);
    assert!(bad.stderr.contains("SHA-256 verification failed"), "{}", bad.stderr);
}

#[test]
fn xcframework_uses_rustc_staticlib_and_installers_hardened() {
    let root = repo_root();
    let xcf = get(&root, "scripts/build-xcframework.sh");
    assert!(xcf.contains("cargo rustc --locked --release -p nativeview-runtime"));
    assert!(xcf.contains("--crate-type staticlib"));
    assert!(!xcf.contains("cargo build --release --locked -p nativeview-runtime"));

    // StrictMode-safe PATH splits.
    let ps1 = get(&root, "scripts/installers/install.ps1");
    assert!(ps1.contains("$entries = @($currentUserPath.Split(';')"));
    assert!(ps1.contains("$sessionEntries = @($env:Path.Split(';')"));

    // POSIX dash traps with explicit signal exit codes.
    let sh = get(&root, "scripts/installers/install.sh");
    assert!(sh.contains("trap cleanup EXIT"));
    assert!(sh.contains("trap 'cleanup; exit 130' INT"));
    assert!(sh.contains("trap 'cleanup; exit 143' TERM"));
    assert!(!sh.contains("trap cleanup EXIT INT TERM"));
}

#[test]
fn help_flags_succeed_on_all_cli_scripts() {
    for rel in ["scripts/package-sdk.sh", "scripts/build-xcframework.sh", "scripts/installers/install.sh"] {
        let r = script(rel, &["--help"], &[]);
        assert_eq!(r.code, 0, "{rel} --help failed: {}", r.stderr);
        assert!(r.stdout.contains("Usage:"), "{rel}");
    }
}
