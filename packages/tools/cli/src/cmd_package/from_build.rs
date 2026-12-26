//! `--from-build` lightweight packaging path for `nv package` (packages prebuilt artifacts
//! without invoking Cargo/CMake or requiring an NV SDK checkout).

use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{ManifestAppInfo, NvManifest};

use crate::args_release::PackageArgs;
use crate::build::apple::ios_device::validate_build_number;
use crate::build::host_cache::HostShell;
use crate::build::package::inventory::{BuildInventory, BUILD_INVENTORY_FILENAME};
use crate::build::package::ios::{
    format_ios_package_plan, ios_sim_zip_path, package_ios_sim_zip_pure_rust,
    record_ios_package_manifest, IosManifestInputs,
};
use crate::build::package::linux::{
    format_linux_package_plan, package_linux_app, LinuxPackageSpec,
};
use crate::build::package::macos::{
    format_macos_package_plan, is_macho_universal_binary, package_macos, resolve_macos_formats,
    resolve_macos_pkg_signing_identity, MacosPackageSpec,
};
use crate::build::package::updater_config::apply_sequence_override;
use crate::build::package::web::{format_web_package_plan, package_web_app, WebPackageSpec};
use crate::build::package::windows::{
    format_windows_package_plan, package_windows_app, WindowsPackageSpec,
};
use crate::build::package::{PackageFormat, PackageManifest};
use crate::build::signing::apple::{resolve_apple_signing, ApplePlatform};
use crate::build::signing::linux::resolve_linux_signing;
use crate::build::signing::windows::resolve_windows_signing;
use crate::build::signing::OsEnv;
use crate::build::target::BuildTarget;
use crate::build::web_bundle::BuiltWebBundle;
use crate::cargo_env::absolutize_path_from;

use super::discover::{
    find_prebuilt_binary, find_prebuilt_dylib, find_prebuilt_runtime_libs,
    find_prebuilt_windows_a11y_dll, find_universal_slices, load_lightweight_manifest_info,
    parse_windows_arch, resolve_target_arch_for_from_build,
};
use super::{format_packaged_summary, resolve_linux_formats, resolve_windows_formats};

