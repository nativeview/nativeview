//! Enforces `[INV:os-module-single-source]` across the live repository plus synthetic
//! positive and negative unit tests covering every rule.

use std::collections::BTreeSet;

use nativeview_arch_invariants::dag::{
    check_os_native_build_script, check_os_native_example_manifest,
    check_os_native_features_opt_in, is_os_native_module_build_script,
};
use nativeview_arch_invariants::os_unification_guard::{
    check_os_module_single_source, check_os_module_single_source_files,
};
use nativeview_arch_invariants::{assert_no_violations, repo_index};

/// Enforces [INV:os-module-single-source]: Pure-OS modules (`secure-store`, `haptics`) have zero
/// `gtk/` or `qt/` leaves; toolkit leaves (`gtk/`, `qt/`) have zero `#if __APPLE__` / `_WIN32`
/// or Apple/Win32 OS-API re-implementations; `packages/modules/*/src/` has zero raw `objc_msgSend`
/// or duplicate Win32 `#[link(name = ...)]` FFI; and every Cargo-compiled Apple `*Core/*.m` file
/// guards every ObjC `@interface` class it defines under its `*_RUST_BUILD` macro.
#[test]
fn os_modules_enforce_single_source_unification() {
    let violations = check_os_module_single_source(repo_index());
    assert_no_violations("[INV:os-module-single-source]", &violations);
}

#[test]
fn unit_pure_os_modules_reject_gtk_and_qt_leaves() {
    let bad = vec![
        (
            "packages/modules/secure-store/gtk/NvSecureStoreGtk.cpp".into(),
            "int x = 0;\n".into(),
        ),
        (
            "packages/modules/haptics/qt/NvHapticsQt.cpp".into(),
            "int y = 0;\n".into(),
        ),
        (
            "packages/modules/clipboard/gtk/Core.cpp".into(),
            "// Linux display-server exception is permitted.\nint ok = 1;\n".into(),
        ),
    ];
    let v = check_os_module_single_source_files(&bad);
    assert_eq!(v.len(), 2, "expected exactly 2 pure-OS violations: {v:#?}");
    assert!(v.iter().any(|x| x.path.contains("secure-store/gtk/")));
    assert!(v.iter().any(|x| x.path.contains("haptics/qt/")));
}

#[test]
fn unit_toolkit_leaves_reject_apple_and_win32_os_api_reimpls() {
    let files = vec![
        // Clean Qt file using Q_OS_MACOS and comments mentioning NSPasteboard must pass.
        (
            "packages/modules/desktop-menu/qt/Core.cpp".into(),
            r#"
// Never uses NSPasteboard or #include <windows.h>
/* SecItemCopyMatching is Apple-only */
#ifdef Q_OS_MACOS
static const bool kHasAppMenu = true;
#endif
"#
            .into(),
        ),
        // Dirty GTK file with #if defined(__APPLE__), #import <AppKit/AppKit.h>, NSPasteboard.
        (
            "packages/modules/clipboard/gtk/Core.cpp".into(),
            r#"
#if defined(__APPLE__)
#import <AppKit/AppKit.h>
void bad() { (void)NSPasteboard; }
#endif
"#
            .into(),
        ),
        // Dirty Qt file with _WIN32 + <windows.h> + CredReadW.
        (
            "packages/modules/filesystem/qt/Core.cpp".into(),
            r#"
#ifdef _WIN32
#include <windows.h>
void bad_win() { CredReadW(); }
#endif
"#
            .into(),
        ),
    ];
    let v = check_os_module_single_source_files(&files);
    assert!(v.iter().all(|x| !x.path.contains("desktop-menu/qt/")), "clean Qt file must pass: {v:#?}");
    assert!(v.iter().any(|x| x.path.contains("clipboard/gtk/") && x.reason.contains("__APPLE__")));
    assert!(v.iter().any(|x| x.path.contains("clipboard/gtk/") && x.reason.contains("<AppKit/")));
    assert!(v.iter().any(|x| x.path.contains("clipboard/gtk/") && x.reason.contains("NSPasteboard")));
    assert!(v.iter().any(|x| x.path.contains("filesystem/qt/") && x.reason.contains("_WIN32")));
    assert!(v.iter().any(|x| x.path.contains("filesystem/qt/") && x.reason.contains("<windows.h>")));
    assert!(v.iter().any(|x| x.path.contains("filesystem/qt/") && x.reason.contains("CredReadW")));
}

