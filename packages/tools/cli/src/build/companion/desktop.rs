//! Live desktop Companion shell compilation plus Windows (`.msix` + `.zip`) and Linux
//! (AppDir + `.AppImage`) packaging.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_cli::manifest::{NvManifest, WindowsArch};

use super::commands::{
    build_appimagetool_command, build_makeappx_command, linux_appimage_path, stage_linux_appdir,
    windows_msix_path, windows_portable_zip_path,
};
use super::{companion_cmake_configure_args, companion_host_cache_dir, companion_runtime_spec};
use crate::build::apple::macos_bundle::run_checked as run_cmd_checked;
use crate::build::host_cache::{
    cmake_build_args, expected_cmake_generator, has_ninja_on_path, locate_cmake_shell_binary,
    prebuild_win_a11y_spec, reset_stale_cmake_cache, select_windows_implib,
    should_use_ninja_for_host, HostShell,
};
use crate::build::signing::linux::{
    resolve_linux_signing, sign_linux_artifacts, ResolvedLinuxSigning,
};
use crate::build::signing::windows::{
    resolve_windows_signing, sign_windows_artifacts, ResolvedWindowsSigning,
};
use crate::build::signing::{find_tool_on_path, run_resolved_command, OsEnv};
use crate::build::artwork::write_windows_logos;
use crate::build::target::{
    ensure_matching_host_os, BuildTarget, BuiltAppArtifact, ResolvedBuildPlan,
};
use crate::build::web_bundle::copy_file_ensuring_parent;
use crate::cargo_env::{build_artifact, build_artifact_with_siblings, AppContext, BuildProfile, NvSdkRoot};

pub(crate) fn build_desktop_companion_shell(
    sdk_root: &NvSdkRoot,
    target_dir: &Path,
    shell: HostShell,
    release: bool,
    modules: &[String],
) -> Result<(PathBuf, Option<PathBuf>), String> {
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
    Ok((binary, win_a11y.map(|(d, _)| d)))
}

