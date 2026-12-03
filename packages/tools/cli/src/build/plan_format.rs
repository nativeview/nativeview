//! Deterministic `--dry-run` plan formatter for `nve build` and `nve run`.

use super::host_cache::{
    cmake_build_args, cmake_configure_args, host_cache_dir, modules_cache_key,
    prebuild_runtime_spec, prebuild_win_a11y_spec, HostShell,
};
use super::ios_bundle::{
    ios_sim_app_cdylib_spec, ios_sim_cmake_configure_args, ios_sim_host_cache_dir,
    ios_sim_runtime_spec, IOS_SIM_CMAKE_TARGET, IOS_SIM_RUST_TARGET,
};
use super::macos_bundle::macos_bundle_id;
use super::pipeline::{
    app_cdylib_spec, app_wasm_spec, desktop_shell_launch_args, should_direct_exec_macos,
    BuildTarget, BuiltAppArtifact, ResolvedBuildPlan,
};
use crate::cargo_env::{AppContext, NveSdkRoot};
use nve_cli::manifest::NveManifest;

/// Launch-specific options rendered in `[run]` sections of `nve run --dry-run`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PlanRunOptions<'a> {
    pub http_port: u16,
    pub direct: bool,
    pub device: Option<&'a str>,
    pub headless: bool,
    pub pair_only: bool,
    pub pair_uri: Option<&'a str>,
    pub shell_args: &'a [String],
}

/// Formats a deterministic `--dry-run` plan for `nve build` or `nve run`.
pub(crate) fn format_app_plan(
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    manifest: &NveManifest,
    plan: &ResolvedBuildPlan,
    run_opts: Option<PlanRunOptions<'_>>,
) -> String {
    let profile = if plan.release { "release" } else { "debug" };
    let info = app.manifest_app_info();
    let mut out = format!(
        "Native View Engine — {} Plan\n  app:      {} ({}, lib={})\n  manifest: {}\n  sdk_root: {}\n  target:   {}{}\n  profile:  {profile}\n  modules:  {}\n  out_dir:  {}\n\n",
        if run_opts.is_some() { "Run" } else { "Build" },
        manifest.resolved_name(&info),
        app.package_name,
        app.lib_name,
        app.manifest_path.display(),
        sdk_root.path().display(),
        plan.target.as_str(),
        plan.shell.map(|s| format!(" (shell={})", s.as_str())).unwrap_or_default(),
        modules_cache_key(&app.host_modules),
        plan.out_dir.display(),
    );

    match plan.target {
        BuildTarget::Macos | BuildTarget::Linux | BuildTarget::Windows => {
            format_desktop_plan(&mut out, app, sdk_root, manifest, plan, profile, run_opts);
        }
        BuildTarget::Web => {
            let wasm_cmd = app_wasm_spec(app, plan.release).cargo_args().join(" ");
            let pwa_dir = plan.out_dir.join("pwa");
            out.push_str(&format!("[1/3] WASM cdylib\n  cmd  cargo {wasm_cmd}\n\n"));
            out.push_str(&format!(
                "[2/3] wasm-bindgen\n  cmd  wasm-bindgen --target web --no-typescript --out-dir {}/pkg <wasm>\n\n",
                pwa_dir.display()
            ));
            out.push_str(&format!("[3/3] Web bundle\n  pwa  {}\n", pwa_dir.display()));
            if manifest.web.extension.is_some() {
                out.push_str(&format!("  ext  {}\n", plan.out_dir.join("extension").display()));
            }
            if let Some(run) = run_opts {
                out.push_str(&format!(
                    "\n[run]\n  serve {} at http://localhost:{}/\n",
                    pwa_dir.display(),
                    run.http_port
                ));
            }
        }
        BuildTarget::IosSim => {
            format_ios_sim_plan(&mut out, app, sdk_root, manifest, plan, profile, run_opts);
        }
        BuildTarget::Android => {
            out.push_str("[pending] --target android is planned for Slice 3.\n");
        }
        BuildTarget::WebPkg | BuildTarget::RnPkg | BuildTarget::NitroUiPkg => {
            out.push_str("[export] handled by export_pkg::format_export_plan.\n");
        }
    }
    out
}

