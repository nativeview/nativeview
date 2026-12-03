//! Shared host runtime kit builder (`nve build --kit rn|nitro-ui`).
//!
//! Populates the gitignored native runtime artifacts inside `hosts/rn-kit` (`@nve/react-native`)
//! or `hosts/nitro-ui-kit` (`@nve/nitro-ui`):
//! - `ios/nve-host/` (staged shared Apple/C++/Swift host sources for CocoaPods/SwiftPM)
//! - `ios/NveRuntime.xcframework` (dynamic `.framework` XCFramework from `nve-runtime` `cdylib`)
//! - `android/src/main/jniLibs/<abi>/libnve_android_shell.so` (from `hosts/android-shell` + `nve-runtime`)

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use super::native_libs::{
    android_cmake_configure_args, android_host_cache_dir, build_ios_dynamic_xcframework,
    build_kit_android_shell_so, discover_android_ndk, has_rust_target_installed, ios_cdylib_spec,
    ios_dynamic_framework_rustc_args, ios_xcf_staging_dir, ios_xcf_target_dir,
    DynamicFrameworkCrate, IOS_DEVICE_RUST_TARGET, IOS_SIM_X86_64_RUST_TARGET,
};
use super::{copy_tree_filtered, write_text_file, ExportPlatformSelection};
use crate::build::apple::ios_bundle::IOS_SIM_RUST_TARGET;
use crate::build::web_bundle::copy_file_ensuring_parent;
use crate::cargo_env::{absolutize_path_from, find_workspace_root, NveSdkRoot};

const KIT_DEFAULT_ANDROID_MIN_SDK: u32 = 24;
const KIT_RUNTIME_FRAMEWORK_NAME: &str = "NveRuntime";
const KIT_RUNTIME_BUNDLE_ID: &str = "dev.nve.runtime";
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
            Self::Rn => "@nve/react-native",
            Self::NitroUi => "@nve/nitro-ui",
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
            Self::Rn => "15.1",
            Self::NitroUi => "16.0",
        }
    }
}

fn default_kit_modules() -> Vec<String> {
    vec!["canvas".to_owned(), "svg".to_owned()]
}

fn resolve_sdk_root_for_kit(sdk_root_opt: Option<&Path>, cwd: &Path) -> Result<NveSdkRoot, String> {
    let root = match sdk_root_opt {
        Some(p) => absolutize_path_from(p, cwd),
        None => find_workspace_root(),
    };
    if !root.join("packages/core/runtime/Cargo.toml").is_file() {
        return Err(format!(
            "could not locate NVE SDK root at '{}' (expected packages/core/runtime/Cargo.toml)",
            root.display()
        ));
    }
    Ok(NveSdkRoot(root))
}

