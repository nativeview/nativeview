//! Shared host runtime kit builder (`nv build --kit rn|nitro-ui`).
//!
//! Populates the gitignored native runtime artifacts inside `hosts/rn-kit` (`@nativeview/rn`)
//! or `hosts/nitro-ui-kit` (`@nativeview/nitro-ui`):
//! - `ios/nv-host/` (staged shared Apple/C++/Swift host sources for CocoaPods/SwiftPM)
//! - `ios/NvRuntime.xcframework` (dynamic `.framework` XCFramework from `nativeview-runtime` `cdylib`)
//! - `android/src/main/jniLibs/<abi>/libnv_android_shell.so` (from `packages/core/host-java/jni` + `nativeview-runtime`)

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use super::native_libs::{
    android_cmake_configure_args, android_host_cache_dir, append_ios_xcframework_plan,
    build_ios_dynamic_xcframework, build_kit_android_shell_so, discover_android_ndk,
    ios_xcf_staging_dir, ios_xcf_target_dir, run_android_if_ndk, run_ios_if_supported,
    AndroidCmakeConfig, DynamicFrameworkCrate, IosXcframeworkBuild, IosXcframeworkPlan,
    KitAndroidShellBuild,
};
use super::{
    copy_tree_filtered, write_text_file, ExportPlatformSelection, SUPPORTED_EXPORT_HOST_MODULES,
};
use crate::build::android::bundle::ANDROID_JNI_CMAKE_DIR;
use crate::build::web_bundle::copy_file_ensuring_parent;
use crate::cargo_env::{absolutize_path_from, find_workspace_root, NvSdkRoot};

const KIT_DEFAULT_ANDROID_MIN_SDK: u32 = 24;
const KIT_RUNTIME_FRAMEWORK_NAME: &str = "NvRuntime";
const KIT_RUNTIME_BUNDLE_ID: &str = "io.github.nativeview.runtime";
const KIT_RUNTIME_VERSION: &str = "0.1.0";

/// Supported shared mobile runtime kits under `hosts/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HostKit {
    Rn,
    NitroUi,
}

impl HostKit {
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("rn")
            || trimmed.eq_ignore_ascii_case("rn-kit")
            || trimmed.eq_ignore_ascii_case("react-native")
        {
            Ok(Self::Rn)
        } else if trimmed.eq_ignore_ascii_case("nitro-ui")
            || trimmed.eq_ignore_ascii_case("nitro-ui-kit")
            || trimmed.eq_ignore_ascii_case("nitro")
        {
            Ok(Self::NitroUi)
        } else {
            Err(format!(
                "unknown --kit '{trimmed}' (expected one of: rn, nitro-ui)"
            ))
        }
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Rn => "rn",
            Self::NitroUi => "nitro-ui",
        }
    }

    pub(crate) const fn npm_name(self) -> &'static str {
        match self {
            Self::Rn => "@nativeview/rn",
            Self::NitroUi => "@nativeview/nitro-ui",
        }
    }

    pub(crate) const fn default_rel_dir(self) -> &'static str {
        match self {
            Self::Rn => "hosts/rn-kit",
            Self::NitroUi => "hosts/nitro-ui-kit",
        }
    }

    pub(crate) const fn min_ios(self) -> &'static str {
        match self {
            Self::Rn => "16.0",
            Self::NitroUi => "16.0",
        }
    }
}

fn default_kit_modules() -> Vec<String> {
    SUPPORTED_EXPORT_HOST_MODULES.iter().map(|&m| m.to_owned()).collect()
}

fn resolve_sdk_root_for_kit(sdk_root_opt: Option<&Path>, cwd: &Path) -> Result<NvSdkRoot, String> {
    let root = match sdk_root_opt {
        Some(p) => absolutize_path_from(p, cwd),
        None => {
            if let Ok(env_sdk) = env::var("NV_SDK_ROOT")
                && !env_sdk.trim().is_empty()
            {
                absolutize_path_from(Path::new(env_sdk.trim()), cwd)
            } else {
                find_workspace_root()
            }
        }
    };
    if !crate::cargo_env::is_nv_sdk_root(&root) {
        return Err(format!(
            "could not locate NV SDK root at '{}' (expected sdk-manifest.json or packages/core/abi)",
            root.display()
        ));
    }
    Ok(NvSdkRoot(root))
}

fn resolve_target_dir(sdk_root: &NvSdkRoot, cwd: &Path) -> PathBuf {
    env::var_os("CARGO_TARGET_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            if sdk_root.is_packaged_sdk() {
                cwd.join("target/nv-build")
            } else {
                sdk_root.path().join("target")
            }
        })
}

