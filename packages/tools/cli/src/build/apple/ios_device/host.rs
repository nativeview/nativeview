//! Physical iOS static host archive (`libnv_ios_host.a`) builder and Cargo/CMake spec helpers.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::UNIX_EPOCH;

use nativeview_abi::xxh64;

use super::super::clip::{merge_app_clip_features, ResolvedAppClipCrate};
use super::super::ios_bundle::{ios_cargo_env, ios_runtime_staticlib_spec};
use super::super::macos_bundle::run_checked;
use crate::build::export_pkg::native_libs::IOS_DEVICE_RUST_TARGET;
use crate::build::host_cache::{
    cmake_build_args, cmake_build_type, expected_cmake_generator, has_ninja_on_path,
    host_variant_suffix, modules_cache_key, push_apple_clang_pins, push_cmake_dead_strip_args,
    reset_stale_cmake_cache, CmakeDeadStripTarget,
};
use crate::build::options::AppFeatureSelection;
use crate::cargo_env::{
    build_artifact, AppContext, ArtifactKind, BuildArtifactSpec, BuildProfile, NvSdkRoot,
};

pub(crate) const IOS_STATIC_HOST_CMAKE_TARGET: &str = "nv_ios_shell_archive_inputs";
pub(crate) const NV_APP_FRAMEWORK_NAME: &str = "NvApp";
const MERGED_HOST_STAMP_SEED: u64 = 0x4E56_494F_5348_4F53;

/// Parsed transitive link manifest emitted by `nv_write_ios_link_manifest` in `hosts/ios-shell`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct IosLinkManifest {
    pub archive_inputs: Vec<PathBuf>,
    pub frameworks: Vec<String>,
    pub link_flags: Vec<String>,
    /// Valid `.framework` bundles discovered in CMake targets (`FRAMEWORK_BUNDLE:`).
    pub framework_bundles: Vec<PathBuf>,
    /// Bare shared libraries (`.dylib`) discovered in CMake targets; rejected on iOS device per TN2435.
    pub runtime_libs: Vec<PathBuf>,
}

/// Shared static iOS host CMake build directory:
/// `<target_dir>/nv-hosts/ios-host-<sdk>-<profile>[-nowire][-size][-static-<key>]-ios<min_ios>-<modules_key>/`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ios_static_host_cache_dir(
    target_dir: &Path,
    sdk_name: &str,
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
        .join(format!("ios-host-{sdk_name}-{prof}{variant}-ios{min_ios}-{key}"))
}

