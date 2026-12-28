//! pub.dev publishing helpers for `scripts/publish-pub.sh`.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use crate::util::{copy_tree, fail, read, walk_files, Res};

/// All 100 publishable Dart and Flutter package manifests in strict 5-layer topological order
/// (matching `scripts/publish-pub.sh`). Exported here so `manifests.rs` can wire it cleanly.
pub const ALL_PUB_MANIFESTS: &[&str] = &[
    // Layer 0 (2 packages: zero internal nativeview_* dependencies)
    "packages/core/host-dart/pubspec.yaml",
    "packages/modules/media-picker/flutter/pubspec.yaml",
    // Layer 1 (60 packages: Flutter backend + 59 pure-Dart framework & module packages)
    "packages/backends/flutter/pubspec.yaml",
    "packages/framework/i18n/dart/pubspec.yaml",
    "packages/framework/math/dart/pubspec.yaml",
    "packages/framework/mdx/dart/pubspec.yaml",
    "packages/framework/query/dart/pubspec.yaml",
    "packages/framework/router/dart/pubspec.yaml",
    "packages/framework/sync/dart/pubspec.yaml",
    "packages/framework/vault/dart/pubspec.yaml",
    "packages/modules/adaptive-paint/dart/pubspec.yaml",
    "packages/modules/ai/dart/pubspec.yaml",
    "packages/modules/app-scene/dart/pubspec.yaml",
    "packages/modules/assets/dart/pubspec.yaml",
    "packages/modules/button/dart/pubspec.yaml",
    "packages/modules/canvas/dart/pubspec.yaml",
    "packages/modules/charts/dart/pubspec.yaml",
    "packages/modules/checkbox/dart/pubspec.yaml",
    "packages/modules/clipboard/dart/pubspec.yaml",
    "packages/modules/color-picker/dart/pubspec.yaml",
    "packages/modules/context-menu/dart/pubspec.yaml",
    "packages/modules/date-picker/dart/pubspec.yaml",
    "packages/modules/date-text/dart/pubspec.yaml",
    "packages/modules/desktop-menu/dart/pubspec.yaml",
    "packages/modules/document-extract/dart/pubspec.yaml",
    "packages/modules/filesystem/dart/pubspec.yaml",
    "packages/modules/gauge/dart/pubspec.yaml",
    "packages/modules/gestures/dart/pubspec.yaml",
    "packages/modules/glass/dart/pubspec.yaml",
    "packages/modules/gpu-canvas/dart/pubspec.yaml",
    "packages/modules/graph-layout/dart/pubspec.yaml",
    "packages/modules/haptics/dart/pubspec.yaml",
    "packages/modules/http/dart/pubspec.yaml",
    "packages/modules/icons/dart/pubspec.yaml",
    "packages/modules/linking/dart/pubspec.yaml",
    "packages/modules/lottie/dart/pubspec.yaml",
    "packages/modules/media-fit/dart/pubspec.yaml",
    "packages/modules/media-picker/dart/pubspec.yaml",
    "packages/modules/motion/dart/pubspec.yaml",
    "packages/modules/native-component/dart/pubspec.yaml",
    "packages/modules/notifications/dart/pubspec.yaml",
    "packages/modules/particles/dart/pubspec.yaml",
    "packages/modules/progress/dart/pubspec.yaml",
    "packages/modules/secure-store/dart/pubspec.yaml",
    "packages/modules/segmented-control/dart/pubspec.yaml",
    "packages/modules/select/dart/pubspec.yaml",
    "packages/modules/shader/dart/pubspec.yaml",
    "packages/modules/share/dart/pubspec.yaml",
    "packages/modules/shortcuts/dart/pubspec.yaml",
    "packages/modules/slider/dart/pubspec.yaml",
    "packages/modules/splash/dart/pubspec.yaml",
    "packages/modules/stepper/dart/pubspec.yaml",
    "packages/modules/storage/dart/pubspec.yaml",
    "packages/modules/svg/dart/pubspec.yaml",
    "packages/modules/system-env/dart/pubspec.yaml",
    "packages/modules/text-input/dart/pubspec.yaml",
    "packages/modules/time-picker/dart/pubspec.yaml",
    "packages/modules/toggle/dart/pubspec.yaml",
    "packages/modules/tv/dart/pubspec.yaml",
    "packages/modules/web-auth/dart/pubspec.yaml",
    "packages/modules/webview/dart/pubspec.yaml",
    "packages/modules/widgets/dart/pubspec.yaml",
    // Layer 2 (4 packages: Flutter test-support + pure-Dart media modules depending on media-fit)
    "packages/tools/test-support/flutter/pubspec.yaml",
    "packages/modules/camera/dart/pubspec.yaml",
    "packages/modules/image/dart/pubspec.yaml",
    "packages/modules/video/dart/pubspec.yaml",
    // Layer 3 (33 packages: Flutter module leaves)
    "packages/modules/button/flutter/pubspec.yaml",
    "packages/modules/camera/flutter/pubspec.yaml",
    "packages/modules/canvas/flutter/pubspec.yaml",
    "packages/modules/charts/flutter/pubspec.yaml",
    "packages/modules/checkbox/flutter/pubspec.yaml",
    "packages/modules/clipboard/flutter/pubspec.yaml",
    "packages/modules/color-picker/flutter/pubspec.yaml",
    "packages/modules/context-menu/flutter/pubspec.yaml",
    "packages/modules/date-picker/flutter/pubspec.yaml",
    "packages/modules/date-text/flutter/pubspec.yaml",
    "packages/modules/gauge/flutter/pubspec.yaml",
    "packages/modules/glass/flutter/pubspec.yaml",
    "packages/modules/image/flutter/pubspec.yaml",
    "packages/modules/lottie/flutter/pubspec.yaml",
    "packages/modules/native-component/flutter/pubspec.yaml",
    "packages/modules/notifications/flutter/pubspec.yaml",
    "packages/modules/particles/flutter/pubspec.yaml",
    "packages/modules/progress/flutter/pubspec.yaml",
    "packages/modules/segmented-control/flutter/pubspec.yaml",
    "packages/modules/select/flutter/pubspec.yaml",
    "packages/modules/shader/flutter/pubspec.yaml",
    "packages/modules/share/flutter/pubspec.yaml",
    "packages/modules/slider/flutter/pubspec.yaml",
    "packages/modules/splash/flutter/pubspec.yaml",
    "packages/modules/stepper/flutter/pubspec.yaml",
    "packages/modules/svg/flutter/pubspec.yaml",
    "packages/modules/system-env/flutter/pubspec.yaml",
    "packages/modules/text-input/flutter/pubspec.yaml",
    "packages/modules/time-picker/flutter/pubspec.yaml",
    "packages/modules/toggle/flutter/pubspec.yaml",
    "packages/modules/video/flutter/pubspec.yaml",
    "packages/modules/web-auth/flutter/pubspec.yaml",
    "packages/modules/webview/flutter/pubspec.yaml",
    // Layer 4 (1 package: Flutter umbrella pack)
    "packages/packs/standard-flutter/pubspec.yaml",
];

