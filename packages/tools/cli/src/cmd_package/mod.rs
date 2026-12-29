//! Dispatcher for `nv package` across macOS, iOS, Windows, Linux, Android, and Web,
//! emitting `<out>/package-artifacts.json`.

mod discover;
mod from_build;

use std::env;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{AndroidShell, NvManifest, WindowsArch};

use crate::args_release::PackageArgs;
use crate::build::apple::ios_bundle::build_ios_sim_app;
use crate::build::apple::ios_device::{
    build_ios_device_app, resolve_asc_auth_from, validate_build_number, IosDeviceBuildOptions,
};
use crate::build::host_cache::{ensure_host_shell, HostShell};
use crate::build::options::{app_cdylib_spec, prepare_build_plan, AppFeatureSelection};
use crate::build::package::android::{
    format_android_package_plan, package_android_app, AndroidPackageSpec,
};
use crate::build::package::ios::{
    format_ios_package_plan, ios_sim_zip_path,
    package_ios_sim_zip_pure_rust, record_ios_package_manifest, resolve_ios_asc_auth_key,
    resolve_provisioning_profile_specifier, IosArchiveSigningOptions, IosManifestInputs,
};
use crate::build::package::linux::{
    format_linux_package_plan, package_linux_app, LinuxPackageSpec,
};
use crate::build::package::macos::{
    format_macos_package_plan, package_macos, resolve_macos_formats,
    resolve_macos_pkg_signing_identity, MacosPackageSpec,
};
use crate::build::package::macos_universal::{
    build_macos_companion_universal_slices, build_macos_universal_slices, MACOS_UNIVERSAL_SLICES,
};
use crate::build::package::updater_config::apply_sequence_override;
use crate::build::package::web::{format_web_package_plan, package_web_app, WebPackageSpec};
use crate::build::package::windows::{
    format_windows_package_plan, package_windows_app, WindowsPackageSpec,
};
use crate::build::package::{
    PackageArtifact, PackageFormat, PackageManifest, PACKAGE_ARTIFACTS_FILENAME,
};
use crate::build::signing::android::resolve_android_signing;
use crate::build::signing::apple::{resolve_apple_signing, ApplePlatform};
use crate::build::signing::linux::resolve_linux_signing;
use crate::build::signing::windows::resolve_windows_signing;
use crate::build::signing::OsEnv;
use crate::build::static_leaf::{build_static_app_lib, BuiltStaticAppLib, StaticLeafSpec};
use crate::build::target::{
    ensure_matching_host_os, AppBuildOptions, BuildTarget, ResolvedBuildPlan,
};
use crate::build::web_bundle::build_web_app;
use crate::cargo_env::{absolutize_path_from, build_artifact, AppContext, AppSelector, NvSdkRoot};

pub(crate) fn cmd_package(args: PackageArgs) {
    crate::build::pipeline::run_cwd_report_command(|cwd| run_package_command(args, cwd));
}

fn parse_formats(raw: &[String]) -> Result<Vec<PackageFormat>, String> {
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        if item.trim().is_empty() {
            continue;
        }
        let fmt = PackageFormat::parse(item)?;
        if !out.contains(&fmt) {
            out.push(fmt);
        }
    }
    Ok(out)
}

pub(super) fn resolve_windows_formats(
    manifest: &NvManifest,
    requested: &[PackageFormat],
) -> Result<Vec<PackageFormat>, String> {
    let raw: Vec<PackageFormat> = if !requested.is_empty() {
        requested.to_vec()
    } else if !manifest.package.windows.formats.is_empty() {
        manifest
            .package
            .windows
            .formats
            .iter()
            .map(|f| PackageFormat::parse(f))
            .collect::<Result<_, _>>()?
    } else {
        vec![PackageFormat::Msix, PackageFormat::Zip]
    };
    for fmt in &raw {
        if !matches!(
            fmt,
            PackageFormat::Msix
                | PackageFormat::AppInstaller
                | PackageFormat::Zip
                | PackageFormat::ExeInstaller
        ) {
            return Err(format!(
                "unsupported Windows package format '{}' (expected msix, appinstaller, zip, or exe)",
                fmt.as_str()
            ));
        }
    }
    Ok(raw)
}