pub(super) fn run_from_build_package(
    args: &PackageArgs,
    target: BuildTarget,
    formats: &[PackageFormat],
    from_build: &Path,
    cwd: &Path,
    companion_override: Option<(PathBuf, NvManifest, ManifestAppInfo, Vec<String>)>,
) -> Result<String, String> {
    let inventory_opt = BuildInventory::read_optional(from_build)?;
    if let Some((_, ref inv)) = inventory_opt
        && !inv.target.eq_ignore_ascii_case(target.as_str())
    {
        return Err(format!(
            "build inventory at '{}' targets '{}', which does not match --target '{}'",
            from_build.display(),
            inv.target,
            target.as_str()
        ));
    }

    let (manifest_dir, mut manifest, mut info, fallback_modules) = if let Some(ctx) = companion_override {
        ctx
    } else {
        let app_dir = args
            .app_path
            .as_deref()
            .map(|p| absolutize_path_from(p, cwd))
            .unwrap_or_else(|| cwd.to_path_buf());
        let (dir, m, i) = load_lightweight_manifest_info(
            &app_dir,
            inventory_opt.as_ref().map(|(_, inv)| inv.version.as_str()),
        )?;
        (dir, m, i, Vec::new())
    };
    apply_sequence_override(&mut manifest, args.sequence)?;
    let host_modules: Vec<String> = inventory_opt
        .as_ref()
        .map(|(_, inv)| inv.host_modules.clone())
        .filter(|m| !m.is_empty())
        .unwrap_or(fallback_modules);
    if let Some((_, ref inv)) = inventory_opt {
        info.package_version = inv.version.clone();
    }

    let out_dir = args
        .out
        .as_deref()
        .map(|p| absolutize_path_from(p, cwd))
        .unwrap_or_else(|| manifest_dir.join("dist").join(target.as_str()));
    let channel = manifest.updater.channel.clone();
    let exe = inventory_opt
        .as_ref()
        .map(|(_, inv)| inv.executable_name.clone())
        .unwrap_or_else(|| manifest.resolved_executable(&info));
    let release = args.effective_release();

    let inv_binary = || -> Result<Option<PathBuf>, String> {
        let Some((ref base, ref inv)) = inventory_opt else {
            return Ok(None);
        };
        let Some(ref rel) = inv.executable_path else {
            return Ok(None);
        };
        let path = BuildInventory::resolve_path(base, rel);
        if !path.exists() {
            return Err(format!(
                "{BUILD_INVENTORY_FILENAME} references missing executable_path '{}'",
                path.display()
            ));
        }
        Ok(Some(path))
    };
    let inv_dylib = || -> Result<Option<PathBuf>, String> {
        let Some((ref base, ref inv)) = inventory_opt else {
            return Ok(None);
        };
        let Some(ref rel) = inv.app_dylib_path else {
            return Ok(None);
        };
        let path = BuildInventory::resolve_path(base, rel);
        if !path.is_file() {
            return Err(format!(
                "{BUILD_INVENTORY_FILENAME} references missing app_dylib_path '{}'",
                path.display()
            ));
        }
        Ok(Some(path))
    };

    match target {
        BuildTarget::Macos => {
            let mac_formats =
                resolve_macos_formats(&manifest, (!formats.is_empty()).then_some(formats))?;
            let signing = resolve_apple_signing(
                &manifest, &args.signing, args.team.as_deref(), ApplePlatform::Macos,
                release, &manifest_dir, &OsEnv,
            )?;
            let pkg_id = resolve_macos_pkg_signing_identity(&manifest, &OsEnv);
            let discovered_universal = if args.universal {
                Some(find_universal_slices(from_build, &exe, &info.lib_name)?)
            } else {
                None
            };
            let shell_bin = if let Some(ref u) = discovered_universal {
                u.bin_slices[0].clone()
            } else if let Some(p) = inv_binary()? {
                p
            } else {
                find_prebuilt_binary(from_build, &exe, false)?
            };
            let dylib = if discovered_universal.as_ref().is_some_and(|u| u.dylib_slices.is_some()) {
                None
            } else if let Some(p) = inv_dylib()? {
                Some(p)
            } else if inventory_opt.is_none() {
                find_prebuilt_dylib(from_build, &info.lib_name, BuildTarget::Macos)?
            } else {
                None
            };
            let runtime_libs = if discovered_universal.is_some() {
                Vec::new()
            } else if let Some((ref base, ref inv)) = inventory_opt {
                inv.resolved_all_runtime_libs(base)
            } else {
                find_prebuilt_runtime_libs(&shell_bin, dylib.as_deref())
            };
            let effective_modules = discovered_universal
                .as_ref()
                .map(|u| u.host_modules.clone())
                .filter(|m| !m.is_empty())
                .unwrap_or(host_modules);
            if args.universal
                && discovered_universal.is_none()
                && !is_macho_universal_binary(&shell_bin)
            {
                return Err(format!(
                    "--universal requested, but '{}' is not a Mach-O universal binary",
                    shell_bin.display()
                ));
            }
            let build_num = args.build_number.as_deref().map(validate_build_number).transpose()?;
            let spec = MacosPackageSpec {
                out_dir: &out_dir,
                manifest_dir: &manifest_dir,
                manifest: &manifest,
                info: &info,
                shell: HostShell::Macos,
                shell_binary: &shell_bin,
                universal_inputs: discovered_universal.as_ref().map(|u| u.bin_slices.as_slice()),
                app_dylib: dylib.as_deref(),
                universal_dylib_inputs: discovered_universal
                    .as_ref()
                    .and_then(|u| u.dylib_slices.as_deref()),
                runtime_libs: &runtime_libs,
                universal_runtime_libs: discovered_universal
                    .as_ref()
                    .map(|u| &u.runtime_lib_slices)
                    .filter(|m| !m.is_empty()),
                host_modules: &effective_modules,
                build_number: build_num.as_deref(),
                strip_symbols: false,
                formats: &mac_formats,
                signing: &signing,
                pkg_installer_identity: pkg_id.as_deref(),
                channel: &channel,
            };
            if args.dry_run {
                return Ok(format_macos_package_plan(&spec));
            }
            let out = package_macos(&spec)?;
            Ok(format_packaged_summary(&out.manifest_path, &out.artifacts))
        }
        BuildTarget::Linux => {
            let lin_formats = resolve_linux_formats(&manifest, formats)?;
            let signing = resolve_linux_signing(&manifest, &args.signing, &manifest_dir, &OsEnv)?;
            let shell_bin = match inv_binary()? {
                Some(p) => p,
                None => find_prebuilt_binary(from_build, &exe, false)?,
            };
            let arch = resolve_target_arch_for_from_build(
                inventory_opt.as_ref().map(|(_, inv)| inv),
                &shell_bin,
                BuildTarget::Linux,
            )?;
            if args.dry_run {
                return format_linux_package_plan(&out_dir, &manifest, &info, &arch, &lin_formats, &signing);
            }
            let dylib = match inv_dylib()? {
                Some(p) => Some(p),
                None if inventory_opt.is_none() => {
                    find_prebuilt_dylib(from_build, &info.lib_name, BuildTarget::Linux)?
                }
                None => None,
            };
            let runtime_libs = if let Some((ref base, ref inv)) = inventory_opt {
                inv.resolved_all_runtime_libs(base)
            } else {
                find_prebuilt_runtime_libs(&shell_bin, dylib.as_deref())
            };
            let out = package_linux_app(&LinuxPackageSpec {
                out_dir: &out_dir, manifest_dir: &manifest_dir, manifest: &manifest, info: &info,
                shell_binary: &shell_bin, app_dylib: dylib.as_deref(), runtime_libs: &runtime_libs,
                host_modules: &host_modules, extra_files: &[],
                arch: &arch, formats: &lin_formats, signing: &signing,
                include_assets: manifest_dir.join("assets").is_dir(),
            })?;
            let manifest_path = PackageManifest::upsert_and_write(
                &out_dir, &manifest.resolved_name(&info), &manifest.resolved_id(&info),
                &info.package_version, &channel, &out.artifacts,
            )?;
            Ok(format_packaged_summary(&manifest_path, &out.artifacts))
        }
        BuildTarget::Windows => {
            let win_formats = resolve_windows_formats(&manifest, formats)?;
            let signing = resolve_windows_signing(&manifest, &args.signing, &manifest_dir, &OsEnv)?;
            let shell_bin = match inv_binary()? {
                Some(p) => p,
                None => find_prebuilt_binary(from_build, &exe, true)?,
            };
            let raw_arch = resolve_target_arch_for_from_build(
                inventory_opt.as_ref().map(|(_, inv)| inv),
                &shell_bin,
                BuildTarget::Windows,
            )?;
            let arch = parse_windows_arch(&raw_arch)?;
            if args.dry_run {
                return format_windows_package_plan(&out_dir, &manifest, &info, arch, &win_formats, &signing);
            }
            let dylib = match inv_dylib()? {
                Some(p) => Some(p),
                None if inventory_opt.is_none() => {
                    find_prebuilt_dylib(from_build, &info.lib_name, BuildTarget::Windows)?
                }
                None => None,
            };
            let a11y_dll = inventory_opt
                .as_ref()
                .and_then(|(base, inv)| inv.resolved_a11y_dll(base))
                .or_else(|| find_prebuilt_windows_a11y_dll(from_build));
            let runtime_libs = if let Some((ref base, ref inv)) = inventory_opt {
                inv.resolved_extra_runtime_libs(base)
            } else {
                find_prebuilt_runtime_libs(&shell_bin, dylib.as_deref())
                    .into_iter()
                    .filter(|p| a11y_dll.as_ref() != Some(p))
                    .collect()
            };
            let out = package_windows_app(&WindowsPackageSpec {
                out_dir: &out_dir, manifest_dir: &manifest_dir, manifest: &manifest, info: &info,
                shell_binary: &shell_bin, app_dylib: dylib.as_deref(),
                a11y_dll: a11y_dll.as_deref(), runtime_libs: &runtime_libs,
                host_modules: &host_modules, extra_files: &[], arch,
                formats: &win_formats, signing: &signing,
                include_assets: manifest_dir.join("assets").is_dir(),
            })?;
            let manifest_path = PackageManifest::upsert_and_write(
                &out_dir, &manifest.resolved_name(&info), &manifest.resolved_id(&info),
                &info.package_version, &channel, &out.artifacts,
            )?;
            Ok(format_packaged_summary(&manifest_path, &out.artifacts))
        }
        BuildTarget::Web => {
            if args.dry_run {
                return format_web_package_plan(&out_dir, &manifest, &info, formats);
            }
            let pwa_dir = if let Some(p) = inv_binary()?
                && p.is_dir()
            {
                p
            } else if from_build.join("pwa").is_dir() {
                from_build.join("pwa")
            } else {
                from_build.to_path_buf()
            };
            let extension_dir = from_build.join("extension");
            let bundle = BuiltWebBundle {
                pwa_dir,
                extension_dir: extension_dir.is_dir().then_some(extension_dir),
            };
            let out = package_web_app(&WebPackageSpec {
                bundle: &bundle, out_dir: &out_dir, manifest: &manifest, info: &info,
                host_modules: &host_modules, formats,
            })?;
            let manifest_path = PackageManifest::upsert_and_write(
                &out_dir, &manifest.resolved_name(&info), &manifest.resolved_id(&info),
                &info.package_version, &channel, &out.artifacts,
            )?;
            Ok(format_packaged_summary(&manifest_path, &out.artifacts))
        }
        BuildTarget::IosSim => {
            let bundle_dir = if let Some(p) = inv_binary()? {
                p
            } else if from_build.extension().and_then(|e| e.to_str()) == Some("app") {
                from_build.to_path_buf()
            } else {
                from_build.join(format!("{exe}.app"))
            };
            if args.dry_run {
                return Ok(format_ios_package_plan(
                    &out_dir, &manifest, &info, None, None, Some(&bundle_dir),
                ));
            }
            let stem = crate::build::package::resolved_artifact_stem(&manifest, &info);
            let zip = ios_sim_zip_path(&out_dir, &stem, &info.package_version);
            package_ios_sim_zip_pure_rust(&bundle_dir, &zip)?;
            let (artifacts, manifest_path) = record_ios_package_manifest(
                &out_dir, &manifest, &info, &channel,
                IosManifestInputs { sim_zip_path: Some(&zip), ..IosManifestInputs::default() },
            )?;
            Ok(format_packaged_summary(&manifest_path, &artifacts))
        }
        other => Err(format!(
            "--from-build is not supported for target '{}' (supported: macos, linux, windows, web, ios-sim)",
            other.as_str()
        )),
    }
}
