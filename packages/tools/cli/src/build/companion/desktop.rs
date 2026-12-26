//! Live desktop Companion shell compilation plus Windows (`.msix` + `.zip`) and Linux
//! (AppDir + `.AppImage`) packaging.

use std::collections::BTreeMap;
use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_cli::manifest::{NvManifest, WindowsArch};

use super::{companion_cmake_configure_args, companion_host_cache_dir, companion_runtime_spec};
use crate::build::apple::macos_bundle::run_checked as run_cmd_checked;
use crate::build::host_cache::{
    cmake_build_args, expected_cmake_generator, has_ninja_on_path, locate_cmake_shell_binary,
    prebuild_win_a11y_spec, reset_stale_cmake_cache, select_windows_implib,
    should_use_ninja_for_host, HostShell,
};
use crate::build::package::linux::{package_linux_app, LinuxPackageSpec};
use crate::build::package::windows::{package_windows_app, WindowsPackageSpec};
use crate::build::package::PackageFormat;
use crate::build::signing::linux::resolve_linux_signing;
use crate::build::signing::windows::resolve_windows_signing;
use crate::build::signing::OsEnv;
use crate::build::target::{
    ensure_matching_host_os, BuildTarget, BuiltAppArtifact, ResolvedBuildPlan,
};
use crate::cargo_env::{build_artifact, build_artifact_with_siblings, AppContext, BuildProfile, NvSdkRoot};

pub(crate) fn build_desktop_companion_shell(
    sdk_root: &NvSdkRoot,
    target_dir: &Path,
    shell: HostShell,
    release: bool,
    modules: &[String],
) -> Result<(PathBuf, Option<PathBuf>, Vec<PathBuf>), String> {
    let host_dir = shell
        .cmake_host_dir()
        .ok_or_else(|| format!("shell '{}' has no CMake host directory", shell.as_str()))?;
    let target_name = shell
        .cmake_target_name()
        .ok_or_else(|| format!("shell '{}' has no CMake target", shell.as_str()))?;
    let source_dir = sdk_root.path().join("hosts").join(host_dir);
    if !source_dir.join("CMakeLists.txt").is_file() {
        return Err(format!("missing host CMakeLists.txt at '{}'", source_dir.display()));
    }

    println!("==> Ensuring generated ABI headers...");
    crate::codegen::ensure_sdk_abi_headers(sdk_root)?;

    println!("==> Building unified nativeview-companion-runtime staticlib...");
    let runtime_lib = build_artifact(&companion_runtime_spec(
        sdk_root.path(),
        target_dir,
        None,
        release,
        cfg!(all(windows, target_env = "msvc")),
        BTreeMap::new(),
    ))?;

    let profile = BuildProfile::from_release(release, false);
    let win_a11y = if shell == HostShell::Windows {
        let (dll, siblings) = build_artifact_with_siblings(&prebuild_win_a11y_spec(
            sdk_root.path(),
            target_dir,
            profile,
        ))?;
        let dir = dll.parent().unwrap_or(target_dir);
        let implib = select_windows_implib(&siblings, dir, cfg!(target_env = "msvc")).ok_or_else(
            || format!("missing Windows a11y import library next to '{}'", dll.display()),
        )?;
        Some((dll, implib))
    } else {
        None
    };

    let build_dir = companion_host_cache_dir(target_dir, shell, release, modules);
    let use_ninja = should_use_ninja_for_host(
        cfg!(all(windows, target_env = "msvc")),
        has_ninja_on_path(),
        cfg!(all(windows, target_env = "msvc")) && Command::new("cl.exe").output().is_ok(),
    );
    reset_stale_cmake_cache(&build_dir, &source_dir, expected_cmake_generator(use_ninja))?;
    let cfg_args = companion_cmake_configure_args(
        &source_dir,
        &build_dir,
        shell,
        release,
        modules,
        &runtime_lib,
        win_a11y.as_ref().map(|(d, i)| (d.as_path(), i.as_path())),
        use_ninja,
        cfg!(target_os = "macos"),
    );
    run_cmd_checked("cmake", &cfg_args)?;
    let multi_config = cfg!(windows) && !use_ninja;
    let build_args = cmake_build_args(&build_dir, target_name, profile, multi_config);
    run_cmd_checked("cmake", &build_args)?;

    let binary = locate_cmake_shell_binary(&build_dir, target_name, profile, env::consts::EXE_SUFFIX)
        .ok_or_else(|| format!("missing built companion shell '{target_name}' in '{}'", build_dir.display()))?;
    let a11y = win_a11y.map(|(d, _)| d);
    let mut rt_libs = crate::build::package::inventory::collect_staged_runtime_libs(&binary, &[]);
    if let Some(ref d) = a11y
        && !rt_libs.iter().any(|p| p.file_name() == d.file_name())
    {
        rt_libs.push(d.clone());
    }
    rt_libs.sort();
    Ok((binary, a11y, rt_libs))
}

