//! iOS `.xcframework` (single combined Rust `staticlib` shim crate) and Android NDK `.so` native
//! library builders shared by `rn-pkg` and `nitro-ui-pkg`.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nve_cli::manifest::NveManifest;

use super::{write_text_file, AndroidAbi, ExportContext, ExportPlatformSelection};
use crate::build::host_cache::{
    cmake_build_args, cmake_build_type, expected_cmake_generator, has_ninja_on_path,
    locate_cmake_shell_binary, modules_cache_key, reset_stale_cmake_cache,
};
use crate::build::ios_bundle::{ios_cargo_env, resolve_apple_sdk, IOS_SIM_RUST_TARGET};
use crate::build::macos_bundle::run_checked;
use crate::build::web_bundle::copy_file_ensuring_parent;
use crate::cargo_env::{build_artifact, AppContext, ArtifactKind, BuildArtifactSpec, NveSdkRoot};

pub(super) const IOS_DEVICE_RUST_TARGET: &str = "aarch64-apple-ios";
pub(super) const IOS_SIM_X86_64_RUST_TARGET: &str = "x86_64-apple-ios";

/// Distinct staticlib stem inside `<IosModuleName>.xcframework` (`lib<IosModuleName>Core.a`) so
/// CocoaPods does not collide `-l<IosModuleName>` between the ObjC++ pod archive and the Rust
/// staticlib.
pub(super) fn ios_xcf_staticlib_stem(ios_module_name: &str) -> String {
    format!("{ios_module_name}Core")
}

