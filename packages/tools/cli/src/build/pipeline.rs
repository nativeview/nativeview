//! Unified `nv build` and `nv run` pipeline for desktop (macOS, Linux, Windows), iOS Simulator,
//! physical iPhone, Android, and Web apps.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_cli::manifest::{AndroidShell, NvManifest, WindowsArch};

use super::android::apksim::run_android_apksim;
use super::android::bundle::build_android_apk;
use super::android::run::run_android_apk;
use super::apple::devicectl::launch_ios_device_app;
use super::apple::ios_bundle::{build_ios_sim_app, launch_ios_sim_app};
use super::apple::ios_device::{build_ios_device_app, IosDeviceBuildOptions};
use super::apple::macos_bundle::{
    launch_macos_app, package_macos_app_bundle, should_direct_exec_macos, MacosBundleSpec,
};
use super::apple::macos_dmg::{
    package_macos_dmg, should_enable_dmg_auto_install, MacosDmgSpec,
};
use super::export_pkg::{build_export_package, format_export_plan};
use super::host_cache::{ensure_host_shell, HostShell};
pub(crate) use super::options::{app_cdylib_spec, app_wasm_spec, append_manifest_shell_args};
use super::options::{desktop_shell_launch_args, prepare_build_plan, PlanRunOptions};
use super::plan_format::format_app_plan;
use super::signing::apple::{resolve_apple_signing, ApplePlatform};
use super::signing::apple_staged::{resolve_apple_tui_signing, sign_apple_staged_binaries};
use super::signing::linux::{resolve_linux_signing, sign_linux_artifacts};
use super::signing::windows::{resolve_windows_signing, sign_windows_artifacts};
use super::signing::OsEnv;
use super::static_leaf::{build_static_app_lib, BuiltStaticAppLib, StaticLeafSpec};
pub(crate) use super::target::{
    detect_linux_default_shell, ensure_matching_host_os, format_built_app_summary,
    resolved_out_dir, validate_build_target_flags, validate_run_target_flags, AppBuildOptions,
    AppRunOptions, BuildTarget, BuiltAppArtifact, ResolvedBuildPlan, WASM_TARGET,
};
#[cfg(test)]
pub(crate) use super::target::{
    detect_linux_default_shell_from, filter_platform_for_target, resolve_target_and_shell,
    resolve_target_and_shell_with_linux_default,
};
use super::wasm_guest::build_wasm_guest;
use super::web_bundle::{build_web_app, copy_file_ensuring_parent, serve_web_bundle};
use crate::cargo_env::{absolutize_path_from, build_artifact, AppContext, AppSelector, NvSdkRoot};

/// Removes stale dynamically-linked app shared libraries from `out_dir` when staging a static
/// build so host auto-discovery cannot load an outdated `.dylib`/`.so`/`.dll` from an earlier run.
pub(crate) fn remove_stale_staged_app_libs(out_dir: &Path, lib_name: &str) {
    for filename in [
        format!("lib{lib_name}.dylib"),
        format!("lib{lib_name}.so"),
        format!("{lib_name}.dll"),
        "libnv_app.dylib".to_owned(),
        "libnv_app.so".to_owned(),
        "nv_app.dll".to_owned(),
    ] {
        let p = out_dir.join(filename);
        if p.exists() {
            let _ = fs::remove_file(&p);
        }
    }
}

fn build_desktop_app_artifact(
    app: &AppContext,
    sdk: &NvSdkRoot,
    plan: &ResolvedBuildPlan,
    is_windows_msvc: bool,
) -> Result<(Option<PathBuf>, Option<BuiltStaticAppLib>), String> {
    if plan.static_link {
        println!("==> Building unified static runtime+app archive '{}'...", app.package_name);
        let leaf_spec = StaticLeafSpec::for_app(
            app,
            sdk.path(),
            plan.wire_enabled,
            plan.feature_selection(),
            plan.profile,
            None,
            std::collections::BTreeMap::new(),
            is_windows_msvc,
        );
        Ok((None, Some(build_static_app_lib(&leaf_spec)?)))
    } else {
        println!("==> Building app cdylib '{}'...", app.package_name);
        let built = build_artifact(&app_cdylib_spec(
            app,
            plan.profile,
            plan.feature_selection(),
            env::consts::DLL_SUFFIX,
        ))?;
        Ok((Some(built), None))
    }
}

