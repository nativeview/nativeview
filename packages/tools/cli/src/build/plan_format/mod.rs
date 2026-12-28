//! Deterministic `--dry-run` plan formatter for `nv build` and `nv run`.

mod mobile;

use std::collections::BTreeMap;

use nativeview_cli::manifest::{NvManifest, WebEngine};

use self::mobile::{format_android_plan, format_ios_sim_plan};
use super::apple::ios_device::IosDeviceBuildOptions;
use super::apple::macos_bundle::{macos_bundle_id, should_direct_exec_macos};
use super::apple::macos_dmg::{
    resolved_dmg_path, resolved_dmg_volume_name, should_enable_dmg_auto_install,
};
use super::apple::xcode_script::format_ios_device_plan;
use super::host_cache::{
    cargo_host_shell_spec, cmake_build_args, cmake_configure_args, host_cache_dir,
    modules_cache_key, prebuild_runtime_spec, prebuild_win_a11y_spec, HostShell,
};
use super::options::{desktop_shell_launch_args, PlanRunOptions};
use super::pipeline::{app_cdylib_spec, app_wasm_spec, BuildTarget, ResolvedBuildPlan};
use super::signing::apple::{resolve_apple_signing, ApplePlatform};
use super::signing::plan::{
    append_apple_signing_plan, append_apple_staged_signing_plan, append_linux_signing_plan,
    append_windows_signing_plan,
};
use super::signing::OsEnv;
use super::static_leaf::{
    static_leaf_artifact_spec, static_leaf_expected_archive_path, static_leaf_layout,
    StaticLeafSpec,
};
use crate::cargo_env::{AppContext, NvSdkRoot};

/// Validates and normalizes `--route <route>` for `cargo nv run`.
///
/// Accepts either a route path (`docs/modules/camera`, `/docs/modules/camera#install`) or a
/// canonical `nv://open?route=<percent-encoded>` deep link, returning a normalized `'/'`-prefixed
/// route forwarded via `--prop route=<route>`.
pub(crate) fn normalize_run_route(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("--route requires a non-empty route path".to_owned());
    }
    if trimmed.bytes().any(|b| b.is_ascii_control() || b == b'\\') {
        return Err("--route must not contain control characters or backslashes".to_owned());
    }
    let decoded = if trimmed.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("nv://")) {
        parse_nv_open_route(trimmed)?
    } else {
        trimmed.to_owned()
    };
    let clean = decoded.trim();
    let first_sep = clean.find(['/', '?', '#']).unwrap_or(clean.len());
    let has_scheme = clean[..first_sep].contains(':');
    let path_only = clean.split(['?', '#']).next().unwrap_or(clean);
    if clean.is_empty()
        || clean.starts_with("//")
        || clean.contains("://")
        || has_scheme
        || path_only.split('/').any(|seg| seg == "..")
        || clean.bytes().any(|b| b.is_ascii_control() || b == b'\\')
    {
        return Err(format!("invalid --route '{trimmed}': expected an app-internal route path"));
    }
    Ok(if clean.starts_with('/') { clean.to_owned() } else { format!("/{clean}") })
}

fn parse_nv_open_route(raw: &str) -> Result<String, String> {
    let rest = raw
        .get(5..)
        .ok_or_else(|| format!("invalid --route deep link '{raw}': expected `nv://open?route=...`"))?;
    let (host, query_and_frag) = rest
        .split_once('?')
        .ok_or_else(|| format!("invalid --route deep link '{raw}': expected `nv://open?route=...`"))?;
    if !host.trim_end_matches('/').eq_ignore_ascii_case("open") {
        return Err(format!("invalid --route deep link '{raw}': expected `nv://open?route=...`"));
    }
    let (query, outer_frag) = match query_and_frag.split_once('#') {
        Some((q, f)) => (q, (!f.is_empty()).then_some(f)),
        None => (query_and_frag, None),
    };
    let mut route_val: Option<String> = None;
    let mut anchor_val: Option<String> = None;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k.eq_ignore_ascii_case("route") && !v.is_empty() {
                route_val = Some(
                    percent_decode_route(v)
                        .map_err(|e| format!("invalid --route deep link '{raw}': {e}"))?,
                );
            } else if k.eq_ignore_ascii_case("anchor") && !v.is_empty() {
                anchor_val = Some(
                    percent_decode_route(v)
                        .map_err(|e| format!("invalid --route deep link '{raw}': {e}"))?,
                );
            }
        }
    }
    let mut route = route_val.ok_or_else(|| {
        format!("invalid --route deep link '{raw}': missing `route=` query parameter")
    })?;
    if !route.contains('#') {
        if let Some(a) = anchor_val {
            route.push('#');
            route.push_str(&a);
        } else if let Some(f) = outer_frag {
            route.push('#');
            route.push_str(f);
        }
    }
    Ok(route)
}

