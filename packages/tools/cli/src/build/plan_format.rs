//! Deterministic `--dry-run` plan formatter for `nve build` and `nve run`.

use super::host_cache::{cmake_configure_args, host_cache_dir, modules_cache_key, HostShell};
use super::macos_bundle::macos_bundle_id;
use super::pipeline::{
    app_cdylib_spec, app_wasm_spec, desktop_shell_launch_args, BuildTarget, ResolvedBuildPlan,
};
use crate::cargo_env::{AppContext, NveSdkRoot};
use nve_cli::manifest::NveManifest;

/// Formats a deterministic `--dry-run` plan for `nve build` or `nve run`.
pub(crate) fn format_app_plan(
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    manifest: &NveManifest,
    plan: &ResolvedBuildPlan,
    run_port: Option<u16>,
    shell_args: &[String],
) -> String {
    let profile = if plan.release { "release" } else { "debug" };
    let info = app.manifest_app_info();
    let mut out = format!(
        "Native View Engine — {} Plan\n  app:      {} ({}, lib={})\n  manifest: {}\n  sdk_root: {}\n  target:   {}{}\n  profile:  {profile}\n  modules:  {}\n  out_dir:  {}\n\n",
        if run_port.is_some() { "Run" } else { "Build" },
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
            format_desktop_plan(&mut out, app, sdk_root, manifest, plan, profile, run_port, shell_args);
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
            if let Some(port) = run_port {
                out.push_str(&format!(
                    "\n[run]\n  serve {} at http://localhost:{port}/\n",
                    pwa_dir.display()
                ));
            }
        }
        BuildTarget::IosSim | BuildTarget::Android => {
            out.push_str(&format!(
                "[pending] --target {} is planned for Slices 2/3.\n",
                plan.target.as_str()
            ));
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn format_desktop_plan(
    out: &mut String,
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    manifest: &NveManifest,
    plan: &ResolvedBuildPlan,
    profile: &str,
    run_port: Option<u16>,
    shell_args: &[String],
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
        let build_dir =
            host_cache_dir(&app.target_directory, shell, plan.release, &app.host_modules);
        let rt_lib = app.target_directory.join(profile).join(format!(
            "{}nve_runtime{}",
            if plan.target == BuildTarget::Windows { "" } else { "lib" },
            if plan.target == BuildTarget::Windows { ".lib" } else { ".a" }
        ));
        let win_a11y = (shell == HostShell::Windows).then(|| {
            (
                app.target_directory.join(profile).join("nve_accessibility_windows.dll"),
                app.target_directory.join(profile).join("nve_accessibility_windows.dll.lib"),
            )
        });
        let cfg = cmake_configure_args(
            &sdk_root.path().join("hosts").join(hdir),
            &build_dir,
            shell,
            plan.release,
            &app.host_modules,
            &rt_lib,
            win_a11y.as_ref().map(|(d, i)| (d.as_path(), i.as_path())),
            true,
            plan.target == BuildTarget::Macos,
        );
        out.push_str(&format!("  cache {}\n", build_dir.display()));
        out.push_str(&format!("  cmd  cmake {}\n", cfg.join(" ")));
        out.push_str(&format!(
            "  cmd  cmake --build {} --target {target_name} --parallel\n\n",
            build_dir.display()
        ));
    }

    if plan.target == BuildTarget::Macos {
        let exe = manifest.resolved_executable(&info);
        let bundle_id = macos_bundle_id(manifest, &info, shell);
        let bundle = plan.out_dir.join(format!("{exe}.app"));
        out.push_str(&format!(
            "[3/3] macOS .app bundle\n  bundle    {}\n  bundle_id {bundle_id}\n  binary    {}/Contents/MacOS/{exe}\n  dylib     {}/Contents/Frameworks/libnve_app.dylib\n",
            bundle.display(),
            bundle.display(),
            bundle.display(),
        ));
        if run_port.is_some() {
            let extra = if shell_args.is_empty() {
                String::new()
            } else {
                format!(" --args {}", shell_args.join(" "))
            };
            out.push_str(&format!("\n[run]\n  cmd  open -W -n {}{extra}\n", bundle.display()));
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
        if run_port.is_some() {
            let args = desktop_shell_launch_args(shell, &staged_lib, manifest, shell_args);
            out.push_str(&format!(
                "\n[run]\n  cmd  {} {}\n",
                staged_exe.display(),
                args.join(" ")
            ));
        }
    }
}