/// Cargo spec to cross-compile the app's `cdylib` for `aarch64-apple-ios`.
pub(crate) fn ios_device_app_cdylib_spec(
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
        crate_type_override: Some("cdylib"),
        target_triple: Some(IOS_DEVICE_RUST_TARGET.to_owned()),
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

/// Cargo spec to cross-compile an App Clip `cdylib` for `aarch64-apple-ios`.
pub(crate) fn ios_device_app_clip_cdylib_spec(
    app: &AppContext,
    clip_crate: Option<&ResolvedAppClipCrate>,
    clip: &nativeview_cli::manifest::AppleAppClipSection,
    profile: BuildProfile,
    cli_features: AppFeatureSelection<'_>,
    sdkroot: Option<&str>,
    min_ios: &str,
) -> BuildArtifactSpec {
    let (no_default_features, merged_features) = merge_app_clip_features(clip, cli_features);
    let mut spec = ios_device_app_cdylib_spec(
        app,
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

/// Rustc args for compiling an iOS device App Clip dynamic framework (`NvApp.framework/NvApp`).
/// On release builds, preserves usable DWARF (`-C debuginfo=2 -C strip=none`) through linking so
/// `dsymutil` extracts matching `.dSYM`s before post-extraction `strip -x` (and adds `-C opt-level=s`
/// when no custom `[apple.app_clip].profile` is configured).
pub(crate) fn ios_device_app_clip_rustc_args(
    framework_name: &str,
    clip: &nativeview_cli::manifest::AppleAppClipSection,
    release: bool,
) -> Vec<String> {
    let mut args = vec![
        "-C".to_owned(),
        format!("link-arg=-Wl,-install_name,@rpath/{framework_name}.framework/{framework_name}"),
    ];
    if release {
        args.push("-C".to_owned());
        args.push("debuginfo=2".to_owned());
        args.push("-C".to_owned());
        args.push("strip=none".to_owned());
        if clip.profile.is_none() {
            args.push("-C".to_owned());
            args.push("opt-level=s".to_owned());
        }
    }
    args
}

/// Deterministic CMake configure args for `hosts/ios-shell` static host archive (`iphoneos` / `iphonesimulator`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn ios_static_host_cmake_configure_args(
    source_dir: &Path,
    build_dir: &Path,
    sdk_name: &str,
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
    args.push(format!("-DCMAKE_OSX_SYSROOT={sdk_name}"));
    args.push("-DCMAKE_OSX_ARCHITECTURES=arm64".to_owned());
    args.push(format!("-DCMAKE_OSX_DEPLOYMENT_TARGET={min_ios}"));
    let swift_target = if sdk_name == "iphoneos" {
        format!("arm64-apple-ios{min_ios}")
    } else {
        format!("arm64-apple-ios{min_ios}-simulator")
    };
    args.push(format!("-DCMAKE_Swift_COMPILER_TARGET={swift_target}"));
    args.push(format!("-DCMAKE_BUILD_TYPE={}", cmake_build_type(profile)));
    args.push("-DNV_SKIP_CODEGEN=ON".to_owned());
    args.push("-DNV_IOS_BUILD_STATIC_HOST=ON".to_owned());
    let rust_triple = if sdk_name == "iphoneos" {
        IOS_DEVICE_RUST_TARGET
    } else {
        super::super::ios_bundle::IOS_SIM_RUST_TARGET
    };
    args.push(format!("-DNV_RUNTIME_CARGO_TARGET={rust_triple}"));
    args.push(format!("-DNV_RUNTIME_PREBUILT_LIB={}", prebuilt_runtime_lib.display()));
    if static_app {
        args.push("-DNV_STATIC_APP=1".to_owned());
    }
    args.push("-DNV_HOST_SANITIZE=OFF".to_owned());
    args.push(format!("-DNV_MODULES={}", modules.join(";")));
    push_apple_clang_pins(&mut args);
    if profile.is_release() {
        args.push("-DNV_ALLOW_PRIVATE_APIS=OFF".to_owned());
        args.push("-DCMAKE_C_FLAGS=-DNV_ALLOW_PRIVATE_APIS=0".to_owned());
        args.push("-DCMAKE_CXX_FLAGS=-DNV_ALLOW_PRIVATE_APIS=0".to_owned());
        args.push("-DCMAKE_OBJC_FLAGS=-DNV_ALLOW_PRIVATE_APIS=0".to_owned());
        args.push("-DCMAKE_OBJCXX_FLAGS=-DNV_ALLOW_PRIVATE_APIS=0".to_owned());
        push_cmake_dead_strip_args(&mut args, CmakeDeadStripTarget::Apple);
    }
    args
}

fn is_dylib_path(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed
        .len()
        .checked_sub(6)
        .is_some_and(|s| trimmed.is_char_boundary(s) && trimmed[s..].eq_ignore_ascii_case(".dylib"))
}

fn push_unique_runtime_lib(runtime_libs: &mut Vec<PathBuf>, pb: PathBuf) {
    if pb.as_os_str().is_empty() {
        return;
    }
    let dup = runtime_libs
        .iter()
        .any(|existing| existing == &pb || existing.file_name() == pb.file_name());
    if !dup {
        runtime_libs.push(pb);
    }
}

/// Parses `nv_ios_link_manifest.txt` produced by `nv_write_ios_link_manifest`.
pub(crate) fn parse_ios_link_manifest(text: &str) -> IosLinkManifest {
    let mut out = IosLinkManifest::default();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(p) = line.strip_prefix("OBJECT:") {
            let pb = PathBuf::from(p.trim());
            if !pb.as_os_str().is_empty() && !out.archive_inputs.contains(&pb) {
                out.archive_inputs.push(pb);
            }
        } else if let Some(p) = line.strip_prefix("LIB:") {
            let trimmed = p.trim();
            if is_dylib_path(trimmed) {
                push_unique_runtime_lib(&mut out.runtime_libs, PathBuf::from(trimmed));
            } else {
                let pb = PathBuf::from(trimmed);
                if !pb.as_os_str().is_empty() && !out.archive_inputs.contains(&pb) {
                    out.archive_inputs.push(pb);
                }
            }
        } else if let Some(fb) = line.strip_prefix("FRAMEWORK_BUNDLE:") {
            let pb = PathBuf::from(fb.trim());
            if !pb.as_os_str().is_empty() && !out.framework_bundles.contains(&pb) {
                out.framework_bundles.push(pb);
            }
        } else if let Some(shared) = line
            .strip_prefix("SHARED_LIBS:")
            .or_else(|| line.strip_prefix("SHARED_LIB:"))
            .or_else(|| line.strip_prefix("DYLIB:"))
        {
            for item in shared.split(';').map(str::trim).filter(|s| !s.is_empty()) {
                push_unique_runtime_lib(&mut out.runtime_libs, PathBuf::from(item));
            }
        } else if let Some(fw) = line.strip_prefix("FRAMEWORK:") {
            let fw = fw.trim().to_owned();
            if !fw.is_empty() && !out.frameworks.contains(&fw) {
                out.frameworks.push(fw);
            }
        } else if let Some(fl) = line.strip_prefix("LINKFLAG:") {
            let fl = fl.trim().to_owned();
            if !fl.is_empty() && !out.link_flags.contains(&fl) {
                out.link_flags.push(fl);
            }
        }
    }
    out
}

fn compute_archive_stamp(inputs: &[PathBuf]) -> Result<String, String> {
    let mut buf = Vec::with_capacity(inputs.len() * 64);
    for p in inputs {
        let meta = fs::metadata(p)
            .map_err(|e| format!("missing archive input '{}': {e}", p.display()))?;
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0u128, |d| d.as_nanos());
        let s = p.display().to_string();
        buf.extend_from_slice(&(s.len() as u64).to_le_bytes());
        buf.extend_from_slice(s.as_bytes());
        buf.extend_from_slice(&meta.len().to_le_bytes());
        buf.extend_from_slice(&mtime.to_le_bytes());
    }
    Ok(format!("{:016x}", xxh64(&buf, MERGED_HOST_STAMP_SEED)))
}