#[test]
fn unit_module_rust_src_rejects_raw_objc_and_win32_links() {
    let files = vec![
        // Clean file mentioning objc_msgSend only in comments and linking non-Win32 core lib.
        (
            "packages/modules/linking/src/native.rs".into(),
            r#"
//! Zero raw objc_msgSend here; calls nv_linking_apple_core.
unsafe extern "C" {
    fn nv_linking_apple_rs_open_url() -> i32;
}
"#
            .into(),
        ),
        // Bad raw objc_msgSend + Win32 link in module, and raw objc_allocateClassPair in backend.
        (
            "packages/modules/clipboard/src/native.rs".into(),
            r#"
#[link(name = "user32")]
unsafe extern "C" {
    fn OpenClipboard();
}
unsafe extern "C" {
    fn objc_msgSend();
}
"#
            .into(),
        ),
        (
            "packages/backends/skia-desktop/src/surface/foo.rs".into(),
            r#"
unsafe extern "C" {
    fn objc_allocateClassPair();
}
"#
            .into(),
        ),
    ];
    let v = check_os_module_single_source_files(&files);
    assert_eq!(v.len(), 3, "expected user32 + objc_msgSend + objc_allocateClassPair violations: {v:#?}");
    assert!(v.iter().any(|x| x.reason.contains("user32")));
    assert!(v.iter().any(|x| x.reason.contains("objc_msgSend")));
    assert!(v.iter().any(|x| x.path.contains("skia-desktop") && x.reason.contains("objc2")));
}

