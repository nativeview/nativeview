//! Dynamic iOS `.framework` XCFramework and Android NDK `.so` native library builders shared by
//! component packages (`rn-pkg`, `nitro-ui-pkg`) and checked-in host kits (`nve build --kit`).
//!
//! Every iOS Rust `cdylib` (`NveRuntime.xcframework` in kits, `<Mod>.xcframework` in components)
//! is packaged as a dynamic `.framework` with `@rpath/<Name>.framework/<Name>` install name so
//! Mach-O two-level namespaces isolate each crate's Rust `std` symbols cleanly across multi-component apps.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nve_cli::manifest::NveManifest;
use nve_codegen::{IosFrameworkPlistMeta, emit_ios_framework_info_plist};

use super::{write_text_file, AndroidAbi, ExportContext, ExportPlatformSelection};
use crate::build::apple::ios_bundle::{ios_cargo_env, resolve_apple_sdk, IOS_SIM_RUST_TARGET};
use crate::build::apple::macos_bundle::{run_checked, set_mode};
use crate::build::host_cache::{
    cmake_build_args, cmake_build_type, expected_cmake_generator, has_ninja_on_path,
    locate_cmake_shell_binary, modules_cache_key, reset_stale_cmake_cache,
};
use crate::build::web_bundle::copy_file_ensuring_parent;
use crate::cargo_env::{
    build_artifact, build_artifact_with_rustc_args, AppContext, ArtifactKind, BuildArtifactSpec,
    NveSdkRoot,
};

pub(super) const IOS_DEVICE_RUST_TARGET: &str = "aarch64-apple-ios";
pub(super) const IOS_SIM_X86_64_RUST_TARGET: &str = "x86_64-apple-ios";

/// Inputs describing a Rust `cdylib` crate compiled into a dynamic iOS `.framework` XCFramework.
#[derive(Debug, Clone)]
pub(super) struct DynamicFrameworkCrate<'a> {
    pub manifest_path: &'a Path,
    pub working_dir: &'a Path,
    pub package: &'a str,
    pub package_id: &'a str,
    pub artifact_name: &'a str,
    pub locked: bool,
    pub target_dir: &'a Path,
    pub workspace_root: &'a Path,
}