pub(super) fn resolve_linux_formats(
    manifest: &NvManifest,
    requested: &[PackageFormat],
) -> Result<Vec<PackageFormat>, String> {
    let raw: Vec<PackageFormat> = if !requested.is_empty() {
        requested.to_vec()
    } else if !manifest.package.linux.formats.is_empty() {
        manifest
            .package
            .linux
            .formats
            .iter()
            .map(|f| PackageFormat::parse(f))
            .collect::<Result<_, _>>()?
    } else {
        vec![PackageFormat::AppImage, PackageFormat::Deb, PackageFormat::TarZst]
    };
    for fmt in &raw {
        if !matches!(
            fmt,
            PackageFormat::AppImage
                | PackageFormat::Deb
                | PackageFormat::Rpm
                | PackageFormat::TarZst
        ) {
            return Err(format!(
                "unsupported Linux package format '{}' (expected appimage, deb, rpm, or tar.zst)",
                fmt.as_str()
            ));
        }
    }
    Ok(raw)
}

pub(super) fn format_packaged_summary(manifest_path: &Path, artifacts: &[PackageArtifact]) -> String {
    let mut out = format!("Packaged {} artifact(s):\n", artifacts.len());
    for art in artifacts {
        out.push_str(&format!(
            "  - [{} / {} / {}] {} ({} bytes, sha256={})\n",
            art.format.as_str(),
            art.target,
            art.arch,
            art.path.display(),
            art.size_bytes,
            &art.sha256[..12],
        ));
    }
    out.push_str(&format!("  manifest  {}\n", manifest_path.display()));
    out
}

fn require_sdk(sdk_root: Option<&NvSdkRoot>, target: BuildTarget) -> Result<&NvSdkRoot, String> {
    sdk_root.ok_or_else(|| {
        format!(
            "NV SDK root is required for `nv package --target {}` (run `nv sdk install`, pass --sdk-root <DIR>, or set NV_SDK_ROOT)",
            target.as_str()
        )
    })
}

type DesktopShellArtifacts = (PathBuf, Option<PathBuf>, Option<PathBuf>, Vec<PathBuf>);

fn build_desktop_shell_and_app(
    app: &AppContext,
    sdk: &NvSdkRoot,
    plan: &ResolvedBuildPlan,
    shell: HostShell,
    is_windows_msvc: bool,
) -> Result<DesktopShellArtifacts, String> {
    let (dylib, static_lib) = if plan.static_link {
        let leaf_spec = StaticLeafSpec::for_app(
            app, sdk.path(), plan.wire_enabled, plan.feature_selection(),
            plan.profile, None, std::collections::BTreeMap::new(), is_windows_msvc,
        );
        (None, Some(build_static_app_lib(&leaf_spec)?))
    } else {
        let built = build_artifact(&app_cdylib_spec(
            app, plan.profile, plan.feature_selection(), env::consts::DLL_SUFFIX,
        ))?;
        (Some(built), None)
    };
    let host = ensure_host_shell(
        sdk, &app.target_directory, shell, plan.profile, plan.wire_enabled,
        &app.host_modules, static_lib.as_ref().map(BuiltStaticAppLib::as_cache_input),
    )?;
    Ok((host.binary_path, dylib, host.a11y_dll_path, host.runtime_libs))
}