#[test]
fn unit_apple_core_objc_interface_namespacing_positive_and_negative() {
    let files = vec![
        // Good: build.rs defines NV_GOOD_APPLE_RUST_BUILD and .m renames @interface before decl.
        (
            "packages/modules/good-mod/build.rs".into(),
            r#"
fn main() {
    cc::Build::new()
        .file("apple/Sources/NativeViewGoodAppleCore/nv_good_apple_core.m")
        .define("NV_GOOD_APPLE_RUST_BUILD", "1")
        .compile("nv_good_apple_core");
}
"#
            .into(),
        ),
        (
            "packages/modules/good-mod/apple/Sources/NativeViewGoodAppleCore/nv_good_apple_core.m".into(),
            r#"
#ifdef NV_GOOD_APPLE_RUST_BUILD
#define NvGoodHelper NvGoodRustHelper
#endif
@interface NvGoodHelper : NSObject
@end
@interface NvGoodHelper ()
@end
"#
            .into(),
        ),
        // Bad: missing #define for NvBadLeakyClass + #define inside #else branch must not count.
        (
            "packages/modules/bad-mod/build.rs".into(),
            r#"
fn main() {
    cc::Build::new()
        .file("apple/Sources/NativeViewBadAppleCore/nv_bad_apple_core.m")
        .define("NV_BAD_APPLE_RUST_BUILD", "1")
        .compile("nv_bad_apple_core");
}
"#
            .into(),
        ),
        (
            "packages/modules/bad-mod/apple/Sources/NativeViewBadAppleCore/nv_bad_apple_core.m".into(),
            r#"
#ifdef NV_BAD_APPLE_RUST_BUILD
#define NvBadOkClass NvBadRustOkClass
#else
#define NvBadElseClass NvBadRustElseClass
#endif
@interface NvBadOkClass : NSObject
@end
@interface NvBadElseClass : NSObject
@end
@interface NvBadLeakyClass : NSObject
@end
"#
            .into(),
        ),
        // Unrelated non-Cargo native-view AppleCore (no build.rs) must not be flagged.
        (
            "packages/modules/blur/apple/Sources/NativeViewBlurAppleCore/core.m".into(),
            "@interface NvAppleBlurTintOverlayView : NSView\n@end\n".into(),
        ),
    ];

    let v = check_os_module_single_source_files(&files);
    assert_eq!(v.len(), 2, "expected NvBadElseClass + NvBadLeakyClass violations: {v:#?}");

    // Private internal header in core_dir counts only when imported by the `.m` file.
    let priv_hdr_files = vec![
        (
            "packages/modules/priv-mod/build.rs".into(),
            r#"
fn main() {
    cc::Build::new()
        .file("apple/Sources/NativeViewPrivAppleCore/nv_priv_apple_core.m")
        .define("NV_PRIV_APPLE_RUST_BUILD", "1")
        .compile("nv_priv_apple_core");
}
"#
            .into(),
        ),
        (
            "packages/modules/priv-mod/apple/Sources/NativeViewPrivAppleCore/nv_priv_unused.h".into(),
            "#ifdef NV_PRIV_APPLE_RUST_BUILD\n#define NvUnimportedHelper NvUnimportedRustHelper\n#endif\n".into(),
        ),
        (
            "packages/modules/priv-mod/apple/Sources/NativeViewPrivAppleCore/nv_priv_apple_core.m".into(),
            "#import \"nv_priv_internal.h\"\n@interface NvPrivHelper : NSObject\n@end\n@interface NvUnimportedHelper : NSObject\n@end\n@interface NvNestedHelper : NSObject\n@end\n".into(),
        ),
        // Renames reached through a private header the imported one includes count too.
        (
            "packages/modules/priv-mod/apple/Sources/NativeViewPrivAppleCore/nv_priv_internal.h".into(),
            "#include \"nv_priv_syms.h\"\n#ifdef NV_PRIV_APPLE_RUST_BUILD\n#define NvPrivHelper NvPrivRustHelper\n#endif\n".into(),
        ),
        (
            "packages/modules/priv-mod/apple/Sources/NativeViewPrivAppleCore/nv_priv_syms.h".into(),
            "#ifdef NV_PRIV_APPLE_RUST_BUILD\n#define NvNestedHelper NvNestedRustHelper\n#endif\n".into(),
        ),
    ];
    let v_priv = check_os_module_single_source_files(&priv_hdr_files);
    assert_eq!(v_priv.len(), 1, "expected only NvUnimportedHelper violation: {v_priv:#?}");
    assert!(v_priv[0].reason.contains("NvUnimportedHelper"));
    assert!(v.iter().any(|x| x.reason.contains("NvBadElseClass")));
    assert!(v.iter().any(|x| x.reason.contains("NvBadLeakyClass")));
    assert!(v.iter().all(|x| !x.path.contains("good-mod") && !x.path.contains("blur")));
}

