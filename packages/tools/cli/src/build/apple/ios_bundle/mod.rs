//! iOS Simulator host shell builder, `.app` bundle packager, and `xcrun simctl` launcher.
//!
//! Layout emitted under `<out_dir>/<Executable>.app`:
//! - `<Executable>`      (real arm64 iOS Simulator Mach-O shell binary, chmod 0755)
//! - `libnv_app.dylib`  (app cdylib with `@executable_path/libnv_app.dylib`, omitted for `--pair-only`)
//! - `Info.plist`        (generated from `nativeview.toml`, linted via `plutil -lint`)
//!
//! Signed bottom-up with ad-hoc `codesign` via [`super::macos_bundle::sign_apple_bundle`].

mod simctl;
mod size_report;
mod specs;
#[cfg(test)]
mod tests;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_cli::manifest::{ManifestAppInfo, NvManifest};

use super::clip::{app_clip_static_leaf_spec, merge_app_clip_features, ResolvedAppClipCrate};
use super::ios_device::apply_plist_build_number;
use super::macos_bundle::{run_checked, set_mode, sign_apple_bundle};
use crate::build::host_cache::{
    cmake_build_args, expected_cmake_generator, has_ninja_on_path, locate_cmake_shell_binary,
    modules_cache_key, reset_stale_cmake_cache,
};
use crate::build::options::AppFeatureSelection;
use crate::build::signing::apple::{resolve_apple_signing, ApplePlatform, ResolvedAppleSigning};
use crate::build::signing::{OsEnv, SigningCliArgs};
use crate::build::static_leaf::{build_static_app_lib, BuiltStaticAppLib, StaticLeafSpec};
use crate::cargo_env::{
    build_artifact, build_artifact_with_rustc_args, AppContext, BuildProfile, NvSdkRoot,
};

#[allow(unused_imports)]
pub(crate) use simctl::{
    launch_ios_sim_app, resolve_simulator_gui_app, select_simulator_device, SimDevice,
    SimulatorGuiApp,
};
#[allow(unused_imports)]
pub(crate) use size_report::{
    directory_size_bytes, format_app_clip_size_report, report_app_clip_size,
};
pub(crate) use specs::{
    app_clip_size_opt_rustc_args, ios_cargo_env, ios_runtime_staticlib_spec,
    ios_sim_app_cdylib_spec, ios_sim_app_clip_cdylib_spec, ios_sim_cmake_configure_args,
    ios_sim_host_cache_dir, ios_sim_runtime_spec, resolve_apple_sdk, IOS_SIM_CMAKE_TARGET,
    IOS_SIM_RUST_TARGET,
};

/// Resolved paths inside a packaged iOS Simulator `.app` bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IosSimBundleOutput {
    pub app_bundle: PathBuf,
    pub executable_path: PathBuf,
    pub dylib_path: Option<PathBuf>,
    pub plist_path: PathBuf,
    pub bundle_id: String,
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
) -> Result<(PathBuf, Vec<PathBuf>), String> {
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

    let shell_bin =
        locate_cmake_shell_binary(&build_dir, IOS_SIM_CMAKE_TARGET, profile, "").ok_or_else(|| {
            format!(
                "CMake build succeeded but '{IOS_SIM_CMAKE_TARGET}' was not found under '{}'",
                build_dir.display()
            )
        })?;
    let runtime_libs =
        crate::build::package::inventory::collect_staged_runtime_libs(&shell_bin, &[]);
    Ok((shell_bin, runtime_libs))
}

/// Test convenience wrapper packaging `shell_binary` and optional `app_dylib` with no extra
/// runtime libraries or host modules into a signed iOS Simulator `<Executable>.app`.
#[cfg(test)]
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
    package_ios_sim_app_bundle_with_runtime(
        out_dir,
        manifest_dir,
        manifest,
        info,
        shell_binary,
        app_dylib,
        &[],
        &[],
        signing,
        app_clip,
        release,
        build_number,
    )
}

