//! pub.dev publishing helpers for `scripts/publish-pub.sh`.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use crate::util::{copy_tree, fail, read, walk_files, Res};

static FORBIDDEN_IGNORE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:\*\*/)?(?:\*\.generated\.\*|\*\.generated\.dart|lib/.*generated.*|lib/src/generated/?)$")
        .expect("pubignore regex")
});
static FLUTTER_SDK_DEP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^\s+sdk:\s*flutter\b").expect("sdk regex"));
static ENV_FLUTTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s+flutter:\s*").expect("env regex"));

/// `pub check-pubignore`: a package's `.pubignore` must not drop generated Dart files outside
/// `test/` (they are gitignored, so pub would otherwise ship packages without them).
pub fn check_pubignore(pkg_dir: &Path) -> Res<()> {
    let path = pkg_dir.join(".pubignore");
    if !path.is_file() {
        return fail(format!(
            "missing .pubignore in {} (required so generated Dart files are shipped instead of gitignored)",
            pkg_dir.display()
        ));
    }
    let bad: Vec<String> = read(&path)?
        .lines()
        .enumerate()
        .map(|(i, l)| (i + 1, l.trim()))
        .filter(|(_, l)| !l.is_empty() && !l.starts_with(['#', '!']) && !l.starts_with("test/"))
        .filter(|(_, l)| FORBIDDEN_IGNORE.is_match(l) || l.contains(".generated."))
        .map(|(n, l)| format!("\n  - line {n}: {l}"))
        .collect();
    if !bad.is_empty() {
        return fail(format!("{} ignores generated Dart files outside test/:{}", path.display(), bad.concat()));
    }
    println!("OK: {}", path.display());
    Ok(())
}

/// `pub tool`: `flutter` for packages on the Flutter SDK (`sdk: flutter` or an
/// `environment: flutter:` constraint), else `dart`.
pub fn tool(pkg_dir: &Path) -> Res<&'static str> {
    let path = pkg_dir.join("pubspec.yaml");
    if !path.is_file() {
        return fail(format!("missing pubspec.yaml in {}", pkg_dir.display()));
    }
    let text = read(&path)?;
    if FLUTTER_SDK_DEP.is_match(&text) {
        return Ok("flutter");
    }
    let mut in_env = false;
    for raw in text.lines() {
        if !raw.starts_with([' ', '\t']) {
            in_env = raw.trim() == "environment:";
        } else if in_env && ENV_FLUTTER.is_match(raw) {
            return Ok("flutter");
        }
    }
    Ok("dart")
}

fn top_level(text: &str, key: &str) -> Option<String> {
    text.lines().filter(|l| !l.starts_with([' ', '\t', '#'])).find_map(|l| {
        let rest = l.trim().strip_prefix(key)?.strip_prefix(':')?;
        let value = rest.split_whitespace().next()?.split('#').next()?;
        Some(value.trim_matches(['\'', '"']).to_string()).filter(|v| !v.is_empty())
    })
}

/// `pub check-pubspec`: name and version match and the package is publishable.
pub fn check_pubspec(pkg_dir: &Path, name: &str, version: &str) -> Res<()> {
    let path = pkg_dir.join("pubspec.yaml");
    if !path.is_file() {
        return fail(format!("missing pubspec.yaml for {name} at {}", path.display()));
    }
    let text = read(&path)?;
    let p = path.display();
    let found = top_level(&text, "name").unwrap_or_default();
    if found != name {
        return fail(format!("{p}: expected name '{name}', found '{found}'"));
    }
    let found = top_level(&text, "version").unwrap_or_default();
    if found != version {
        return fail(format!("{p}: expected version '{version}', found '{found}'"));
    }
    if top_level(&text, "publish_to").as_deref() == Some("none") {
        return fail(format!("{p}: Wave 1 package must not set publish_to: none"));
    }
    Ok(())
}

/// `pub has-version`: the pub.dev package JSON (`/api/packages/<name>`) lists `version`.
pub fn has_version(package_json: &str, version: &str) -> bool {
    serde_json::from_str::<Value>(package_json).ok().is_some_and(|v| {
        v.get("versions")
            .and_then(Value::as_array)
            .is_some_and(|a| a.iter().any(|e| e.get("version").and_then(Value::as_str) == Some(version)))
    })
}

const CAMERA_HEADERS: &[(&str, &str)] = &[
    ("packages/modules/camera/cxx/include", "nv/camera/CameraHybridAbi.generated.h"),
    ("packages/modules/camera/cxx/include", "nv/camera/CameraHybridWire.generated.h"),
    ("packages/modules/camera/cxx/include", "nv/camera/nv_camera_policy.generated.h"),
    ("packages/core/host-cxx/include", "nv/generated/nv_abi.generated.h"),
    ("packages/core/host-cxx/include", "nv/generated/nv_wire_c11.generated.h"),
    ("packages/core/host-cxx/include", "nv/host/api.h"),
];

/// `pub stage-camera-vendor`: a self-contained copy of the Darwin camera core sources and the ABI
/// headers they include, for the `nativeview_camera_flutter` pod.
pub fn stage_camera_vendor(repo: &Path, vendor: &Path) -> Res<()> {
    let core = repo.join("packages/modules/camera/apple/Sources/NativeViewCameraAppleCore");
    if !core.is_dir() {
        return fail(format!("missing NativeViewCameraAppleCore sources at {}", core.display()));
    }
    for file in walk_files(&core)? {
        if file.extension().is_some_and(|e| e == "h" || e == "m") {
            let rel = file.strip_prefix(&core).unwrap_or(&file);
            copy_tree(&file, &vendor.join("core").join(rel), &|_, _, _| false)?;
        }
    }
    let mut missing = Vec::new();
    for (base, rel) in CAMERA_HEADERS {
        let src = repo.join(base).join(rel);
        if src.is_file() {
            copy_tree(&src, &vendor.join("include").join(rel), &|_, _, _| false)?;
        } else {
            missing.push(src.display().to_string());
        }
    }
    if !missing.is_empty() {
        return fail(format!(
            "missing required materialized camera/ABI header(s) for nativeview_camera_flutter \
             (run `cargo xtask codegen abi` first):\n  {}",
            missing.join("\n  ")
        ));
    }
    Ok(())
}