fn percent_decode_route(input: &str) -> Result<String, &'static str> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err("truncated percent-encoding");
            }
            let hi = (bytes[i + 1] as char).to_digit(16).ok_or("invalid hex digit")?;
            let lo = (bytes[i + 2] as char).to_digit(16).ok_or("invalid hex digit")?;
            out.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "non-UTF-8 percent-encoding")
}

/// Formats a deterministic `--dry-run` plan for `nv build` or `nv run`.
pub(crate) fn format_app_plan(
    app: &AppContext,
    sdk_root: Option<&NvSdkRoot>,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
    run_opts: Option<PlanRunOptions<'_>>,
    ios_opts: &IosDeviceBuildOptions,
) -> Result<String, String> {
    let profile = plan.profile.dir_name();
    let info = app.manifest_app_info();
    let sdk_display = sdk_root.map(|s| s.path().display().to_string()).unwrap_or_else(|| {
        if plan.target == BuildTarget::WasmGuest {
            "<none (standalone wasm-guest)>".to_owned()
        } else {
            "<none (standalone web)>".to_owned()
        }
    });
    let wire_line = match plan.target {
        BuildTarget::Web | BuildTarget::WasmGuest | BuildTarget::WebPkg => String::new(),
        _ => format!(
            "  wire:     {}\n  link:     {}\n",
            if plan.wire_enabled { "on" } else { "off" },
            if plan.static_link { "static" } else { "dynamic" },
        ),
    };
    let features_line = if plan.no_default_features || !plan.features.is_empty() {
        let mut parts = Vec::new();
        if plan.no_default_features {
            parts.push("--no-default-features".to_owned());
        }
        if !plan.features.is_empty() {
            parts.push(plan.features.join(","));
        }
        format!("  features: {}\n", parts.join(" "))
    } else {
        String::new()
    };
    let mut out = format!(
        "Native View Engine — {} Plan\n  app:      {} ({}, lib={})\n  manifest: {}\n  sdk_root: {}\n  target:   {}{}\n  profile:  {profile}\n{wire_line}{features_line}  modules:  {}\n  out_dir:  {}\n\n",
        if run_opts.is_some() { "Run" } else { "Build" },
        manifest.resolved_name(&info),
        app.package_name,
        app.lib_name,
        app.manifest_path.display(),
        sdk_display,
        plan.target.as_str(),
        plan.shell.map(|s| format!(" (shell={})", s.as_str())).unwrap_or_default(),
        modules_cache_key(&app.host_modules),
        plan.out_dir.display(),
    );

    match plan.target {
        BuildTarget::Macos | BuildTarget::Linux | BuildTarget::Windows => {
            if let Some(sdk) = sdk_root {
                format_desktop_plan(&mut out, app, sdk, manifest, plan, profile, run_opts, ios_opts)?;
            }
        }
        BuildTarget::Web => {
            let pwa_dir = plan.out_dir.join("pwa");
            match plan.web_engine {
                WebEngine::Wasm => {
                    let wasm_cmd = app_wasm_spec(app, plan.profile, &plan.features).cargo_args().join(" ");
                    out.push_str(&format!("[1/3] WASM cdylib\n  cmd  cargo {wasm_cmd}\n\n"));
                    out.push_str(&format!(
                        "[2/3] JS/WASM bindings (--target web)\n  out  {}/pkg\n\n",
                        pwa_dir.display()
                    ));
                    out.push_str(&format!("[3/3] Web bundle (engine=wasm)\n  pwa  {}\n", pwa_dir.display()));
                }
                WebEngine::Dual => {
                    let wasm_cmd = app_wasm_spec(app, plan.profile, &plan.features).cargo_args().join(" ");
                    out.push_str(&format!("[1/4] WASM cdylib\n  cmd  cargo {wasm_cmd}\n\n"));
                    out.push_str(&format!(
                        "[2/4] JS/WASM bindings (--target web)\n  out  {}/pkg\n\n",
                        pwa_dir.display()
                    ));
                    out.push_str(&format!(
                        "[3/4] Zero-WASM JS fallback (rustc-codegen-js)\n  out  {}/assets\n\n",
                        pwa_dir.display()
                    ));
                    out.push_str(&format!("[4/4] Dual web bundle (engine=dual)\n  pwa  {}\n", pwa_dir.display()));
                }
                WebEngine::Js => {
                    out.push_str(&format!(
                        "[1/2] Zero-WASM JS cdylib (rustc-codegen-js)\n  out  {}/assets\n\n",
                        pwa_dir.display()
                    ));
                    out.push_str(&format!("[2/2] JS-only web bundle (engine=js)\n  pwa  {}\n", pwa_dir.display()));
                }
            }
            if manifest.web.extension.is_some() {
                out.push_str(&format!("  ext  {}\n", plan.out_dir.join("extension").display()));
            }
            if let Some(run) = run_opts {
                let suffix = run.route.unwrap_or("/");
                out.push_str(&format!(
                    "\n[run]\n  serve {} at http://localhost:{}{suffix}\n",
                    pwa_dir.display(),
                    run.http_port
                ));
            }
        }
        BuildTarget::WasmGuest => {
            super::wasm_guest::format_wasm_guest_plan(&mut out, app, manifest, plan);
        }
        BuildTarget::IosSim => {
            if let Some(sdk) = sdk_root {
                format_ios_sim_plan(
                    &mut out,
                    app,
                    sdk,
                    manifest,
                    plan,
                    run_opts,
                    ios_opts.pair_only,
                    ios_opts.app_clip,
                )?;
            }
        }
        BuildTarget::Ios => {
            if let Some(sdk) = sdk_root {
                format_ios_device_plan(&mut out, app, sdk, manifest, plan, profile, run_opts, ios_opts);
            }
        }
        BuildTarget::Android | BuildTarget::AndroidSim => {
            if let Some(sdk) = sdk_root {
                format_android_plan(
                    &mut out,
                    app,
                    sdk,
                    manifest,
                    plan,
                    profile,
                    run_opts,
                    ios_opts.pair_only,
                )?;
            }
        }
        BuildTarget::WebPkg | BuildTarget::RnPkg | BuildTarget::NitroUiPkg => {
            out.push_str("[export] handled by export_pkg::format_export_plan.\n");
        }
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn format_desktop_plan(
    out: &mut String,
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
    profile: &str,
    run_opts: Option<PlanRunOptions<'_>>,
    ios_opts: &IosDeviceBuildOptions,
) -> Result<(), String> {
    let info = app.manifest_app_info();
    let shell = plan.shell.unwrap_or(HostShell::Skia);
    let dll_suffix = match plan.target {
        BuildTarget::Macos => ".dylib",
        BuildTarget::Linux => ".so",
        _ => ".dll",
    };
    let is_win = plan.target == BuildTarget::Windows;
    let static_leaf = plan.static_link.then(|| {
        let spec = StaticLeafSpec::for_app(
            app,
            sdk_root.path(),
            plan.wire_enabled,
            plan.feature_selection(),
            plan.profile,
            None,
            BTreeMap::new(),
            is_win,
        );
        let layout = static_leaf_layout(&spec);
        (spec, layout)
    });

    if let Some((ref leaf_spec, ref layout)) = static_leaf {
        let leaf_cmd = static_leaf_artifact_spec(leaf_spec, layout).cargo_args().join(" ");
        out.push_str(&format!(
            "[1/3] Unified static runtime+app archive\n  leaf {}\n  cmd  cargo {leaf_cmd}\n\n",
            layout.crate_dir.display(),
        ));
    } else {
        let app_cmd = app_cdylib_spec(app, plan.profile, plan.feature_selection(), dll_suffix)
            .cargo_args()
            .join(" ");
        out.push_str(&format!("[1/3] App cdylib\n  cmd  cargo {app_cmd}\n\n"));
    }

    out.push_str("[2/3] Host shell\n");
    if let Some(pkg) = shell.cargo_shell_package() {
        if sdk_root.is_packaged_sdk() {
            let label = if shell == HostShell::Skia { "nv-skia-shell" } else { pkg };
            out.push_str(&format!("  prebuilt {label} (from packaged SDK)\n\n"));
        } else if let Some(spec) =
            cargo_host_shell_spec(sdk_root.path(), &app.target_directory, shell, plan.profile)
        {
            out.push_str(&format!("  cmd  cargo {}\n\n", spec.cargo_args().join(" ")));
        }
    } else if let Some(hdir) = shell.cmake_host_dir()
        && let Some(target_name) = shell.cmake_target_name()
    {
        let static_app_key = static_leaf.as_ref().map(|(_, l)| l.cache_key.as_str());
        let build_dir = host_cache_dir(
            &app.target_directory,
            shell,
            plan.profile,
            plan.wire_enabled,
            static_app_key,
            &app.host_modules,
        );
        let rt_lib = if let Some((ref leaf_spec, ref layout)) = static_leaf {
            if shell == HostShell::Windows {
                let a11y_spec =
                    prebuild_win_a11y_spec(sdk_root.path(), &app.target_directory, plan.profile);
                out.push_str(&format!("  cmd  cargo {}\n", a11y_spec.cargo_args().join(" ")));
            }
            static_leaf_expected_archive_path(leaf_spec, layout)
        } else {
            if sdk_root.is_packaged_sdk() {
                out.push_str("  prebuilt libnv_runtime (from packaged SDK)\n");
                if shell == HostShell::Windows {
                    out.push_str("  prebuilt nv_accessibility_windows (optional, from packaged SDK)\n");
                }
            } else {
                let rt_spec = prebuild_runtime_spec(
                    sdk_root.path(),
                    &app.target_directory,
                    plan.profile,
                    plan.wire_enabled,
                    is_win,
                );
                out.push_str(&format!("  cmd  cargo {}\n", rt_spec.cargo_args().join(" ")));
                if shell == HostShell::Windows {
                    let a11y_spec =
                        prebuild_win_a11y_spec(sdk_root.path(), &app.target_directory, plan.profile);
                    out.push_str(&format!("  cmd  cargo {}\n", a11y_spec.cargo_args().join(" ")));
                }
            }
            app.target_directory.join(profile).join(format!(
                "{}nv_runtime{}",
                if is_win { "" } else { "lib" },
                if is_win { ".lib" } else { ".a" }
            ))
        };
        let win_a11y = (shell == HostShell::Windows).then(|| {
            (
                app.target_directory.join(profile).join("nativeview_accessibility_windows.dll"),
                app.target_directory.join(profile).join("nativeview_accessibility_windows.dll.lib"),
            )
        });
        let use_ninja = !is_win;
        let cfg = cmake_configure_args(
            &sdk_root.path().join("hosts").join(hdir),
            &build_dir,
            shell,
            plan.profile,
            &app.host_modules,
            &rt_lib,
            static_app_key.is_some(),
            win_a11y.as_ref().map(|(d, i)| (d.as_path(), i.as_path())),
            use_ninja,
            plan.target == BuildTarget::Macos,
        );
        let bld = cmake_build_args(&build_dir, target_name, plan.profile, is_win && !use_ninja);
        out.push_str(&format!("  cache {}\n", build_dir.display()));
        out.push_str(&format!("  cmd  cmake {}\n", cfg.join(" ")));
        out.push_str(&format!("  cmd  cmake {}\n\n", bld.join(" ")));
    }

    if plan.target == BuildTarget::Macos && shell != HostShell::Tui {
        let exe = manifest.resolved_executable(&info);
        let bundle_id = macos_bundle_id(manifest, &info, shell);
        let bundle = plan.out_dir.join(format!("{exe}.app"));
        let binary = bundle.join("Contents").join("MacOS").join(&exe);
        let dylib = (!plan.static_link).then(|| bundle.join("Contents/Frameworks/libnv_app.dylib"));
        out.push_str(&format!(
            "[3/3] macOS .app bundle\n  bundle    {}\n  bundle_id {bundle_id}\n  binary    {}\n",
            bundle.display(),
            binary.display(),
        ));
        if let Some(ref d) = dylib {
            out.push_str(&format!("  dylib     {}\n", d.display()));
        }
        let mac_signing = resolve_apple_signing(
            manifest,
            &plan.signing,
            ios_opts.team_id.as_deref(),
            ApplePlatform::Macos,
            plan.release,
            &app.manifest_dir,
            &OsEnv,
        )?;
        append_apple_signing_plan(
            out,
            &mac_signing,
            &bundle,
            &bundle_id,
            dylib.as_deref(),
            manifest
                .emit_apple_entitlements_plist_with_team(mac_signing.team_id.as_deref())
                .is_some(),
        );
        if plan.dmg {
            let dmg_path = resolved_dmg_path(&plan.out_dir, manifest, &info);
            let vol = resolved_dmg_volume_name(manifest, &info);
            let auto_install = should_enable_dmg_auto_install(manifest);
            out.push_str(&format!(
                "\n[4/4] macOS .dmg disk image\n  dmg          {}\n  volume       {vol}\n  auto_install {auto_install}\n  cmd          hdiutil create -fs HFS+ -format UDRW ... && hdiutil convert -format UDZO -o {}\n",
                dmg_path.display(),
                dmg_path.display(),
            ));
        }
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
        let exe_name = shell
            .cmake_target_name()
            .or_else(|| shell.cargo_shell_package())
            .unwrap_or("nativeview-skia-shell");
        let exe_suffix = if plan.target == BuildTarget::Windows { ".exe" } else { "" };
        let staged_exe = plan.out_dir.join(format!("{exe_name}{exe_suffix}"));
        let staged_lib = (!plan.static_link).then(|| {
            plan.out_dir.join(format!(
                "{}{}{}",
                if plan.target == BuildTarget::Windows { "" } else { "lib" },
                app.lib_name,
                dll_suffix
            ))
        });
        out.push_str(&format!("[3/3] Stage desktop bundle\n  exe   {}\n", staged_exe.display()));
        if let Some(ref lib) = staged_lib {
            out.push_str(&format!("  dylib {}\n", lib.display()));
        }
        let mut staged_refs = vec![staged_exe.as_path()];
        if let Some(ref lib) = staged_lib {
            staged_refs.push(lib.as_path());
        }
        if plan.target == BuildTarget::Windows {
            if shell != HostShell::Tui {
                out.push_str(&format!(
                    "  msix  {} (+ Assets\\*.png)\n",
                    plan.out_dir.join(super::pipeline::WINDOWS_MANIFEST_FILENAME).display()
                ));
            }
            append_windows_signing_plan(
                out,
                manifest,
                &plan.signing,
                &staged_refs,
                &app.manifest_dir,
                &OsEnv,
            )?;
        } else if plan.target == BuildTarget::Linux {
            append_linux_signing_plan(
                out,
                manifest,
                &plan.signing,
                &staged_refs,
                &app.manifest_dir,
                &OsEnv,
            )?;
        } else if plan.target == BuildTarget::Macos {
            append_apple_staged_signing_plan(
                out,
                manifest,
                &plan.signing,
                ios_opts.team_id.as_deref(),
                &staged_refs,
                plan.release,
                &app.manifest_dir,
                &OsEnv,
            )?;
        }
        if let Some(run) = run_opts {
            let args = desktop_shell_launch_args(
                shell,
                staged_lib.as_deref(),
                manifest,
                run.shell_args,
            );
            let suffix = if args.is_empty() {
                String::new()
            } else {
                format!(" {}", args.join(" "))
            };
            out.push_str(&format!("\n[run]\n  cmd  {}{suffix}\n", staged_exe.display()));
        }
    }
    Ok(())
}