fn sanitize_min_ios(min_ios: &str) -> String {
    min_ios
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

/// Cargo `--target-dir` scoped by `min_ios` so Cargo build caches never mix different
/// `IPHONEOS_DEPLOYMENT_TARGET` values across `rn-pkg` (`15.1`) and `nitro-ui-pkg` (`16.0`).
pub(super) fn ios_xcf_target_dir(target_dir: &Path, min_ios: &str) -> PathBuf {
    target_dir
        .join("nve-hosts")
        .join(format!("xcf-target-ios-{}", sanitize_min_ios(min_ios)))
}

/// Staging directory for assembling per-slice `<FrameworkName>.framework` bundles before
/// `xcodebuild -create-xcframework`.
pub(super) fn ios_xcf_staging_dir(
    target_dir: &Path,
    framework_name: &str,
    min_ios: &str,
) -> PathBuf {
    target_dir
        .join("nve-hosts")
        .join("xcf-staging")
        .join(format!("{framework_name}_ios{}", sanitize_min_ios(min_ios)))
}

/// Linker flags setting the Mach-O dynamic framework install name to
/// `@rpath/<FrameworkName>.framework/<FrameworkName>`.
pub(super) fn ios_dynamic_framework_rustc_args(framework_name: &str) -> Vec<String> {
    vec![
        "-C".to_owned(),
        format!("link-arg=-Wl,-install_name,@rpath/{framework_name}.framework/{framework_name}"),
    ]
}

/// Cargo spec to compile any Rust crate as a dynamic `cdylib` for an iOS target triple.
pub(super) fn ios_cdylib_spec(
    krate: &DynamicFrameworkCrate<'_>,
    rust_triple: &str,
    release: bool,
    sdkroot: Option<&str>,
    min_ios: &str,
) -> BuildArtifactSpec {
    BuildArtifactSpec {
        manifest_path: Some(krate.manifest_path.to_path_buf()),
        working_dir: krate.working_dir.to_path_buf(),
        package: krate.package.to_owned(),
        package_id: krate.package_id.to_owned(),
        artifact_name: krate.artifact_name.to_owned(),
        kind: ArtifactKind::Cdylib,
        crate_type_override: Some("cdylib"),
        target_triple: Some(rust_triple.to_owned()),
        no_default_features: false,
        features: Vec::new(),
        release,
        locked: krate.locked,
        target_dir: Some(krate.target_dir.to_path_buf()),
        env: ios_cargo_env(sdkroot, min_ios),
        expected_suffix: ".dylib".to_owned(),
    }
}

pub(super) fn has_rust_target_installed(triple: &str, workspace_root: &Path) -> bool {
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let Ok(out) = Command::new(rustc)
        .current_dir(workspace_root)
        .args(["--print", "sysroot"])
        .output()
    else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let sysroot = String::from_utf8_lossy(&out.stdout);
    Path::new(sysroot.trim()).join("lib/rustlib").join(triple).is_dir()
}

/// Wraps one iOS dynamic binary (`dylib_path`) into `<slice_dir>/<framework_name>.framework/` with
/// an executable binary, `@rpath` install name, and valid `Info.plist`.
fn assemble_ios_framework_slice(
    slice_dir: &Path,
    framework_name: &str,
    bundle_id: &str,
    version: &str,
    min_ios: &str,
    platform_name: &str,
    dylib_path: &Path,
) -> Result<PathBuf, String> {
    let fw_dir = slice_dir.join(format!("{framework_name}.framework"));
    if fw_dir.exists() {
        fs::remove_dir_all(&fw_dir)
            .map_err(|e| format!("failed to clean '{}': {e}", fw_dir.display()))?;
    }
    fs::create_dir_all(&fw_dir)
        .map_err(|e| format!("failed to create '{}': {e}", fw_dir.display()))?;

    let fw_bin = fw_dir.join(framework_name);
    fs::copy(dylib_path, &fw_bin).map_err(|e| {
        format!("failed to copy '{}' -> '{}': {e}", dylib_path.display(), fw_bin.display())
    })?;
    set_mode(&fw_bin, 0o755)?;
    let install_name = format!("@rpath/{framework_name}.framework/{framework_name}");
    run_checked(
        "install_name_tool",
        &["-id".to_owned(), install_name, fw_bin.display().to_string()],
    )?;

    let plist = emit_ios_framework_info_plist(&IosFrameworkPlistMeta {
        framework_name,
        bundle_id,
        version,
        min_ios,
        platform_name,
    })
    .map_err(|e| e.to_string())?;
    let plist_path = fw_dir.join("Info.plist");
    write_text_file(&plist_path, &plist)?;
    run_checked("plutil", &["-lint".to_owned(), plist_path.display().to_string()])?;
    Ok(fw_dir)
}

/// Compiles `krate` as a dynamic `.framework` XCFramework (Simulator and/or Device slices) at `xcf_out`.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_ios_dynamic_xcframework(
    krate: &DynamicFrameworkCrate<'_>,
    framework_name: &str,
    bundle_id: &str,
    version: &str,
    xcf_out: &Path,
    staging_root: &Path,
    release: bool,
    platforms: &ExportPlatformSelection,
    min_ios: &str,
) -> Result<PathBuf, String> {
    let rustc_args = ios_dynamic_framework_rustc_args(framework_name);
    let mut xcf_args = vec!["-create-xcframework".to_owned()];

    if platforms.ios_sim {
        if !has_rust_target_installed(IOS_SIM_RUST_TARGET, krate.workspace_root) {
            return Err(format!(
                "Rust target '{IOS_SIM_RUST_TARGET}' is not installed. Run: rustup target add {IOS_SIM_RUST_TARGET}"
            ));
        }
        let sdkroot = resolve_apple_sdk("iphonesimulator")?;
        println!(
            "==> Building dynamic '{}' cdylib ({IOS_SIM_RUST_TARGET}, min_ios={min_ios})...",
            krate.package
        );
        let sim_arm64 = build_artifact_with_rustc_args(
            &ios_cdylib_spec(krate, IOS_SIM_RUST_TARGET, release, Some(&sdkroot), min_ios),
            &rustc_args,
        )?;
        let sim_dylib = if has_rust_target_installed(IOS_SIM_X86_64_RUST_TARGET, krate.workspace_root)
        {
            println!(
                "==> Building dynamic '{}' cdylib ({IOS_SIM_X86_64_RUST_TARGET}, min_ios={min_ios})...",
                krate.package
            );
            let sim_x64 = build_artifact_with_rustc_args(
                &ios_cdylib_spec(krate, IOS_SIM_X86_64_RUST_TARGET, release, Some(&sdkroot), min_ios),
                &rustc_args,
            )?;
            let fat_dir = staging_root.join("universal-sim");
            fs::create_dir_all(&fat_dir)
                .map_err(|e| format!("failed to create '{}': {e}", fat_dir.display()))?;
            let fat_bin = fat_dir.join(framework_name);
            run_checked(
                "lipo",
                &[
                    "-create".to_owned(),
                    sim_arm64.display().to_string(),
                    sim_x64.display().to_string(),
                    "-output".to_owned(),
                    fat_bin.display().to_string(),
                ],
            )?;
            fat_bin
        } else {
            eprintln!(
                "warning: Rust target '{IOS_SIM_X86_64_RUST_TARGET}' is not installed; building arm64-only iOS Simulator slice. Run `rustup target add {IOS_SIM_X86_64_RUST_TARGET}` for universal Simulator support."
            );
            sim_arm64
        };
        let sim_fw = assemble_ios_framework_slice(
            &staging_root.join("ios-sim"),
            framework_name,
            bundle_id,
            version,
            min_ios,
            "iPhoneSimulator",
            &sim_dylib,
        )?;
        xcf_args.extend(["-framework".to_owned(), sim_fw.display().to_string()]);
    }

    if platforms.ios_device {
        if !has_rust_target_installed(IOS_DEVICE_RUST_TARGET, krate.workspace_root) {
            return Err(format!(
                "Rust target '{IOS_DEVICE_RUST_TARGET}' is not installed. Run: rustup target add {IOS_DEVICE_RUST_TARGET}"
            ));
        }
        let sdkroot = resolve_apple_sdk("iphoneos")?;
        println!(
            "==> Building dynamic '{}' cdylib ({IOS_DEVICE_RUST_TARGET}, min_ios={min_ios})...",
            krate.package
        );
        let device_dylib = build_artifact_with_rustc_args(
            &ios_cdylib_spec(krate, IOS_DEVICE_RUST_TARGET, release, Some(&sdkroot), min_ios),
            &rustc_args,
        )?;
        let dev_fw = assemble_ios_framework_slice(
            &staging_root.join("ios-device"),
            framework_name,
            bundle_id,
            version,
            min_ios,
            "iPhoneOS",
            &device_dylib,
        )?;
        xcf_args.extend(["-framework".to_owned(), dev_fw.display().to_string()]);
    }

    if let Some(parent) = xcf_out.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    if xcf_out.exists() {
        fs::remove_dir_all(xcf_out)
            .map_err(|e| format!("failed to replace '{}': {e}", xcf_out.display()))?;
    }
    xcf_args.extend(["-output".to_owned(), xcf_out.display().to_string()]);
    println!("==> Bundling {}...", xcf_out.display());
    run_checked("xcodebuild", &xcf_args)?;
    Ok(xcf_out.to_path_buf())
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

/// Builds ONLY the thin component crate's native libraries: `<Mod>.xcframework` (dynamic iOS
/// `.framework`) and `lib<crate>.so` (Android). Shared `NveRuntime.xcframework` and
/// `libnve_android_shell.so` live in `@nve/react-native` / `@nve/nitro-ui`.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_component_mobile_native_libs(
    app: &AppContext,
    manifest: &NveManifest,
    ctx: &ExportContext,
    out_dir: &Path,
    release: bool,
    platforms: &ExportPlatformSelection,
    min_ios: &str,
) -> Result<Vec<String>, String> {
    let mut notes = Vec::new();
    if platforms.has_ios() {
        if env::consts::OS != "macos" {
            if platforms.explicit {
                return Err("building iOS .xcframework requires macOS with Xcode".to_owned());
            }
            notes.push("ios: skipped (non-macOS host)".to_owned());
        } else {
            let xcf_target_dir = ios_xcf_target_dir(&app.target_directory, min_ios);
            let staging_root =
                ios_xcf_staging_dir(&app.target_directory, &ctx.ios_module_name, min_ios);
            let krate = DynamicFrameworkCrate {
                manifest_path: &app.manifest_path,
                working_dir: &app.manifest_dir,
                package: &app.package_name,
                package_id: &app.package_id,
                artifact_name: &app.lib_name,
                locked: app.has_lockfile,
                target_dir: &xcf_target_dir,
                workspace_root: &app.workspace_root,
            };
            let bundle_id = format!("dev.nve.export.{}", ctx.ios_module_name);
            let xcf_out = out_dir.join("ios").join(format!("{}.xcframework", ctx.ios_module_name));
            let xcf = build_ios_dynamic_xcframework(
                &krate,
                &ctx.ios_module_name,
                &bundle_id,
                &ctx.version,
                &xcf_out,
                &staging_root,
                release,
                platforms,
                min_ios,
            )?;
            notes.push(format!("ios: {}", xcf.display()));
        }
    }
    if !platforms.android_abis.is_empty() {
        match discover_android_ndk() {
            Some(ndk) => {
                for &abi in &platforms.android_abis {
                    let abi_so = build_component_android_so(
                        app, manifest, ctx, out_dir, release, &ndk, abi,
                    )?;
                    notes.push(format!("android ({}): {}", abi.jni_dir(), abi_so.display()));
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

fn build_component_android_so(
    app: &AppContext,
    manifest: &NveManifest,
    ctx: &ExportContext,
    out_dir: &Path,
    release: bool,
    ndk: &Path,
    abi: AndroidAbi,
) -> Result<PathBuf, String> {
    let env_map = android_cargo_env(ndk, abi, manifest.android.min_sdk)?;
    println!("==> Building '{}' cdylib for Android {}...", app.package_name, abi.jni_dir());
    let app_so = build_artifact(&BuildArtifactSpec {
        manifest_path: Some(app.manifest_path.clone()),
        working_dir: app.manifest_dir.clone(),
        package: app.package_name.clone(),
        package_id: app.package_id.clone(),
        artifact_name: app.lib_name.clone(),
        kind: ArtifactKind::Cdylib,
        crate_type_override: Some("cdylib"),
        target_triple: Some(abi.rust_triple().to_owned()),
        no_default_features: false,
        features: Vec::new(),
        release,
        locked: app.has_lockfile,
        target_dir: Some(app.target_directory.clone()),
        env: env_map,
        expected_suffix: ".so".to_owned(),
    })?;
    let dst = out_dir
        .join("android/src/main/jniLibs")
        .join(abi.jni_dir())
        .join(format!("lib{}.so", ctx.crate_lib_stem));
    copy_file_ensuring_parent(&app_so, &dst)?;
    Ok(dst)
}

/// Builds `libnve_android_shell.so` (linking `nve-runtime`) for one Android ABI into a host kit.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_kit_android_shell_so(
    sdk_root: &NveSdkRoot,
    target_dir: &Path,
    kit_dir: &Path,
    min_sdk: u32,
    release: bool,
    modules: &[String],
    ndk: &Path,
    abi: AndroidAbi,
) -> Result<PathBuf, String> {
    let env_map = android_cargo_env(ndk, abi, min_sdk)?;
    println!("==> Building nve-runtime + libnve_android_shell.so for Android {}...", abi.jni_dir());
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
        target_dir: Some(target_dir.to_path_buf()),
        env: env_map,
        expected_suffix: ".a".to_owned(),
    })?;

    let source_dir = sdk_root.path().join("hosts/android-shell");
    let build_dir = android_host_cache_dir(target_dir, abi, release, modules);
    let use_ninja = has_ninja_on_path();
    reset_stale_cmake_cache(&build_dir, &source_dir, expected_cmake_generator(use_ninja))?;
    let cfg_args = android_cmake_configure_args(
        &source_dir,
        &build_dir,
        ndk,
        abi,
        min_sdk,
        release,
        modules,
        &rt_lib,
        use_ninja,
    );
    run_checked("cmake", &cfg_args)?;
    let bld_args = cmake_build_args(&build_dir, "nve_android_shell", release, false);
    run_checked("cmake", &bld_args)?;

    let shell_so = locate_cmake_shell_binary(&build_dir, "libnve_android_shell", release, ".so")
        .ok_or_else(|| {
            format!(
                "built Android shell library libnve_android_shell.so not found under '{}'",
                build_dir.display()
            )
        })?;
    let dst = kit_dir
        .join("android/src/main/jniLibs")
        .join(abi.jni_dir())
        .join("libnve_android_shell.so");
    copy_file_ensuring_parent(&shell_so, &dst)?;
    Ok(dst)
}