pub(crate) fn build_host_archive(inputs: &[PathBuf], output: &Path) -> Result<(), String> {
    if inputs.is_empty() {
        return Err("iOS link manifest contained no archive inputs".to_owned());
    }
    let stamp = compute_archive_stamp(inputs)?;
    let stamp_path = output.with_extension("a.stamp");
    if output.is_file()
        && fs::read_to_string(&stamp_path)
            .ok()
            .is_some_and(|s| s.trim() == stamp)
    {
        return Ok(());
    }
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    let mut args = vec![
        "libtool".to_owned(),
        "-static".to_owned(),
        "-no_warning_for_no_symbols".to_owned(),
        "-o".to_owned(),
        output.display().to_string(),
    ];
    for input in inputs {
        args.push(input.display().to_string());
    }
    run_checked("xcrun", &args)?;
    fs::write(&stamp_path, format!("{stamp}\n"))
        .map_err(|e| format!("failed to write '{}': {e}", stamp_path.display()))?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn ensure_ios_static_host(
    sdk_root: &NvSdkRoot,
    target_dir: &Path,
    sdk_name: &str,
    rust_triple: &str,
    profile: BuildProfile,
    wire_enabled: bool,
    modules: &[String],
    min_ios: &str,
    sdkroot: &str,
    static_app: Option<(&Path, &str)>,
) -> Result<(PathBuf, IosLinkManifest), String> {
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
        let slice = if sdk_name == "iphoneos" {
            "ios-arm64/libnv_runtime.a"
        } else {
            "ios-arm64_x86_64-simulator/libnv_runtime.a"
        };
        let lib = xcf.join(slice);
        if lib.is_file() {
            lib
        } else {
            return Err(format!(
                "prebuilt NvRuntime.xcframework at '{}' missing {slice}",
                xcf.display()
            ));
        }
    } else {
        println!("==> Prebuilding nativeview-runtime staticlib ({rust_triple})...");
        let rt_spec = ios_runtime_staticlib_spec(
            sdk_root.path(),
            target_dir,
            rust_triple,
            profile,
            wire_enabled,
            Some(sdkroot),
            min_ios,
        );
        build_artifact(&rt_spec)?
    };

    let build_dir = ios_static_host_cache_dir(
        target_dir,
        sdk_name,
        profile,
        wire_enabled,
        static_app_key,
        min_ios,
        modules,
    );
    let use_ninja = has_ninja_on_path();
    reset_stale_cmake_cache(&build_dir, &source_dir, expected_cmake_generator(use_ninja))?;

    let cfg_args = ios_static_host_cmake_configure_args(
        &source_dir,
        &build_dir,
        sdk_name,
        profile,
        modules,
        &runtime_lib,
        static_app_key.is_some(),
        min_ios,
        use_ninja,
    );
    println!(
        "==> Configuring '{IOS_STATIC_HOST_CMAKE_TARGET}' ({sdk_name}, modules={}, min_ios={min_ios})...",
        modules_cache_key(modules)
    );
    let cfg_status = Command::new("cmake")
        .args(&cfg_args)
        .status()
        .map_err(|e| format!("failed to run `cmake` configure: {e}"))?;
    if !cfg_status.success() {
        return Err(format!(
            "`cmake` configure for '{IOS_STATIC_HOST_CMAKE_TARGET}' failed with {cfg_status}"
        ));
    }

    println!("==> Building '{IOS_STATIC_HOST_CMAKE_TARGET}' ({sdk_name})...");
    let build_args = cmake_build_args(&build_dir, IOS_STATIC_HOST_CMAKE_TARGET, profile, false);
    let build_status = Command::new("cmake")
        .args(&build_args)
        .status()
        .map_err(|e| format!("failed to run `cmake --build`: {e}"))?;
    if !build_status.success() {
        return Err(format!(
            "`cmake --build` for '{IOS_STATIC_HOST_CMAKE_TARGET}' failed with {build_status}"
        ));
    }

    let manifest_path = build_dir.join("nv_ios_link_manifest.txt");
    let raw_manifest = fs::read_to_string(&manifest_path).map_err(|e| {
        format!(
            "CMake build succeeded but '{}' was missing: {e}",
            manifest_path.display()
        )
    })?;
    let link_manifest = parse_ios_link_manifest(&raw_manifest);
    super::validate::validate_ios_device_link_manifest(&link_manifest)?;
    let merged_lib = build_dir.join("libnv_ios_host.a");
    println!("==> Assembling iOS host archive ({} inputs)...", link_manifest.archive_inputs.len());
    build_host_archive(&link_manifest.archive_inputs, &merged_lib)?;
    Ok((merged_lib, link_manifest))
}
