//! iOS `.xcframework` and Android NDK `.so` native library builders shared by `rn-pkg` and
//! `nitro-ui-pkg`.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nve_cli::manifest::NveManifest;

use super::{AndroidAbi, ExportContext, ExportPlatformSelection};
use crate::build::host_cache::{
    cmake_build_args, cmake_build_type, expected_cmake_generator, has_ninja_on_path,
    modules_cache_key, reset_stale_cmake_cache,
};
use crate::build::ios_bundle::IOS_SIM_RUST_TARGET;
use crate::build::macos_bundle::run_checked;
use crate::build::web_bundle::copy_file_ensuring_parent;
use crate::cargo_env::{build_artifact, AppContext, ArtifactKind, BuildArtifactSpec, NveSdkRoot};

pub(super) const IOS_DEVICE_RUST_TARGET: &str = "aarch64-apple-ios";

fn ios_cargo_env(sdkroot: Option<&str>, min_ios: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    if let Some(root) = sdkroot.map(str::trim).filter(|s| !s.is_empty()) {
        map.insert("SDKROOT".to_owned(), root.to_owned());
    }
    map.insert("IPHONEOS_DEPLOYMENT_TARGET".to_owned(), min_ios.to_owned());
    map
}

pub(super) fn ios_app_staticlib_spec(
    app: &AppContext,
    rust_triple: &str,
    release: bool,
    sdkroot: Option<&str>,
    min_ios: &str,
) -> BuildArtifactSpec {
    BuildArtifactSpec {
        manifest_path: Some(app.manifest_path.clone()),
        working_dir: app.manifest_dir.clone(),
        package: app.package_name.clone(),
        package_id: app.package_id.clone(),
        artifact_name: app.lib_name.clone(),
        kind: ArtifactKind::Staticlib,
        crate_type_override: Some("staticlib"),
        target_triple: Some(rust_triple.to_owned()),
        no_default_features: false,
        features: Vec::new(),
        release,
        locked: app.has_lockfile,
        target_dir: Some(app.target_directory.clone()),
        env: ios_cargo_env(sdkroot, min_ios),
        expected_suffix: ".a".to_owned(),
    }
}

pub(super) fn ios_runtime_staticlib_spec(
    sdk_root: &Path,
    target_dir: &Path,
    rust_triple: &str,
    release: bool,
    sdkroot: Option<&str>,
    min_ios: &str,
) -> BuildArtifactSpec {
    BuildArtifactSpec {
        manifest_path: Some(sdk_root.join("Cargo.toml")),
        working_dir: sdk_root.to_path_buf(),
        package: "nve-runtime".to_owned(),
        package_id: String::new(),
        artifact_name: "nve_runtime".to_owned(),
        kind: ArtifactKind::Staticlib,
        crate_type_override: Some("staticlib"),
        target_triple: Some(rust_triple.to_owned()),
        no_default_features: false,
        features: Vec::new(),
        release,
        locked: sdk_root.join("Cargo.lock").is_file(),
        target_dir: Some(target_dir.to_path_buf()),
        env: ios_cargo_env(sdkroot, min_ios),
        expected_suffix: ".a".to_owned(),
    }
}

