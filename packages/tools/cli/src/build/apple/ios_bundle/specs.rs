//! Cargo, CMake, and Apple SDK specification builders for iOS Simulator builds.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::super::clip::{merge_app_clip_features, ResolvedAppClipCrate};
use crate::build::host_cache::{
    cmake_build_type, host_variant_suffix, modules_cache_key, push_apple_clang_pins,
    push_cmake_dead_strip_args, runtime_staticlib_spec, CmakeDeadStripTarget,
};
use crate::build::options::AppFeatureSelection;
use crate::cargo_env::{AppContext, ArtifactKind, BuildArtifactSpec, BuildProfile};

pub(crate) const IOS_SIM_RUST_TARGET: &str = "aarch64-apple-ios-sim";
pub(crate) const IOS_SIM_CMAKE_TARGET: &str = "nv_ios_shell";

/// Shared iOS Simulator host CMake build directory:
/// `<target_dir>/nv-hosts/ios-sim-shell-<profile>[-nowire][-size][-static-<key>]-ios<min_ios>-<modules_key>/`.
pub(crate) fn ios_sim_host_cache_dir(
    target_dir: &Path,
    profile: BuildProfile,
    wire_enabled: bool,
    static_app_key: Option<&str>,
    min_ios: &str,
    modules: &[String],
) -> PathBuf {
    let prof = if profile.is_release() { "release" } else { "debug" };
    let variant = host_variant_suffix(wire_enabled, profile.is_size_opt(), static_app_key);
    let key = modules_cache_key(modules);
    target_dir
        .join("nv-hosts")
        .join(format!("ios-sim-shell-{prof}{variant}-ios{min_ios}-{key}"))
}

pub(crate) fn ios_cargo_env(sdkroot: Option<&str>, min_ios: &str) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    if let Some(root) = sdkroot
        && !root.trim().is_empty()
    {
        env.insert("SDKROOT".to_owned(), root.trim().to_owned());
    }
    env.insert("IPHONEOS_DEPLOYMENT_TARGET".to_owned(), min_ios.to_owned());
    env
}

/// Cargo spec to prebuild `libnv_runtime.a` for an iOS Rust target triple.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ios_runtime_staticlib_spec(
    sdk_root: &Path,
    target_dir: &Path,
    rust_triple: &str,
    profile: BuildProfile,
    wire_enabled: bool,
    sdkroot: Option<&str>,
    min_ios: &str,
) -> BuildArtifactSpec {
    runtime_staticlib_spec(
        sdk_root,
        target_dir,
        Some(rust_triple),
        profile,
        wire_enabled,
        ios_cargo_env(sdkroot, min_ios),
        ".a",
    )
}

/// Cargo spec to prebuild `libnv_runtime.a` for `aarch64-apple-ios-sim`.
pub(crate) fn ios_sim_runtime_spec(
    sdk_root: &Path,
    target_dir: &Path,
    profile: BuildProfile,
    wire_enabled: bool,
    sdkroot: Option<&str>,
    min_ios: &str,
) -> BuildArtifactSpec {
    ios_runtime_staticlib_spec(
        sdk_root, target_dir, IOS_SIM_RUST_TARGET, profile, wire_enabled, sdkroot, min_ios,
    )
}

/// Shared Cargo spec to cross-compile an iOS app `cdylib` for simulator or physical device.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ios_app_cdylib_spec(
    app: &AppContext,
    rust_triple: &str,
    crate_type_override: Option<&'static str>,
    profile: BuildProfile,
    features: AppFeatureSelection<'_>,
    sdkroot: Option<&str>,
    min_ios: &str,
) -> BuildArtifactSpec {
    BuildArtifactSpec {
        manifest_path: Some(app.manifest_path.clone()),
        working_dir: app.manifest_dir.clone(),
        package: app.package_name.clone(),
        package_id: app.package_id.clone(),
        artifact_name: app.lib_name.clone(),
        kind: ArtifactKind::Cdylib,
        crate_type_override,
        target_triple: Some(rust_triple.to_owned()),
        no_default_features: features.no_default_features,
        features: features.features.to_vec(),
        profile,
        custom_profile: None,
        locked: app.has_lockfile,
        target_dir: Some(app.target_directory.clone()),
        env: ios_cargo_env(sdkroot, min_ios),
        expected_suffix: ".dylib".to_owned(),
    }
}

/// Shared Cargo spec to cross-compile an iOS App Clip `cdylib` for simulator or physical device.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ios_app_clip_cdylib_spec(
    app: &AppContext,
    clip_crate: Option<&ResolvedAppClipCrate>,
    clip: &nativeview_cli::manifest::AppleAppClipSection,
    rust_triple: &str,
    crate_type_override: Option<&'static str>,
    profile: BuildProfile,
    cli_features: AppFeatureSelection<'_>,
    sdkroot: Option<&str>,
    min_ios: &str,
) -> BuildArtifactSpec {
    let (no_default_features, merged_features) = merge_app_clip_features(clip, cli_features);
    let mut spec = ios_app_cdylib_spec(
        app,
        rust_triple,
        crate_type_override,
        profile,
        AppFeatureSelection { no_default_features, features: &merged_features },
        sdkroot,
        min_ios,
    );
    if let Some(resolved) = clip_crate {
        spec.manifest_path = Some(resolved.manifest_path.clone());
        spec.working_dir = resolved.manifest_dir.clone();
        spec.package = resolved.package_name.clone();
        spec.package_id = String::new();
        spec.artifact_name = resolved.lib_name.clone();
    } else if let Some(pkg) = &clip.package {
        spec.package = pkg.clone();
        spec.package_id = String::new();
        spec.artifact_name = pkg.replace('-', "_");
    }
    spec.custom_profile = clip.profile.clone();
    spec
}