pub(super) const WINDOWS_MANIFEST_FILENAME: &str = "AppxManifest.xml";

/// Writes `AppxManifest.xml` and the logo PNGs it references next to the staged shell, so
/// `MakeAppx pack /d <out_dir>` (or `Add-AppxPackage -Register`) can package the app as MSIX.
pub(super) fn stage_windows_package_manifest(
    manifest: &NvManifest,
    app: &AppContext,
    shell_name: &std::ffi::OsStr,
    out_dir: &Path,
) -> Result<WindowsArch, String> {
    let executable = shell_name
        .to_str()
        .ok_or_else(|| format!("non-UTF-8 shell name '{}'", shell_name.display()))?;
    // Windows builds run on the target machine, so the shell and app are host-architecture.
    let arch = WindowsArch::from_rust_arch(env::consts::ARCH)
        .ok_or_else(|| format!("MSIX packages do not support the '{}' architecture", env::consts::ARCH))?;
    let path = out_dir.join(WINDOWS_MANIFEST_FILENAME);
    fs::write(&path, manifest.emit_windows_appxmanifest(&app.manifest_app_info(), executable, arch))
        .map_err(|e| format!("failed to write '{}': {e}", path.display()))?;
    super::artwork::write_windows_logos(&app.manifest_dir, &manifest.app, out_dir)?;
    Ok(arch)
}

fn require_sdk(sdk_root: Option<&NvSdkRoot>, target: BuildTarget) -> Result<&NvSdkRoot, String> {
    sdk_root.ok_or_else(|| {
        format!(
            "NV SDK root is required for --target {} (run `nv sdk install`, pass --sdk-root <DIR>, or set NV_SDK_ROOT)",
            target.as_str()
        )
    })
}