/// Executes or dry-runs `nv build --kit rn|nitro-ui`.
pub(crate) fn run_kit_runtime_build(
    kit_raw: &str,
    platforms_opt: Option<&str>,
    release: bool,
    out_opt: Option<&Path>,
    sdk_root_opt: Option<&Path>,
    dry_run: bool,
    cwd: &Path,
) -> Result<String, String> {
    let kit = HostKit::parse(kit_raw)?;
    let sdk_root = resolve_sdk_root_for_kit(sdk_root_opt, cwd)?;
    let platforms = ExportPlatformSelection::parse(platforms_opt, env::consts::OS, release)?;
    let kit_dir = match out_opt {
        Some(p) => absolutize_path_from(p, cwd),
        None if sdk_root.is_packaged_sdk() => {
            return Err(format!(
                "--out <DIR> is required when running `nv build --kit {}` against a read-only packaged SDK ({})",
                kit.as_str(),
                sdk_root.path().display()
            ));
        }
        None => sdk_root.path().join(kit.default_rel_dir()),
    };
    let target_dir = resolve_target_dir(&sdk_root, cwd);

    if dry_run {
        return Ok(format_kit_runtime_plan(
            kit,
            &sdk_root,
            &target_dir,
            &kit_dir,
            release,
            &platforms,
        ));
    }

    println!("==> Ensuring generated ABI headers and Java/Swift host files...");
    crate::codegen::ensure_sdk_abi_headers(&sdk_root)?;

    println!("==> Staging shared Apple/C++/Swift host runtime into {}...", kit_dir.display());
    stage_kit_apple_host(sdk_root.path(), &kit_dir, kit == HostKit::NitroUi)?;
    println!("==> Staging shared Android Java host sources into {}...", kit_dir.display());
    stage_kit_android_host(sdk_root.path(), &kit_dir)?;

    let mut notes = Vec::new();
    let min_ios = kit.min_ios();
    run_ios_if_supported(&platforms, "iOS NvRuntime.xcframework", &mut notes, || {
        let xcf_out = kit_dir.join("ios").join(format!("{KIT_RUNTIME_FRAMEWORK_NAME}.xcframework"));
        if sdk_root.is_packaged_sdk() {
            let prebuilt_xcf = crate::cargo_env::sdk::resolve_prebuilt_xcframework(&sdk_root)?
                .ok_or_else(|| {
                    format!(
                        "packaged SDK at '{}' does not provide a prebuilt `NvRuntime.xcframework` (reinstall with `nv sdk install --force`)",
                        sdk_root.path().display()
                    )
                })?;
            if xcf_out.exists() {
                fs::remove_dir_all(&xcf_out)
                    .map_err(|e| format!("failed to clean '{}': {e}", xcf_out.display()))?;
            }
            copy_tree_filtered(&prebuilt_xcf, &xcf_out, &|_| true)?;
            return Ok(xcf_out);
        }
        let xcf_target_dir = ios_xcf_target_dir(&target_dir, min_ios);
        let staging_root = ios_xcf_staging_dir(&target_dir, KIT_RUNTIME_FRAMEWORK_NAME, min_ios);
        let manifest_path = sdk_root.path().join("Cargo.toml");
        let krate = DynamicFrameworkCrate {
            manifest_path: &manifest_path,
            working_dir: sdk_root.path(),
            package: "nativeview-runtime",
            package_id: "",
            artifact_name: "nv_runtime",
            locked: sdk_root.path().join("Cargo.lock").is_file(),
            target_dir: &xcf_target_dir,
            workspace_root: sdk_root.path(),
        };
        build_ios_dynamic_xcframework(&IosXcframeworkBuild {
            krate: &krate,
            framework_name: KIT_RUNTIME_FRAMEWORK_NAME,
            bundle_id: KIT_RUNTIME_BUNDLE_ID,
            version: KIT_RUNTIME_VERSION,
            xcf_out: &xcf_out,
            staging_root: &staging_root,
            release,
            platforms: &platforms,
            min_ios,
        })
    })?;

    let modules = default_kit_modules();
    run_android_if_ndk(
        &platforms,
        "android: skipped libnv_android_shell.so (Android NDK not detected)",
        &mut notes,
        |ndk, abi| {
            if sdk_root.is_packaged_sdk() {
                let prebuilt_android =
                    crate::cargo_env::sdk::resolve_prebuilt_android_runtime(&sdk_root)?
                        .ok_or_else(|| {
                            format!(
                                "packaged SDK at '{}' does not provide a prebuilt Android runtime (`runtime[\"android-all\"]`)",
                                sdk_root.path().display()
                            )
                        })?;
                let abi_src_dir = prebuilt_android.join("jniLibs").join(abi.jni_dir());
                let src_so = abi_src_dir.join("libnv_android_shell.so");
                if !src_so.is_file() {
                    return Err(format!(
                        "packaged SDK Android runtime is missing '{}' for ABI '{}'",
                        src_so.display(),
                        abi.jni_dir()
                    ));
                }
                let abi_dst_dir = kit_dir.join("android/src/main/jniLibs").join(abi.jni_dir());
                let dst = abi_dst_dir.join("libnv_android_shell.so");
                copy_file_ensuring_parent(&src_so, &dst)?;
                let src_img = abi_src_dir.join("libnativeview_image.so");
                if src_img.is_file() {
                    copy_file_ensuring_parent(&src_img, &abi_dst_dir.join("libnativeview_image.so"))?;
                }
                return Ok(dst);
            }
            build_kit_android_shell_so(&KitAndroidShellBuild {
                sdk_root: &sdk_root,
                target_dir: &target_dir,
                kit_dir: &kit_dir,
                min_sdk: KIT_DEFAULT_ANDROID_MIN_SDK,
                release,
                modules: &modules,
                ndk,
                abi,
            })
        },
    )?;

    let mut summary = format!(
        "==> Host kit runtime ({}, {}) complete:\n    kit_dir: {}\n",
        kit.as_str(),
        kit.npm_name(),
        kit_dir.display()
    );
    for note in &notes {
        summary.push_str(&format!("    {note}\n"));
    }
    Ok(summary)
}