#[test]
fn unit_apple_core_declarative_module_build_defines_recognized() {
    let files = vec![
        (
            "packages/modules/decl-good/build.rs".into(),
            r#"
fn main() {
    nativeview_module_build::compile_apple_core(&nativeview_module_build::AppleCoreConfig {
        source: "apple/Sources/NativeViewDeclGoodAppleCore/nv_decl_good_apple_core.m",
        header: "apple/Sources/NativeViewDeclGoodAppleCore/include/nv_decl_good_apple_core.h",
        include_dir: "apple/Sources/NativeViewDeclGoodAppleCore/include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[("NV_DECL_GOOD_APPLE_RUST_BUILD", "1")],
        lib_name: "nv_decl_good_apple_core",
        frameworks: &["Foundation"],
        macos_frameworks: &[],
        ios_frameworks: &[],
    });
}
"#
            .into(),
        ),
        (
            "packages/modules/decl-good/apple/Sources/NativeViewDeclGoodAppleCore/nv_decl_good_apple_core.m"
                .into(),
            r#"
#ifdef NV_DECL_GOOD_APPLE_RUST_BUILD
#define NvDeclHelper NvDeclRustHelper
#endif
@interface NvDeclHelper : NSObject
@end
"#
            .into(),
        ),
        (
            "packages/modules/decl-missing/build.rs".into(),
            r#"
fn main() {
    nativeview_module_build::compile_apple_core(&nativeview_module_build::AppleCoreConfig {
        source: "apple/Sources/NativeViewDeclMissingAppleCore/nv_decl_missing_apple_core.m",
        header: "apple/Sources/NativeViewDeclMissingAppleCore/include/nv_decl_missing_apple_core.h",
        include_dir: "apple/Sources/NativeViewDeclMissingAppleCore/include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[],
        lib_name: "nv_decl_missing_apple_core",
        frameworks: &["Foundation"],
        macos_frameworks: &[],
        ios_frameworks: &[],
    });
}
"#
            .into(),
        ),
        (
            "packages/modules/decl-missing/apple/Sources/NativeViewDeclMissingAppleCore/nv_decl_missing_apple_core.m"
                .into(),
            "@interface NvDeclMissing : NSObject\n@end\n".into(),
        ),
    ];

    let v = check_os_module_single_source_files(&files);
    assert_eq!(v.len(), 1, "expected only decl-missing violation: {v:#?}");
    assert!(v[0].path.contains("decl-missing/build.rs"));
}

/// Ensures EVERY OS-native capability module keeps `native` strictly opt-in (default = `spec`),
/// pure-spec workspace crates and standalone `packages/modules/*/example` apps never enable
/// `<mod>/native`, `hosts/skia-shell` enables `<mod>/native` for every OS-native module it depends
/// on across all native triples, and every OS-native `build.rs` gates on `CARGO_FEATURE_NATIVE`.
#[test]
fn os_native_features_stay_opt_in_and_isolated_from_app_dylibs() {
    let violations = check_os_native_features_opt_in(repo_index());
    assert_no_violations(
        "OS-native capability modules `native` feature opt-in isolation (zero native ObjC/C core in pure-spec crates and app dylibs)",
        &violations,
    );
}

#[test]
fn unit_os_native_build_script_classifier_and_gate_positive_and_negative() {
    let module_build_helper_good = r#"
fn main() {
    if !nativeview_module_build::native_feature_enabled() { return; }
    nativeview_module_build::compile_apple_core(&cfg);
}
"#;
    assert!(is_os_native_module_build_script(module_build_helper_good, true));
    assert!(is_os_native_module_build_script(module_build_helper_good, false));
    assert!(
        check_os_native_build_script(
            "packages/modules/clipboard/build.rs",
            module_build_helper_good,
        )
        .is_empty()
    );

    let module_build_manual_good = r#"
fn main() {
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE");
    if std::env::var_os("CARGO_FEATURE_NATIVE").is_none() { return; }
    nativeview_module_build::compile_apple_core(&cfg);
}
"#;
    assert!(
        check_os_native_build_script(
            "packages/modules/clipboard/build.rs",
            module_build_manual_good,
        )
        .is_empty()
    );

    let cc_camera_good = r#"
fn main() {
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE");
    if std::env::var("CARGO_FEATURE_NATIVE").is_err() { return; }
    let mut b = cc::Build::new();
    let _ = b;
}
"#;
    assert!(is_os_native_module_build_script(cc_camera_good, true));
    // Pure C++ algorithm crate (like layout-yoga) with cc::Build and no src/spec.rs is excluded.
    assert!(!is_os_native_module_build_script(cc_camera_good, false));
    assert!(
        check_os_native_build_script("packages/modules/camera/build.rs", cc_camera_good).is_empty()
    );

    // Comment-only or rerun-only build.rs must still fail the env-read gate.
    let rerun_only_build = r#"
fn main() {
    // if std::env::var_os("CARGO_FEATURE_NATIVE").is_none() { return; }
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE");
}
"#;
    let v_rerun_only =
        check_os_native_build_script("packages/modules/camera/build.rs", rerun_only_build);
    assert_eq!(
        v_rerun_only.len(),
        1,
        "rerun-only build.rs must fail: {v_rerun_only:#?}"
    );

    // Missing rerun directive must also fail.
    let no_rerun_build = r#"
fn main() {
    if std::env::var_os("CARGO_FEATURE_NATIVE").is_none() { return; }
}
"#;
    let v_no_rerun =
        check_os_native_build_script("packages/modules/haptics/build.rs", no_rerun_build);
    assert_eq!(
        v_no_rerun.len(),
        1,
        "missing rerun-if-env-changed must fail: {v_no_rerun:#?}"
    );
}