fn execute_build(
    app: &AppContext,
    sdk_root: Option<&NvSdkRoot>,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
    ios_opts: &IosDeviceBuildOptions,
) -> Result<BuiltAppArtifact, String> {
    match plan.target {
        BuildTarget::IosSim => {
            ensure_matching_host_os(BuildTarget::IosSim)?;
            let sdk = require_sdk(sdk_root, plan.target)?;
            let bundle = build_ios_sim_app(
                app, sdk, manifest, &plan.out_dir, plan.profile, plan.wire_enabled,
                plan.static_link, plan.feature_selection(), plan.clip_crate.as_ref(),
                ios_opts.pair_only, ios_opts.app_clip, ios_opts.build_number.as_deref(),
                &plan.signing,
            )?;
            Ok(BuiltAppArtifact::IosSimApp {
                app_bundle: bundle.app_bundle, executable: bundle.executable_path,
                dylib: bundle.dylib_path, bundle_id: bundle.bundle_id,
            })
        }
        BuildTarget::Ios => {
            ensure_matching_host_os(BuildTarget::Ios)?;
            let sdk = require_sdk(sdk_root, plan.target)?;
            let out = build_ios_device_app(
                app, sdk, manifest, &plan.out_dir, plan.profile, plan.clip_profile,
                plan.wire_enabled, plan.static_link, plan.feature_selection(),
                plan.clip_crate.as_ref(), ios_opts,
            )?;
            Ok(BuiltAppArtifact::IosDeviceApp {
                xcodeproj_dir: out.xcodeproj_dir, app_bundle: out.app_bundle,
                archive_path: out.archive_path, export_dir: out.export_dir,
                ipa_path: out.ipa_path, uploaded: out.uploaded,
                submission_id: out.submission_id, framework_dir: out.framework_dir,
                bundle_id: out.bundle_id, team_id: out.team_id,
            })
        }
        BuildTarget::Android | BuildTarget::AndroidSim => {
            let sdk = require_sdk(sdk_root, plan.target)?;
            let shell = match plan.shell {
                Some(HostShell::Compose) => AndroidShell::Compose,
                _ => AndroidShell::View,
            };
            let built = build_android_apk(
                app, sdk, manifest, shell, &plan.out_dir, plan.profile, plan.wire_enabled,
                plan.static_link, plan.feature_selection(), ios_opts.pair_only, &plan.signing,
            )?;
            Ok(BuiltAppArtifact::AndroidApk { apk_path: built.apk_path, app_id: built.app_id, shell: built.shell })
        }
        BuildTarget::WebPkg | BuildTarget::RnPkg | BuildTarget::NitroUiPkg => {
            Err("export package targets are dispatched directly by run_build_command".to_owned())
        }
        BuildTarget::Web => {
            let web = build_web_app(
                app,
                sdk_root,
                manifest,
                &plan.out_dir,
                plan.profile,
                plan.web_engine,
                &plan.features,
            )?;
            Ok(BuiltAppArtifact::WebBundle {
                pwa_dir: web.pwa_dir,
                extension_dir: web.extension_dir,
            })
        }
        BuildTarget::WasmGuest => {
            let guest = build_wasm_guest(
                app,
                manifest,
                &plan.out_dir,
                plan.profile,
                &plan.features,
            )?;
            Ok(BuiltAppArtifact::WasmGuest {
                wasm_path: guest.wasm_path,
                brotli_path: guest.brotli_path,
                meta_path: guest.meta_path,
                sha256: guest.metadata.sha256,
                size_bytes: guest.metadata.size_bytes,
                brotli_size_bytes: guest.metadata.brotli_size_bytes,
                optimized: guest.metadata.optimized,
            })
        }
        BuildTarget::Macos => {
            ensure_matching_host_os(BuildTarget::Macos)?;
            let sdk = require_sdk(sdk_root, plan.target)?;
            let shell = plan.shell.ok_or_else(|| "missing macOS host shell".to_owned())?;
            if shell == HostShell::Tui {
                return stage_desktop_shell_bundle(app, sdk, manifest, plan, shell, ios_opts.team_id.as_deref());
            }
            let apple_signing = resolve_apple_signing(
                manifest,
                &plan.signing,
                ios_opts.team_id.as_deref(),
                ApplePlatform::Macos,
                plan.release,
                &app.manifest_dir,
                &OsEnv,
            )?;
            let (dylib, static_app_lib) = build_desktop_app_artifact(app, sdk, plan, false)?;
            let host = ensure_host_shell(
                sdk,
                &app.target_directory,
                shell,
                plan.profile,
                plan.wire_enabled,
                &app.host_modules,
                static_app_lib.as_ref().map(BuiltStaticAppLib::as_cache_input),
            )?;
            let info = app.manifest_app_info();
            println!(
                "==> Packaging macOS .app bundle (signing: {})...",
                apple_signing.mode_summary()
            );
            let auto_install_from_dmg = plan.dmg && should_enable_dmg_auto_install(manifest);
            let bundle = package_macos_app_bundle(&MacosBundleSpec {
                out_dir: &plan.out_dir,
                manifest_dir: &app.manifest_dir,
                manifest,
                info: &info,
                shell,
                shell_binary: &host.binary_path,
                app_dylib: dylib.as_deref(),
                build_number: ios_opts.build_number.as_deref(),
                strip_symbols: plan.release,
                signing: &apple_signing,
                auto_install_from_dmg,
                skip_notarize: plan.dmg,
            })?;
            let dmg_path = if plan.dmg {
                println!("==> Packaging macOS .dmg disk image...");
                let dmg = package_macos_dmg(&MacosDmgSpec {
                    out_dir: &plan.out_dir,
                    manifest_dir: &app.manifest_dir,
                    manifest,
                    info: &info,
                    app_bundle: &bundle.app_bundle,
                    signing: &apple_signing,
                    dmg_path: None,
                    auto_install: auto_install_from_dmg,
                })?;
                Some(dmg.dmg_path)
            } else {
                None
            };
            Ok(BuiltAppArtifact::MacosApp {
                app_bundle: bundle.app_bundle,
                executable: bundle.executable_path,
                dylib: bundle.dylib_path,
                bundle_id: bundle.bundle_id,
                dmg_path,
            })
        }
        BuildTarget::Linux | BuildTarget::Windows => {
            ensure_matching_host_os(plan.target)?;
            let sdk = require_sdk(sdk_root, plan.target)?;
            let shell = plan.shell.ok_or_else(|| "missing desktop host shell".to_owned())?;
            stage_desktop_shell_bundle(app, sdk, manifest, plan, shell, None)
        }
    }
}

