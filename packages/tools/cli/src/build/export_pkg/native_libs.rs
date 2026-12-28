//! Dynamic iOS `.framework` XCFramework and Android NDK `.so` native library builders shared by
//! component packages (`rn-pkg`, `nitro-ui-pkg`) and checked-in host kits (`nv build --kit`).
//!
//! Every iOS Rust `cdylib` (`NvRuntime.xcframework` in kits, `<Mod>Core.xcframework` in components)
//! is packaged as a dynamic `.framework` with `@rpath/<Name>.framework/<Name>` install name so
//! Mach-O two-level namespaces and `dlopen(RTLD_LOCAL)` isolate each crate cleanly across apps.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_cli::manifest::NvManifest;
use nativeview_codegen::{
    IosFrameworkPlistMeta, emit_ios_framework_info_plist, ios_core_framework_name,
};

use super::{write_text_file, AndroidAbi, ExportContext, ExportPlatformSelection};
use crate::build::android::bundle::{
    android_image_cabi_rustc_args, android_image_cabi_spec_for_target,
    android_runtime_spec_for_target, ANDROID_JNI_CMAKE_DIR,
};
use crate::build::apple::ios_bundle::{ios_cargo_env, resolve_apple_sdk, IOS_SIM_RUST_TARGET};
use crate::build::apple::ios_device::apply_plist_build_number;
use crate::build::apple::macos_bundle::{run_checked, set_mode};
use crate::build::host_cache::{
    cmake_build_args, cmake_build_type, expected_cmake_generator, has_ninja_on_path,
    locate_cmake_shell_binary, modules_cache_key, reset_stale_cmake_cache,
};
use crate::build::web_bundle::copy_file_ensuring_parent;
use crate::cargo_env::{
    build_artifact, build_artifact_with_rustc_args, AppContext, ArtifactKind, BuildArtifactSpec,
    BuildProfile, NvSdkRoot,
};

pub(crate) const IOS_DEVICE_RUST_TARGET: &str = "aarch64-apple-ios";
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
    min_ios.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}

/// Cargo `--target-dir` scoped by `min_ios` so Cargo build caches never mix different
/// `IPHONEOS_DEPLOYMENT_TARGET` values across `rn-pkg` (`16.0`) and `nitro-ui-pkg` (`16.0` or custom).
pub(super) fn ios_xcf_target_dir(target_dir: &Path, min_ios: &str) -> PathBuf {
    target_dir.join("nv-hosts").join(format!("xcf-target-ios-{}", sanitize_min_ios(min_ios)))
}

/// Staging directory for assembling per-slice `<FrameworkName>.framework` bundles before
/// `xcodebuild -create-xcframework`.
pub(super) fn ios_xcf_staging_dir(target_dir: &Path, framework_name: &str, min_ios: &str) -> PathBuf {
    target_dir.join("nv-hosts").join("xcf-staging").join(format!("{framework_name}_ios{}", sanitize_min_ios(min_ios)))
}

/// Linker flags setting the Mach-O dynamic framework install name to
/// `@rpath/<FrameworkName>.framework/<FrameworkName>`.
/// On release builds, explicitly requests `-C debuginfo=2 -C strip=none` so usable DWARF survives
/// linking for `dsymutil` extraction before post-extraction `strip -x`.
pub(crate) fn ios_dynamic_framework_rustc_args(framework_name: &str, release: bool) -> Vec<String> {
    let mut args = vec![
        "-C".to_owned(),
        format!("link-arg=-Wl,-install_name,@rpath/{framework_name}.framework/{framework_name}"),
    ];
    if release {
        args.push("-C".to_owned());
        args.push("debuginfo=2".to_owned());
        args.push("-C".to_owned());
        args.push("strip=none".to_owned());
    }
    args
}