pub(crate) fn format_kit_runtime_plan(
    kit: HostKit,
    sdk_root: &NvSdkRoot,
    target_dir: &Path,
    kit_dir: &Path,
    release: bool,
    platforms: &ExportPlatformSelection,
) -> String {
    let profile = if release { "release" } else { "debug" };
    let min_ios = kit.min_ios();
    let modules = default_kit_modules();
    let mut out = format!(
        "Native View Engine — Host Kit Runtime Plan ({}, {})\n  sdk_root:  {}\n  kit_dir:   {}\n  platforms: {}\n  min_ios:   {min_ios}\n  profile:   {profile}\n\n",
        kit.as_str(),
        kit.npm_name(),
        sdk_root.path().display(),
        kit_dir.display(),
        platforms.summary_label(),
    );

    out.push_str("[1/3] Stage shared Apple/C++/Swift/Java host sources\n");
    out.push_str(&format!(
        "  ios {}/ios/nv-host (packages/backends/apple, hosts/ios-shell/RCTNvComponentView, host-cxx + canvas/svg headers{})\n",
        kit_dir.display(),
        if kit == HostKit::NitroUi { ", host-swift" } else { "" }
    ));
    out.push_str(&format!(
        "  android {}/android/nv-host/java (packages/core/host-java, packages/backends/android)\n\n",
        kit_dir.display()
    ));

    out.push_str("[2/3] iOS dynamic NvRuntime.xcframework (nativeview-runtime cdylib)\n");
    let xcf_target_dir = ios_xcf_target_dir(target_dir, min_ios);
    let staging_root = ios_xcf_staging_dir(target_dir, KIT_RUNTIME_FRAMEWORK_NAME, min_ios);
    let manifest_path = sdk_root.path().join("Cargo.toml");
    let krate = DynamicFrameworkCrate {
        manifest_path: &manifest_path,
        working_dir: sdk_root.path(),
        package: "nativeview-runtime",
        package_id: "",
        artifact_name: "nv_runtime",
        locked: sdk_root.path().join("Cargo.lock").is_file(),
        target_dir: &xcf_target_dir,
        workspace_root: sdk_root.path(),
    };
    append_ios_xcframework_plan(
        &mut out,
        &IosXcframeworkPlan {
            krate: &krate,
            framework_name: KIT_RUNTIME_FRAMEWORK_NAME,
            out_dir: kit_dir,
            staging_root: &staging_root,
            release,
            platforms,
            min_ios,
        },
    );

    out.push_str("[3/3] Android JNI runtime (libnv_android_shell.so + libnativeview_image.so)\n");
    if platforms.android_abis.is_empty() {
        out.push_str("  skip (Android not selected in --platforms)\n");
    } else {
        let ndk = discover_android_ndk().unwrap_or_else(|| PathBuf::from("<ANDROID_NDK_HOME>"));
        for &abi in &platforms.android_abis {
            let build_dir = android_host_cache_dir(target_dir, abi, release, &modules);
            let rt_lib = target_dir.join(abi.rust_triple()).join(profile).join("libnv_runtime.a");
            let img_lib = target_dir.join(abi.rust_triple()).join(profile).join("libnativeview_image.so");
            let cfg = android_cmake_configure_args(&AndroidCmakeConfig {
                source_dir: &sdk_root.path().join(ANDROID_JNI_CMAKE_DIR),
                build_dir: &build_dir,
                ndk_root: &ndk,
                abi,
                min_sdk: KIT_DEFAULT_ANDROID_MIN_SDK,
                release,
                modules: &modules,
                prebuilt_runtime_lib: &rt_lib,
                prebuilt_image_lib: &img_lib,
                use_ninja: true,
            });
            out.push_str(&format!("  abi  {} ({})\n", abi.jni_dir(), abi.rust_triple()));
            out.push_str(&format!("  cmd  cmake {}\n", cfg.join(" ")));
            out.push_str(&format!(
                "  out  {}/android/src/main/jniLibs/{}/libnv_android_shell.so\n",
                kit_dir.display(),
                abi.jni_dir()
            ));
            out.push_str(&format!(
                "  out  {}/android/src/main/jniLibs/{}/libnativeview_image.so\n",
                kit_dir.display(),
                abi.jni_dir()
            ));
        }
    }
    out
}