/// All 7 Darwin CocoaPods podspecs shipped by publishable Flutter plugin packages.
pub const ALL_PODSPEC_MANIFESTS: &[&str] = &[
    "packages/modules/camera/flutter/darwin/nativeview_camera_flutter.podspec",
    "packages/modules/clipboard/flutter/darwin/nativeview_clipboard_flutter.podspec",
    "packages/modules/notifications/flutter/darwin/nativeview_notifications_flutter.podspec",
    "packages/modules/share/flutter/darwin/nativeview_share_flutter.podspec",
    "packages/modules/video/flutter/darwin/nativeview_video_flutter.podspec",
    "packages/modules/web-auth/flutter/darwin/nativeview_web_auth_flutter.podspec",
    "packages/modules/webview/flutter/darwin/nativeview_webview_flutter.podspec",
];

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
        return fail(format!("{p}: publishable package must not set publish_to: none"));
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

struct DarwinVendorSpec {
    module: &'static str,
    pkg_name: &'static str,
    core_dir: &'static str,
    headers: &'static [(&'static str, &'static str)],
}

const DARWIN_VENDOR_SPECS: &[DarwinVendorSpec] = &[
    DarwinVendorSpec {
        module: "camera",
        pkg_name: "nativeview_camera_flutter",
        core_dir: "packages/modules/camera/apple/Sources/NativeViewCameraAppleCore",
        headers: &[
            ("packages/modules/camera/cxx/include", "nv/camera/CameraHybridAbi.generated.h"),
            ("packages/modules/camera/cxx/include", "nv/camera/CameraHybridWire.generated.h"),
            ("packages/modules/camera/cxx/include", "nv/camera/nv_camera_policy.generated.h"),
            ("packages/core/host-cxx/include", "nv/generated/nv_abi.generated.h"),
            ("packages/core/host-cxx/include", "nv/generated/nv_wire_c11.generated.h"),
            ("packages/core/host-cxx/include", "nv/host/api.h"),
        ],
    },
    DarwinVendorSpec {
        module: "notifications",
        pkg_name: "nativeview_notifications_flutter",
        core_dir: "packages/modules/notifications/apple/Sources/NativeViewNotificationsAppleCore",
        headers: &[
            ("packages/modules/notifications/cxx/include", "nv/notifications/NotificationsHybridAbi.generated.h"),
            ("packages/modules/notifications/cxx/include", "nv/notifications/NotificationsHybridWire.generated.h"),
            ("packages/modules/notifications/cxx/include", "nv/notifications/nv_notifications_policy.generated.h"),
            ("packages/modules/notifications/cxx/include", "nv/notifications/validation.h"),
            ("packages/core/host-cxx/include", "nv/generated/nv_abi.generated.h"),
            ("packages/core/host-cxx/include", "nv/generated/nv_wire_c11.generated.h"),
            ("packages/core/host-cxx/include", "nv/host/api.h"),
        ],
    },
    DarwinVendorSpec {
        module: "share",
        pkg_name: "nativeview_share_flutter",
        core_dir: "packages/modules/share/apple/Sources/NativeViewShareAppleCore",
        headers: &[
            ("packages/modules/share/cxx/include", "nv/share/nv_share_policy.generated.h"),
            ("packages/modules/share/cxx/include", "nv/share/validation.h"),
            ("packages/modules/share/cxx/include", "nv/share/attachment.h"),
            ("packages/core/host-cxx/include", "nv/generated/nv_wire_c11.generated.h"),
            ("packages/core/host-cxx/include", "nv/host/platform/apple_foundation.h"),
        ],
    },
    DarwinVendorSpec {
        module: "web-auth",
        pkg_name: "nativeview_web_auth_flutter",
        core_dir: "packages/modules/web-auth/apple/Sources/NativeViewWebAuthAppleCore",
        headers: &[
            ("packages/modules/web-auth/cxx/include", "nv/web_auth/nv_web_auth_policy.generated.h"),
            ("packages/modules/web-auth/cxx/include", "nv/web_auth/validation.h"),
            ("packages/core/host-cxx/include", "nv/generated/nv_wire_c11.generated.h"),
        ],
    },
];