fn sanitize_min_ios(min_ios: &str) -> String {
    min_ios
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

/// Location of the generated combined `staticlib` bridge crate linking both the app crate (`rlib`)
/// and `nve-runtime` (`rlib`) into one `.a` per iOS slice (scoped by `min_ios` so `rn-pkg` and
/// `nitro-ui-pkg` never reuse archives built for a different `IPHONEOS_DEPLOYMENT_TARGET`).
pub(super) fn ios_xcf_bridge_dir(target_dir: &Path, app: &AppContext, min_ios: &str) -> PathBuf {
    let tag = sanitize_min_ios(min_ios);
    target_dir
        .join("nve-hosts")
        .join("xcf-bridge")
        .join(format!("{}_ios{tag}", app.lib_name))
}

/// Cargo `--target-dir` scoped by `min_ios` so Cargo build caches never mix different
/// `IPHONEOS_DEPLOYMENT_TARGET` values across `rn-pkg` (`15.1`) and `nitro-ui-pkg` (`16.0`).
pub(super) fn ios_xcf_target_dir(target_dir: &Path, min_ios: &str) -> PathBuf {
    target_dir
        .join("nve-hosts")
        .join(format!("xcf-target-ios-{}", sanitize_min_ios(min_ios)))
}

pub(super) fn ios_combined_staticlib_spec(
    bridge_dir: &Path,
    ios_module_name: &str,
    target_dir: &Path,
    rust_triple: &str,
    release: bool,
    sdkroot: Option<&str>,
    min_ios: &str,
) -> BuildArtifactSpec {
    let pkg_name = format!(
        "nve_xcf_bridge_{}",
        bridge_dir.file_name().and_then(|n| n.to_str()).unwrap_or("app")
    );
    BuildArtifactSpec {
        manifest_path: Some(bridge_dir.join("Cargo.toml")),
        working_dir: bridge_dir.to_path_buf(),
        package: pkg_name,
        package_id: String::new(),
        artifact_name: ios_xcf_staticlib_stem(ios_module_name),
        kind: ArtifactKind::Staticlib,
        crate_type_override: None,
        target_triple: Some(rust_triple.to_owned()),
        no_default_features: false,
        features: Vec::new(),
        release,
        locked: false,
        target_dir: Some(target_dir.to_path_buf()),
        env: ios_cargo_env(sdkroot, min_ios),
        expected_suffix: ".a".to_owned(),
    }
}

fn escape_toml_str(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Extracts any `[patch.*]` tables from the workspace root `Cargo.toml` so the standalone combined
/// bridge crate resolves identical git/path overrides as the app workspace.
fn extract_workspace_patch_toml(workspace_root: &Path) -> Result<String, String> {
    let manifest_path = workspace_root.join("Cargo.toml");
    let raw = match fs::read_to_string(&manifest_path) {
        Ok(s) => s,
        Err(_) => return Ok(String::new()),
    };
    let mut out = String::new();
    let mut in_patch = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && !trimmed.starts_with("[[") {
            in_patch = trimmed.starts_with("[patch.") || trimmed == "[patch]";
        } else if trimmed.starts_with("[[") {
            in_patch = false;
        }
        if in_patch {
            out.push_str(line);
            out.push('\n');
        }
    }
    Ok(out)
}

/// Generates `<target_dir>/nve-hosts/xcf-bridge/<crate>/` linking both the app crate (`rlib`) and
/// `nve-runtime` (`rlib`) into a single `staticlib` exporting `nve_runtime_get_interface` and every
/// view's `nve_get_interface*` symbol.
fn materialize_ios_xcf_bridge_crate(
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    ctx: &ExportContext,
    min_ios: &str,
) -> Result<PathBuf, String> {
    let bridge_dir = ios_xcf_bridge_dir(&app.target_directory, app, min_ios);
    fs::create_dir_all(bridge_dir.join("src"))
        .map_err(|e| format!("failed to create '{}': {e}", bridge_dir.display()))?;

    let pkg_name = format!(
        "nve_xcf_bridge_{}",
        bridge_dir.file_name().and_then(|n| n.to_str()).unwrap_or(&app.lib_name)
    );
    let app_dir = escape_toml_str(&app.manifest_dir.display().to_string());
    let runtime_dir = escape_toml_str(&sdk_root.path().join("packages/core/runtime").display().to_string());
    let patch_section = extract_workspace_patch_toml(&app.workspace_root)?;

    let mut cargo_toml = format!(
        r#"# @generated by `nve build` (single combined staticlib for iOS .xcframework) — DO NOT EDIT.
[package]
name = "{pkg_name}"
version = "0.1.0"
edition = "2024"
publish = false

[workspace]

[lib]
name = "{lib_name}"
crate-type = ["staticlib"]

[dependencies]
nve_app_crate = {{ package = "{app_pkg}", path = "{app_dir}" }}
nve_runtime_crate = {{ package = "nve-runtime", path = "{runtime_dir}" }}
"#,
        lib_name = escape_toml_str(&ios_xcf_staticlib_stem(&ctx.ios_module_name)),
        app_pkg = escape_toml_str(&app.package_name),
    );
    if !patch_section.trim().is_empty() {
        cargo_toml.push('\n');
        cargo_toml.push_str(&patch_section);
    }

    let mut lib_rs = String::from(
        "// @generated by `nve build` — combines app rlib + nve-runtime rlib into one iOS staticlib.\n\
         #![allow(non_snake_case)]\n\
         extern crate nve_app_crate;\n\
         extern crate nve_runtime_crate;\n\n\
         pub use nve_runtime_crate::nve_runtime_get_interface;\n\n\
         mod _nve_anchors {\n\
             unsafe extern \"C\" {\n\
                 fn nve_runtime_get_interface(abi_version: u32) -> *const core::ffi::c_void;\n",
    );
    let mut seen_syms = Vec::new();
    for view in &ctx.spec.views {
        let sym = view.vtable_symbol(&ctx.spec);
        if seen_syms.contains(&sym) {
            continue;
        }
        seen_syms.push(sym.clone());
        lib_rs.push_str(&format!(
            "        fn {sym}(interface_id: u32) -> *const core::ffi::c_void;\n"
        ));
    }
    lib_rs.push_str(
        "    }\n\
             #[used]\n\
             static KEEP_RUNTIME: unsafe extern \"C\" fn(u32) -> *const core::ffi::c_void = nve_runtime_get_interface;\n",
    );
    for (idx, sym) in seen_syms.iter().enumerate() {
        lib_rs.push_str(&format!(
            "    #[used]\n\
             static KEEP_VIEW_{idx}: unsafe extern \"C\" fn(u32) -> *const core::ffi::c_void = {sym};\n"
        ));
    }
    lib_rs.push_str("}\n");

    write_if_changed(&bridge_dir.join("Cargo.toml"), &cargo_toml)?;
    write_if_changed(&bridge_dir.join("src/lib.rs"), &lib_rs)?;

    // Seed Cargo.lock from the workspace once so all crate versions match offline/cached deps.
    let dst_lock = bridge_dir.join("Cargo.lock");
    if !dst_lock.is_file() {
        let src_lock = if app.workspace_root.join("Cargo.lock").is_file() {
            Some(app.workspace_root.join("Cargo.lock"))
        } else if sdk_root.path().join("Cargo.lock").is_file() {
            Some(sdk_root.path().join("Cargo.lock"))
        } else {
            None
        };
        if let Some(lock) = src_lock {
            let _ = fs::copy(&lock, &dst_lock);
        }
    }
    Ok(bridge_dir)
}

fn write_if_changed(path: &Path, content: &str) -> Result<(), String> {
    if let Ok(existing) = fs::read_to_string(path)
        && existing == content
    {
        return Ok(());
    }
    write_text_file(path, content)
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

#[allow(clippy::too_many_arguments)]
pub(super) fn build_mobile_native_libs(
    app: &AppContext,
    sdk_root: &NveSdkRoot,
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
            let xcf = build_ios_xcframework(app, sdk_root, ctx, out_dir, release, platforms, min_ios)?;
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

fn build_ios_xcframework(
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    ctx: &ExportContext,
    out_dir: &Path,
    release: bool,
    platforms: &ExportPlatformSelection,
    min_ios: &str,
) -> Result<PathBuf, String> {
    let bridge_dir = materialize_ios_xcf_bridge_crate(app, sdk_root, ctx, min_ios)?;
    let xcf_target_dir = ios_xcf_target_dir(&app.target_directory, min_ios);
    let headers_dir = sdk_root.path().join("packages/core/host-cxx/include");
    let lib_stem = ios_xcf_staticlib_stem(&ctx.ios_module_name);
    let mut xcf_args = vec!["-create-xcframework".to_owned()];

    if platforms.ios_sim {
        if !has_rust_target_installed(IOS_SIM_RUST_TARGET, &app.workspace_root) {
            return Err(format!(
                "Rust target '{IOS_SIM_RUST_TARGET}' is not installed. Run: rustup target add {IOS_SIM_RUST_TARGET}"
            ));
        }
        let sdkroot = resolve_apple_sdk("iphonesimulator")?;
        println!(
            "==> Building single combined '{}' + nve-runtime staticlib ({IOS_SIM_RUST_TARGET}, min_ios={min_ios})...",
            app.package_name
        );
        let sim_arm64 = build_artifact(&ios_combined_staticlib_spec(
            &bridge_dir,
            &ctx.ios_module_name,
            &xcf_target_dir,
            IOS_SIM_RUST_TARGET,
            release,
            Some(&sdkroot),
            min_ios,
        ))?;
        let sim_lib = if has_rust_target_installed(IOS_SIM_X86_64_RUST_TARGET, &app.workspace_root) {
            println!(
                "==> Building single combined '{}' + nve-runtime staticlib ({IOS_SIM_X86_64_RUST_TARGET}, min_ios={min_ios})...",
                app.package_name
            );
            let sim_x64 = build_artifact(&ios_combined_staticlib_spec(
                &bridge_dir,
                &ctx.ios_module_name,
                &xcf_target_dir,
                IOS_SIM_X86_64_RUST_TARGET,
                release,
                Some(&sdkroot),
                min_ios,
            ))?;
            let fat_dir = bridge_dir.join("universal-sim");
            fs::create_dir_all(&fat_dir)
                .map_err(|e| format!("failed to create '{}': {e}", fat_dir.display()))?;
            let fat_lib = fat_dir.join(format!("lib{lib_stem}.a"));
            run_checked(
                "lipo",
                &[
                    "-create".to_owned(),
                    sim_arm64.display().to_string(),
                    sim_x64.display().to_string(),
                    "-output".to_owned(),
                    fat_lib.display().to_string(),
                ],
            )?;
            fat_lib
        } else {
            eprintln!(
                "warning: Rust target '{IOS_SIM_X86_64_RUST_TARGET}' is not installed; building arm64-only iOS Simulator slice. Run `rustup target add {IOS_SIM_X86_64_RUST_TARGET}` for universal Simulator support."
            );
            sim_arm64
        };
        xcf_args.extend([
            "-library".to_owned(),
            sim_lib.display().to_string(),
            "-headers".to_owned(),
            headers_dir.display().to_string(),
        ]);
    }

    if platforms.ios_device {
        if !has_rust_target_installed(IOS_DEVICE_RUST_TARGET, &app.workspace_root) {
            return Err(format!(
                "Rust target '{IOS_DEVICE_RUST_TARGET}' is not installed. Run: rustup target add {IOS_DEVICE_RUST_TARGET}"
            ));
        }
        let sdkroot = resolve_apple_sdk("iphoneos")?;
        println!(
            "==> Building single combined '{}' + nve-runtime staticlib ({IOS_DEVICE_RUST_TARGET}, min_ios={min_ios})...",
            app.package_name
        );
        let device_lib = build_artifact(&ios_combined_staticlib_spec(
            &bridge_dir,
            &ctx.ios_module_name,
            &xcf_target_dir,
            IOS_DEVICE_RUST_TARGET,
            release,
            Some(&sdkroot),
            min_ios,
        ))?;
        xcf_args.extend([
            "-library".to_owned(),
            device_lib.display().to_string(),
            "-headers".to_owned(),
            headers_dir.display().to_string(),
        ]);
    }

    let xcf_out = out_dir.join("ios").join(format!("{}.xcframework", ctx.ios_module_name));
    if xcf_out.exists() {
        fs::remove_dir_all(&xcf_out)
            .map_err(|e| format!("failed to replace '{}': {e}", xcf_out.display()))?;
    }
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

    let shell_so = locate_cmake_shell_binary(&build_dir, "libnve_android_shell", release, ".so")
        .ok_or_else(|| {
            format!("built Android shell library libnve_android_shell.so not found under '{}'", build_dir.display())
        })?;
    let jni_dir = out_dir.join("android/src/main/jniLibs").join(abi.jni_dir());
    copy_file_ensuring_parent(&shell_so, &jni_dir.join("libnve_android_shell.so"))?;
    copy_file_ensuring_parent(
        &app_so,
        &jni_dir.join(format!("lib{}.so", ctx.crate_lib_stem)),
    )?;
    Ok(jni_dir)
}
