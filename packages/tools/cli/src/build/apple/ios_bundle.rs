//! iOS Simulator host shell builder, `.app` bundle packager, and `xcrun simctl` launcher.
//!
//! Layout emitted under `<out_dir>/<Executable>.app`:
//! - `<Executable>`      (real arm64 iOS Simulator Mach-O shell binary, chmod 0755)
//! - `libnv_app.dylib`  (app cdylib with `@executable_path/libnv_app.dylib`, omitted for `--pair-only`)
//! - `Info.plist`        (generated from `nativeview.toml`, linted via `plutil -lint`)
//!
//! Signed bottom-up with ad-hoc `codesign` via [`super::macos_bundle::sign_apple_bundle`].

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_cli::manifest::{ManifestAppInfo, NvManifest};

use super::clip::{app_clip_static_leaf_spec, merge_app_clip_features, ResolvedAppClipCrate};
use super::ios_device::apply_plist_build_number;
use super::macos_bundle::{run_checked, set_mode, sign_apple_bundle};
use crate::build::host_cache::{
    cmake_build_args, cmake_build_type, expected_cmake_generator, has_ninja_on_path,
    host_variant_suffix, locate_cmake_shell_binary, modules_cache_key, push_apple_clang_pins,
    push_cmake_dead_strip_args, reset_stale_cmake_cache, CmakeDeadStripTarget,
};
use crate::build::options::AppFeatureSelection;
use crate::build::signing::apple::{resolve_apple_signing, ApplePlatform, ResolvedAppleSigning};
use crate::build::signing::{OsEnv, SigningCliArgs};
use crate::build::static_leaf::{build_static_app_lib, BuiltStaticAppLib, StaticLeafSpec};
use crate::cargo_env::{
    build_artifact, build_artifact_with_rustc_args, AppContext, ArtifactKind, BuildArtifactSpec,
    BuildProfile, NvSdkRoot,
};

pub(crate) const IOS_SIM_RUST_TARGET: &str = "aarch64-apple-ios-sim";
pub(crate) const IOS_SIM_CMAKE_TARGET: &str = "nv_ios_shell";

/// Resolved paths inside a packaged iOS Simulator `.app` bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IosSimBundleOutput {
    pub app_bundle: PathBuf,
    pub executable_path: PathBuf,
    pub dylib_path: Option<PathBuf>,
    pub plist_path: PathBuf,
    pub bundle_id: String,
}

/// Resolved iOS Simulator device entry parsed from `xcrun simctl list devices available -j`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SimDevice {
    pub udid: String,
    pub name: String,
    pub state: String,
    pub runtime: String,
}

/// GUI launcher strategy preserving Xcode 27 `Simulator.app` -> `DeviceHub.app` fallback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SimulatorGuiApp {
    SimulatorApp(PathBuf),
    DeviceHubApp(PathBuf),
    OpenByName,
}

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
    BuildArtifactSpec {
        manifest_path: Some(sdk_root.join("Cargo.toml")),
        working_dir: sdk_root.to_path_buf(),
        package: "nativeview-runtime".to_owned(),
        package_id: String::new(),
        artifact_name: "nv_runtime".to_owned(),
        kind: ArtifactKind::Staticlib,
        crate_type_override: Some("staticlib"),
        target_triple: Some(rust_triple.to_owned()),
        no_default_features: !wire_enabled,
        features: Vec::new(),
        profile,
        custom_profile: None,
        locked: sdk_root.join("Cargo.lock").is_file(),
        target_dir: Some(target_dir.to_path_buf()),
        env: ios_cargo_env(sdkroot, min_ios),
        expected_suffix: ".a".to_owned(),
    }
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