fn resolve_target_dir(sdk_root: &Path) -> PathBuf {
    env::var_os("CARGO_TARGET_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| sdk_root.join("target"))
}

/// Executes or dry-runs `nve build --kit rn|nitro-ui`.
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
        None => sdk_root.path().join(kit.default_rel_dir()),
    };
    let target_dir = resolve_target_dir(sdk_root.path());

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
    crate::codegen::run_codegen_abi(sdk_root.path(), false)?;

    println!("==> Staging shared Apple/C++/Swift host runtime into {}...", kit_dir.display());
    stage_kit_apple_host(sdk_root.path(), &kit_dir, kit == HostKit::NitroUi)?;
    if kit == HostKit::NitroUi {
        println!("==> Staging shared Android Java host sources into {}...", kit_dir.display());
        stage_kit_android_host(sdk_root.path(), &kit_dir)?;
    }

    let mut notes = Vec::new();
    let min_ios = kit.min_ios();
    if platforms.has_ios() {
        if env::consts::OS != "macos" {
            if platforms.explicit {
                return Err("building iOS NveRuntime.xcframework requires macOS with Xcode".to_owned());
            }
            notes.push("ios: skipped (non-macOS host)".to_owned());
        } else {
            let xcf_target_dir = ios_xcf_target_dir(&target_dir, min_ios);
            let staging_root =
                ios_xcf_staging_dir(&target_dir, KIT_RUNTIME_FRAMEWORK_NAME, min_ios);
            let manifest_path = sdk_root.path().join("Cargo.toml");
            let krate = DynamicFrameworkCrate {
                manifest_path: &manifest_path,
                working_dir: sdk_root.path(),
                package: "nve-runtime",
                package_id: "",
                artifact_name: "nve_runtime",
                locked: sdk_root.path().join("Cargo.lock").is_file(),
                target_dir: &xcf_target_dir,
                workspace_root: sdk_root.path(),
            };
            let xcf_out = kit_dir.join("ios").join(format!("{KIT_RUNTIME_FRAMEWORK_NAME}.xcframework"));
            let xcf = build_ios_dynamic_xcframework(
                &krate,
                KIT_RUNTIME_FRAMEWORK_NAME,
                KIT_RUNTIME_BUNDLE_ID,
                KIT_RUNTIME_VERSION,
                &xcf_out,
                &staging_root,
                release,
                &platforms,
                min_ios,
            )?;
            notes.push(format!("ios: {}", xcf.display()));
        }
    }

    if !platforms.android_abis.is_empty() {
        let modules = default_kit_modules();
        match discover_android_ndk() {
            Some(ndk) => {
                for &abi in &platforms.android_abis {
                    let shell_so = build_kit_android_shell_so(
                        &sdk_root,
                        &target_dir,
                        &kit_dir,
                        KIT_DEFAULT_ANDROID_MIN_SDK,
                        release,
                        &modules,
                        &ndk,
                        abi,
                    )?;
                    notes.push(format!("android ({}): {}", abi.jni_dir(), shell_so.display()));
                }
            }
            None if platforms.explicit => {
                return Err(
                    "Android NDK not found (set $ANDROID_NDK_HOME or install NDK under ~/Library/Android/sdk/ndk)"
                        .to_owned(),
                );
            }
            None => {
                notes.push(
                    "android: skipped libnve_android_shell.so (Android NDK not detected)".to_owned(),
                );
            }
        }
    }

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
    sdk_root: &NveSdkRoot,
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
        "  ios {}/ios/nve-host (packages/backends/apple, hosts/ios-shell/RCTNveComponentView, host-cxx + canvas/svg headers{})\n",
        kit_dir.display(),
        if kit == HostKit::NitroUi { ", host-swift" } else { "" }
    ));
    if kit == HostKit::NitroUi {
        out.push_str(&format!(
            "  android {}/android/nve-host/java (packages/core/host-java, packages/backends/android)\n",
            kit_dir.display()
        ));
    }
    out.push('\n');

    out.push_str("[2/3] iOS dynamic NveRuntime.xcframework (nve-runtime cdylib)\n");
    if platforms.has_ios() {
        let xcf_target_dir = ios_xcf_target_dir(target_dir, min_ios);
        let staging_root = ios_xcf_staging_dir(target_dir, KIT_RUNTIME_FRAMEWORK_NAME, min_ios);
        let manifest_path = sdk_root.path().join("Cargo.toml");
        let krate = DynamicFrameworkCrate {
            manifest_path: &manifest_path,
            working_dir: sdk_root.path(),
            package: "nve-runtime",
            package_id: "",
            artifact_name: "nve_runtime",
            locked: sdk_root.path().join("Cargo.lock").is_file(),
            target_dir: &xcf_target_dir,
            workspace_root: sdk_root.path(),
        };
        let rustc_args = ios_dynamic_framework_rustc_args(KIT_RUNTIME_FRAMEWORK_NAME);
        let has_x64_sim =
            platforms.ios_sim && has_rust_target_installed(IOS_SIM_X86_64_RUST_TARGET, sdk_root.path());
        for (enabled, triple) in [
            (platforms.ios_sim, IOS_SIM_RUST_TARGET),
            (has_x64_sim, IOS_SIM_X86_64_RUST_TARGET),
            (platforms.ios_device, IOS_DEVICE_RUST_TARGET),
        ] {
            if !enabled {
                continue;
            }
            let cmd = ios_cdylib_spec(&krate, triple, release, None, min_ios)
                .cargo_args_with_rustc(&rustc_args)
                .join(" ");
            out.push_str(&format!("  cmd  cargo {cmd}\n"));
        }
        if has_x64_sim {
            out.push_str(&format!(
                "  cmd  lipo -create ... -output {}/universal-sim/{KIT_RUNTIME_FRAMEWORK_NAME}\n",
                staging_root.display()
            ));
        }
        out.push_str(&format!(
            "  cmd  xcodebuild -create-xcframework -framework ... -output {}/ios/{KIT_RUNTIME_FRAMEWORK_NAME}.xcframework\n\n",
            kit_dir.display()
        ));
    } else {
        out.push_str("  skip (iOS not selected in --platforms)\n\n");
    }

    out.push_str("[3/3] Android JNI runtime (libnve_android_shell.so)\n");
    if platforms.android_abis.is_empty() {
        out.push_str("  skip (Android not selected in --platforms)\n");
    } else {
        let ndk = discover_android_ndk().unwrap_or_else(|| PathBuf::from("<ANDROID_NDK_HOME>"));
        for &abi in &platforms.android_abis {
            let build_dir = android_host_cache_dir(target_dir, abi, release, &modules);
            let rt_lib = target_dir.join(abi.rust_triple()).join(profile).join("libnve_runtime.a");
            let cfg = android_cmake_configure_args(
                &sdk_root.path().join("hosts/android-shell"),
                &build_dir,
                &ndk,
                abi,
                KIT_DEFAULT_ANDROID_MIN_SDK,
                release,
                &modules,
                &rt_lib,
                true,
            );
            out.push_str(&format!("  abi  {} ({})\n", abi.jni_dir(), abi.rust_triple()));
            out.push_str(&format!("  cmd  cmake {}\n", cfg.join(" ")));
            out.push_str(&format!(
                "  out  {}/android/src/main/jniLibs/{}/libnve_android_shell.so\n",
                kit_dir.display(),
                abi.jni_dir()
            ));
        }
    }
    out
}