pub(crate) fn build_windows_companion(
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
) -> Result<BuiltAppArtifact, String> {
    ensure_matching_host_os(BuildTarget::Windows)?;
    let signing = resolve_windows_signing(manifest, &plan.signing, &app.manifest_dir, &OsEnv)?;
    let (shell_bin, a11y_dll, rt_libs) = build_desktop_companion_shell(
        sdk_root,
        &app.target_directory,
        HostShell::Windows,
        plan.release,
        &app.host_modules,
    )?;

    let info = app.manifest_app_info();
    let arch = WindowsArch::from_rust_arch(env::consts::ARCH).ok_or_else(|| {
        format!("MSIX packages do not support the '{}' architecture", env::consts::ARCH)
    })?;
    let packaged = package_windows_app(&WindowsPackageSpec {
        out_dir: &plan.out_dir,
        manifest_dir: &app.manifest_dir,
        manifest,
        info: &info,
        shell_binary: &shell_bin,
        app_dylib: None,
        a11y_dll: a11y_dll.as_deref(),
        runtime_libs: &rt_libs,
        host_modules: &app.host_modules,
        extra_files: &[],
        arch,
        formats: &[PackageFormat::Msix, PackageFormat::Zip],
        signing: &signing,
        include_assets: false,
    })?;

    let msix = packaged
        .artifacts
        .iter()
        .find(|a| a.format == PackageFormat::Msix)
        .map(|a| a.path.clone());
    let zip = packaged
        .artifacts
        .iter()
        .find(|a| a.format == PackageFormat::Zip)
        .map(|a| a.path.clone());
    let (primary_artifact, secondary_artifacts) = match (msix, zip) {
        (Some(m), Some(z)) => (m, vec![z]),
        (Some(m), None) => (m, vec![packaged.stage_dir]),
        (None, Some(z)) => (z, vec![packaged.stage_dir]),
        (None, None) => {
            return Err(
                "Windows Companion packaging produced neither .msix nor portable .zip".to_owned(),
            );
        }
    };
    Ok(BuiltAppArtifact::CompanionPackage {
        target: BuildTarget::Windows,
        primary_artifact,
        secondary_artifacts,
        signed: packaged.signed,
        signing_summary: packaged.signing_summary,
    })
}

pub(crate) fn build_linux_companion(
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
) -> Result<BuiltAppArtifact, String> {
    ensure_matching_host_os(BuildTarget::Linux)?;
    let signing = resolve_linux_signing(manifest, &plan.signing, &app.manifest_dir, &OsEnv)?;
    let (shell_bin, _, rt_libs) = build_desktop_companion_shell(
        sdk_root,
        &app.target_directory,
        HostShell::Gtk,
        plan.release,
        &app.host_modules,
    )?;

    let info = app.manifest_app_info();
    let arch = crate::build::package::inventory::detect_native_binary_arch(&shell_bin)
        .unwrap_or(env::consts::ARCH);
    let packaged = package_linux_app(&LinuxPackageSpec {
        out_dir: &plan.out_dir,
        manifest_dir: &app.manifest_dir,
        manifest,
        info: &info,
        shell_binary: &shell_bin,
        app_dylib: None,
        runtime_libs: &rt_libs,
        host_modules: &app.host_modules,
        extra_files: &[],
        arch,
        formats: &[PackageFormat::AppImage],
        signing: &signing,
        include_assets: false,
    })?;

    let staged = packaged
        .appdir
        .ok_or_else(|| "Linux Companion packaging did not stage an AppDir".to_owned())?;
    let mut secondary = vec![staged.desktop_path];
    secondary.extend(packaged.detached_signatures);
    let primary = packaged
        .artifacts
        .iter()
        .find(|a| a.format == PackageFormat::AppImage)
        .map(|a| a.path.clone())
        .unwrap_or(staged.appdir);

    Ok(BuiltAppArtifact::CompanionPackage {
        target: BuildTarget::Linux,
        primary_artifact: primary,
        secondary_artifacts: secondary,
        signed: packaged.signed,
        signing_summary: packaged.signing_summary,
    })
}