/// Inputs describing a `--dry-run` plan for building a dynamic iOS `.framework` XCFramework.
pub(super) struct IosXcframeworkPlan<'a> {
    pub krate: &'a DynamicFrameworkCrate<'a>,
    pub framework_name: &'a str,
    pub out_dir: &'a Path,
    pub staging_root: &'a Path,
    pub release: bool,
    pub platforms: &'a ExportPlatformSelection,
    pub min_ios: &'a str,
}

/// Inputs for compiling a Rust `cdylib` crate into a dynamic iOS `.framework` XCFramework.
pub(super) struct IosXcframeworkBuild<'a> {
    pub krate: &'a DynamicFrameworkCrate<'a>,
    pub framework_name: &'a str,
    pub bundle_id: &'a str,
    pub version: &'a str,
    pub xcf_out: &'a Path,
    pub staging_root: &'a Path,
    pub release: bool,
    pub platforms: &'a ExportPlatformSelection,
    pub min_ios: &'a str,
}

/// Inputs for formatting Android CMake configure flags for a host kit library.
pub(super) struct AndroidCmakeConfig<'a> {
    pub source_dir: &'a Path,
    pub build_dir: &'a Path,
    pub ndk_root: &'a Path,
    pub abi: AndroidAbi,
    pub min_sdk: u32,
    pub release: bool,
    pub modules: &'a [String],
    pub prebuilt_runtime_lib: &'a Path,
    pub prebuilt_image_lib: &'a Path,
    pub use_ninja: bool,
}

/// Inputs for building a component crate's mobile native libraries (`<Mod>Core.xcframework` + `.so`).
pub(super) struct ComponentMobileLibsBuild<'a> {
    pub app: &'a AppContext,
    pub manifest: &'a NvManifest,
    pub ctx: &'a ExportContext,
    pub out_dir: &'a Path,
    pub release: bool,
    pub platforms: &'a ExportPlatformSelection,
    pub min_ios: &'a str,
}

/// Inputs for building `libnv_android_shell.so` + `libnativeview_image.so` for a host kit ABI.
pub(super) struct KitAndroidShellBuild<'a> {
    pub sdk_root: &'a NvSdkRoot,
    pub target_dir: &'a Path,
    pub kit_dir: &'a Path,
    pub min_sdk: u32,
    pub release: bool,
    pub modules: &'a [String],
    pub ndk: &'a Path,
    pub abi: AndroidAbi,
}

/// Appends the deterministic `--dry-run` plan for building a dynamic iOS `.framework` XCFramework.
/// Never probes host `rustup` targets so `--dry-run` output stays identical across machines.
pub(super) fn append_ios_xcframework_plan(out: &mut String, spec: &IosXcframeworkPlan<'_>) {
    if !spec.platforms.has_ios() {
        out.push_str("  skip (iOS not selected in --platforms)\n\n");
        return;
    }
    let rustc_args = ios_dynamic_framework_rustc_args(spec.framework_name, spec.release);
    for (enabled, triple) in [
        (spec.platforms.ios_sim, IOS_SIM_RUST_TARGET),
        (spec.platforms.ios_sim, IOS_SIM_X86_64_RUST_TARGET),
        (spec.platforms.ios_device, IOS_DEVICE_RUST_TARGET),
    ] {
        if !enabled {
            continue;
        }
        let cmd = ios_cdylib_spec(spec.krate, triple, spec.release, None, spec.min_ios)
            .cargo_args_with_rustc(&rustc_args)
            .join(" ");
        out.push_str(&format!("  cmd  cargo {cmd}\n"));
    }
    if spec.platforms.ios_sim {
        out.push_str(&format!(
            "  cmd  lipo -create ... -output {}/universal-sim/{}\n",
            spec.staging_root.display(),
            spec.framework_name,
        ));
    }
    out.push_str(&format!(
        "  cmd  xcodebuild -create-xcframework -framework ... -output {}/ios/{}.xcframework\n\n",
        spec.out_dir.display(),
        spec.framework_name,
    ));
}