fn stage_desktop_shell_bundle(
    app: &AppContext,
    sdk: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
    shell: HostShell,
    apple_team: Option<&str>,
) -> Result<BuiltAppArtifact, String> {
    let apple_signing = (plan.target == BuildTarget::Macos)
        .then(|| resolve_apple_tui_signing(manifest, &plan.signing, apple_team, plan.release, &app.manifest_dir, &OsEnv))
        .transpose()?;
    let win_signing = (plan.target == BuildTarget::Windows)
        .then(|| resolve_windows_signing(manifest, &plan.signing, &app.manifest_dir, &OsEnv))
        .transpose()?;
    let linux_signing = (plan.target == BuildTarget::Linux)
        .then(|| resolve_linux_signing(manifest, &plan.signing, &app.manifest_dir, &OsEnv))
        .transpose()?;
    let (dylib, static_app_lib) =
        build_desktop_app_artifact(app, sdk, plan, cfg!(all(windows, target_env = "msvc")))?;
    let host = ensure_host_shell(
        sdk,
        &app.target_directory,
        shell,
        plan.profile,
        plan.wire_enabled,
        &app.host_modules,
        static_app_lib.as_ref().map(BuiltStaticAppLib::as_cache_input),
    )?;
    fs::create_dir_all(&plan.out_dir)
        .map_err(|e| format!("failed to create '{}': {e}", plan.out_dir.display()))?;
    let shell_name = host
        .binary_path
        .file_name()
        .ok_or_else(|| format!("invalid shell path '{}'", host.binary_path.display()))?;
    let staged_shell = plan.out_dir.join(shell_name);
    copy_file_ensuring_parent(&host.binary_path, &staged_shell)?;
    let mut staged_binaries = vec![staged_shell.clone()];
    let staged_dylib = if let Some(ref built_dylib) = dylib {
        let dylib_name = built_dylib
            .file_name()
            .ok_or_else(|| format!("invalid dylib path '{}'", built_dylib.display()))?;
        let dest = plan.out_dir.join(dylib_name);
        copy_file_ensuring_parent(built_dylib, &dest)?;
        staged_binaries.push(dest.clone());
        Some(dest)
    } else {
        remove_stale_staged_app_libs(&plan.out_dir, &app.lib_name);
        None
    };
    if let Some(a11y_dll) = &host.a11y_dll_path
        && let Some(name) = a11y_dll.file_name()
    {
        let staged_a11y = plan.out_dir.join(name);
        copy_file_ensuring_parent(a11y_dll, &staged_a11y)?;
        staged_binaries.push(staged_a11y);
    }
    if plan.target == BuildTarget::Windows && shell != HostShell::Tui {
        stage_windows_package_manifest(manifest, app, shell_name, &plan.out_dir)?;
    }
    super::assets_stage::stage_assets(&super::assets_stage::AssetStageSpec {
        manifest_dir: &app.manifest_dir,
        bundle_root: &plan.out_dir,
        cdn_out_dir: &plan.out_dir,
        assets: &manifest.assets,
        bundle_is_assets_dir: false,
    })?;
    if let Some(ref cfg) = apple_signing {
        for note in &sign_apple_staged_binaries(cfg, &staged_binaries)?.notes {
            println!("==> macOS signing: {note}");
        }
    } else if let Some(ref cfg) = win_signing {
        for note in &sign_windows_artifacts(cfg, &staged_binaries, &plan.out_dir)?.notes {
            println!("==> Windows signing: {note}");
        }
    } else if let Some(ref cfg) = linux_signing {
        for note in &sign_linux_artifacts(cfg, &staged_binaries)?.notes {
            println!("==> Linux signing: {note}");
        }
    }
    Ok(BuiltAppArtifact::DesktopStaged { shell_binary: staged_shell, app_dylib: staged_dylib, shell })
}