#[allow(clippy::too_many_arguments)]
fn dispatch_desktop_package(
    args: &PackageArgs,
    target: BuildTarget,
    formats: &[PackageFormat],
    app: &AppContext,
    sdk_root: Option<&NvSdkRoot>,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
    companion: bool,
) -> Result<String, String> {
    let info = app.manifest_app_info();
    let channel = manifest.updater.channel.clone();

    match target {
        BuildTarget::Macos => {
            let mac_formats =
                resolve_macos_formats(manifest, (!formats.is_empty()).then_some(formats))?;
            let shell = plan.shell.unwrap_or(HostShell::Macos);
            let signing = resolve_apple_signing(
                manifest, &plan.signing, args.team.as_deref(), ApplePlatform::Macos,
                plan.release, &app.manifest_dir, &OsEnv,
            )?;
            let pkg_id = resolve_macos_pkg_signing_identity(manifest, &OsEnv);
            let build_num = args.build_number.as_deref().map(validate_build_number).transpose()?;
            if args.dry_run {
                let exe = manifest.resolved_executable(&info);
                let placeholder = plan.out_dir.join(&exe);
                let planned_slices: Option<Vec<PathBuf>> = args.universal.then(|| {
                    MACOS_UNIVERSAL_SLICES
                        .iter()
                        .map(|(_, arch)| plan.out_dir.join(".slices").join(arch).join(&exe))
                        .collect()
                });
                let planned_dylibs: Option<Vec<PathBuf>> =
                    (args.universal && !companion && !plan.static_link).then(|| {
                        MACOS_UNIVERSAL_SLICES
                            .iter()
                            .map(|(_, arch)| {
                                plan.out_dir
                                    .join(".slices")
                                    .join(arch)
                                    .join(format!("lib{}.dylib", info.lib_name))
                            })
                            .collect()
                    });
                return Ok(format_macos_package_plan(&MacosPackageSpec {
                    out_dir: &plan.out_dir, manifest_dir: &app.manifest_dir, manifest,
                    info: &info, shell, shell_binary: &placeholder,
                    universal_inputs: planned_slices.as_deref(), app_dylib: None,
                    universal_dylib_inputs: planned_dylibs.as_deref(),
                    runtime_libs: &[], universal_runtime_libs: None,
                    host_modules: &app.host_modules, build_number: build_num.as_deref(),
                    strip_symbols: plan.release, formats: &mac_formats, signing: &signing,
                    pkg_installer_identity: pkg_id.as_deref(), channel: &channel,
                }));
            }
            ensure_matching_host_os(BuildTarget::Macos)?;
            let sdk = require_sdk(sdk_root, target)?;
            let out = if args.universal && companion {
                let slices = build_macos_companion_universal_slices(
                    sdk, &app.target_directory, shell, plan.release, &app.host_modules,
                )?;
                package_macos(&MacosPackageSpec {
                    out_dir: &plan.out_dir, manifest_dir: &app.manifest_dir, manifest,
                    info: &info, shell, shell_binary: &slices.shell_slices[0],
                    universal_inputs: Some(&slices.shell_slices), app_dylib: None,
                    universal_dylib_inputs: None,
                    runtime_libs: &[],
                    universal_runtime_libs: (!slices.runtime_lib_slices.is_empty())
                        .then_some(&slices.runtime_lib_slices),
                    host_modules: &app.host_modules, build_number: build_num.as_deref(),
                    strip_symbols: plan.release, formats: &mac_formats, signing: &signing,
                    pkg_installer_identity: pkg_id.as_deref(), channel: &channel,
                })?
            } else if args.universal {
                let slices = build_macos_universal_slices(app, sdk, plan, shell)?;
                package_macos(&MacosPackageSpec {
                    out_dir: &plan.out_dir, manifest_dir: &app.manifest_dir, manifest,
                    info: &info, shell, shell_binary: &slices.shell_slices[0],
                    universal_inputs: Some(&slices.shell_slices), app_dylib: None,
                    universal_dylib_inputs: slices.dylib_slices.as_deref(),
                    runtime_libs: &[],
                    universal_runtime_libs: (!slices.runtime_lib_slices.is_empty())
                        .then_some(&slices.runtime_lib_slices),
                    host_modules: &app.host_modules, build_number: build_num.as_deref(),
                    strip_symbols: plan.release, formats: &mac_formats, signing: &signing,
                    pkg_installer_identity: pkg_id.as_deref(), channel: &channel,
                })?
            } else if companion {
                let (shell_bin, _, rt_libs) =
                    crate::build::companion::desktop::build_desktop_companion_shell(
                        sdk, &app.target_directory, shell, plan.release, &app.host_modules,
                    )?;
                package_macos(&MacosPackageSpec {
                    out_dir: &plan.out_dir, manifest_dir: &app.manifest_dir, manifest,
                    info: &info, shell, shell_binary: &shell_bin, universal_inputs: None,
                    app_dylib: None, universal_dylib_inputs: None, runtime_libs: &rt_libs,
                    universal_runtime_libs: None, host_modules: &app.host_modules,
                    build_number: build_num.as_deref(), strip_symbols: plan.release,
                    formats: &mac_formats, signing: &signing,
                    pkg_installer_identity: pkg_id.as_deref(), channel: &channel,
                })?
            } else {
                let (shell_bin, dylib, _, rt_libs) =
                    build_desktop_shell_and_app(app, sdk, plan, shell, false)?;
                package_macos(&MacosPackageSpec {
                    out_dir: &plan.out_dir, manifest_dir: &app.manifest_dir, manifest,
                    info: &info, shell, shell_binary: &shell_bin, universal_inputs: None,
                    app_dylib: dylib.as_deref(), universal_dylib_inputs: None,
                    runtime_libs: &rt_libs, universal_runtime_libs: None,
                    host_modules: &app.host_modules, build_number: build_num.as_deref(),
                    strip_symbols: plan.release, formats: &mac_formats, signing: &signing,
                    pkg_installer_identity: pkg_id.as_deref(), channel: &channel,
                })?
            };
            Ok(format_packaged_summary(&out.manifest_path, &out.artifacts))
        }
        BuildTarget::Linux => {
            let lin_formats = resolve_linux_formats(manifest, formats)?;
            let signing = resolve_linux_signing(manifest, &plan.signing, &app.manifest_dir, &OsEnv)?;
            if args.dry_run {
                let mut plan_txt = format_linux_package_plan(
                    &plan.out_dir, manifest, &info, env::consts::ARCH, &lin_formats, &signing,
                )?;
                plan_txt.push_str(&format!(
                    "  manifest {}\n",
                    plan.out_dir.join(PACKAGE_ARTIFACTS_FILENAME).display()
                ));
                return Ok(plan_txt);
            }
            ensure_matching_host_os(BuildTarget::Linux)?;
            let sdk = require_sdk(sdk_root, target)?;
            let shell = plan.shell.unwrap_or(HostShell::Gtk);
            let (shell_bin, dylib, rt_libs) = if companion {
                let (bin, _, libs) =
                    crate::build::companion::desktop::build_desktop_companion_shell(
                        sdk, &app.target_directory, shell, plan.release, &app.host_modules,
                    )?;
                (bin, None, libs)
            } else {
                let (bin, dylib, _, libs) =
                    build_desktop_shell_and_app(app, sdk, plan, shell, false)?;
                (bin, dylib, libs)
            };
            let arch = crate::build::package::inventory::detect_native_binary_arch(&shell_bin)
                .unwrap_or(env::consts::ARCH);
            let out = package_linux_app(&LinuxPackageSpec {
                out_dir: &plan.out_dir, manifest_dir: &app.manifest_dir, manifest, info: &info,
                shell_binary: &shell_bin, app_dylib: dylib.as_deref(), runtime_libs: &rt_libs,
                host_modules: &app.host_modules, extra_files: &[], arch, formats: &lin_formats,
                signing: &signing,
                include_assets: !companion && app.manifest_dir.join("assets").is_dir(),
            })?;
            let manifest_path = PackageManifest::upsert_and_write(
                &plan.out_dir, &manifest.resolved_name(&info), &manifest.resolved_id(&info),
                &info.package_version, &channel, &out.artifacts,
            )?;
            Ok(format_packaged_summary(&manifest_path, &out.artifacts))
        }
        BuildTarget::Windows => {
            let win_formats = resolve_windows_formats(manifest, formats)?;
            let signing = resolve_windows_signing(manifest, &plan.signing, &app.manifest_dir, &OsEnv)?;
            if args.dry_run {
                let arch = WindowsArch::from_rust_arch(env::consts::ARCH).unwrap_or(WindowsArch::X64);
                let mut plan_txt = format_windows_package_plan(
                    &plan.out_dir, manifest, &info, arch, &win_formats, &signing,
                )?;
                plan_txt.push_str(&format!(
                    "  manifest {}\n",
                    plan.out_dir.join(PACKAGE_ARTIFACTS_FILENAME).display()
                ));
                return Ok(plan_txt);
            }
            ensure_matching_host_os(BuildTarget::Windows)?;
            let sdk = require_sdk(sdk_root, target)?;
            let shell = plan.shell.unwrap_or(HostShell::Windows);
            let (shell_bin, dylib, a11y, rt_libs) = if companion {
                let (bin, a11y, libs) =
                    crate::build::companion::desktop::build_desktop_companion_shell(
                        sdk, &app.target_directory, shell, plan.release, &app.host_modules,
                    )?;
                (bin, None, a11y, libs)
            } else {
                build_desktop_shell_and_app(
                    app, sdk, plan, shell, cfg!(all(windows, target_env = "msvc")),
                )?
            };
            let arch = crate::build::package::inventory::detect_native_binary_arch(&shell_bin)
                .and_then(WindowsArch::from_rust_arch)
                .or_else(|| WindowsArch::from_rust_arch(env::consts::ARCH))
                .unwrap_or(WindowsArch::X64);
            let out = package_windows_app(&WindowsPackageSpec {
                out_dir: &plan.out_dir, manifest_dir: &app.manifest_dir, manifest, info: &info,
                shell_binary: &shell_bin, app_dylib: dylib.as_deref(),
                a11y_dll: a11y.as_deref(), runtime_libs: &rt_libs,
                host_modules: &app.host_modules, extra_files: &[], arch, formats: &win_formats,
                signing: &signing,
                include_assets: !companion && app.manifest_dir.join("assets").is_dir(),
            })?;
            let manifest_path = PackageManifest::upsert_and_write(
                &plan.out_dir, &manifest.resolved_name(&info), &manifest.resolved_id(&info),
                &info.package_version, &channel, &out.artifacts,
            )?;
            Ok(format_packaged_summary(&manifest_path, &out.artifacts))
        }
        _ => unreachable!("dispatch_desktop_package only handles desktop targets"),
    }
}