#[test]
fn unit_os_native_example_manifest_guard_positive_and_negative() {
    let os_mods: BTreeSet<String> = [
        "nativeview-app-scene",
        "nativeview-camera",
        "nativeview-desktop-menu",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();

    let good_example = r#"
[dependencies]
nativeview-app-scene = { path = ".." }
nativeview-desktop-menu = { path = "../../desktop-menu" }

[dev-dependencies]
nativeview-app-scene = { path = "..", features = ["native"] }
"#;
    assert!(
        check_os_native_example_manifest(
            "packages/modules/app-scene/example/Cargo.toml",
            good_example,
            &os_mods,
            Some("nativeview-app-scene"),
        )
        .is_empty()
    );

    // Enabling native on a sibling OS module inside an example must fail.
    let bad_sibling = r#"
[dependencies]
nativeview-app-scene = { path = ".." }
nativeview-desktop-menu = { path = "../../desktop-menu", features = ["native"] }
"#;
    assert_eq!(
        check_os_native_example_manifest(
            "packages/modules/app-scene/example/Cargo.toml",
            bad_sibling,
            &os_mods,
            Some("nativeview-app-scene"),
        )
        .len(),
        1
    );

    // Single-quoted feature, weak dep feature, renamed alias, target dep, and multiline table must all fail.
    let bad_single_quote = r#"
[dependencies]
nativeview-camera = { path = "..", features = ['native'] }
"#;
    assert_eq!(
        check_os_native_example_manifest(
            "packages/modules/camera/example/Cargo.toml",
            bad_single_quote,
            &os_mods,
            Some("nativeview-camera"),
        )
        .len(),
        1
    );

    let bad_weak_feature = r#"
[features]
default = ["nativeview-camera?/native"]
[dependencies]
nativeview-camera = { path = ".." }
"#;
    assert_eq!(
        check_os_native_example_manifest(
            "packages/modules/camera/example/Cargo.toml",
            bad_weak_feature,
            &os_mods,
            Some("nativeview-camera"),
        )
        .len(),
        1
    );

    let bad_renamed = r#"
[features]
extra = ["cam?/native"]
[dependencies]
cam = { package = "nativeview-camera", path = "..", features = ["native"] }
"#;
    assert_eq!(
        check_os_native_example_manifest(
            "packages/modules/camera/example/Cargo.toml",
            bad_renamed,
            &os_mods,
            Some("nativeview-camera"),
        )
        .len(),
        2
    );

    let bad_multiline_table = r#"
[dependencies.nv-camera]
path = ".."
features = [
    "native",
]
"#;
    assert_eq!(
        check_os_native_example_manifest(
            "packages/modules/camera/example/Cargo.toml",
            bad_multiline_table,
            &os_mods,
            Some("nativeview-camera"),
        )
        .len(),
        1
    );

    let bad_target_dep = r#"
[dependencies]
nativeview-camera = { path = ".." }
[target.'cfg(target_os = "macos")'.dependencies]
nativeview-desktop-menu = { path = "../../desktop-menu", features = ["native"] }
"#;
    assert_eq!(
        check_os_native_example_manifest(
            "packages/modules/camera/example/Cargo.toml",
            bad_target_dep,
            &os_mods,
            Some("nativeview-camera"),
        )
        .len(),
        1
    );
}
