//! Deterministic `--dry-run` plan formatter for `nv build` and `nv run`.

use std::collections::BTreeMap;
use std::path::Path;

use nativeview_cli::manifest::{AndroidShell, NvManifest};

use super::android::bundle::{
    android_apk_output_path, android_app_cdylib_spec, android_cmake_configure_args,
    android_debug_keystore, android_image_cabi_rustc_args, android_image_cabi_spec_for_target,
    android_runtime_spec, android_shell_cache_dir, ANDROID_JNI_CMAKE_DIR, ANDROID_RUST_TARGET,
};
use super::android::compose::compose_project_dir;
use super::android::run::{android_am_start_args, android_launch_component, extract_pair_ws_port};
use super::android::tools::NinjaLocation;
use super::apple::clip::{app_clip_static_leaf_spec, merge_app_clip_features};
use super::apple::ios_bundle::{
    ios_sim_app_cdylib_spec, ios_sim_app_clip_cdylib_spec, ios_sim_cmake_configure_args,
    ios_sim_host_cache_dir, ios_sim_runtime_spec, IOS_SIM_CMAKE_TARGET, IOS_SIM_RUST_TARGET,
};
use super::apple::ios_device::IosDeviceBuildOptions;
use super::apple::macos_bundle::{macos_bundle_id, should_direct_exec_macos};
use super::apple::xcode_script::format_ios_device_plan;
use super::host_cache::{
    cargo_host_shell_spec, cmake_build_args, cmake_configure_args, host_cache_dir,
    modules_cache_key, prebuild_runtime_spec, prebuild_win_a11y_spec, HostShell,
};
use super::options::{desktop_shell_launch_args, PlanRunOptions};
use super::pipeline::{app_cdylib_spec, app_wasm_spec, BuildTarget, ResolvedBuildPlan};
use super::signing::apple::{resolve_apple_signing, ApplePlatform};
use super::signing::plan::{
    append_android_signing_plan, append_apple_signing_plan, append_apple_staged_signing_plan,
    append_linux_signing_plan, append_windows_signing_plan,
};
use super::signing::OsEnv;
use super::static_leaf::{
    static_leaf_artifact_spec, static_leaf_expected_archive_path, static_leaf_layout,
    StaticLeafSpec,
};
use crate::cargo_env::{AppContext, NvSdkRoot};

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
            let wasm_cmd = app_wasm_spec(app, plan.profile, &plan.features).cargo_args().join(" ");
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
        BuildTarget::Android => {
            if let Some(sdk) = sdk_root {
                format_android_plan(&mut out, app, sdk, manifest, plan, profile, run_opts, ios_opts.pair_only)?;
            }
        }
        BuildTarget::WebPkg | BuildTarget::RnPkg | BuildTarget::NitroUiPkg => {
            out.push_str("[export] handled by export_pkg::format_export_plan.\n");
        }
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn format_ios_sim_plan(
    out: &mut String,
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
    run_opts: Option<PlanRunOptions<'_>>,
    pair_only_flag: bool,
    app_clip: bool,
) -> Result<(), String> {
    let profile = plan.profile.dir_name();
    let info = app.manifest_app_info();
    let min_ios = manifest.apple.min_ios.as_str();
    let pair_only = pair_only_flag || run_opts.is_some_and(|r| r.pair_only || r.pair_uri.is_some());
    let clip_cfg = manifest.apple.app_clip.as_ref().filter(|_| app_clip);
    let clip_merged = clip_cfg.map(|c| merge_app_clip_features(c, plan.feature_selection()));
    if pair_only {
        out.push_str("[1/3] App cdylib\n  skip --pair-only (no embedded iOS app cdylib)\n\n");
    } else if plan.static_link {
        let leaf_spec = if let (Some(clip), Some((ndf, feats))) = (clip_cfg, clip_merged.as_ref()) {
            app_clip_static_leaf_spec(
                app,
                sdk_root.path(),
                clip,
                plan.wire_enabled,
                *ndf,
                feats,
                plan.profile,
                IOS_SIM_RUST_TARGET,
                BTreeMap::new(),
            )
        } else {
            StaticLeafSpec::for_app(
                app,
                sdk_root.path(),
                plan.wire_enabled,
                plan.feature_selection(),
                plan.profile,
                Some(IOS_SIM_RUST_TARGET),
                BTreeMap::new(),
                false,
            )
        };
        let layout = static_leaf_layout(&leaf_spec);
        let leaf_cmd = static_leaf_artifact_spec(&leaf_spec, &layout).cargo_args().join(" ");
        out.push_str(&format!(
            "[1/3] Unified static runtime+app archive ({IOS_SIM_RUST_TARGET})\n  leaf {}\n  cmd  cargo {leaf_cmd}\n\n",
            layout.crate_dir.display(),
        ));
    } else if let Some(clip) = clip_cfg {
        let app_cmd = ios_sim_app_clip_cdylib_spec(
            app,
            clip,
            plan.profile,
            plan.feature_selection(),
            None,
            min_ios,
        )
        .cargo_args()
        .join(" ");
        out.push_str(&format!(
            "[1/3] App Clip cdylib ({IOS_SIM_RUST_TARGET})\n  cmd  cargo {app_cmd}\n\n"
        ));
    } else {
        let app_cmd =
            ios_sim_app_cdylib_spec(app, plan.profile, plan.feature_selection(), None, min_ios)
                .cargo_args()
                .join(" ");
        out.push_str(&format!(
            "[1/3] App cdylib ({IOS_SIM_RUST_TARGET})\n  cmd  cargo {app_cmd}\n\n"
        ));
    }

    let build_dir = ios_sim_host_cache_dir(
        &app.target_directory,
        plan.profile,
        plan.wire_enabled,
        plan.static_link,
        min_ios,
        &app.host_modules,
    );
    let rt_lib = if plan.static_link {
        let leaf_spec = if let (Some(clip), Some((ndf, feats))) = (clip_cfg, clip_merged.as_ref()) {
            app_clip_static_leaf_spec(
                app,
                sdk_root.path(),
                clip,
                plan.wire_enabled,
                *ndf,
                feats,
                plan.profile,
                IOS_SIM_RUST_TARGET,
                BTreeMap::new(),
            )
        } else {
            StaticLeafSpec::for_app(
                app,
                sdk_root.path(),
                plan.wire_enabled,
                plan.feature_selection(),
                plan.profile,
                Some(IOS_SIM_RUST_TARGET),
                BTreeMap::new(),
                false,
            )
        };
        static_leaf_expected_archive_path(&leaf_spec, &static_leaf_layout(&leaf_spec))
    } else if sdk_root.is_packaged_sdk() {
        sdk_root.path().join("lib").join(IOS_SIM_RUST_TARGET).join("libnv_runtime.a")
    } else {
        app.target_directory.join(IOS_SIM_RUST_TARGET).join(profile).join("libnv_runtime.a")
    };
    let cfg = ios_sim_cmake_configure_args(
        &sdk_root.path().join("hosts").join("ios-shell"),
        &build_dir,
        plan.profile,
        &app.host_modules,
        &rt_lib,
        plan.static_link,
        min_ios,
        true,
    );
    let bld = cmake_build_args(&build_dir, IOS_SIM_CMAKE_TARGET, plan.profile, false);
    if plan.static_link {
        out.push_str(&format!(
            "[2/3] iOS Simulator host shell (static app)\n  cache {}\n  cmd  cmake {}\n  cmd  cmake {}\n\n",
            build_dir.display(), cfg.join(" "), bld.join(" "),
        ));
    } else if sdk_root.is_packaged_sdk() {
        out.push_str(&format!(
            "[2/3] iOS Simulator host shell (packaged SDK prebuilt runtime)\n  prebuilt libnv_runtime.a ({IOS_SIM_RUST_TARGET})\n  cache {}\n  cmd  cmake {}\n  cmd  cmake {}\n\n",
            build_dir.display(), cfg.join(" "), bld.join(" "),
        ));
    } else {
        let rt_spec = ios_sim_runtime_spec(
            sdk_root.path(), &app.target_directory, plan.profile, plan.wire_enabled, None, min_ios,
        );
        out.push_str(&format!(
            "[2/3] iOS Simulator host shell\n  cmd  cargo {}\n  cache {}\n  cmd  cmake {}\n  cmd  cmake {}\n\n",
            rt_spec.cargo_args().join(" "), build_dir.display(), cfg.join(" "), bld.join(" "),
        ));
    }

    let exe = if app_clip {
        manifest.resolved_app_clip_executable(&info)
    } else {
        manifest.resolved_executable(&info)
    };
    let bundle_id = if app_clip {
        manifest.resolved_app_clip_id(&info)
    } else {
        manifest.resolved_id(&info)
    };
    let bundle = plan.out_dir.join(format!("{exe}.app"));
    let binary = bundle.join(&exe);
    out.push_str(&format!(
        "[3/3] iOS Simulator {} bundle\n  bundle    {}\n  bundle_id {bundle_id}\n  binary    {}\n",
        if app_clip { "App Clip .app" } else { ".app" },
        bundle.display(),
        binary.display(),
    ));
    let sim_dylib = (!pair_only && !plan.static_link).then(|| bundle.join("libnv_app.dylib"));
    if let Some(ref d) = sim_dylib {
        out.push_str(&format!("  dylib     {}\n", d.display()));
    }
    let sim_signing = resolve_apple_signing(
        manifest,
        &plan.signing,
        None,
        ApplePlatform::IosSim,
        plan.release,
        &app.manifest_dir,
        &OsEnv,
    )?;
    append_apple_signing_plan(
        out,
        &sim_signing,
        &bundle,
        &bundle_id,
        sim_dylib.as_deref(),
        manifest.emit_ios_entitlements_plist_with_team(sim_signing.team_id.as_deref()).is_some(),
    );

    if let Some(run) = run_opts {
        let dev = run.device.unwrap_or("<auto-booted-or-newest-iPhone>");
        let extra = if run.shell_args.is_empty() {
            String::new()
        } else {
            format!(" {}", run.shell_args.join(" "))
        };
        let env_prefix = match run.pair_uri {
            Some(uri) => format!("SIMCTL_CHILD_NV_PAIR_CONNECT={uri} "),
            None => String::new(),
        };
        out.push_str(&format!(
            "\n[run]\n  device   {dev} (headless={})\n  cmd  xcrun simctl install {dev} {}\n  cmd  {env_prefix}xcrun simctl launch {dev} {bundle_id}{extra}\n",
            run.headless,
            bundle.display(),
        ));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn format_android_plan(
    out: &mut String,
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
    profile: &str,
    run_opts: Option<PlanRunOptions<'_>>,
    pair_only_flag: bool,
) -> Result<(), String> {
    let info = app.manifest_app_info();
    let app_id = manifest
        .resolved_android_id(&info)
        .unwrap_or_else(|_| manifest.resolved_id(&info));
    let shell = match plan.shell {
        Some(HostShell::Compose) => AndroidShell::Compose,
        _ => AndroidShell::View,
    };
    let min_sdk = manifest.android.min_sdk;
    let target_sdk = manifest.android.target_sdk;
    let pair_only = pair_only_flag || run_opts.is_some_and(|r| r.pair_only || r.pair_uri.is_some());
    let static_app = plan.static_link && !pair_only;
    let rt_cmd = if static_app {
        let leaf_spec = StaticLeafSpec::for_app(
            app,
            sdk_root.path(),
            plan.wire_enabled,
            plan.feature_selection(),
            plan.profile,
            Some(ANDROID_RUST_TARGET),
            BTreeMap::new(),
            false,
        );
        static_leaf_artifact_spec(&leaf_spec, &static_leaf_layout(&leaf_spec))
            .cargo_args()
            .join(" ")
    } else {
        android_runtime_spec(
            sdk_root.path(),
            &app.target_directory,
            plan.profile,
            plan.wire_enabled,
            BTreeMap::new(),
        )
        .cargo_args()
        .join(" ")
    };
    let img_cmd = android_image_cabi_spec_for_target(
        sdk_root.path(),
        &app.target_directory,
        ANDROID_RUST_TARGET,
        plan.profile,
        BTreeMap::new(),
    )
    .cargo_args_with_rustc(&android_image_cabi_rustc_args())
    .join(" ");
    let app_line = if pair_only {
        "skip --pair-only (no embedded Android app cdylib)".to_owned()
    } else if static_app {
        "skip static link (app embedded in unified libnv_android_shell.so)".to_owned()
    } else {
        format!(
            "cmd   cargo {}",
            android_app_cdylib_spec(app, plan.profile, plan.feature_selection(), BTreeMap::new())
                .cargo_args()
                .join(" ")
        )
    };
    let cache_dir = android_shell_cache_dir(
        &app.target_directory,
        min_sdk,
        plan.profile,
        plan.wire_enabled,
        static_app,
        &app.host_modules,
    );
    let rt_lib = if static_app {
        let leaf_spec = StaticLeafSpec::for_app(
            app,
            sdk_root.path(),
            plan.wire_enabled,
            plan.feature_selection(),
            plan.profile,
            Some(ANDROID_RUST_TARGET),
            BTreeMap::new(),
            false,
        );
        static_leaf_expected_archive_path(&leaf_spec, &static_leaf_layout(&leaf_spec))
    } else {
        app.target_directory.join(ANDROID_RUST_TARGET).join(profile).join("libnv_runtime.a")
    };
    let img_lib = app.target_directory.join(ANDROID_RUST_TARGET).join(profile).join("libnativeview_image.so");
    let cfg = android_cmake_configure_args(
        &sdk_root.path().join(ANDROID_JNI_CMAKE_DIR),
        &cache_dir,
        Path::new("<ndk>/build/cmake/android.toolchain.cmake"),
        min_sdk,
        plan.profile,
        &app.host_modules,
        &rt_lib,
        static_app,
        &img_lib,
        &NinjaLocation::OnPath,
    );
    let apk_path = android_apk_output_path(&plan.out_dir, &app.lib_name, plan.release);

    if sdk_root.is_packaged_sdk() {
        out.push_str(&format!(
            "[1/3] Native arm64-v8a libraries ({ANDROID_RUST_TARGET}, min_sdk={min_sdk}, packaged SDK prebuilt)\n\
             \x20 abi      prebuilt SDK headers (read-only)\n\
             \x20 prebuilt libnv_android_shell.so + libnativeview_image.so (runtime[\"android-all\"])\n\
             \x20 {app_line}\n\n",
        ));
    } else {
        out.push_str(&format!(
            "[1/3] Native arm64-v8a libraries ({ANDROID_RUST_TARGET}, min_sdk={min_sdk})\n\
             \x20 abi   cargo xtask codegen abi (workspace checkout)\n\
             \x20 cmd   cargo {rt_cmd}\n\
             \x20 cmd   cargo {img_cmd}\n\
             \x20 {app_line}\n\
             \x20 cache {}\n\
             \x20 cmd   cmake {}\n\
             \x20 cmd   cmake --build {} --target nv_android_shell --parallel\n\n",
            cache_dir.display(),
            cfg.join(" "),
            cache_dir.display(),
        ));
    }

    match shell {
        AndroidShell::View => {
            let ks = android_debug_keystore(&app.target_directory);
            let libs = if pair_only || static_app {
                "lib/arm64-v8a/{libnv_android_shell.so,libnativeview_image.so,libc++_shared.so}"
            } else {
                "lib/arm64-v8a/{libnv_android_shell.so,libnativeview_image.so,libnv_app.so,libc++_shared.so}"
            };
            out.push_str(&format!(
                "[2/3] Android View host Java + DEX (HotSpot JDK)\n\
                 \x20 cmd   javac --release 11 -Xlint:all -Werror -cp <android.jar> <host-java,backends/android,canvas,image,linking,media-fit,svg,android-app>\n\
                 \x20 cmd   d8 --min-api {min_sdk} --lib <android.jar> <classes>\n\n\
                 [3/3] Signed zero-Gradle APK\n\
                 \x20 cmd   aapt2 link --min-sdk-version {min_sdk} --target-sdk-version {target_sdk}\n\
                 \x20 libs  {libs} (uncompressed)\n\
                 \x20 ks    {}\n\
                 \x20 apk   {}\n\
                 \x20 id    {app_id}\n",
                ks.display(),
                apk_path.display(),
            ));
            append_android_signing_plan(
                out,
                manifest,
                &plan.signing,
                &ks,
                &apk_path,
                plan.release,
                &app.manifest_dir,
                &OsEnv,
            )?;
        }
        AndroidShell::Compose => {
            let ks = android_debug_keystore(&app.target_directory);
            let proj = compose_project_dir(&app.target_directory, &app.lib_name);
            let gradlew = sdk_root.path().join("packages/backends/compose/gradlew");
            let task = if plan.release { "assembleRelease" } else { "assembleDebug" };
            let has_camera = app.host_modules.iter().any(|m| m == "camera");
            let deps = if has_camera {
                "io.github.nativeview:nativeview-standard-android, io.github.nativeview:camera"
            } else {
                "io.github.nativeview:nativeview-standard-android"
            };
            let libs = if pair_only || static_app {
                "src/main/jniLibs/arm64-v8a/{libnv_android_shell.so,libc++_shared.so}"
            } else {
                "src/main/jniLibs/arm64-v8a/{libnv_android_shell.so,libnv_app.so,libc++_shared.so}"
            };
            out.push_str(&format!(
                "[2/3] Synthesize cached Android Compose project\n\
                 \x20 dir   {}\n\
                 \x20 deps  {deps}\n\
                 \x20 libs  {libs}\n\n\
                 [3/3] Assemble Compose APK (HotSpot JDK 17–23)\n\
                 \x20 cmd   {} -p {} {task} --no-daemon\n\
                 \x20 apk   {}\n\
                 \x20 id    {app_id}\n",
                proj.display(),
                gradlew.display(),
                proj.display(),
                apk_path.display(),
            ));
            append_android_signing_plan(
                out,
                manifest,
                &plan.signing,
                &ks,
                &apk_path,
                plan.release,
                &app.manifest_dir,
                &OsEnv,
            )?;
        }
    }

    if let Some(run) = run_opts {
        let serial = run.device.unwrap_or("<first-online-adb-device>");
        let component = android_launch_component(&app_id, shell);
        let reverse_line = run
            .pair_uri
            .and_then(extract_pair_ws_port)
            .map(|p| format!("  cmd  adb -s {serial} reverse tcp:{p} tcp:{p}\n"))
            .unwrap_or_default();
        let am_cmd = android_am_start_args(serial, &component, run.pair_uri).join(" ");
        out.push_str(&format!(
            "\n[run]\n  cmd  adb -s {serial} install -r {}\n{reverse_line}  cmd  adb {am_cmd}\n",
            apk_path.display(),
        ));
    }
    Ok(())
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
    if plan.static_link {
        let leaf_spec = StaticLeafSpec::for_app(
            app,
            sdk_root.path(),
            plan.wire_enabled,
            plan.feature_selection(),
            plan.profile,
            None,
            BTreeMap::new(),
            is_win,
        );
        let layout = static_leaf_layout(&leaf_spec);
        let leaf_cmd = static_leaf_artifact_spec(&leaf_spec, &layout).cargo_args().join(" ");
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
        let build_dir = host_cache_dir(
            &app.target_directory,
            shell,
            plan.profile,
            plan.wire_enabled,
            plan.static_link,
            &app.host_modules,
        );
        let rt_lib = if plan.static_link {
            if shell == HostShell::Windows {
                let a11y_spec =
                    prebuild_win_a11y_spec(sdk_root.path(), &app.target_directory, plan.profile);
                out.push_str(&format!("  cmd  cargo {}\n", a11y_spec.cargo_args().join(" ")));
            }
            let leaf_spec = StaticLeafSpec::for_app(
                app,
                sdk_root.path(),
                plan.wire_enabled,
                plan.feature_selection(),
                plan.profile,
                None,
                BTreeMap::new(),
                is_win,
            );
            static_leaf_expected_archive_path(&leaf_spec, &static_leaf_layout(&leaf_spec))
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
            plan.static_link,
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
                    plan.out_dir.join("Package.appxmanifest").display()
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