pub(crate) fn run_package_command(args: PackageArgs, cwd: &Path) -> Result<String, String> {
    let release = args.effective_release();
    let formats = parse_formats(&args.formats)?;
    let target = match args.target.as_deref() {
        Some(raw) => BuildTarget::parse(raw)?,
        None => BuildTarget::host_default()?,
    };
    if args.universal && target != BuildTarget::Macos {
        return Err(format!("--universal is only supported with --target macos (got --target {})", target.as_str()));
    }
    if args.profile_args.internal_only && target != BuildTarget::Ios {
        return Err(format!("--internal-only is only supported with --target ios (got --target {})", target.as_str()));
    }

    if args.companion {
        let selector = AppSelector { app_path: args.app_path.clone(), package: args.package.clone() };
        let (app, sdk_root, mut manifest) = crate::build::companion::resolve_companion_context(
            &selector,
            args.sdk_root.as_deref(),
            cwd,
        )?;
        apply_sequence_override(&mut manifest, args.sequence)?;
        let info = app.manifest_app_info();
        let shell = crate::build::companion::resolve_companion_shell(
            target,
            args.shell.as_deref(),
            &manifest,
        )?;
        if let Some(ref from_build_raw) = args.from_build {
            let from_build = absolutize_path_from(from_build_raw, cwd);
            return from_build::run_from_build_package(
                &args, target, &formats, &from_build, cwd,
                Some((app.manifest_dir.clone(), manifest, info, app.host_modules.clone())),
            );
        }
        let out_dir = crate::build::target::resolved_out_dir(
            &app.target_directory, &app.lib_name, target, shell, args.out.as_deref(), cwd,
        );
        if matches!(target, BuildTarget::Macos | BuildTarget::Linux | BuildTarget::Windows) {
            let plan = ResolvedBuildPlan {
                target,
                shell,
                web_engine: nativeview_cli::manifest::WebEngine::default(),
                profile: crate::cargo_env::BuildProfile::from_release(release, false),
                clip_profile: None,
                release,
                wire_enabled: true,
                link_mode: nativeview_cli::manifest::LinkMode::Static,
                static_link: true,
                no_default_features: false,
                features: Vec::new(),
                out_dir,
                companion: true,
                dmg: false,
                clip_crate: None,
                signing: args.signing.clone(),
            };
            return dispatch_desktop_package(
                &args, target, &formats, &app, Some(&sdk_root), &manifest, &plan, true,
            );
        }
        let build_opts = AppBuildOptions {
            app_path: args.app_path.clone(), package: args.package.clone(),
            target: Some(target.as_str().to_owned()), shell: args.shell.clone(),
            web_engine: None, kit: None, platforms: None, release,
            out: Some(out_dir), sdk_root: args.sdk_root.clone(), team: args.team.clone(),
            pair_only: false, xcode_only: false, open: false, dmg: true,
            dry_run: args.dry_run, companion: true, app_clip: args.app_clip,
            build_number: args.build_number.clone(), archive: false, export: None,
            upload: false, submit: false, asc_key_path: None, asc_key_id: None,
            asc_issuer_id: None, profile_args: args.profile_args.clone(),
            signing: args.signing.clone(),
        };
        return crate::build::companion::run_companion_build(build_opts, cwd);
    }

    if let Some(ref from_build_raw) = args.from_build {
        let from_build = absolutize_path_from(from_build_raw, cwd);
        return from_build::run_from_build_package(&args, target, &formats, &from_build, cwd, None);
    }

    let selector = AppSelector { app_path: args.app_path.clone(), package: args.package.clone() };
    let (app, sdk_root, mut manifest, plan) = prepare_build_plan(
        &selector, Some(target.as_str()), args.shell.as_deref(), None,
        args.sdk_root.as_deref(), args.out.as_deref(), release, false, args.app_clip,
        &args.profile_args, args.signing.clone(), cwd,
    )?;
    apply_sequence_override(&mut manifest, args.sequence)?;
    let info = app.manifest_app_info();
    let channel = manifest.updater.channel.clone();

    match plan.target {
        BuildTarget::Macos | BuildTarget::Linux | BuildTarget::Windows => {
            dispatch_desktop_package(
                &args, plan.target, &formats, &app, sdk_root.as_ref(), &manifest, &plan, false,
            )
        }
        BuildTarget::Android | BuildTarget::AndroidSim => {
            let shell = match plan.shell {
                Some(HostShell::Compose) => AndroidShell::Compose,
                _ => AndroidShell::View,
            };
            let debug_ks = crate::build::android::bundle::android_debug_keystore(&app.target_directory);
            let signing = resolve_android_signing(
                &manifest, &plan.signing, debug_ks, plan.release, &app.manifest_dir, &OsEnv,
            )?;
            let cli_abis = (!args.abis.is_empty()).then_some(args.abis.as_slice());
            if args.dry_run {
                let mut plan_txt = format_android_package_plan(
                    &plan.out_dir, &manifest, &info, shell, &formats, cli_abis, plan.release, &signing,
                )?;
                plan_txt.push_str(&format!(
                    "  manifest      {}\n",
                    plan.out_dir.join(PACKAGE_ARTIFACTS_FILENAME).display()
                ));
                return Ok(plan_txt);
            }
            let sdk = require_sdk(sdk_root.as_ref(), plan.target)?;
            let out = package_android_app(&AndroidPackageSpec {
                app: &app, sdk_root: sdk, manifest: &manifest, out_dir: &plan.out_dir,
                profile: plan.profile, shell, formats: &formats, cli_abis,
                wire_enabled: plan.wire_enabled, static_link: plan.static_link,
                features: AppFeatureSelection { features: &plan.features, no_default_features: false },
                pair_only: false, signing: &signing,
            })?;
            let manifest_path = PackageManifest::upsert_and_write(
                &plan.out_dir, &manifest.resolved_name(&info), &out.app_id,
                &info.package_version, &channel, &out.artifacts,
            )?;
            Ok(format_packaged_summary(&manifest_path, &out.artifacts))
        }
        BuildTarget::Web => {
            if args.dry_run {
                let mut plan_txt = format_web_package_plan(&plan.out_dir, &manifest, &info, &formats)?;
                plan_txt.push_str(&format!(
                    "  manifest      {}\n",
                    plan.out_dir.join(PACKAGE_ARTIFACTS_FILENAME).display()
                ));
                return Ok(plan_txt);
            }
            let bundle = build_web_app(
                &app, sdk_root.as_ref(), &manifest, &plan.out_dir,
                plan.profile, plan.web_engine, &plan.features,
            )?;
            let out = package_web_app(&WebPackageSpec {
                bundle: &bundle, out_dir: &plan.out_dir, manifest: &manifest, info: &info,
                host_modules: &app.host_modules, formats: &formats,
            })?;
            let manifest_path = PackageManifest::upsert_and_write(
                &plan.out_dir, &manifest.resolved_name(&info), &manifest.resolved_id(&info),
                &info.package_version, &channel, &out.artifacts,
            )?;
            Ok(format_packaged_summary(&manifest_path, &out.artifacts))
        }
        BuildTarget::Ios => {
            let export_method = manifest.package.ios.export_method;
            if args.profile_args.internal_only {
                if export_method != nativeview_cli::manifest::IosExportMethod::AppStoreConnect {
                    return Err(format!(
                        "--internal-only requires [package.ios].export_method = \"app-store-connect\" (got \"{}\")",
                        export_method.as_str()
                    ));
                }
                manifest.apple.testflight_internal_only = true;
            }
            let build_num = args.build_number.as_deref().map(validate_build_number).transpose()?;
            let team = args
                .team
                .clone()
                .or_else(|| manifest.apple.team_id.clone())
                .unwrap_or_else(|| "<unset-team>".to_owned());
            let asc = resolve_asc_auth_from(None, None, None, &OsEnv)?
                .or_else(|| resolve_ios_asc_auth_key(&OsEnv));
            let profile_spec = resolve_provisioning_profile_specifier(None, &OsEnv);
            let sig = IosArchiveSigningOptions {
                team_id: team, export_method, provisioning_profile_specifier: profile_spec,
                code_sign_identity: None, asc_auth_key: asc.clone(),
            };
            if args.dry_run {
                let proj = plan.out_dir.join(format!("{}.xcodeproj", manifest.resolved_executable(&info)));
                return Ok(format_ios_package_plan(
                    &plan.out_dir, &manifest, &info, Some(&proj), Some(&sig), None,
                ));
            }
            ensure_matching_host_os(BuildTarget::Ios)?;
            let sdk = require_sdk(sdk_root.as_ref(), plan.target)?;
            let ios_opts = IosDeviceBuildOptions {
                pair_only: false, pair_uri: None, team_id: args.team.clone(),
                xcode_only: false, open_xcode: false, app_clip: args.app_clip, clip_url: None,
                build_number: build_num, archive: true, export_method: Some(export_method),
                upload: false, submit: false, asc_auth: asc,
            };
            let built = build_ios_device_app(
                &app, sdk, &manifest, &plan.out_dir, plan.profile, plan.clip_profile,
                plan.wire_enabled, plan.static_link, plan.feature_selection(),
                plan.clip_crate.as_ref(), &ios_opts,
            )?;
            let (artifacts, manifest_path) = record_ios_package_manifest(
                &plan.out_dir, &manifest, &info, &channel,
                IosManifestInputs {
                    archive_path: built.archive_path.as_deref(),
                    ipa_path: built.ipa_path.as_deref(),
                    sim_zip_path: None,
                    signed: built.team_id.is_some(),
                },
            )?;
            Ok(format_packaged_summary(&manifest_path, &artifacts))
        }
        BuildTarget::IosSim => {
            let build_num = args.build_number.as_deref().map(validate_build_number).transpose()?;
            if args.dry_run {
                let app_b = plan.out_dir.join(format!("{}.app", manifest.resolved_executable(&info)));
                return Ok(format_ios_package_plan(
                    &plan.out_dir, &manifest, &info, None, None, Some(&app_b),
                ));
            }
            ensure_matching_host_os(BuildTarget::IosSim)?;
            let sdk = require_sdk(sdk_root.as_ref(), plan.target)?;
            let built = build_ios_sim_app(
                &app, sdk, &manifest, &plan.out_dir, plan.profile, plan.wire_enabled,
                plan.static_link, plan.feature_selection(), plan.clip_crate.as_ref(),
                false, args.app_clip, build_num.as_deref(), &plan.signing,
            )?;
            let stem = crate::build::package::resolved_artifact_stem(&manifest, &info);
            let zip = ios_sim_zip_path(&plan.out_dir, &stem, &info.package_version);
            package_ios_sim_zip_pure_rust(&built.app_bundle, &zip)?;
            let (artifacts, manifest_path) = record_ios_package_manifest(
                &plan.out_dir, &manifest, &info, &channel,
                IosManifestInputs { sim_zip_path: Some(&zip), ..IosManifestInputs::default() },
            )?;
            Ok(format_packaged_summary(&manifest_path, &artifacts))
        }
        other => Err(format!(
            "`nv package` does not support target '{}' (supported: macos, ios, ios-sim, windows, linux, android, web)",
            other.as_str()
        )),
    }
}