/// `pub stage-darwin-vendor`: stage a self-contained copy of a module's AppleCore `.h`/`.m`
/// sources and the ABI/policy headers they include into `vendor` for its Flutter Darwin pod.
pub fn stage_darwin_vendor(repo: &Path, module: &str, vendor: &Path) -> Res<()> {
    let Some(spec) = DARWIN_VENDOR_SPECS.iter().find(|s| s.module == module) else {
        let supported: Vec<&str> = DARWIN_VENDOR_SPECS.iter().map(|s| s.module).collect();
        return fail(format!("unknown Darwin vendor module '{module}' (supported: {})", supported.join(", ")));
    };
    let core = repo.join(spec.core_dir);
    if !core.is_dir() {
        return fail(format!("missing AppleCore sources for {} at {}", spec.pkg_name, core.display()));
    }
    for file in walk_files(&core)? {
        if file.extension().is_some_and(|e| e == "h" || e == "m") {
            let rel = file.strip_prefix(&core).unwrap_or(&file);
            copy_tree(&file, &vendor.join("core").join(rel), &|_, _, _| false)?;
        }
    }
    let mut missing = Vec::new();
    for (base, rel) in spec.headers {
        let src = repo.join(base).join(rel);
        if src.is_file() {
            copy_tree(&src, &vendor.join("include").join(rel), &|_, _, _| false)?;
        } else {
            missing.push(src.display().to_string());
        }
    }
    if !missing.is_empty() {
        return fail(format!(
            "missing required materialized {module}/ABI header(s) for {} \
             (run `cargo xtask codegen abi && cargo xtask codegen specs` first):\n  {}",
            spec.pkg_name,
            missing.join("\n  ")
        ));
    }
    Ok(())
}

