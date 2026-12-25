//! npm publishing helpers for `scripts/publish-npm.sh`: packed-tarball hygiene and the staged
//! copies of the native kits (`@nativeview/rn`, `@nativeview/nitro-ui`) with their Apple host
//! sources and the stamped XCFramework checksum.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::LazyLock;

use flate2::read::GzDecoder;
use regex::{Captures, Regex};
use serde_json::Value;

use nativeview_hash::is_sha256_hex;

use super::RELEASE_BASE_URL;
use crate::util::{copy_tree, fail, io, read, sorted_dir, usage, walk_files, write, Fail, Res};

/// All 56 publishable on-disk `@nativeview/*` npm manifests (plus the 5 dynamically staged
/// `@nativeview/cli-*` platform binary packages = 61 npm packages total), ordered by publish
/// layer (Layer 0 -> Layer 1 -> Layer 2).
pub const ALL_NPM_MANIFESTS: &[&str] = &[
    // Layer 0
    "packages/core/host-ts/package.json",
    // Layer 1: web kit + framework JS packages + module JS/TS packages
    "hosts/web-kit/package.json",
    "packages/framework/i18n/js/package.json",
    "packages/framework/math/js/package.json",
    "packages/framework/mdx/js/package.json",
    "packages/framework/query/js/package.json",
    "packages/framework/router/js/package.json",
    "packages/framework/sync/js/package.json",
    "packages/framework/vault/js/package.json",
    "packages/modules/ai/js/package.json",
    "packages/modules/app-scene/js/package.json",
    "packages/modules/assets/js/package.json",
    "packages/modules/camera/js/package.json",
    "packages/modules/canvas/js/package.json",
    "packages/modules/charts/js/package.json",
    "packages/modules/clipboard/js/package.json",
    "packages/modules/color-picker/ts/package.json",
    "packages/modules/date-text/js/package.json",
    "packages/modules/desktop-menu/js/package.json",
    "packages/modules/document-extract/js/package.json",
    "packages/modules/filesystem/js/package.json",
    "packages/modules/gauge/js/package.json",
    "packages/modules/gestures/js/package.json",
    "packages/modules/glass/js/package.json",
    "packages/modules/gpu-canvas/js/package.json",
    "packages/modules/graph-layout/js/package.json",
    "packages/modules/haptics/js/package.json",
    "packages/modules/http/js/package.json",
    "packages/modules/icons/js/package.json",
    "packages/modules/image/js/package.json",
    "packages/modules/linking/js/package.json",
    "packages/modules/lottie/js/package.json",
    "packages/modules/media-fit/js/package.json",
    "packages/modules/media-picker/js/package.json",
    "packages/modules/motion/js/package.json",
    "packages/modules/notifications/js/package.json",
    "packages/modules/particles/js/package.json",
    "packages/modules/secure-store/js/package.json",
    "packages/modules/segmented-control/ts/package.json",
    "packages/modules/shader/js/package.json",
    "packages/modules/share/js/package.json",
    "packages/modules/shortcuts/js/package.json",
    "packages/modules/splash/js/package.json",
    "packages/modules/stepper/ts/package.json",
    "packages/modules/storage/js/package.json",
    "packages/modules/svg/js/package.json",
    "packages/modules/system-env/js/package.json",
    "packages/modules/time-picker/ts/package.json",
    "packages/modules/tv/js/package.json",
    "packages/modules/video/js/package.json",
    "packages/modules/web-auth/js/package.json",
    "packages/modules/webview/js/package.json",
    "packages/modules/widgets/js/package.json",
    // Layer 2: CLI launcher + native mobile kits
    "packages/tools/cli-npm/package.json",
    "hosts/rn-kit/package.json",
    "hosts/nitro-ui-kit/package.json",
];

macro_rules! re {
    ($name:ident, $pat:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pat).expect(stringify!($name)));
    };
}