/// Executes an iOS dynamic XCFramework build when selected and running on macOS.
pub(super) fn run_ios_if_supported<F>(
    platforms: &ExportPlatformSelection,
    artifact_label: &str,
    notes: &mut Vec<String>,
    build: F,
) -> Result<(), String>
where
    F: FnOnce() -> Result<PathBuf, String>,
{
    if !platforms.has_ios() {
        return Ok(());
    }
    if env::consts::OS != "macos" {
        if platforms.explicit {
            return Err(format!("building {artifact_label} requires macOS with Xcode"));
        }
        notes.push("ios: skipped (non-macOS host)".to_owned());
        return Ok(());
    }
    let xcf = build()?;
    notes.push(format!("ios: {}", xcf.display()));
    Ok(())
}

/// Discovers Android NDK and runs `build_abi` for every selected Android ABI.
pub(super) fn run_android_if_ndk<F>(
    platforms: &ExportPlatformSelection,
    skip_note: &str,
    notes: &mut Vec<String>,
    mut build_abi: F,
) -> Result<(), String>
where
    F: FnMut(&Path, AndroidAbi) -> Result<PathBuf, String>,
{
    if platforms.android_abis.is_empty() {
        return Ok(());
    }
    match discover_android_ndk() {
        Some(ndk) => {
            for &abi in &platforms.android_abis {
                let so = build_abi(&ndk, abi)?;
                notes.push(format!("android ({}): {}", abi.jni_dir(), so.display()));
            }
            Ok(())
        }
        None if platforms.explicit => Err(
            "Android NDK not found (set $ANDROID_NDK_HOME or install NDK under ~/Library/Android/sdk/ndk)"
                .to_owned(),
        ),
        None => {
            notes.push(skip_note.to_owned());
            Ok(())
        }
    }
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
        profile: BuildProfile::from_release(release, false),
        custom_profile: None,
        locked: krate.locked,
        target_dir: Some(krate.target_dir.to_path_buf()),
        env: ios_cargo_env(sdkroot, min_ios),
        expected_suffix: ".dylib".to_owned(),
    }
}

pub(crate) fn has_rust_target_installed(triple: &str, workspace_root: &Path) -> bool {
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let Ok(out) = Command::new(rustc).current_dir(workspace_root).args(["--print", "sysroot"]).output() else {
        return false;
    };
    out.status.success() && Path::new(String::from_utf8_lossy(&out.stdout).trim()).join("lib/rustlib").join(triple).is_dir()
}

/// Wraps one iOS dynamic binary (`dylib_path`) into `<slice_dir>/<framework_name>.framework/` with
/// an executable binary, `@rpath` install name, and valid `Info.plist`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn assemble_ios_framework_slice(
    slice_dir: &Path,
    framework_name: &str,
    bundle_id: &str,
    version: &str,
    build_number: Option<&str>,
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

    let plist = emit_ios_framework_info_plist(&IosFrameworkPlistMeta {
        framework_name,
        bundle_id,
        version,
        min_ios,
        platform_name,
    })
    .map_err(|e| e.to_string())?;
    let plist = apply_plist_build_number(&plist, build_number);
    let plist_path = fw_dir.join("Info.plist");
    write_text_file(&plist_path, &plist)?;
    run_checked("plutil", &["-lint".to_owned(), plist_path.display().to_string()])?;
    Ok(fw_dir)
}

fn build_ios_cdylib_target(
    krate: &DynamicFrameworkCrate<'_>,
    triple: &str,
    release: bool,
    sdkroot: &str,
    min_ios: &str,
    rustc_args: &[String],
) -> Result<PathBuf, String> {
    if !has_rust_target_installed(triple, krate.workspace_root) {
        return Err(format!("Rust target '{triple}' is not installed. Run: rustup target add {triple}"));
    }
    println!("==> Building dynamic '{}' cdylib ({triple}, min_ios={min_ios})...", krate.package);
    build_artifact_with_rustc_args(
        &ios_cdylib_spec(krate, triple, release, Some(sdkroot), min_ios),
        rustc_args,
    )
}