/// Cargo spec to cross-compile the app's `cdylib` for `aarch64-apple-ios-sim`.
pub(crate) fn ios_sim_app_cdylib_spec(
    app: &AppContext,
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
        crate_type_override: None,
        target_triple: Some(IOS_SIM_RUST_TARGET.to_owned()),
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

/// Cargo spec to cross-compile an App Clip `cdylib` for `aarch64-apple-ios-sim`.
pub(crate) fn ios_sim_app_clip_cdylib_spec(
    app: &AppContext,
    clip: &nativeview_cli::manifest::AppleAppClipSection,
    profile: BuildProfile,
    cli_features: AppFeatureSelection<'_>,
    sdkroot: Option<&str>,
    min_ios: &str,
) -> BuildArtifactSpec {
    let (no_default_features, merged_features) = merge_app_clip_features(clip, cli_features);
    let mut spec = ios_sim_app_cdylib_spec(
        app,
        profile,
        AppFeatureSelection { no_default_features, features: &merged_features },
        sdkroot,
        min_ios,
    );
    if let Some(pkg) = &clip.package {
        spec.package = pkg.clone();
        spec.package_id = String::new();
        spec.artifact_name = pkg.replace('-', "_");
    }
    spec.custom_profile = clip.profile.clone();
    spec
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

/// Recursively computes the uncompressed byte size of a bundle directory.
pub(crate) fn directory_size_bytes(path: &Path) -> u64 {
    let mut total = 0u64;
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if let Ok(meta) = fs::symlink_metadata(&p) {
            if meta.is_dir() {
                total = total.saturating_add(directory_size_bytes(&p));
            } else if meta.is_file() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

fn entry_size_bytes(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_dir() {
        directory_size_bytes(path)
    } else if meta.is_file() {
        meta.len()
    } else {
        0
    }
}

fn collect_app_clip_components(bundle_dir: &Path) -> Vec<(String, u64)> {
    let mut components = Vec::new();
    let Ok(entries) = fs::read_dir(bundle_dir) else {
        return components;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() && name == "Frameworks" {
            if let Ok(fw_entries) = fs::read_dir(&path) {
                for fw in fw_entries.flatten() {
                    let fw_name = fw.file_name().to_string_lossy().into_owned();
                    let sz = entry_size_bytes(&fw.path());
                    components.push((format!("Frameworks/{fw_name}"), sz));
                }
            }
        } else {
            components.push((name, entry_size_bytes(&path)));
        }
    }
    components.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    components
}

/// Formats a deterministic per-component uncompressed size report for an App Clip bundle against
/// Apple's 15 MB (physical/NFC/QR) and 50 MB (digital) limits.
pub(crate) fn format_app_clip_size_report(bundle_dir: &Path) -> String {
    const PHYSICAL_LIMIT: u64 = 15 * 1024 * 1024;
    const DIGITAL_LIMIT: u64 = 50 * 1024 * 1024;
    const MAX_SHOWN: usize = 8;

    let components = collect_app_clip_components(bundle_dir);
    let bytes: u64 = components.iter().map(|(_, sz)| *sz).fold(0u64, u64::saturating_add);
    let mb = bytes as f64 / (1024.0 * 1024.0);

    let mut out = if bytes > DIGITAL_LIMIT {
        format!(
            "warning: App Clip bundle '{}' is {mb:.2} MB uncompressed (exceeds Apple's 50 MB digital limit and 15 MB physical/QR/NFC limit).",
            bundle_dir.display()
        )
    } else if bytes > PHYSICAL_LIMIT {
        format!(
            "note: App Clip bundle '{}' is {mb:.2} MB uncompressed (within Apple's 50 MB digital limit, exceeds 15 MB physical/QR/NFC limit).",
            bundle_dir.display()
        )
    } else {
        format!(
            "==> App Clip uncompressed size: {mb:.2} MB (within Apple's 15 MB physical/QR/NFC limit)"
        )
    };

    if !components.is_empty() {
        out.push_str("\n  breakdown:");
        let shown = components.len().min(MAX_SHOWN);
        for (name, sz) in &components[..shown] {
            let item_mb = *sz as f64 / (1024.0 * 1024.0);
            let pct = if bytes > 0 { (*sz as f64 / bytes as f64) * 100.0 } else { 0.0 };
            out.push_str(&format!("\n    {name:<34} {item_mb:>6.2} MB ({pct:>5.1}%)"));
        }
        if components.len() > MAX_SHOWN {
            let rem = &components[MAX_SHOWN..];
            let rem_bytes: u64 = rem.iter().map(|(_, sz)| *sz).fold(0u64, u64::saturating_add);
            let rem_mb = rem_bytes as f64 / (1024.0 * 1024.0);
            let rem_pct = if bytes > 0 { (rem_bytes as f64 / bytes as f64) * 100.0 } else { 0.0 };
            let label = format!("other ({} items)", rem.len());
            out.push_str(&format!("\n    {label:<34} {rem_mb:>6.2} MB ({rem_pct:>5.1}%)"));
        }
    }
    out
}

/// Reports the uncompressed App Clip bundle size and per-component breakdown against Apple's
/// 15 MB (physical/NFC/QR) and 50 MB (digital) limits.
pub(crate) fn report_app_clip_size(bundle_dir: &Path) {
    println!("{}", format_app_clip_size_report(bundle_dir));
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
    args.push(format!("-DCMAKE_BUILD_TYPE={}", cmake_build_type(profile)));
    args.push("-DNV_SKIP_CODEGEN=ON".to_owned());
    args.push(format!("-DNV_RUNTIME_PREBUILT_LIB={}", prebuilt_runtime_lib.display()));
    if static_app {
        args.push("-DNV_STATIC_APP=1".to_owned());
    }
    args.push("-DNV_HOST_SANITIZE=OFF".to_owned());
    args.push(format!("-DNV_MODULES={}", modules.join(";")));
    push_apple_clang_pins(&mut args);
    if profile.is_size_opt() {
        push_cmake_dead_strip_args(&mut args, CmakeDeadStripTarget::Apple);
    }
    args
}

use nativeview_abi::contains_ignore_ascii_case;

fn parse_ios_runtime_version(runtime: &str) -> (u32, u32, u32) {
    let Some(pos) = runtime.find("iOS-") else {
        return (0, 0, 0);
    };
    let mut nums = runtime[pos + 4..]
        .split('-')
        .take_while(|seg| !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit()))
        .filter_map(|seg| seg.parse::<u32>().ok());
    (nums.next().unwrap_or(0), nums.next().unwrap_or(0), nums.next().unwrap_or(0))
}

/// Parses `xcrun simctl list devices available -j` JSON and picks a target iOS Simulator device.
///
/// Precedence:
/// - With `query`: exact UDID or name match, then ASCII case-insensitive substring on name; among
///   matches, prefers `Booted` then newest numeric iOS runtime.
/// - Without `query`: newest `Booted` iPhone -> newest `Booted` iOS device (e.g. iPad) ->
///   newest available iPhone -> newest available iOS device.
pub(crate) fn select_simulator_device(
    devices_json: &str,
    query: Option<&str>,
) -> Result<SimDevice, String> {
    let parsed: serde_json::Value = serde_json::from_str(devices_json)
        .map_err(|e| format!("failed to parse `xcrun simctl list` JSON: {e}"))?;
    let map = parsed
        .get("devices")
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| "`xcrun simctl list` JSON missing `devices` map".to_owned())?;

    let mut candidates: Vec<SimDevice> = Vec::new();
    for (runtime, list) in map {
        if !runtime.contains("iOS") {
            continue;
        }
        let Some(arr) = list.as_array() else {
            continue;
        };
        for dev in arr {
            if !dev.get("isAvailable").and_then(serde_json::Value::as_bool).unwrap_or(false) {
                continue;
            }
            let Some(udid) = dev.get("udid").and_then(serde_json::Value::as_str) else {
                continue;
            };
            let Some(name) = dev.get("name").and_then(serde_json::Value::as_str) else {
                continue;
            };
            let state = dev
                .get("state")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("Shutdown");
            candidates.push(SimDevice {
                udid: udid.to_owned(),
                name: name.to_owned(),
                state: state.to_owned(),
                runtime: runtime.clone(),
            });
        }
    }

    if candidates.is_empty() {
        return Err("no available iOS Simulator devices found (check Xcode Simulator runtimes)".to_owned());
    }
    candidates.sort_by(|a, b| {
        parse_ios_runtime_version(&a.runtime)
            .cmp(&parse_ios_runtime_version(&b.runtime))
            .then_with(|| a.runtime.cmp(&b.runtime))
            .then_with(|| a.name.cmp(&b.name))
    });

    if let Some(raw) = query.map(str::trim).filter(|s| !s.is_empty()) {
        let exact: Vec<&SimDevice> =
            candidates.iter().filter(|d| d.udid == raw || d.name == raw).collect();
        let matches: Vec<&SimDevice> = if !exact.is_empty() {
            exact
        } else {
            candidates.iter().filter(|d| contains_ignore_ascii_case(&d.name, raw)).collect()
        };
        if let Some(booted) = matches.iter().rev().find(|d| d.state == "Booted") {
            return Ok((*booted).clone());
        }
        if let Some(newest) = matches.last() {
            return Ok((*newest).clone());
        }
        return Err(format!("no available iOS Simulator matching '{raw}'"));
    }

    if let Some(booted_iphone) =
        candidates.iter().rev().find(|d| d.state == "Booted" && d.name.contains("iPhone"))
    {
        return Ok(booted_iphone.clone());
    }
    if let Some(booted_any) = candidates.iter().rev().find(|d| d.state == "Booted") {
        return Ok(booted_any.clone());
    }
    if let Some(newest_iphone) = candidates.iter().rev().find(|d| d.name.contains("iPhone")) {
        return Ok(newest_iphone.clone());
    }
    Ok(candidates[candidates.len() - 1].clone())
}

/// Resolves the Simulator GUI app path, preserving the Xcode 27 `Simulator.app` -> `DeviceHub.app`
/// fallback documented in `docs/UPSTREAM.md`.
pub(crate) fn resolve_simulator_gui_app(dev_dir: Option<&Path>) -> SimulatorGuiApp {
    if let Some(dir) = dev_dir {
        let sim_app = dir.join("Applications").join("Simulator.app");
        if sim_app.is_dir() {
            return SimulatorGuiApp::SimulatorApp(sim_app);
        }
        if let Some(parent) = dir.parent() {
            let hub_app = parent.join("Applications").join("DeviceHub.app");
            if hub_app.is_dir() {
                return SimulatorGuiApp::DeviceHubApp(hub_app);
            }
        }
    }
    SimulatorGuiApp::OpenByName
}

fn ensure_ios_sim_target_installed() -> Result<(), String> {
    let out = Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
        .map_err(|e| format!("failed to run `rustup target list --installed`: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "`rustup target list --installed` failed with {}",
            out.status
        ));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !stdout.lines().any(|l| l.trim() == IOS_SIM_RUST_TARGET) {
        return Err(format!(
            "Rust target '{IOS_SIM_RUST_TARGET}' is not installed. Run: rustup target add {IOS_SIM_RUST_TARGET}"
        ));
    }
    Ok(())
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

fn resolve_iphonesimulator_sdkroot() -> Result<String, String> {
    resolve_apple_sdk("iphonesimulator")
}

#[allow(clippy::too_many_arguments)]
fn ensure_ios_sim_host_shell(
    sdk_root: &NvSdkRoot,
    target_dir: &Path,
    profile: BuildProfile,
    wire_enabled: bool,
    modules: &[String],
    min_ios: &str,
    sdkroot: &str,
    static_app: Option<(&Path, &str)>,
) -> Result<PathBuf, String> {
    let source_dir = sdk_root.path().join("hosts").join("ios-shell");
    if !source_dir.join("CMakeLists.txt").is_file() {
        return Err(format!("missing iOS shell CMakeLists.txt at '{}'", source_dir.display()));
    }

    println!("==> Ensuring generated ABI headers...");
    crate::codegen::ensure_sdk_abi_headers(sdk_root)?;

    let static_app_key = static_app.map(|(_, key)| key);
    let runtime_lib = if let Some((lib, _)) = static_app {
        lib.to_path_buf()
    } else if sdk_root.is_packaged_sdk() {
        let xcf = crate::cargo_env::sdk::resolve_prebuilt_xcframework(sdk_root)?
            .ok_or_else(|| "packaged SDK missing NvRuntime.xcframework".to_owned())?;
        let sim_lib = xcf.join("ios-arm64_x86_64-simulator/libnv_runtime.a");
        if sim_lib.is_file() {
            sim_lib
        } else {
            return Err(format!(
                "prebuilt NvRuntime.xcframework at '{}' missing ios-arm64_x86_64-simulator/libnv_runtime.a",
                xcf.display()
            ));
        }
    } else {
        println!("==> Prebuilding nativeview-runtime staticlib ({IOS_SIM_RUST_TARGET})...");
        let rt_spec = ios_sim_runtime_spec(
            sdk_root.path(), target_dir, profile, wire_enabled, Some(sdkroot), min_ios,
        );
        build_artifact(&rt_spec)?
    };

    let build_dir = ios_sim_host_cache_dir(
        target_dir,
        profile,
        wire_enabled,
        static_app_key,
        min_ios,
        modules,
    );
    let use_ninja = has_ninja_on_path();
    reset_stale_cmake_cache(&build_dir, &source_dir, expected_cmake_generator(use_ninja))?;

    let cfg_args = ios_sim_cmake_configure_args(
        &source_dir,
        &build_dir,
        profile,
        modules,
        &runtime_lib,
        static_app_key.is_some(),
        min_ios,
        use_ninja,
    );
    println!(
        "==> Configuring '{IOS_SIM_CMAKE_TARGET}' (modules={}, min_ios={min_ios})...",
        modules_cache_key(modules)
    );
    let cfg_status = Command::new("cmake")
        .args(&cfg_args)
        .status()
        .map_err(|e| format!("failed to run `cmake` configure: {e}"))?;
    if !cfg_status.success() {
        return Err(format!(
            "`cmake` configure for '{IOS_SIM_CMAKE_TARGET}' failed with {cfg_status}"
        ));
    }

    println!("==> Building '{IOS_SIM_CMAKE_TARGET}'...");
    let build_args = cmake_build_args(&build_dir, IOS_SIM_CMAKE_TARGET, profile, false);
    let build_status = Command::new("cmake")
        .args(&build_args)
        .status()
        .map_err(|e| format!("failed to run `cmake --build`: {e}"))?;
    if !build_status.success() {
        return Err(format!(
            "`cmake --build` for '{IOS_SIM_CMAKE_TARGET}' failed with {build_status}"
        ));
    }

    locate_cmake_shell_binary(&build_dir, IOS_SIM_CMAKE_TARGET, profile, "").ok_or_else(|| {
        format!(
            "CMake build succeeded but '{IOS_SIM_CMAKE_TARGET}' was not found under '{}'",
            build_dir.display()
        )
    })
}

/// Packages `shell_binary` and optional `app_dylib` into a signed iOS Simulator `<Executable>.app`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn package_ios_sim_app_bundle(
    out_dir: &Path,
    manifest_dir: &Path,
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    shell_binary: &Path,
    app_dylib: Option<&Path>,
    signing: &ResolvedAppleSigning,
    app_clip: bool,
    release: bool,
    build_number: Option<&str>,
) -> Result<IosSimBundleOutput, String> {
    let executable = if app_clip {
        manifest.resolved_app_clip_executable(info)
    } else {
        manifest.resolved_executable(info)
    };
    let bundle_id = if app_clip {
        manifest.resolved_app_clip_id(info)
    } else {
        manifest.resolved_id(info)
    };
    let app_bundle = out_dir.join(format!("{executable}.app"));

    if app_bundle.exists() {
        fs::remove_dir_all(&app_bundle).map_err(|e| {
            format!("failed to clean previous bundle '{}': {e}", app_bundle.display())
        })?;
    }
    fs::create_dir_all(&app_bundle)
        .map_err(|e| format!("failed to create '{}': {e}", app_bundle.display()))?;

    let executable_path = app_bundle.join(&executable);
    fs::copy(shell_binary, &executable_path).map_err(|e| {
        format!(
            "failed to copy iOS shell binary '{}' -> '{}': {e}",
            shell_binary.display(),
            executable_path.display()
        )
    })?;
    set_mode(&executable_path, 0o755)?;

    let dylib_path = match app_dylib {
        Some(src) => {
            let dest = app_bundle.join("libnv_app.dylib");
            fs::copy(src, &dest).map_err(|e| {
                format!("failed to copy app dylib '{}' -> '{}': {e}", src.display(), dest.display())
            })?;
            set_mode(&dest, 0o755)?;
            run_checked(
                "install_name_tool",
                &[
                    "-id".to_owned(),
                    "@executable_path/libnv_app.dylib".to_owned(),
                    dest.display().to_string(),
                ],
            )?;
            Some(dest)
        }
        None => {
            // Remove any stale `libnv_app.dylib` left in `out_dir` from an earlier dynamic build.
            let stale = out_dir.join("libnv_app.dylib");
            if stale.exists() {
                let _ = fs::remove_file(&stale);
            }
            None
        }
    };

    let plist_path = app_bundle.join("Info.plist");
    let plist_xml = if app_clip {
        manifest
            .emit_ios_app_clip_sim_info_plist(info)
            .ok_or_else(|| "App Clip requested but [apple.app_clip] is not configured in nativeview.toml".to_owned())?
    } else {
        manifest.emit_ios_sim_info_plist(info)
    };
    let plist_xml = apply_plist_build_number(&plist_xml, build_number);
    fs::write(&plist_path, plist_xml)
        .map_err(|e| format!("failed to write '{}': {e}", plist_path.display()))?;
    if manifest.app.has_package_artwork() {
        let catalog = app_bundle.join("Assets.xcassets");
        super::assets::generate_ios_xcassets(manifest_dir, &manifest.app, &catalog)?;
        super::assets::compile_ios_xcassets(&catalog, &app_bundle, "iphonesimulator", &manifest.apple.min_ios)?;
        fs::remove_dir_all(&catalog).map_err(|e| format!("failed to remove '{}': {e}", catalog.display()))?;
    }
    run_checked("plutil", &["-lint".to_owned(), plist_path.display().to_string()])?;
    let resolved_assets = manifest.resolved_assets(app_clip);
    crate::build::assets_stage::stage_assets(&crate::build::assets_stage::AssetStageSpec {
        manifest_dir,
        bundle_root: &app_bundle,
        cdn_out_dir: out_dir,
        assets: &resolved_assets,
        bundle_is_assets_dir: false,
    })?;

    if app_clip && release && cfg!(target_os = "macos") {
        run_checked("strip", &["-x".to_owned(), executable_path.display().to_string()])?;
        if let Some(dylib) = dylib_path.as_deref() {
            run_checked("strip", &["-x".to_owned(), dylib.display().to_string()])?;
        }
    }

    // Ad-hoc Simulator signing has no provisioning profile; attaching restricted
    // `com.apple.developer.*` entitlements (such as associated-domains or App Clip
    // parent-application-identifiers) causes `launchd_sim` to reject launch with
    // SimXPCErrorDomain code 163 ("Security policy issue").
    let ent_xml = if signing.provisioning_profile.is_none() {
        None
    } else if app_clip {
        manifest.emit_ios_app_clip_entitlements_plist_with_team(info, signing.team_id.as_deref())
    } else {
        manifest.emit_ios_entitlements_plist_with_team(signing.team_id.as_deref())
    };
    sign_apple_bundle(
        out_dir,
        &app_bundle,
        &executable,
        &bundle_id,
        dylib_path.as_deref(),
        ent_xml.as_deref(),
        signing,
    )?;

    if app_clip {
        report_app_clip_size(&app_bundle);
    }

    Ok(IosSimBundleOutput { app_bundle, executable_path, dylib_path, plist_path, bundle_id })
}

/// Full end-to-end iOS Simulator build: prebuilds runtime + app cdylib (unless `pair_only`),
/// builds cached `hosts/ios-shell`, and packages + signs `<Executable>.app`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_ios_sim_app(
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    out_dir: &Path,
    profile: BuildProfile,
    wire_enabled: bool,
    static_link: bool,
    features: AppFeatureSelection<'_>,
    clip_crate: Option<&ResolvedAppClipCrate>,
    pair_only: bool,
    app_clip: bool,
    build_number: Option<&str>,
    signing_cli: &SigningCliArgs,
) -> Result<IosSimBundleOutput, String> {
    let release = profile.is_release();
    if app_clip && manifest.apple.app_clip.is_none() {
        return Err(
            "--app-clip requires an `[apple.app_clip]` section in nativeview.toml".to_owned(),
        );
    }
    let signing = resolve_apple_signing(
        manifest,
        signing_cli,
        None,
        ApplePlatform::IosSim,
        release,
        &app.manifest_dir,
        &OsEnv,
    )?;
    ensure_ios_sim_target_installed()?;
    let sdkroot = resolve_iphonesimulator_sdkroot()?;
    let min_ios = manifest.apple.min_ios.as_str();

    let (dylib, static_app_lib): (Option<PathBuf>, Option<BuiltStaticAppLib>) = if pair_only {
        println!(
            "==> Skipping iOS Simulator (aarch64-apple-ios-sim) app cross-compile (live-pairing thin client; Rust app runs on Mac)."
        );
        (None, None)
    } else if static_link {
        let env = ios_cargo_env(Some(&sdkroot), min_ios);
        if let Some(clip) = manifest.apple.app_clip.as_ref().filter(|_| app_clip) {
            let (clip_ndf, clip_features) = merge_app_clip_features(clip, features);
            let leaf_spec = app_clip_static_leaf_spec(
                app,
                clip_crate,
                sdk_root.path(),
                clip,
                wire_enabled,
                clip_ndf,
                &clip_features,
                profile,
                IOS_SIM_RUST_TARGET,
                env,
            );
            println!(
                "==> Building unified static runtime+app archive '{}' ({IOS_SIM_RUST_TARGET})...",
                leaf_spec.app_package_name
            );
            (None, Some(build_static_app_lib(&leaf_spec)?))
        } else {
            let leaf_spec = StaticLeafSpec::for_app(
                app,
                sdk_root.path(),
                wire_enabled,
                features,
                profile,
                Some(IOS_SIM_RUST_TARGET),
                env,
                false,
            );
            println!(
                "==> Building unified static runtime+app archive '{}' ({IOS_SIM_RUST_TARGET})...",
                leaf_spec.app_package_name
            );
            (None, Some(build_static_app_lib(&leaf_spec)?))
        }
    } else if let Some(clip) = manifest.apple.app_clip.as_ref().filter(|_| app_clip) {
        let spec =
            ios_sim_app_clip_cdylib_spec(app, clip, profile, features, Some(&sdkroot), min_ios);
        let rustc_args = if profile.is_size_opt() {
            Vec::new()
        } else {
            app_clip_size_opt_rustc_args(clip, release)
        };
        println!("==> Building App Clip cdylib '{}' ({IOS_SIM_RUST_TARGET})...", spec.package);
        (Some(build_artifact_with_rustc_args(&spec, &rustc_args)?), None)
    } else {
        println!("==> Building app cdylib '{}' ({IOS_SIM_RUST_TARGET})...", app.package_name);
        let spec = ios_sim_app_cdylib_spec(app, profile, features, Some(&sdkroot), min_ios);
        (Some(build_artifact(&spec)?), None)
    };

    let host_modules: &[String] = if app_clip {
        manifest
            .apple
            .app_clip
            .as_ref()
            .and_then(|c| c.modules.as_deref())
            .unwrap_or(&app.host_modules)
    } else {
        &app.host_modules
    };
    let shell_bin = ensure_ios_sim_host_shell(
        sdk_root,
        &app.target_directory,
        profile,
        wire_enabled,
        host_modules,
        min_ios,
        &sdkroot,
        static_app_lib.as_ref().map(BuiltStaticAppLib::as_cache_input),
    )?;
    let info = app.manifest_app_info();
    println!(
        "==> Packaging iOS Simulator {} bundle (signing: {})...",
        if app_clip { "App Clip .app" } else { ".app" },
        signing.mode_summary()
    );
    package_ios_sim_app_bundle(
        out_dir,
        &app.manifest_dir,
        manifest,
        &info,
        &shell_bin,
        dylib.as_deref(),
        &signing,
        app_clip,
        release,
        build_number,
    )
}

/// Resolves an iOS Simulator device, boots it, optionally opens Simulator/DeviceHub GUI,
/// installs the `.app` bundle, and launches it via `xcrun simctl`.
pub(crate) fn launch_ios_sim_app(
    app_bundle: &Path,
    bundle_id: &str,
    device_query: Option<&str>,
    headless: bool,
    pair_uri: Option<&str>,
    clip_url: Option<&str>,
    shell_args: &[String],
) -> Result<(), String> {
    let list_out = Command::new("xcrun")
        .args(["simctl", "list", "devices", "available", "-j"])
        .output()
        .map_err(|e| format!("failed to run `xcrun simctl list`: {e}"))?;
    if !list_out.status.success() {
        let stderr = String::from_utf8_lossy(&list_out.stderr);
        return Err(format!("`xcrun simctl list` failed: {}", stderr.trim()));
    }
    let json = String::from_utf8_lossy(&list_out.stdout);
    let device = select_simulator_device(&json, device_query)?;
    println!("==> Simulator: {} ({}, state={})", device.name, device.udid, device.state);

    if device.state == "Shutdown" {
        run_checked("xcrun", &["simctl".to_owned(), "boot".to_owned(), device.udid.clone()])?;
    }
    run_checked(
        "xcrun",
        &["simctl".to_owned(), "bootstatus".to_owned(), device.udid.clone(), "-b".to_owned()],
    )?;

    if !headless {
        let dev_dir = Command::new("xcode-select")
            .arg("-p")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()));
        match resolve_simulator_gui_app(dev_dir.as_deref()) {
            SimulatorGuiApp::SimulatorApp(path) => {
                let _ = Command::new("open")
                    .arg(&path)
                    .args(["--args", "-CurrentDeviceUDID", &device.udid])
                    .status();
            }
            SimulatorGuiApp::DeviceHubApp(path) => {
                let _ = Command::new("open").arg(&path).status();
            }
            SimulatorGuiApp::OpenByName => {
                let ok = Command::new("open")
                    .args(["-a", "Simulator", "--args", "-CurrentDeviceUDID", &device.udid])
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
                if !ok {
                    println!(
                        "note: Simulator GUI app not found; continuing install/launch on booted device {}",
                        device.udid
                    );
                }
            }
        }
    }

    let _ = Command::new("xcrun")
        .args(["simctl", "terminate", &device.udid, bundle_id])
        .output();
    println!("==> Installing {}...", app_bundle.display());
    run_checked(
        "xcrun",
        &[
            "simctl".to_owned(),
            "install".to_owned(),
            device.udid.clone(),
            app_bundle.display().to_string(),
        ],
    )?;

    println!("==> Launching {bundle_id} on {}...", device.name);
    let mut launch = Command::new("xcrun");
    launch.args(["simctl", "launch", &device.udid, bundle_id]).args(shell_args);
    if let Some(uri) = pair_uri {
        launch.env("SIMCTL_CHILD_NV_PAIR_CONNECT", uri);
    }
    if let Some(url) = clip_url {
        launch.env("SIMCTL_CHILD__XCAppClipURL", url);
    }
    let status = launch
        .status()
        .map_err(|e| format!("failed to run `xcrun simctl launch`: {e}"))?;
    if !status.success() {
        return Err(format!("`xcrun simctl launch` failed with {status}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use nativeview_cli::manifest::AppleAppClipSection;

    use super::*;

    fn write_sized_file(path: &Path, len: usize) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, vec![0u8; len]).unwrap();
    }

    #[test]
    fn format_app_clip_size_report_sorts_components_and_checks_thresholds() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("nv-clip-size-test-{nanos}"));

        // 1. Within 15 MB physical/QR/NFC limit, sorted descending by size.
        let small = root.join("SmallClip.app");
        write_sized_file(&small.join("SmallClip"), 2 * 1024 * 1024);
        write_sized_file(&small.join("Frameworks/NvApp.framework/NvApp"), 5 * 1024 * 1024);
        write_sized_file(&small.join("Assets.car"), 512 * 1024);
        write_sized_file(&small.join("Info.plist"), 2048);

        let small_report = format_app_clip_size_report(&small);
        assert!(
            small_report.contains("within Apple's 15 MB physical/QR/NFC limit"),
            "{small_report}"
        );
        let fw_pos = small_report.find("Frameworks/NvApp.framework").expect("framework listed");
        let bin_pos = small_report.find("SmallClip").expect("host binary listed");
        let assets_pos = small_report.find("Assets.car").expect("Assets.car listed");
        let plist_pos = small_report.find("Info.plist").expect("Info.plist listed");
        assert!(fw_pos < bin_pos && bin_pos < assets_pos && assets_pos < plist_pos, "{small_report}");

        // 2. Between 15 MB and 50 MB -> exceeds 15 MB physical, within 50 MB digital.
        let medium = root.join("MediumClip.app");
        write_sized_file(&medium.join("libnv_app.dylib"), 16 * 1024 * 1024);
        let medium_report = format_app_clip_size_report(&medium);
        assert!(
            medium_report.contains("within Apple's 50 MB digital limit, exceeds 15 MB physical/QR/NFC limit"),
            "{medium_report}"
        );
        assert!(medium_report.contains("libnv_app.dylib"), "{medium_report}");

        // 3. Over 50 MB -> exceeds both 50 MB digital and 15 MB physical limits.
        let large = root.join("LargeClip.app");
        write_sized_file(&large.join("LargeClip"), 51 * 1024 * 1024);
        let large_report = format_app_clip_size_report(&large);
        assert!(
            large_report.contains("exceeds Apple's 50 MB digital limit and 15 MB physical/QR/NFC limit"),
            "{large_report}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn build_artifact_spec_custom_profile_and_app_clip_size_opt_args() {
        let mut spec = BuildArtifactSpec {
            manifest_path: Some(PathBuf::from("/repo/Cargo.toml")),
            working_dir: PathBuf::from("/repo"),
            package: "demo".into(),
            package_id: String::new(),
            artifact_name: "demo".into(),
            kind: ArtifactKind::Cdylib,
            crate_type_override: None,
            target_triple: Some(IOS_SIM_RUST_TARGET.into()),
            no_default_features: true,
            features: vec!["native-clip".into()],
            profile: BuildProfile::Release,
            custom_profile: Some("clip".into()),
            locked: false,
            target_dir: Some(PathBuf::from("/repo/target")),
            env: BTreeMap::new(),
            expected_suffix: ".dylib".into(),
        };
        let args = spec.cargo_args();
        assert!(args.windows(2).any(|w| w == ["--profile", "clip"]), "{args:?}");
        assert!(!args.contains(&"--release".to_owned()), "{args:?}");
        assert_eq!(spec.output_profile_dir(), "clip");

        // Debug builds ignore custom release profile.
        spec.profile = BuildProfile::Debug;
        let dbg_args = spec.cargo_args();
        assert!(!dbg_args.contains(&"--profile".to_owned()), "{dbg_args:?}");
        assert!(!dbg_args.contains(&"--release".to_owned()), "{dbg_args:?}");
        assert_eq!(spec.output_profile_dir(), "debug");

        // Without custom profile, release App Clip uses -C strip=symbols -C opt-level=s.
        let default_clip = AppleAppClipSection::default();
        assert_eq!(
            app_clip_size_opt_rustc_args(&default_clip, true),
            vec!["-C", "strip=symbols", "-C", "opt-level=s"]
        );
        assert!(app_clip_size_opt_rustc_args(&default_clip, false).is_empty());

        // With custom profile, profile controls optimization/stripping instead of extra rustc flags.
        let custom_clip = AppleAppClipSection { profile: Some("clip".into()), ..Default::default() };
        assert!(app_clip_size_opt_rustc_args(&custom_clip, true).is_empty());
    }
}