/// Packages `shell_binary`, optional `app_dylib`, runtime shared libraries (such as
/// `libnativeview_updater.dylib` staged into `<Executable>.app/Frameworks/`), and embedded
/// `nv_updater_config.json` into a signed iOS Simulator `<Executable>.app`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn package_ios_sim_app_bundle_with_runtime(
    out_dir: &Path,
    manifest_dir: &Path,
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    shell_binary: &Path,
    app_dylib: Option<&Path>,
    runtime_libs: &[PathBuf],
    host_modules: &[String],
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

    let mut staged_runtime_libs = Vec::with_capacity(runtime_libs.len());
    if !runtime_libs.is_empty() {
        let frameworks_dir = app_bundle.join("Frameworks");
        fs::create_dir_all(&frameworks_dir)
            .map_err(|e| format!("failed to create '{}': {e}", frameworks_dir.display()))?;
        for src_lib in runtime_libs {
            let Some(name) = src_lib.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.eq_ignore_ascii_case("libnv_app.dylib") {
                continue;
            }
            let dest = frameworks_dir.join(name);
            if staged_runtime_libs.contains(&dest) {
                continue;
            }
            fs::copy(src_lib, &dest).map_err(|e| {
                format!(
                    "failed to copy iOS runtime library '{}' -> '{}': {e}",
                    src_lib.display(),
                    dest.display()
                )
            })?;
            set_mode(&dest, 0o755)?;
            if cfg!(target_os = "macos")
                && crate::build::package::macos_universal::is_macho_binary(&dest)
            {
                run_checked(
                    "install_name_tool",
                    &[
                        "-id".to_owned(),
                        format!("@rpath/{name}"),
                        dest.display().to_string(),
                    ],
                )?;
            }
            staged_runtime_libs.push(dest);
        }
        if !staged_runtime_libs.is_empty()
            && cfg!(target_os = "macos")
            && crate::build::package::macos_universal::is_macho_binary(&executable_path)
        {
            ensure_ios_frameworks_rpath(&executable_path)?;
        }
    }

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
    crate::build::package::updater_config::stage_updater_config_if_needed(
        manifest,
        info,
        Some("ios"),
        Some("arm64"),
        host_modules,
        &app_bundle,
    )?;

    if release && cfg!(target_os = "macos") {
        run_checked("strip", &["-x".to_owned(), executable_path.display().to_string()])?;
        if let Some(dylib) = dylib_path.as_deref() {
            run_checked("strip", &["-x".to_owned(), dylib.display().to_string()])?;
        }
        for rt_lib in &staged_runtime_libs {
            if crate::build::package::macos_universal::is_macho_binary(rt_lib) {
                run_checked("strip", &["-x".to_owned(), rt_lib.display().to_string()])?;
            }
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
        let spec = ios_sim_app_clip_cdylib_spec(
            app,
            clip_crate,
            clip,
            profile,
            features,
            Some(&sdkroot),
            min_ios,
        );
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
        clip_crate
            .map(|cc| cc.host_modules.as_slice())
            .or_else(|| {
                manifest
                    .apple
                    .app_clip
                    .as_ref()
                    .and_then(|c| c.modules.as_deref())
            })
            .unwrap_or(&app.host_modules)
    } else {
        &app.host_modules
    };
    let (shell_bin, runtime_libs) = ensure_ios_sim_host_shell(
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
    package_ios_sim_app_bundle_with_runtime(
        out_dir,
        &app.manifest_dir,
        manifest,
        &info,
        &shell_bin,
        dylib.as_deref(),
        &runtime_libs,
        host_modules,
        &signing,
        app_clip,
        release,
        build_number,
    )
}

fn ensure_ios_frameworks_rpath(executable_path: &Path) -> Result<(), String> {
    let exe_str = executable_path.display().to_string();
    let out = Command::new("otool")
        .args(["-l", &exe_str])
        .output()
        .map_err(|e| format!("failed to run `otool -l`: {e}"))?;
    if !out.status.success()
        || String::from_utf8_lossy(&out.stdout).contains("@executable_path/Frameworks")
    {
        return Ok(());
    }
    let add = Command::new("install_name_tool")
        .args(["-add_rpath", "@executable_path/Frameworks", &exe_str])
        .output()
        .map_err(|e| format!("failed to run `install_name_tool`: {e}"))?;
    if add.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&add.stderr);
    if stderr.contains("larger updated load commands do not fit") {
        let deps = Command::new("otool").args(["-L", &exe_str]).output().ok();
        let needs_rpath = deps.is_some_and(|d| {
            d.status.success() && String::from_utf8_lossy(&d.stdout).contains("@rpath/")
        });
        if !needs_rpath {
            return Ok(());
        }
    }
    Err(format!(
        "`install_name_tool -add_rpath @executable_path/Frameworks {exe_str}` failed with {}: {}",
        add.status,
        stderr.trim()
    ))
}