pub(crate) fn run_build_command(opts: AppBuildOptions, cwd: &Path) -> Result<String, String> {
    if opts.companion {
        if opts.kit.is_some() {
            return Err("--kit cannot be combined with --companion".to_owned());
        }
        return super::companion::run_companion_build(opts, cwd);
    }

    if let Some(kit) = opts.kit.as_deref() {
        if opts.app_path.is_some()
            || opts.package.is_some()
            || opts.target.is_some()
            || opts.shell.is_some()
        {
            return Err(
                "--kit cannot be combined with APP_PATH, --package, --target, or --shell"
                    .to_owned(),
            );
        }
        return super::export_pkg::kit_runtime::run_kit_runtime_build(
            kit,
            opts.platforms.as_deref(),
            opts.release,
            opts.out.as_deref(),
            opts.sdk_root.as_deref(),
            opts.dry_run,
            cwd,
        );
    }

    let selector = AppSelector { app_path: opts.app_path.clone(), package: opts.package.clone() };
    let (app, sdk_root, manifest, mut plan) = prepare_build_plan(
        &selector,
        opts.target.as_deref(),
        opts.shell.as_deref(),
        opts.web_engine.as_deref(),
        opts.sdk_root.as_deref(),
        opts.out.as_deref(),
        opts.release,
        opts.pair_only,
        opts.app_clip,
        &opts.profile_args,
        opts.signing.clone(),
        cwd,
    )?;
    plan.dmg = opts.dmg;

    if plan.target.is_export_package() {
        if plan.target == BuildTarget::WebPkg && opts.platforms.is_some() {
            return Err("--platforms is only supported with --target rn-pkg or --target nitro-ui-pkg".to_owned());
        }
        let sdk = require_sdk(sdk_root.as_ref(), plan.target)?;
        if opts.dry_run {
            return format_export_plan(&app, sdk, &manifest, &plan, opts.platforms.as_deref());
        }
        let built =
            build_export_package(&app, sdk, &manifest, &plan, opts.platforms.as_deref())?;
        return Ok(built.format_summary());
    }
    let validated = validate_build_target_flags(plan.target, &opts)?;
    if plan.dmg && plan.shell == Some(HostShell::Tui) {
        return Err("--dmg requires a macOS `.app` bundle and cannot be used with --shell tui".to_owned());
    }

    let ios_opts = IosDeviceBuildOptions {
        pair_only: opts.pair_only,
        pair_uri: None,
        team_id: opts.team.clone(),
        xcode_only: opts.xcode_only,
        open_xcode: opts.open,
        app_clip: opts.app_clip,
        clip_url: None,
        build_number: validated.build_number,
        archive: validated.archive,
        export_method: validated.export_method,
        upload: validated.upload,
        submit: validated.submit,
        asc_auth: validated.asc_auth,
    };

    if opts.dry_run {
        return format_app_plan(&app, sdk_root.as_ref(), &manifest, &plan, None, &ios_opts);
    }

    let built = execute_build(&app, sdk_root.as_ref(), &manifest, &plan, &ios_opts)?;
    Ok(format_built_app_summary(&built))
}