pub(super) fn android_host_cache_dir(
    target_dir: &Path,
    abi: AndroidAbi,
    release: bool,
    modules: &[String],
) -> PathBuf {
    let profile = if release { "release" } else { "debug" };
    let key = modules_cache_key(modules);
    target_dir
        .join("nve-hosts")
        .join(format!("android-{}-{profile}-{key}", abi.jni_dir()))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn android_cmake_configure_args(
    source_dir: &Path,
    build_dir: &Path,
    ndk_root: &Path,
    abi: AndroidAbi,
    min_sdk: u32,
    release: bool,
    modules: &[String],
    prebuilt_runtime_lib: &Path,
    use_ninja: bool,
) -> Vec<String> {
    let toolchain = ndk_root.join("build").join("cmake").join("android.toolchain.cmake");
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
    args.push(format!("-DCMAKE_TOOLCHAIN_FILE={}", toolchain.display()));
    args.push(format!("-DANDROID_ABI={}", abi.jni_dir()));
    args.push(format!("-DANDROID_PLATFORM=android-{min_sdk}"));
    args.push(format!("-DCMAKE_BUILD_TYPE={}", cmake_build_type(release)));
    args.push("-DNVE_SKIP_CODEGEN=ON".to_owned());
    args.push(format!("-DNVE_RUNTIME_PREBUILT_LIB={}", prebuilt_runtime_lib.display()));
    args.push(format!("-DNVE_MODULES={}", modules.join(";")));
    args
}

pub(super) fn build_mobile_native_libs(
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    manifest: &NveManifest,
    ctx: &ExportContext,
    out_dir: &Path,
    release: bool,
    platforms: &ExportPlatformSelection,
) -> Result<Vec<String>, String> {
    let mut notes = Vec::new();
    if platforms.has_ios() {
        if env::consts::OS != "macos" {
            if platforms.explicit {
                return Err("building iOS .xcframework requires macOS with Xcode".to_owned());
            }
            notes.push("ios: skipped (non-macOS host)".to_owned());
        } else {
            let xcf = build_ios_xcframework(app, sdk_root, manifest, ctx, out_dir, release, platforms)?;
            notes.push(format!("ios: {}", xcf.display()));
        }
    }
    if !platforms.android_abis.is_empty() {
        match discover_android_ndk() {
            Some(ndk) => {
                for &abi in &platforms.android_abis {
                    let abi_dir = build_android_abi_libs(
                        app, sdk_root, manifest, ctx, out_dir, release, &ndk, abi,
                    )?;
                    notes.push(format!("android ({}): {}", abi.jni_dir(), abi_dir.display()));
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
                    "android: skipped native .so build (Android NDK not detected; pass --platforms android after installing NDK)"
                        .to_owned(),
                );
            }
        }
    }
    Ok(notes)
}

fn resolve_apple_sdk(sdk_name: &str) -> Result<String, String> {
    let out = Command::new("xcrun")
        .args(["--sdk", sdk_name, "--show-sdk-path"])
        .output()
        .map_err(|e| format!("failed to run `xcrun --sdk {sdk_name} --show-sdk-path`: {e}"))?;
    if !out.status.success() {
        return Err(format!("`xcrun --sdk {sdk_name} --show-sdk-path` failed"));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn build_ios_xcframework(
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    manifest: &NveManifest,
    ctx: &ExportContext,
    out_dir: &Path,
    release: bool,
    platforms: &ExportPlatformSelection,
) -> Result<PathBuf, String> {
    let min_ios = manifest.apple.min_ios.as_str();
    let stage_root = app
        .target_directory
        .join("nve-hosts")
        .join(format!("xcf-stage-{}", ctx.ios_module_name));
    if stage_root.exists() {
        fs::remove_dir_all(&stage_root)
            .map_err(|e| format!("failed to clean '{}': {e}", stage_root.display()))?;
    }
    fs::create_dir_all(&stage_root)
        .map_err(|e| format!("failed to create '{}': {e}", stage_root.display()))?;

    let mut xcf_args = vec!["-create-xcframework".to_owned()];
    let headers_dir = sdk_root.path().join("packages/core/host-cxx/include");
    for (enabled, triple, sdk_name) in [
        (platforms.ios_sim, IOS_SIM_RUST_TARGET, "iphonesimulator"),
        (platforms.ios_device, IOS_DEVICE_RUST_TARGET, "iphoneos"),
    ] {
        if !enabled {
            continue;
        }
        let sdkroot = resolve_apple_sdk(sdk_name)?;
        println!("==> Building '{}' + nve-runtime staticlibs ({triple})...", app.package_name);
        let app_lib = build_artifact(&ios_app_staticlib_spec(
            app,
            triple,
            release,
            Some(&sdkroot),
            min_ios,
        ))?;
        let rt_lib = build_artifact(&ios_runtime_staticlib_spec(
            sdk_root.path(),
            &app.target_directory,
            triple,
            release,
            Some(&sdkroot),
            min_ios,
        ))?;
        let slice_dir = stage_root.join(triple);
        fs::create_dir_all(&slice_dir)
            .map_err(|e| format!("failed to create '{}': {e}", slice_dir.display()))?;
        let merged = slice_dir.join(format!("lib{}.a", ctx.ios_module_name));
        run_checked(
            "libtool",
            &[
                "-static".to_owned(),
                "-o".to_owned(),
                merged.display().to_string(),
                app_lib.display().to_string(),
                rt_lib.display().to_string(),
            ],
        )?;
        xcf_args.extend([
            "-library".to_owned(),
            merged.display().to_string(),
            "-headers".to_owned(),
            headers_dir.display().to_string(),
        ]);
    }

    let xcf_out = out_dir.join("ios").join(format!("{}.xcframework", ctx.ios_module_name));
    xcf_args.extend(["-output".to_owned(), xcf_out.display().to_string()]);
    println!("==> Bundling {}...", xcf_out.display());
    run_checked("xcodebuild", &xcf_args)?;
    Ok(xcf_out)
}

pub(crate) fn discover_android_ndk() -> Option<PathBuf> {
    for var in ["ANDROID_NDK_HOME", "ANDROID_NDK_ROOT", "NDK_HOME"] {
        if let Ok(val) = env::var(var) {
            let p = PathBuf::from(val.trim());
            if p.join("build/cmake/android.toolchain.cmake").is_file() {
                return Some(p);
            }
        }
    }
    let sdk_candidates: Vec<PathBuf> = [
        env::var("ANDROID_SDK_ROOT").ok().map(PathBuf::from),
        env::var("ANDROID_HOME").ok().map(PathBuf::from),
        env::var("HOME").ok().map(|h| PathBuf::from(h).join("Library/Android/sdk")),
        env::var("HOME").ok().map(|h| PathBuf::from(h).join("Android/Sdk")),
    ]
    .into_iter()
    .flatten()
    .collect();
    for sdk in sdk_candidates {
        let ndk_parent = sdk.join("ndk");
        if let Ok(rd) = fs::read_dir(&ndk_parent) {
            let mut versions: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.join("build/cmake/android.toolchain.cmake").is_file())
                .collect();
            versions.sort();
            if let Some(latest) = versions.pop() {
                return Some(latest);
            }
        }
    }
    None
}

fn ndk_host_prebuilt_dir(ndk: &Path) -> Result<PathBuf, String> {
    let prebuilt = ndk.join("toolchains/llvm/prebuilt");
    let entries = fs::read_dir(&prebuilt)
        .map_err(|e| format!("failed to read NDK prebuilt dir '{}': {e}", prebuilt.display()))?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.join("bin/llvm-ar").is_file() || p.join("bin/llvm-ar.exe").is_file() {
            return Ok(p);
        }
    }
    Err(format!("could not locate LLVM toolchain under '{}'", prebuilt.display()))
}

fn android_cargo_env(ndk: &Path, abi: AndroidAbi, min_sdk: u32) -> Result<BTreeMap<String, String>, String> {
    let bin_dir = ndk_host_prebuilt_dir(ndk)?.join("bin");
    let ext = if cfg!(windows) { ".cmd" } else { "" };
    let clang = bin_dir.join(format!("{}{min_sdk}-clang{ext}", abi.ndk_clang_prefix()));
    let ar = bin_dir.join(if cfg!(windows) { "llvm-ar.exe" } else { "llvm-ar" });
    let mut map = BTreeMap::new();
    map.insert(
        format!("CARGO_TARGET_{}_LINKER", abi.cargo_env_triple()),
        clang.display().to_string(),
    );
    map.insert(format!("CC_{}", abi.rust_triple().replace('-', "_")), clang.display().to_string());
    map.insert(format!("AR_{}", abi.rust_triple().replace('-', "_")), ar.display().to_string());
    Ok(map)
}

#[allow(clippy::too_many_arguments)]
fn build_android_abi_libs(
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    manifest: &NveManifest,
    ctx: &ExportContext,
    out_dir: &Path,
    release: bool,
    ndk: &Path,
    abi: AndroidAbi,
) -> Result<PathBuf, String> {
    let env_map = android_cargo_env(ndk, abi, manifest.android.min_sdk)?;
    println!("==> Building '{}' + nve-runtime for Android {}...", app.package_name, abi.jni_dir());
    let rt_lib = build_artifact(&BuildArtifactSpec {
        manifest_path: Some(sdk_root.path().join("Cargo.toml")),
        working_dir: sdk_root.path().to_path_buf(),
        package: "nve-runtime".to_owned(),
        package_id: String::new(),
        artifact_name: "nve_runtime".to_owned(),
        kind: ArtifactKind::Staticlib,
        crate_type_override: Some("staticlib"),
        target_triple: Some(abi.rust_triple().to_owned()),
        no_default_features: false,
        features: Vec::new(),
        release,
        locked: sdk_root.path().join("Cargo.lock").is_file(),
        target_dir: Some(app.target_directory.clone()),
        env: env_map.clone(),
        expected_suffix: ".a".to_owned(),
    })?;
    let app_so = build_artifact(&BuildArtifactSpec {
        manifest_path: Some(app.manifest_path.clone()),
        working_dir: app.manifest_dir.clone(),
        package: app.package_name.clone(),
        package_id: app.package_id.clone(),
        artifact_name: app.lib_name.clone(),
        kind: ArtifactKind::Cdylib,
        crate_type_override: None,
        target_triple: Some(abi.rust_triple().to_owned()),
        no_default_features: false,
        features: Vec::new(),
        release,
        locked: app.has_lockfile,
        target_dir: Some(app.target_directory.clone()),
        env: env_map,
        expected_suffix: ".so".to_owned(),
    })?;

    let source_dir = sdk_root.path().join("hosts/android-shell");
    let build_dir = android_host_cache_dir(&app.target_directory, abi, release, &app.host_modules);
    let use_ninja = has_ninja_on_path();
    reset_stale_cmake_cache(&build_dir, &source_dir, expected_cmake_generator(use_ninja))?;
    let cfg_args = android_cmake_configure_args(
        &source_dir,
        &build_dir,
        ndk,
        abi,
        manifest.android.min_sdk,
        release,
        &app.host_modules,
        &rt_lib,
        use_ninja,
    );
    run_checked("cmake", &cfg_args)?;
    let bld_args = cmake_build_args(&build_dir, "nve_android_shell", release, false);
    run_checked("cmake", &bld_args)?;

    let shell_so = build_dir.join("libnve_android_shell.so");
    let jni_dir = out_dir.join("android/src/main/jniLibs").join(abi.jni_dir());
    copy_file_ensuring_parent(&shell_so, &jni_dir.join("libnve_android_shell.so"))?;
    copy_file_ensuring_parent(
        &app_so,
        &jni_dir.join(format!("lib{}.so", ctx.primary_view_snake)),
    )?;
    Ok(jni_dir)
}