/// Cargo spec to cross-compile the app's `cdylib` for `aarch64-apple-ios-sim`.
pub(crate) fn ios_sim_app_cdylib_spec(
    app: &AppContext,
    profile: BuildProfile,
    features: AppFeatureSelection<'_>,
    sdkroot: Option<&str>,
    min_ios: &str,
) -> BuildArtifactSpec {
    ios_app_cdylib_spec(app, IOS_SIM_RUST_TARGET, None, profile, features, sdkroot, min_ios)
}

/// Cargo spec to cross-compile an App Clip `cdylib` for `aarch64-apple-ios-sim`.
pub(crate) fn ios_sim_app_clip_cdylib_spec(
    app: &AppContext,
    clip_crate: Option<&ResolvedAppClipCrate>,
    clip: &nativeview_cli::manifest::AppleAppClipSection,
    profile: BuildProfile,
    cli_features: AppFeatureSelection<'_>,
    sdkroot: Option<&str>,
    min_ios: &str,
) -> BuildArtifactSpec {
    ios_app_clip_cdylib_spec(
        app, clip_crate, clip, IOS_SIM_RUST_TARGET, None, profile, cli_features, sdkroot, min_ios,
    )
}

/// Extra rustc flags for release App Clip cdylib builds when no custom `[apple.app_clip].profile` is set.
pub(crate) fn app_clip_size_opt_rustc_args(
    clip: &nativeview_cli::manifest::AppleAppClipSection,
    release: bool,
) -> Vec<String> {
    if release && clip.profile.is_none() {
        vec![
            "-C".to_owned(),
            "strip=symbols".to_owned(),
            "-C".to_owned(),
            "opt-level=s".to_owned(),
        ]
    } else {
        Vec::new()
    }
}

/// Deterministic CMake configure args for `hosts/ios-shell` targeting `iphonesimulator` arm64.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ios_sim_cmake_configure_args(
    source_dir: &Path,
    build_dir: &Path,
    profile: BuildProfile,
    modules: &[String],
    prebuilt_runtime_lib: &Path,
    static_app: bool,
    min_ios: &str,
    use_ninja: bool,
) -> Vec<String> {
    let mut args = vec![
        "-S".to_owned(),
        source_dir.display().to_string(),
        "-B".to_owned(),
        build_dir.display().to_string(),
    ];
    if use_ninja {
        args.push("-G".to_owned());
        args.push("Ninja".to_owned());
    }
    args.push("-DCMAKE_SYSTEM_NAME=iOS".to_owned());
    args.push("-DCMAKE_OSX_SYSROOT=iphonesimulator".to_owned());
    args.push("-DCMAKE_OSX_ARCHITECTURES=arm64".to_owned());
    args.push(format!("-DCMAKE_OSX_DEPLOYMENT_TARGET={min_ios}"));
    args.push(format!("-DCMAKE_Swift_COMPILER_TARGET=arm64-apple-ios{min_ios}-simulator"));
    args.push(format!("-DCMAKE_BUILD_TYPE={}", cmake_build_type(profile)));
    args.push("-DNV_SKIP_CODEGEN=ON".to_owned());
    args.push(format!("-DNV_RUNTIME_CARGO_TARGET={IOS_SIM_RUST_TARGET}"));
    args.push(format!("-DNV_RUNTIME_PREBUILT_LIB={}", prebuilt_runtime_lib.display()));
    if static_app {
        args.push("-DNV_STATIC_APP=1".to_owned());
    }
    args.push("-DNV_HOST_SANITIZE=OFF".to_owned());
    args.push(format!("-DNV_MODULES={}", modules.join(";")));
    push_apple_clang_pins(&mut args);
    if profile.is_release() {
        push_cmake_dead_strip_args(&mut args, CmakeDeadStripTarget::Apple);
    }
    args
}

pub(crate) fn resolve_apple_sdk(sdk_name: &str) -> Result<String, String> {
    let out = Command::new("xcrun")
        .args(["--sdk", sdk_name, "--show-sdk-path"])
        .output()
        .map_err(|e| format!("failed to run `xcrun --sdk {sdk_name} --show-sdk-path`: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "Apple SDK '{sdk_name}' not available (`xcrun --sdk {sdk_name} --show-sdk-path` failed): {}",
            stderr.trim()
        ));
    }
    let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if path.is_empty() {
        return Err(format!("`xcrun --sdk {sdk_name} --show-sdk-path` returned an empty path"));
    }
    Ok(path)
}