fn format_ios_sim_plan(
    out: &mut String,
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    manifest: &NveManifest,
    plan: &ResolvedBuildPlan,
    profile: &str,
    run_opts: Option<PlanRunOptions<'_>>,
) {
    let info = app.manifest_app_info();
    let min_ios = manifest.apple.min_ios.as_str();
    let pair_only = run_opts.is_some_and(|r| r.pair_only || r.pair_uri.is_some());
    if pair_only {
        out.push_str("[1/3] App cdylib\n  skip --pair-only (no embedded iOS app cdylib)\n\n");
    } else {
        let app_cmd =
            ios_sim_app_cdylib_spec(app, plan.release, None, min_ios).cargo_args().join(" ");
        out.push_str(&format!(
            "[1/3] App cdylib ({IOS_SIM_RUST_TARGET})\n  cmd  cargo {app_cmd}\n\n"
        ));
    }

    let build_dir =
        ios_sim_host_cache_dir(&app.target_directory, plan.release, min_ios, &app.host_modules);
    let rt_spec =
        ios_sim_runtime_spec(sdk_root.path(), &app.target_directory, plan.release, None, min_ios);
    let rt_lib = app
        .target_directory
        .join(IOS_SIM_RUST_TARGET)
        .join(profile)
        .join("libnve_runtime.a");
    let cfg = ios_sim_cmake_configure_args(
        &sdk_root.path().join("hosts").join("ios-shell"),
        &build_dir,
        plan.release,
        &app.host_modules,
        &rt_lib,
        min_ios,
        true,
    );
    let bld = cmake_build_args(&build_dir, IOS_SIM_CMAKE_TARGET, plan.release, false);
    out.push_str(&format!(
        "[2/3] iOS Simulator host shell\n  cmd  cargo {}\n  cache {}\n  cmd  cmake {}\n  cmd  cmake {}\n\n",
        rt_spec.cargo_args().join(" "),
        build_dir.display(),
        cfg.join(" "),
        bld.join(" "),
    ));

    let exe = manifest.resolved_executable(&info);
    let bundle_id = manifest.resolved_id(&info);
    let bundle = plan.out_dir.join(format!("{exe}.app"));
    let binary = bundle.join(&exe);
    out.push_str(&format!(
        "[3/3] iOS Simulator .app bundle\n  bundle    {}\n  bundle_id {bundle_id}\n  binary    {}\n",
        bundle.display(),
        binary.display(),
    ));
    if !pair_only {
        out.push_str(&format!("  dylib     {}/libnve_app.dylib\n", bundle.display()));
    }

    if let Some(run) = run_opts {
        let dev = run.device.unwrap_or("<auto-booted-or-newest-iPhone>");
        let extra = if run.shell_args.is_empty() {
            String::new()
        } else {
            format!(" {}", run.shell_args.join(" "))
        };
        let env_prefix = match run.pair_uri {
            Some(uri) => format!("SIMCTL_CHILD_NVE_PAIR_CONNECT={uri} "),
            None => String::new(),
        };
        out.push_str(&format!(
            "\n[run]\n  device   {dev} (headless={})\n  cmd  xcrun simctl install {dev} {}\n  cmd  {env_prefix}xcrun simctl launch {dev} {bundle_id}{extra}\n",
            run.headless,
            bundle.display(),
        ));
    }
}