/// Stages shared Apple/C++/Swift host sources into `<kit_dir>/ios/nve-host/` (gitignored).
fn stage_kit_apple_host(
    sdk_root: &Path,
    kit_dir: &Path,
    nitro_swiftpm: bool,
) -> Result<(), String> {
    let ios_host = kit_dir.join("ios/nve-host");
    if ios_host.exists() {
        fs::remove_dir_all(&ios_host)
            .map_err(|e| format!("failed to clean '{}': {e}", ios_host.display()))?;
    }
    copy_tree_filtered(&sdk_root.join("packages/backends/apple"), &ios_host.join("apple"), &|p| {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if p.is_dir() {
            return !matches!(name, "Tests" | "tests" | ".build" | "build");
        }
        if name.starts_with("NveAppKitSurfaceView")
            || name.starts_with("NveMacInputField")
            || name.starts_with("NveMacLabelField")
        {
            return false;
        }
        if nitro_swiftpm
            && matches!(name, "NveAppleComponentViewBase.h" | "NveUiKitSurfaceView.h")
        {
            return false;
        }
        matches!(p.extension().and_then(|e| e.to_str()), Some("h" | "hpp" | "m" | "mm"))
    })?;

    if nitro_swiftpm {
        let pub_headers = ios_host.join("public-headers");
        copy_file_ensuring_parent(
            &sdk_root.join("hosts/ios-shell/RCTNveComponentView.h"),
            &pub_headers.join("RCTNveComponentView.h"),
        )?;
        copy_file_ensuring_parent(
            &sdk_root.join("packages/backends/apple/NveUiKitSurfaceView.h"),
            &pub_headers.join("NveUiKitSurfaceView.h"),
        )?;
        copy_file_ensuring_parent(
            &sdk_root.join("packages/backends/apple/NveAppleComponentViewBase.h"),
            &pub_headers.join("NveAppleComponentViewBase.h"),
        )?;
        copy_file_ensuring_parent(
            &sdk_root.join("hosts/ios-shell/RCTNveComponentView.mm"),
            &ios_host.join("ios-shell/RCTNveComponentView.mm"),
        )?;
        for rel_hdr in [
            "nve/host/api.h",
            "nve/generated/nve_abi.generated.h",
            "nve/generated/nve_runtime_abi.generated.h",
        ] {
            copy_file_ensuring_parent(
                &sdk_root.join("packages/core/host-cxx/include").join(rel_hdr),
                &pub_headers.join(rel_hdr),
            )?;
        }
        write_text_file(
            &pub_headers.join("NveAppleHost.h"),
            "#pragma once\n\n#import \"RCTNveComponentView.h\"\n",
        )?;
        write_text_file(
            &pub_headers.join("module.modulemap"),
            "module NveAppleHost {\n  umbrella header \"NveAppleHost.h\"\n  export *\n}\n",
        )?;
        copy_tree_filtered(
            &sdk_root.join("packages/core/host-swift/Sources/NveHost"),
            &ios_host.join("host-swift"),
            &|p| p.is_dir() || p.extension().and_then(|e| e.to_str()) == Some("swift"),
        )?;
    } else {
        for f in ["RCTNveComponentView.h", "RCTNveComponentView.mm"] {
            copy_file_ensuring_parent(
                &sdk_root.join("hosts/ios-shell").join(f),
                &ios_host.join("ios-shell").join(f),
            )?;
        }
    }

    let include_dst = ios_host.join("include");
    for hdr_root in [
        sdk_root.join("packages/core/host-cxx/include"),
        sdk_root.join("packages/modules/canvas/cxx/include"),
        sdk_root.join("packages/modules/svg/cxx/include"),
    ] {
        copy_tree_filtered(&hdr_root, &include_dst, &|p| {
            p.is_dir() || matches!(p.extension().and_then(|e| e.to_str()), Some("h" | "hpp"))
        })?;
    }
    Ok(())
}

/// Stages shared pure-Android Java host sources into `<kit_dir>/android/nve-host/java/`
/// (gitignored) so `@nve/nitro-ui` stays self-contained when copied into `node_modules/`.
fn stage_kit_android_host(sdk_root: &Path, kit_dir: &Path) -> Result<(), String> {
    let java_dst = kit_dir.join("android/nve-host/java");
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