/// Compiles `spec.krate` as a dynamic `.framework` XCFramework (Simulator and/or Device slices) at `spec.xcf_out`.
pub(super) fn build_ios_dynamic_xcframework(spec: &IosXcframeworkBuild<'_>) -> Result<PathBuf, String> {
    let rustc_args = ios_dynamic_framework_rustc_args(spec.framework_name, spec.release);
    let mut xcf_args = vec!["-create-xcframework".to_owned()];

    if spec.platforms.ios_sim {
        let sdkroot = resolve_apple_sdk("iphonesimulator")?;
        let sim_arm64 = build_ios_cdylib_target(
            spec.krate, IOS_SIM_RUST_TARGET, spec.release, &sdkroot, spec.min_ios, &rustc_args,
        )?;
        let sim_dylib =
            if has_rust_target_installed(IOS_SIM_X86_64_RUST_TARGET, spec.krate.workspace_root) {
                let sim_x64 = build_ios_cdylib_target(
                    spec.krate, IOS_SIM_X86_64_RUST_TARGET, spec.release, &sdkroot, spec.min_ios,
                    &rustc_args,
                )?;
                let fat_dir = spec.staging_root.join("universal-sim");
                fs::create_dir_all(&fat_dir)
                    .map_err(|e| format!("failed to create '{}': {e}", fat_dir.display()))?;
                let fat_bin = fat_dir.join(spec.framework_name);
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
            &spec.staging_root.join("ios-sim"), spec.framework_name, spec.bundle_id, spec.version,
            None, spec.min_ios, "iPhoneSimulator", &sim_dylib,
        )?;
        xcf_args.extend(["-framework".to_owned(), sim_fw.display().to_string()]);
    }

    if spec.platforms.ios_device {
        let sdkroot = resolve_apple_sdk("iphoneos")?;
        let device_dylib = build_ios_cdylib_target(
            spec.krate, IOS_DEVICE_RUST_TARGET, spec.release, &sdkroot, spec.min_ios, &rustc_args,
        )?;
        let dev_fw = assemble_ios_framework_slice(
            &spec.staging_root.join("ios-device"), spec.framework_name, spec.bundle_id,
            spec.version, None, spec.min_ios, "iPhoneOS", &device_dylib,
        )?;
        xcf_args.extend(["-framework".to_owned(), dev_fw.display().to_string()]);
    }

    if let Some(parent) = spec.xcf_out.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    if spec.xcf_out.exists() {
        fs::remove_dir_all(spec.xcf_out)
            .map_err(|e| format!("failed to replace '{}': {e}", spec.xcf_out.display()))?;
    }
    xcf_args.extend(["-output".to_owned(), spec.xcf_out.display().to_string()]);
    println!("==> Bundling {}...", spec.xcf_out.display());
    run_checked("xcodebuild", &xcf_args)?;
    crate::build::hygiene::xcframework_abi::validate_xcframework_swift_abi_stability(spec.xcf_out)?;
    Ok(spec.xcf_out.to_path_buf())
}

pub(super) fn android_host_cache_dir(target_dir: &Path, abi: AndroidAbi, release: bool, modules: &[String]) -> PathBuf {
    let profile = if release { "release" } else { "debug" };
    target_dir.join("nv-hosts").join(format!("android-{}-{profile}-{}", abi.jni_dir(), modules_cache_key(modules)))
}