/// Apple backend headers (name prefixes) that are AppKit-only, so never staged for iOS kits.
const MACOS_ONLY_APPLE_BACKEND_FILES: &[&str] =
    &["appkit_surface_view", "mac_label_field", "window_manager"];
/// Apple backend headers (`nv/apple/<name>`) the iOS component view header exposes: the nitro
/// SwiftPM kit publishes them under `public-headers/nv/apple/`.
const PUBLIC_APPLE_BACKEND_HEADERS: [&str; 2] = ["component_view_base.h", "uikit_surface_view.h"];

/// Stages shared Apple/C++/Swift host sources into `<kit_dir>/ios/nv-host/` (gitignored).
fn stage_kit_apple_host(
    sdk_root: &Path,
    kit_dir: &Path,
    nitro_swiftpm: bool,
) -> Result<(), String> {
    let ios_host = kit_dir.join("ios/nv-host");
    if ios_host.exists() {
        fs::remove_dir_all(&ios_host)
            .map_err(|e| format!("failed to clean '{}': {e}", ios_host.display()))?;
    }
    copy_tree_filtered(&sdk_root.join("packages/backends/apple"), &ios_host.join("apple"), &|p| {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if p.is_dir() {
            return !matches!(name, "appkit" | "Tests" | "tests" | ".build" | "build");
        }
        if MACOS_ONLY_APPLE_BACKEND_FILES.iter().any(|p| name.starts_with(p)) {
            return false;
        }
        if nitro_swiftpm && PUBLIC_APPLE_BACKEND_HEADERS.contains(&name) {
            return false;
        }
        matches!(p.extension().and_then(|e| e.to_str()), Some("h" | "hpp" | "m" | "mm"))
    })?;

    if nitro_swiftpm {
        let pub_headers = ios_host.join("public-headers");
        copy_file_ensuring_parent(
            &sdk_root.join("hosts/ios-shell/RCTNvComponentView.h"),
            &pub_headers.join("RCTNvComponentView.h"),
        )?;
        for h in PUBLIC_APPLE_BACKEND_HEADERS {
            copy_file_ensuring_parent(
                &sdk_root.join("packages/backends/apple/include/nv/apple").join(h),
                &pub_headers.join("nv/apple").join(h),
            )?;
        }
        copy_file_ensuring_parent(
            &sdk_root.join("hosts/ios-shell/RCTNvComponentView.mm"),
            &ios_host.join("ios-shell/RCTNvComponentView.mm"),
        )?;
        for rel_hdr in [
            "nv/host/api.h",
            "nv/generated/nv_abi.generated.h",
            "nv/generated/nv_runtime_abi.generated.h",
        ] {
            copy_file_ensuring_parent(
                &sdk_root.join("packages/core/host-cxx/include").join(rel_hdr),
                &pub_headers.join(rel_hdr),
            )?;
        }
        write_text_file(
            &pub_headers.join("NativeViewAppleHost.h"),
            "#pragma once\n\n#import \"RCTNvComponentView.h\"\n",
        )?;
        write_text_file(
            &pub_headers.join("module.modulemap"),
            "module NativeViewAppleHost {\n  umbrella header \"NativeViewAppleHost.h\"\n  export *\n}\n",
        )?;
        copy_tree_filtered(
            &sdk_root.join("packages/core/host-swift/Sources/NativeViewHost"),
            &ios_host.join("host-swift"),
            &|p| p.is_dir() || p.extension().and_then(|e| e.to_str()) == Some("swift"),
        )?;
    } else {
        for f in ["RCTNvComponentView.h", "RCTNvComponentView.mm"] {
            copy_file_ensuring_parent(
                &sdk_root.join("hosts/ios-shell").join(f),
                &ios_host.join("ios-shell").join(f),
            )?;
        }
    }

    let include_dst = ios_host.join("include");
    for hdr_root in [
        sdk_root.join("packages/core/host-cxx/include"),
        sdk_root.join("packages/modules/svg/cxx/include"),
    ] {
        if hdr_root.is_dir() {
            copy_tree_filtered(&hdr_root, &include_dst, &|p| {
                p.is_dir() || matches!(p.extension().and_then(|e| e.to_str()), Some("h" | "hpp"))
            })?;
        }
    }
    Ok(())
}