pub(crate) fn run_run_command(mut opts: AppRunOptions, cwd: &Path) -> Result<String, String> {
    let target_pre = match opts.target.as_deref() {
        Some(raw) => BuildTarget::parse(raw)?,
        None => BuildTarget::host_default()?,
    };
    validate_run_target_flags(target_pre, &opts)?;
    let mut resolved_pair_uri = opts.pair_uri.clone();
    if opts.pair_dev && !opts.dry_run {
        let start_dir = match opts.app_path.as_deref() {
            Some(p) => {
                let abs = absolutize_path_from(p, cwd);
                if abs.is_file() { abs.parent().unwrap_or(cwd).to_path_buf() } else { abs }
            }
            None => cwd.to_path_buf(),
        };
        let (ws_root, target_dir) =
            crate::dev::session::fast_workspace_and_target_dir_from(&start_dir)
                .ok_or_else(|| "could not locate workspace root for --pair-dev".to_owned())?;
        match crate::dev::session::discover_live_session(
            &target_dir,
            &ws_root,
            opts.package.as_deref(),
        ) {
            Ok(session) => {
                let uri = if target_pre == BuildTarget::Ios {
                    session.pair_lan_uri.or(session.pair_uri)
                } else {
                    session.pair_uri
                }
                .ok_or_else(|| {
                    "live `nv dev` session has no pairing server (started with `--no-pair` or still finishing initial build)"
                        .to_owned()
                })?;
                resolved_pair_uri = Some(uri);
                if opts.app_path.is_none() && opts.package.is_none() {
                    opts.package = Some(session.package);
                }
            }
            Err(_) => {
                println!(
                    "==> No live `nv dev` session found; starting unified `nv dev` + {}...",
                    target_pre.as_str()
                );
                crate::dev::cmd_dev(crate::dev::DevOptions {
                    app_path: opts.app_path, package: opts.package, sdk_root: opts.sdk_root,
                    watch: Vec::new(), host: "0.0.0.0".to_owned(), port: 8089,
                    web: false, web_port: 8088, no_web: false, skia: false,
                    pair: true, no_pair: false, pair_udp_port: 8091, pair_ws_port: 8092,
                    pair_token: None, auto_ports: false, shell: opts.shell,
                    target: Some(target_pre.as_str().to_owned()), device: opts.device,
                    team: opts.team, headless: opts.headless, companion: false,
                    companion_target: None, no_mdns: false,
                });
                return Ok(String::new());
            }
        }
    }
    let pair_only = opts.pair_only || opts.pair_dev || resolved_pair_uri.is_some();
    let app_clip = opts.app_clip || opts.clip_url.is_some();

    let selector = AppSelector { app_path: opts.app_path, package: opts.package };
    let (app, sdk_root, manifest, plan) = prepare_build_plan(
        &selector,
        opts.target.as_deref(),
        opts.shell.as_deref(),
        None,
        opts.sdk_root.as_deref(),
        None,
        opts.release,
        pair_only,
        app_clip,
        &opts.profile_args,
        opts.signing,
        cwd,
    )?;

    let resolved_clip_url = if app_clip {
        opts.clip_url
            .clone()
            .or_else(|| manifest.apple.app_clip.as_ref().and_then(|c| c.invocation_url.clone()))
    } else {
        None
    };
    let ios_opts = IosDeviceBuildOptions {
        pair_only,
        pair_uri: resolved_pair_uri.clone(),
        team_id: opts.team.clone(),
        xcode_only: false,
        open_xcode: false,
        app_clip,
        clip_url: resolved_clip_url.clone(),
        ..IosDeviceBuildOptions::default()
    };

    if opts.dry_run {
        return format_app_plan(
            &app,
            sdk_root.as_ref(),
            &manifest,
            &plan,
            Some(PlanRunOptions {
                http_port: opts.http_port,
                direct: opts.direct,
                device: opts.device.as_deref(),
                headless: opts.headless,
                pair_only,
                pair_uri: resolved_pair_uri.as_deref(),
                shell_args: &opts.shell_args,
            }),
            &ios_opts,
        );
    }

    let built = execute_build(&app, sdk_root.as_ref(), &manifest, &plan, &ios_opts)?;
    match built {
        BuiltAppArtifact::MacosApp { app_bundle, executable, .. } => {
            launch_macos_app(
                &app_bundle,
                &executable,
                should_direct_exec_macos(opts.direct, &opts.shell_args),
                &opts.shell_args,
            )?;
            Ok(String::new())
        }
        BuiltAppArtifact::IosSimApp { app_bundle, bundle_id, .. } => {
            launch_ios_sim_app(
                &app_bundle,
                &bundle_id,
                opts.device.as_deref(),
                opts.headless,
                resolved_pair_uri.as_deref(),
                resolved_clip_url.as_deref(),
                &opts.shell_args,
            )?;
            Ok(String::new())
        }
        BuiltAppArtifact::IosDeviceApp { app_bundle, bundle_id, .. } => {
            let bundle = app_bundle
                .ok_or_else(|| "no signed iOS .app bundle was built for launch".to_owned())?;
            launch_ios_device_app(
                &bundle,
                &bundle_id,
                opts.device.as_deref(),
                resolved_pair_uri.as_deref(),
                resolved_clip_url.as_deref(),
                &opts.shell_args,
            )?;
            Ok(String::new())
        }
        BuiltAppArtifact::DesktopStaged { shell_binary, app_dylib, shell } => {
            let args =
                desktop_shell_launch_args(shell, app_dylib.as_deref(), &manifest, &opts.shell_args);
            println!("==> Launching {}...", shell_binary.display());
            let status = Command::new(&shell_binary)
                .args(&args)
                .status()
                .map_err(|e| format!("failed to spawn '{}': {e}", shell_binary.display()))?;
            if !status.success() {
                return Err(format!("app exited with {status}"));
            }
            Ok(String::new())
        }
        BuiltAppArtifact::WebBundle { pwa_dir, extension_dir } => {
            serve_web_bundle(pwa_dir, extension_dir, &manifest.web.index, opts.http_port)?;
            Ok(String::new())
        }
        BuiltAppArtifact::WasmGuest { .. } => Err(
            "--target wasm-guest artifacts cannot be launched directly with `nv run`; use `nv build --target wasm-guest`"
                .to_owned(),
        ),
        BuiltAppArtifact::AndroidApk { apk_path, app_id, shell } => {
            if plan.target == BuildTarget::AndroidSim {
                run_android_apksim(
                    &apk_path, opts.device.as_deref(), opts.headless,
                    resolved_pair_uri.as_deref(), &opts.shell_args,
                )?;
            } else {
                run_android_apk(
                    &apk_path, &app_id, shell, opts.device.as_deref(),
                    resolved_pair_uri.as_deref(),
                )?;
            }
            Ok(String::new())
        }
        BuiltAppArtifact::CompanionPackage { .. } => Err(
            "Companion packages are built via `nv build --companion`".to_owned(),
        ),
    }
}

pub(crate) fn cmd_build(opts: AppBuildOptions) {
    let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    match run_build_command(opts, &cwd) {
        Ok(report) => print!("{report}"),
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(1);
        }
    }
}

pub(crate) fn cmd_run(opts: AppRunOptions) {
    let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    match run_run_command(opts, &cwd) {
        Ok(report) => print!("{report}"),
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(1);
        }
    }
}