pub(super) fn android_cmake_configure_args(cfg: &AndroidCmakeConfig<'_>) -> Vec<String> {
    let toolchain = cfg.ndk_root.join("build").join("cmake").join("android.toolchain.cmake");
    let mut args = vec![
        "-S".to_owned(),
        cfg.source_dir.display().to_string(),
        "-B".to_owned(),
        cfg.build_dir.display().to_string(),
    ];
    if cfg.use_ninja {
        args.push("-G".to_owned());
        args.push("Ninja".to_owned());
    }
    args.push(format!("-DCMAKE_TOOLCHAIN_FILE={}", toolchain.display()));
    args.push(format!("-DANDROID_ABI={}", cfg.abi.jni_dir()));
    args.push(format!("-DANDROID_PLATFORM=android-{}", cfg.min_sdk));
    args.push(format!("-DCMAKE_BUILD_TYPE={}", cmake_build_type(BuildProfile::from_release(cfg.release, false))));
    args.push("-DNV_SKIP_CODEGEN=ON".to_owned());
    args.push(format!("-DNV_RUNTIME_PREBUILT_LIB={}", cfg.prebuilt_runtime_lib.display()));
    args.push(format!("-DNV_IMAGE_CACHE_PREBUILT_LIB={}", cfg.prebuilt_image_lib.display()));
    args.push(format!("-DNV_MODULES={}", cfg.modules.join(";")));
    args
}

/// Builds ONLY the thin component crate's native libraries: `<Mod>Core.xcframework` (dynamic iOS
/// `.framework`) and `lib<crate>.so` (Android). Shared `NvRuntime.xcframework` and
/// `libnv_android_shell.so` live in `@nativeview/rn` / `@nativeview/nitro-ui`.
pub(super) fn build_component_mobile_native_libs(
    spec: &ComponentMobileLibsBuild<'_>,
) -> Result<Vec<String>, String> {
    let mut notes = Vec::new();
    let framework_name = ios_core_framework_name(&spec.ctx.ios_module_name);
    run_ios_if_supported(spec.platforms, "iOS .xcframework", &mut notes, || {
        let xcf_target_dir = ios_xcf_target_dir(&spec.app.target_directory, spec.min_ios);
        let staging_root =
            ios_xcf_staging_dir(&spec.app.target_directory, &framework_name, spec.min_ios);
        let krate = DynamicFrameworkCrate {
            manifest_path: &spec.app.manifest_path,
            working_dir: &spec.app.manifest_dir,
            package: &spec.app.package_name,
            package_id: &spec.app.package_id,
            artifact_name: &spec.app.lib_name,
            locked: spec.app.has_lockfile,
            target_dir: &xcf_target_dir,
            workspace_root: &spec.app.workspace_root,
        };
        let bundle_id = format!("io.github.nativeview.export.{}", spec.ctx.ios_module_name.replace('_', "-"));
        let xcf_out = spec.out_dir.join("ios").join(format!("{framework_name}.xcframework"));
        build_ios_dynamic_xcframework(&IosXcframeworkBuild {
            krate: &krate,
            framework_name: &framework_name,
            bundle_id: &bundle_id,
            version: &spec.ctx.version,
            xcf_out: &xcf_out,
            staging_root: &staging_root,
            release: spec.release,
            platforms: spec.platforms,
            min_ios: spec.min_ios,
        })
    })?;
    run_android_if_ndk(
        spec.platforms,
        "android: skipped native .so build (Android NDK not detected; pass --platforms android after installing NDK)",
        &mut notes,
        |ndk, abi| build_component_android_so(spec, ndk, abi),
    )?;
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
    build: &ComponentMobileLibsBuild<'_>,
    ndk: &Path,
    abi: AndroidAbi,
) -> Result<PathBuf, String> {
    let app = build.app;
    let env_map = android_cargo_env(ndk, abi, build.manifest.android.min_sdk)?;
    println!("==> Building '{}' cdylib for Android {}...", app.package_name, abi.jni_dir());
    let spec = BuildArtifactSpec {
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
        profile: BuildProfile::from_release(build.release, false),
        custom_profile: None,
        locked: app.has_lockfile,
        target_dir: Some(app.target_directory.clone()),
        env: env_map,
        expected_suffix: ".so".to_owned(),
    };
    let mut rustc_args = if build.release { vec!["-C".to_owned(), "strip=debuginfo".to_owned()] } else { Vec::new() };
    crate::build::hygiene::elf_align::push_android_16kb_rustc_args(&mut rustc_args, abi.rust_triple());
    let app_so = if rustc_args.is_empty() { build_artifact(&spec)? } else { build_artifact_with_rustc_args(&spec, &rustc_args)? };
    crate::build::hygiene::elf_align::verify_android_so_list_16kb([(abi.jni_dir(), app_so.as_path())])?;
    let dst = build.out_dir.join("android/src/main/jniLibs").join(abi.jni_dir()).join(format!("lib{}.so", build.ctx.crate_lib_stem));
    copy_file_ensuring_parent(&app_so, &dst)?;
    Ok(dst)
}