/// Stages shared pure-Android Java host sources into `<kit_dir>/android/nv-host/java/`
/// (gitignored) so both `@nativeview/rn` and `@nativeview/nitro-ui` stay self-contained when copied
/// into `node_modules/` without monorepo symlinks.
fn stage_kit_android_host(sdk_root: &Path, kit_dir: &Path) -> Result<(), String> {
    let java_dst = kit_dir.join("android/nv-host/java");
    if java_dst.exists() {
        fs::remove_dir_all(&java_dst)
            .map_err(|e| format!("failed to clean '{}': {e}", java_dst.display()))?;
    }
    for src_root in [
        sdk_root.join("packages/core/host-java/src/main/java"),
        sdk_root.join("packages/backends/android/src/main/java"),
    ] {
        copy_tree_filtered(&src_root, &java_dst, &|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if p.is_dir() {
                return !matches!(name, "test" | "tests" | "build");
            }
            matches!(p.extension().and_then(|e| e.to_str()), Some("java" | "kt"))
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use crate::build::export_pkg::kit_runtime::stage_kit_apple_host;
    use crate::build::export_pkg::native_libs::stage_kit_android_jni_libs;
    use crate::cargo_env::find_workspace_root;

    #[test]
    fn kit_apple_staging_excludes_appkit_only_sources_and_headers() {
        let root = find_workspace_root();
        let tmp = std::env::temp_dir().join(format!("nv-kit-apple-stage-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        stage_kit_apple_host(&root, &tmp, true).expect("stage nitro apple host");
        let apple_dir = tmp.join("ios/nv-host/apple");
        assert!(apple_dir.join("uikit/SurfaceView.mm").is_file());
        for forbidden in [
            "appkit",
            "appkit/SurfaceView.mm",
            "appkit/SurfaceView+DragDrop.mm",
            "appkit/SurfaceViewInternal.h",
            "appkit/LabelField.mm",
            "appkit/WindowManager.mm",
            "include/nv/apple/appkit_surface_view.h",
            "include/nv/apple/mac_label_field.h",
            "include/nv/apple/window_manager.h",
        ] {
            assert!(
                !apple_dir.join(forbidden).exists(),
                "iOS kit staging must exclude macOS-only file '{forbidden}'"
            );
        }
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn kit_android_jni_staging_copies_both_shell_and_image_so() {
        let tmp = std::env::temp_dir().join(format!("nv-kit-jni-stage-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let fake_shell = tmp.join("src-shell.so");
        let fake_img = tmp.join("src-img.so");
        fs::write(&fake_shell, b"\x7fELFshell").unwrap();
        fs::write(&fake_img, b"\x7fELFimg").unwrap();
        let jni_abi = tmp.join("kit/android/src/main/jniLibs/arm64-v8a");
        let staged_shell =
            stage_kit_android_jni_libs(&fake_shell, &fake_img, &jni_abi).expect("stage jni libs");
        assert_eq!(staged_shell, jni_abi.join("libnv_android_shell.so"));
        assert_eq!(fs::read(&staged_shell).unwrap(), b"\x7fELFshell");
        assert_eq!(fs::read(jni_abi.join("libnativeview_image.so")).unwrap(), b"\x7fELFimg");
        let _ = fs::remove_dir_all(&tmp);
    }
}