pub(crate) fn build_windows_companion(
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
) -> Result<BuiltAppArtifact, String> {
    ensure_matching_host_os(BuildTarget::Windows)?;
    let signing = resolve_windows_signing(manifest, &plan.signing, &app.manifest_dir, &OsEnv)?;
    let (shell_bin, a11y_dll) = build_desktop_companion_shell(
        sdk_root,
        &app.target_directory,
        HostShell::Windows,
        plan.release,
        &app.host_modules,
    )?;

    let info = app.manifest_app_info();
    let executable = manifest.resolved_executable(&info);
    let exe_filename = format!("{executable}.exe");
    let stage_dir = plan.out_dir.join("msix-stage");
    if stage_dir.exists() {
        fs::remove_dir_all(&stage_dir)
            .map_err(|e| format!("failed to clean '{}': {e}", stage_dir.display()))?;
    }
    fs::create_dir_all(&stage_dir)
        .map_err(|e| format!("failed to create '{}': {e}", stage_dir.display()))?;
    let staged_exe = stage_dir.join(&exe_filename);
    copy_file_ensuring_parent(&shell_bin, &staged_exe)?;

    let mut to_sign = vec![staged_exe.clone()];
    if let Some(a11y) = a11y_dll
        && let Some(name) = a11y.file_name()
    {
        let dst = stage_dir.join(name);
        copy_file_ensuring_parent(&a11y, &dst)?;
        to_sign.push(dst);
    }

    let arch = WindowsArch::from_rust_arch(env::consts::ARCH)
        .ok_or_else(|| format!("unsupported Windows MSIX arch '{}'", env::consts::ARCH))?;
    let appx_xml = manifest.emit_windows_appxmanifest(&info, &exe_filename, arch);
    fs::write(stage_dir.join("Package.appxmanifest"), appx_xml)
        .map_err(|e| format!("failed to write Package.appxmanifest: {e}"))?;
    write_windows_logos(&app.manifest_dir, &manifest.app, &stage_dir)?;

    let signed = !matches!(signing, ResolvedWindowsSigning::Disabled);
    if signed {
        sign_windows_artifacts(&signing, &to_sign, &plan.out_dir)?;
    }

    let msix_path =
        windows_msix_path(&plan.out_dir, &executable, &info.package_version, arch, !signed);
    let makeappx_found = find_tool_on_path("MakeAppx").is_some();
    if makeappx_found {
        run_resolved_command(&build_makeappx_command(&stage_dir, &msix_path), &BTreeMap::new())?;
        if !msix_path.is_file() {
            return Err(format!(
                "MakeAppx pack succeeded but '{}' was not found",
                msix_path.display()
            ));
        }
        if signed {
            sign_windows_artifacts(&signing, std::slice::from_ref(&msix_path), &plan.out_dir)?;
        }
    }

    let zip_path = windows_portable_zip_path(&plan.out_dir, &executable, &info.package_version, arch);
    if cfg!(windows) {
        let shell_bin = find_tool_on_path("pwsh").or_else(|| find_tool_on_path("powershell"));
        if let Some(ps) = shell_bin {
            let src = stage_dir.join("*").display().to_string().replace('\'', "''");
            let dst = zip_path.display().to_string().replace('\'', "''");
            let mut zip_cmd = crate::build::signing::ResolvedCommand::new(ps.display().to_string());
            zip_cmd.args([
                "-NoProfile",
                "-Command",
                &format!("Compress-Archive -Path '{src}' -DestinationPath '{dst}' -Force"),
            ]);
            run_resolved_command(&zip_cmd, &BTreeMap::new())?;
        }
    }
    let (primary_artifact, secondary_artifacts, signing_summary) = if makeappx_found {
        let secondary = if zip_path.is_file() { vec![zip_path] } else { vec![stage_dir] };
        (msix_path, secondary, signing.mode_summary())
    } else if zip_path.is_file() {
        eprintln!(
            "warning: MakeAppx not found on PATH; skipped .msix packaging and emitted portable .zip only"
        );
        (
            zip_path,
            vec![stage_dir],
            format!("{} (MakeAppx not on PATH; .msix skipped)", signing.mode_summary()),
        )
    } else {
        return Err(
            "MakeAppx not found on PATH and portable .zip could not be created; install the Windows SDK or add Windows Kits\\10\\bin\\<version>\\x64 to PATH"
                .to_owned(),
        );
    };
    Ok(BuiltAppArtifact::CompanionPackage {
        target: BuildTarget::Windows,
        primary_artifact,
        secondary_artifacts,
        signed,
        signing_summary,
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
    let (shell_bin, _) = build_desktop_companion_shell(
        sdk_root,
        &app.target_directory,
        HostShell::Gtk,
        plan.release,
        &app.host_modules,
    )?;

    let info = app.manifest_app_info();
    let executable = manifest.resolved_executable(&info);
    let appdir = plan.out_dir.join(format!("{executable}.AppDir"));
    let staged = stage_linux_appdir(&appdir, &app.manifest_dir, manifest, &info, &shell_bin)?;

    let appimage_path =
        linux_appimage_path(&plan.out_dir, &executable, &info.package_version, env::consts::ARCH);
    let mut secondary = vec![staged.desktop_path];
    let primary = if find_tool_on_path("appimagetool").is_some() {
        run_resolved_command(
            &build_appimagetool_command(&staged.appdir, &appimage_path),
            &BTreeMap::new(),
        )?;
        if !appimage_path.is_file() {
            return Err(format!(
                "appimagetool succeeded but '{}' was not found",
                appimage_path.display()
            ));
        }
        appimage_path
    } else {
        staged.appdir
    };

    let signing_requested = !matches!(signing, ResolvedLinuxSigning::Disabled);
    let (signed, signing_summary) = if signing_requested && primary.is_file() {
        let outcome = sign_linux_artifacts(&signing, std::slice::from_ref(&primary))?;
        secondary.extend(outcome.detached_signatures);
        (true, signing.mode_summary())
    } else if signing_requested {
        (false, format!("unsigned (appimagetool not on PATH; skipped {})", signing.mode_summary()))
    } else {
        (false, signing.mode_summary())
    };

    Ok(BuiltAppArtifact::CompanionPackage {
        target: BuildTarget::Linux,
        primary_artifact: primary,
        secondary_artifacts: secondary,
        signed,
        signing_summary,
    })
}