/// `pub stage-camera-vendor`: compatibility alias for `stage_darwin_vendor(repo, "camera", vendor)`.
pub fn stage_camera_vendor(repo: &Path, vendor: &Path) -> Res<()> {
    stage_darwin_vendor(repo, "camera", vendor)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;

    use super::*;

    #[test]
    fn manifest_lists_are_unique_and_complete() {
        let pub_set: BTreeSet<&str> = ALL_PUB_MANIFESTS.iter().copied().collect();
        assert_eq!(pub_set.len(), ALL_PUB_MANIFESTS.len(), "duplicate in ALL_PUB_MANIFESTS");
        assert_eq!(ALL_PUB_MANIFESTS.len(), 100);

        let pod_set: BTreeSet<&str> = ALL_PODSPEC_MANIFESTS.iter().copied().collect();
        assert_eq!(pod_set.len(), ALL_PODSPEC_MANIFESTS.len(), "duplicate in ALL_PODSPEC_MANIFESTS");
        assert_eq!(ALL_PODSPEC_MANIFESTS.len(), 7);
    }

    #[test]
    fn stage_darwin_vendor_stages_all_four_modules_and_rejects_unknown() {
        let dir = tempfile::tempdir().expect("tempdir");
        let repo = dir.path().join("repo");
        for spec in DARWIN_VENDOR_SPECS {
            let core_file = repo.join(spec.core_dir).join("core.m");
            fs::create_dir_all(core_file.parent().unwrap()).unwrap();
            fs::write(&core_file, "// core\n").unwrap();
            let core_hdr = repo.join(spec.core_dir).join("include/core.h");
            fs::create_dir_all(core_hdr.parent().unwrap()).unwrap();
            fs::write(&core_hdr, "// hdr\n").unwrap();
            for (base, rel) in spec.headers {
                let h = repo.join(base).join(rel);
                fs::create_dir_all(h.parent().unwrap()).unwrap();
                fs::write(&h, "// gen\n").unwrap();
            }

            let vendor = dir.path().join(format!("vendor-{}", spec.module));
            stage_darwin_vendor(&repo, spec.module, &vendor).expect(spec.module);
            assert!(vendor.join("core/core.m").is_file(), "{}", spec.module);
            assert!(vendor.join("core/include/core.h").is_file(), "{}", spec.module);
            for (_, rel) in spec.headers {
                assert!(vendor.join("include").join(rel).is_file(), "{}: {rel}", spec.module);
            }
        }
        assert!(stage_darwin_vendor(&repo, "unknown-mod", &dir.path().join("bad")).is_err());
    }
}