/// Builds `libnv_android_shell.so` + `libnativeview_image.so` for one Android ABI into a host kit.
pub(super) fn build_kit_android_shell_so(cfg: &KitAndroidShellBuild<'_>) -> Result<PathBuf, String> {
    let env_map = android_cargo_env(cfg.ndk, cfg.abi, cfg.min_sdk)?;
    println!("==> Building nativeview-runtime + nativeview-image + libnv_android_shell.so for Android {}...", cfg.abi.jni_dir());
    let profile = BuildProfile::from_release(cfg.release, false);
    let rt_lib = build_artifact(&android_runtime_spec_for_target(
        cfg.sdk_root.path(), cfg.target_dir, cfg.abi.rust_triple(), profile, !cfg.release, env_map.clone(),
    ))?;
    let mut img_args = android_image_cabi_rustc_args();
    crate::build::hygiene::elf_align::push_android_16kb_rustc_args(&mut img_args, cfg.abi.rust_triple());
    let image_so = build_artifact_with_rustc_args(
        &android_image_cabi_spec_for_target(cfg.sdk_root.path(), cfg.target_dir, cfg.abi.rust_triple(), profile, env_map),
        &img_args,
    )?;

    let source_dir = cfg.sdk_root.path().join(ANDROID_JNI_CMAKE_DIR);
    let build_dir = android_host_cache_dir(cfg.target_dir, cfg.abi, cfg.release, cfg.modules);
    let use_ninja = has_ninja_on_path();
    reset_stale_cmake_cache(&build_dir, &source_dir, expected_cmake_generator(use_ninja))?;
    let cfg_args = android_cmake_configure_args(&AndroidCmakeConfig {
        source_dir: &source_dir,
        build_dir: &build_dir,
        ndk_root: cfg.ndk,
        abi: cfg.abi,
        min_sdk: cfg.min_sdk,
        release: cfg.release,
        modules: cfg.modules,
        prebuilt_runtime_lib: &rt_lib,
        prebuilt_image_lib: &image_so,
        use_ninja,
    });
    run_checked("cmake", &cfg_args)?;
    let bld_args = cmake_build_args(&build_dir, "nv_android_shell", profile, false);
    run_checked("cmake", &bld_args)?;

    let shell_so = locate_cmake_shell_binary(&build_dir, "libnv_android_shell", profile, ".so")
        .ok_or_else(|| format!("built Android shell library libnv_android_shell.so not found under '{}'", build_dir.display()))?;
    crate::build::hygiene::elf_align::verify_android_so_list_16kb([
        (cfg.abi.jni_dir(), shell_so.as_path()),
        (cfg.abi.jni_dir(), image_so.as_path()),
    ])?;
    let jni_dir = cfg.kit_dir.join("android/src/main/jniLibs").join(cfg.abi.jni_dir());
    stage_kit_android_jni_libs(&shell_so, &image_so, &jni_dir)
}

/// Copies `libnv_android_shell.so` and `libnativeview_image.so` into `<kit>/android/src/main/jniLibs/<abi>/`.
pub(super) fn stage_kit_android_jni_libs(
    shell_so: &Path,
    image_so: &Path,
    jni_abi_dir: &Path,
) -> Result<PathBuf, String> {
    let shell_dst = jni_abi_dir.join("libnv_android_shell.so");
    copy_file_ensuring_parent(shell_so, &shell_dst)?;
    copy_file_ensuring_parent(image_so, &jni_abi_dir.join("libnativeview_image.so"))?;
    Ok(shell_dst)
}