re!(ESCAPE, r#"(?:from\s+|import\s*\(|require\s*\(|export\s+[^'"]*from\s+|['"])\s*['"]?\.\./\.\./"#);
re!(LOCAL_DEV_IF, r"^\s*if\s*\([^{}]*\bnativeviewLocalDev\b[^{}]*\)\s*\{");
re!(ELSE_BRANCH, r"^\}\s*else\b");
re!(BINARY_TARGET_PATH, r#"(?m)^(\s*)\.binaryTarget\(\s*name:\s*"NvRuntime"\s*,\s*path:\s*"[^"]+"\s*\)"#);
re!(BINARY_TARGET_PATH_LEFT, r#"\.binaryTarget\(\s*name:\s*"NvRuntime"\s*,\s*path:"#);
re!(PODSPEC_SHA_CONST, r#"((?:NV_)?XCFRAMEWORK_SHA256|xcframework_sha256)(\s*=\s*["'])[^"']*(["'])"#);

const TEXT_EXTS: &[&str] = &[".js", ".mjs", ".cjs", ".ts", ".mts", ".cts", ".gradle", ".podspec", ".swift"];
const ESCAPE_CONTEXT: &[&str] = &["import", "export", "require", "packages/", "hosts/", "new File(", "file("];
const PLACEHOLDERS: &[&str] = &["<NV_XCFRAMEWORK_SHA256>", "<sha256-from-SHA256SUMS.txt>"];

fn tarball_files(tgz: &Path) -> Res<BTreeMap<String, Vec<u8>>> {
    let file = io(fs::File::open(tgz), tgz)?;
    let mut archive = tar::Archive::new(GzDecoder::new(file));
    let mut out = BTreeMap::new();
    for entry in io(archive.entries(), tgz)? {
        let mut entry = io(entry, tgz)?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let name = io(entry.path(), tgz)?.to_string_lossy().trim_start_matches(['.', '/']).to_string();
        let mut data = Vec::new();
        io(entry.read_to_end(&mut data), tgz)?;
        out.insert(name, data);
    }
    Ok(out)
}

/// Declared entry points (`main` / `module` / `types` / `typings`, every `exports` leaf, `bin`).
fn declared_paths(pkg: &Value) -> Vec<String> {
    fn leaves(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::String(s) => out.push(s.clone()),
            Value::Object(m) => m.values().for_each(|v| leaves(v, out)),
            _ => {}
        }
    }
    let mut out: Vec<String> =
        ["main", "module", "types", "typings"].iter().filter_map(|k| pkg.get(k)?.as_str().map(str::to_string)).collect();
    if let Some(e) = pkg.get("exports") {
        leaves(e, &mut out);
    }
    match pkg.get("bin") {
        Some(Value::String(s)) => out.push(s.clone()),
        Some(Value::Object(m)) => out.extend(m.values().filter_map(|v| v.as_str().map(str::to_string))),
        _ => {}
    }
    out
}

/// Lines of a `.gradle` file inside an `if (...nativeviewLocalDev...) { … }` block (up to its
/// closing brace or `} else`), where monorepo-relative paths are allowed.
fn gradle_local_dev_lines(text: &str) -> Vec<bool> {
    let mut guarded = Vec::new();
    let mut inside = false;
    let mut depth: i64 = 0;
    for line in text.lines() {
        let delta = line.matches('{').count() as i64 - line.matches('}').count() as i64;
        let stripped = line.trim();
        let mut g = false;
        if !inside && LOCAL_DEV_IF.is_match(line) {
            depth = delta;
            g = true;
            inside = depth > 0;
        } else if inside {
            depth += delta;
            if stripped.starts_with('}') && (depth <= 0 || ELSE_BRANCH.is_match(stripped)) {
                inside = false;
            } else {
                g = true;
                inside = depth > 0;
            }
        }
        if !inside {
            depth = 0;
        }
        guarded.push(g);
    }
    guarded
}

/// `../../` followed by anything but the scoped sibling `nitro-core` package.
fn escapes_other_than_nitro_core(line: &str) -> bool {
    line.match_indices("../../").any(|(i, m)| {
        let rest = &line[i + m.len()..];
        let sibling = rest.strip_prefix("nitro-core").is_some_and(|after| {
            !after.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_')
        });
        !sibling
    })
}

/// `npm verify-tarball`: a packed tarball is publishable, versioned, complete and free of monorepo
/// `../../` escapes and unstamped checksum placeholders.
pub fn verify_tarball(tgz: &Path, expected_version: &str, kind: &str) -> Res<()> {
    let files = tarball_files(tgz)?;
    let t = tgz.display();
    let Some(pkg_raw) = files.get("package/package.json") else {
        return fail(format!("{t}: missing package/package.json"));
    };
    let pkg: Value = serde_json::from_slice(pkg_raw).map_err(|e| Fail { code: 1, msg: format!("{t}: package.json: {e}") })?;
    let name = pkg.get("name").and_then(Value::as_str).unwrap_or("<unknown>");
    let id = format!("{name} ({t})");
    if pkg.get("private") == Some(&Value::Bool(true)) {
        return fail(format!("{id} has private=true"));
    }
    let actual = pkg.get("version").and_then(Value::as_str).unwrap_or("");
    if !expected_version.is_empty() && actual != expected_version {
        return fail(format!("{id} version mismatch: expected {expected_version}, got {actual}"));
    }
    let missing: Vec<String> = declared_paths(&pkg)
        .into_iter()
        .filter(|rel| {
            let norm = rel.trim_start_matches(['.', '/']);
            !norm.is_empty() && !norm.contains('*') && !files.contains_key(&format!("package/{norm}"))
        })
        .collect();
    if !missing.is_empty() {
        return fail(format!("{id} missing declared entrypoints in tarball: {missing:?}"));
    }
    match kind {
        "js" if !files.keys().any(|n| n.starts_with("package/dist/")) => {
            return fail(format!("{id} contains no dist/ build artifacts"));
        }
        "cli-bin" if !files.contains_key("package/bin/nv") && !files.contains_key("package/bin/nv.exe") => {
            return fail(format!("{id} missing bin/nv or bin/nv.exe"));
        }
        _ => {}
    }
    let mut escapes = Vec::new();
    let mut placeholders = Vec::new();
    for (file, data) in &files {
        if !TEXT_EXTS.iter().any(|e| file.ends_with(e)) {
            continue;
        }
        let text = String::from_utf8_lossy(data);
        let guarded = if file.ends_with(".gradle") { gradle_local_dev_lines(&text) } else { Vec::new() };
        for (i, line) in text.lines().enumerate() {
            let snippet = || format!("{file}:{}: {}", i + 1, line.trim().chars().take(120).collect::<String>());
            if PLACEHOLDERS.iter().any(|p| line.contains(p)) {
                placeholders.push(snippet());
            }
            if guarded.get(i).copied().unwrap_or(false) {
                continue;
            }
            if file == "package/Package.swift" && line.contains("../../nitro-core") && !escapes_other_than_nitro_core(line) {
                continue;
            }
            if ESCAPE.is_match(line) || (line.contains("../../") && ESCAPE_CONTEXT.iter().any(|t| line.contains(t))) {
                escapes.push(snippet());
            }
        }
    }
    let list = |v: &[String]| v.iter().take(20).map(|s| format!("\n  - {s}")).collect::<String>();
    if !placeholders.is_empty() {
        return fail(format!("{id} contains unstamped XCFramework checksum placeholder(s):{}", list(&placeholders)));
    }
    if !escapes.is_empty() {
        return fail(format!("{id} contains forbidden '../../' relative escape reference(s):{}", list(&escapes)));
    }
    println!("  [verified] {name}@{actual} ({} file(s) in tarball, 0 escape imports)", files.len());
    Ok(())
}

const KIT_EXCLUDED_DIRS: &[&str] =
    &["node_modules", ".git", ".nv-cache", "build", ".build", ".swiftpm", "nitrogen", "nv-host", "NvRuntime.xcframework", "jniLibs"];

fn copy_required(src: &Path, dst: &Path) -> Res<()> {
    if !src.is_file() {
        return fail(format!(
            "required Apple host staging file missing: {} (run `cargo xtask codegen abi` first)",
            src.display()
        ));
    }
    copy_tree(src, dst, &|_, _, _| false)
}

/// Copies the files under `src` that `keep` accepts, skipping any path through a `skip_dirs` dir.
fn copy_filtered(src: &Path, dst: &Path, keep: impl Fn(&str) -> bool, skip_dirs: &[&str]) -> Res<()> {
    if !src.is_dir() {
        return fail(format!("required Apple host staging directory missing: {}", src.display()));
    }
    for file in walk_files(src)? {
        let rel = file.strip_prefix(src).unwrap_or(&file);
        if rel.components().any(|c| skip_dirs.iter().any(|d| c.as_os_str() == *d)) {
            continue;
        }
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if keep(&name) {
            copy_tree(&file, &dst.join(rel), &|_, _, _| false)?;
        }
    }
    Ok(())
}

fn has_ext(name: &str, exts: &[&str]) -> bool {
    Path::new(name).extension().and_then(|e| e.to_str()).is_some_and(|e| exts.contains(&e))
}

/// Apple backend headers (name prefixes) that are AppKit-only, so never staged for iOS kits.
const MACOS_ONLY_APPLE_BACKEND_FILES: [&str; 3] =
    ["appkit_surface_view", "mac_label_field", "window_manager"];
/// Apple backend headers (`nv/apple/<name>`) the nitro kit publishes under `public-headers/nv/apple/`.
const PUBLIC_APPLE_BACKEND_HEADERS: [&str; 2] = ["component_view_base.h", "uikit_surface_view.h"];

/// `ios/nv-host`: the Apple backend, the iOS shell component view and the host-cxx (+ svg)
/// headers, mirroring `kit_runtime.rs` `stage_kit_apple_host` (no L1 canvas headers).
fn stage_apple_host(repo: &Path, kit: &Path, pkg_name: &str, nitro: bool) -> Res<()> {
    let host = kit.join("ios/nv-host");
    let _ = fs::remove_dir_all(&host);
    copy_filtered(
        &repo.join("packages/backends/apple"),
        &host.join("apple"),
        |n| {
            !MACOS_ONLY_APPLE_BACKEND_FILES.iter().any(|p| n.starts_with(p))
                && !(nitro && PUBLIC_APPLE_BACKEND_HEADERS.contains(&n))
                && has_ext(n, &["h", "hpp", "m", "mm"])
        },
        &["appkit", "Tests", "tests", ".build", "build"],
    )?;
    let cxx = repo.join("packages/core/host-cxx/include");
    if nitro {
        let public = host.join("public-headers");
        copy_required(&repo.join("hosts/ios-shell/RCTNvComponentView.h"), &public.join("RCTNvComponentView.h"))?;
        for h in PUBLIC_APPLE_BACKEND_HEADERS {
            copy_required(&repo.join("packages/backends/apple/include/nv/apple").join(h), &public.join("nv/apple").join(h))?;
        }
        copy_required(&repo.join("hosts/ios-shell/RCTNvComponentView.mm"), &host.join("ios-shell/RCTNvComponentView.mm"))?;
        for h in ["nv/host/api.h", "nv/generated/nv_abi.generated.h", "nv/generated/nv_runtime_abi.generated.h"] {
            copy_required(&cxx.join(h), &public.join(h))?;
        }
        write(&public.join("NativeViewAppleHost.h"), "#pragma once\n\n#import \"RCTNvComponentView.h\"\n")?;
        write(
            &public.join("module.modulemap"),
            "module NativeViewAppleHost {\n  umbrella header \"NativeViewAppleHost.h\"\n  export *\n}\n",
        )?;
        copy_filtered(
            &repo.join("packages/core/host-swift/Sources/NativeViewHost"),
            &host.join("host-swift"),
            |n| has_ext(n, &["swift"]),
            &[],
        )?;
    } else {
        for f in ["RCTNvComponentView.h", "RCTNvComponentView.mm"] {
            copy_required(&repo.join("hosts/ios-shell").join(f), &host.join("ios-shell").join(f))?;
        }
    }
    let include = host.join("include");
    copy_filtered(&cxx, &include, |n| has_ext(n, &["h", "hpp"]), &[])?;
    let svg = repo.join("packages/modules/svg/cxx/include");
    if svg.is_dir() {
        copy_filtered(&svg, &include, |n| has_ext(n, &["h", "hpp"]), &[])?;
    }
    for req in ["nv/generated/nv_abi.generated.h", "nv/generated/nv_runtime_abi.generated.h"] {
        if !include.join(req).is_file() {
            return fail(format!(
                "staged {pkg_name} missing materialized header ios/nv-host/include/{req} (run `cargo xtask codegen abi` first)"
            ));
        }
    }
    Ok(())
}

fn stamp_package_swift(path: &Path, url: &str, sha: &str) -> Res<()> {
    let text = read(path)?;
    let count = BINARY_TARGET_PATH.find_iter(&text).count();
    if count != 1 {
        return fail(format!(
            "expected exactly 1 .binaryTarget(name: \"NvRuntime\", path: ...) in {}, found {count}",
            path.display()
        ));
    }
    let stamped = BINARY_TARGET_PATH.replace(&text, |c: &Captures| {
        let i = &c[1];
        format!("{i}.binaryTarget(\n{i}  name: \"NvRuntime\",\n{i}  url: \"{url}\",\n{i}  checksum: \"{sha}\"\n{i})")
    });
    if stamped.contains("path: \"ios/NvRuntime.xcframework\"") || BINARY_TARGET_PATH_LEFT.is_match(&stamped) {
        return fail(format!("local NvRuntime path binaryTarget still remains in {} after stamping", path.display()));
    }
    write(path, stamped.as_bytes())
}

/// Stamps the checksum into every podspec that fetches the XCFramework.
fn stamp_podspecs(dir: &Path, version: &str, sha: &str) -> Res<()> {
    for podspec in sorted_dir(dir)?.into_iter().filter(|p| p.extension().is_some_and(|e| e == "podspec")) {
        let text = read(&podspec)?;
        let mut updated = text.replace("<NV_XCFRAMEWORK_SHA256>", sha);
        let mut stamped = updated != text;
        if PODSPEC_SHA_CONST.is_match(&updated) {
            updated = PODSPEC_SHA_CONST.replace_all(&updated, |c: &Captures| format!("{}{}{sha}{}", &c[1], &c[2], &c[3])).into_owned();
            stamped = true;
        }
        updated = updated.replace("<NV_RELEASE_VERSION>", version);
        if !stamped && updated.to_lowercase().contains("xcframework") {
            updated = format!("NV_XCFRAMEWORK_SHA256 = \"{sha}\"\n{updated}");
        }
        if updated != text {
            write(&podspec, updated)?;
        }
    }
    Ok(())
}

/// `npm stage-kit`: a publishable copy of a native kit in `dst` (the source tree stays untouched).
pub fn stage_kit(repo: &Path, pkg_name: &str, src: &Path, dst: &Path, version: &str, sha: &str) -> Res<()> {
    if !is_sha256_hex(sha) {
        return usage(format!("invalid NV_XCFRAMEWORK_SHA256 '{sha}' (expected 64 lowercase hex characters)"));
    }
    if dst.exists() {
        io(fs::remove_dir_all(dst), dst)?;
    }
    copy_tree(src, dst, &|rel, name, _| {
        KIT_EXCLUDED_DIRS.contains(&name) || (name == ".gitignore" && rel.components().count() == 1)
    })?;
    let nitro = pkg_name == "@nativeview/nitro-ui";
    stage_apple_host(repo, dst, pkg_name, nitro)?;
    let url = format!("{RELEASE_BASE_URL}/v{version}/NvRuntime.xcframework.zip");
    let swift = dst.join("Package.swift");
    if nitro && swift.is_file() {
        stamp_package_swift(&swift, &url, sha)?;
    }
    if pkg_name == "@nativeview/rn" {
        stamp_podspecs(dst, version, sha)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::ALL_NPM_MANIFESTS;
    use std::collections::BTreeSet;

    #[test]
    fn all_npm_manifests_unique_and_56_entries() {
        let unique: BTreeSet<&str> = ALL_NPM_MANIFESTS.iter().copied().collect();
        assert_eq!(unique.len(), ALL_NPM_MANIFESTS.len(), "duplicate entries in ALL_NPM_MANIFESTS");
        assert_eq!(ALL_NPM_MANIFESTS.len(), 56);
    }
}