fn format_desktop_plan(
    out: &mut String,
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    manifest: &NveManifest,
    plan: &ResolvedBuildPlan,
    profile: &str,
    run_opts: Option<PlanRunOptions<'_>>,
) {
    let info = app.manifest_app_info();
    let shell = plan.shell.unwrap_or(HostShell::Skia);
    let dll_suffix = match plan.target {
        BuildTarget::Macos => ".dylib",
        BuildTarget::Linux => ".so",
        _ => ".dll",
    };
    let app_cmd = app_cdylib_spec(app, plan.release, dll_suffix).cargo_args().join(" ");
    out.push_str(&format!("[1/3] App cdylib\n  cmd  cargo {app_cmd}\n\n"));

    out.push_str("[2/3] Host shell\n");
    if shell == HostShell::Skia {
        let rel = if plan.release { " --release" } else { "" };
        out.push_str(&format!(
            "  cmd  cargo build -p nve-skia-shell --bin nve-skia-shell{rel}\n\n"
        ));
    } else if let Some(hdir) = shell.cmake_host_dir()
        && let Some(target_name) = shell.cmake_target_name()
    {
        let is_win = plan.target == BuildTarget::Windows;
        let build_dir =
            host_cache_dir(&app.target_directory, shell, plan.release, &app.host_modules);
        let rt_spec =
            prebuild_runtime_spec(sdk_root.path(), &app.target_directory, plan.release, is_win);
        out.push_str(&format!("  cmd  cargo {}\n", rt_spec.cargo_args().join(" ")));
        if shell == HostShell::Windows {
            let a11y_spec =
                prebuild_win_a11y_spec(sdk_root.path(), &app.target_directory, plan.release);
            out.push_str(&format!("  cmd  cargo {}\n", a11y_spec.cargo_args().join(" ")));
        }
        let rt_lib = app.target_directory.join(profile).join(format!(
            "{}nve_runtime{}",
            if is_win { "" } else { "lib" },
            if is_win { ".lib" } else { ".a" }
        ));
        let win_a11y = (shell == HostShell::Windows).then(|| {
            (
                app.target_directory.join(profile).join("nve_accessibility_windows.dll"),
                app.target_directory.join(profile).join("nve_accessibility_windows.dll.lib"),
            )
        });
        let use_ninja = !is_win;
        let cfg = cmake_configure_args(
            &sdk_root.path().join("hosts").join(hdir),
            &build_dir,
            shell,
            plan.release,
            &app.host_modules,
            &rt_lib,
            win_a11y.as_ref().map(|(d, i)| (d.as_path(), i.as_path())),
            use_ninja,
            plan.target == BuildTarget::Macos,
        );
        let bld = cmake_build_args(&build_dir, target_name, plan.release, is_win && !use_ninja);
        out.push_str(&format!("  cache {}\n", build_dir.display()));
        out.push_str(&format!("  cmd  cmake {}\n", cfg.join(" ")));
        out.push_str(&format!("  cmd  cmake {}\n\n", bld.join(" ")));
    }

    if plan.target == BuildTarget::Macos {
        let exe = manifest.resolved_executable(&info);
        let bundle_id = macos_bundle_id(manifest, &info, shell);
        let bundle = plan.out_dir.join(format!("{exe}.app"));
        let binary = bundle.join("Contents").join("MacOS").join(&exe);
        out.push_str(&format!(
            "[3/3] macOS .app bundle\n  bundle    {}\n  bundle_id {bundle_id}\n  binary    {}\n  dylib     {}/Contents/Frameworks/libnve_app.dylib\n",
            bundle.display(),
            binary.display(),
            bundle.display(),
        ));
        if let Some(run) = run_opts {
            if should_direct_exec_macos(run.direct, run.shell_args) {
                let extra = if run.shell_args.is_empty() {
                    String::new()
                } else {
                    format!(" {}", run.shell_args.join(" "))
                };
                out.push_str(&format!("\n[run]\n  cmd  {}{extra}\n", binary.display()));
            } else {
                let extra = if run.shell_args.is_empty() {
                    String::new()
                } else {
                    format!(" --args {}", run.shell_args.join(" "))
                };
                out.push_str(&format!("\n[run]\n  cmd  open -W -n {}{extra}\n", bundle.display()));
            }
        }
    } else {
        let exe_name = shell.cmake_target_name().unwrap_or("nve-skia-shell");
        let exe_suffix = if plan.target == BuildTarget::Windows { ".exe" } else { "" };
        let staged_exe = plan.out_dir.join(format!("{exe_name}{exe_suffix}"));
        let staged_lib = plan.out_dir.join(format!(
            "{}{}{}",
            if plan.target == BuildTarget::Windows { "" } else { "lib" },
            app.lib_name,
            dll_suffix
        ));
        out.push_str(&format!(
            "[3/3] Stage desktop bundle\n  exe   {}\n  dylib {}\n",
            staged_exe.display(),
            staged_lib.display()
        ));
        if let Some(run) = run_opts {
            let args = desktop_shell_launch_args(shell, &staged_lib, manifest, run.shell_args);
            out.push_str(&format!(
                "\n[run]\n  cmd  {} {}\n",
                staged_exe.display(),
                args.join(" ")
            ));
        }
    }
}

/// Formats the post-build artifact summary for non-export app targets.
pub(crate) fn format_built_app_summary(built: &BuiltAppArtifact) -> String {
    let mut summary = String::from("==> Build complete:\n");
    match built {
        BuiltAppArtifact::MacosApp { app_bundle, executable, dylib, bundle_id } => {
            summary.push_str(&format!(
                "    bundle:    {}\n    bundle_id: {bundle_id}\n    binary:    {}\n    dylib:     {}\n",
                app_bundle.display(),
                executable.display(),
                dylib.display(),
            ));
        }
        BuiltAppArtifact::IosSimApp { app_bundle, executable, dylib, bundle_id } => {
            summary.push_str(&format!(
                "    bundle:    {}\n    bundle_id: {bundle_id}\n    binary:    {}\n",
                app_bundle.display(),
                executable.display(),
            ));
            if let Some(d) = dylib {
                summary.push_str(&format!("    dylib:     {}\n", d.display()));
            }
        }
        BuiltAppArtifact::DesktopStaged { shell_binary, app_dylib, .. } => {
            summary.push_str(&format!(
                "    shell: {}\n    dylib: {}\n",
                shell_binary.display(),
                app_dylib.display(),
            ));
        }
        BuiltAppArtifact::WebBundle { pwa_dir, extension_dir } => {
            summary.push_str(&format!("    pwa: {}\n", pwa_dir.display()));
            if let Some(ext) = extension_dir {
                summary.push_str(&format!("    ext: {}\n", ext.display()));
            }
        }
    }
    summary
}
