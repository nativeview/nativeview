//! Mobile (`ios-sim` and `android`) `--dry-run` plan formatters.

use std::collections::BTreeMap;
use std::path::Path;

use nativeview_cli::manifest::{AndroidShell, NvManifest};

use crate::build::android::apksim::{apksim_launch_args_with_route, APKSIM_ENV_VAR};
use crate::build::android::bundle::{
    android_apk_output_path_for_signing, android_app_cdylib_spec, android_cmake_configure_args,
    android_compose_gradle_task, android_debug_keystore, android_image_cabi_rustc_args,
    android_image_cabi_spec_for_target, android_runtime_spec, android_shell_cache_dir,
    ANDROID_JNI_CMAKE_DIR, ANDROID_RUST_TARGET,
};
use crate::build::android::compose::compose_project_dir;
use crate::build::android::run::{
    android_am_start_args, android_launch_component, extract_pair_ws_port,
};
use crate::build::android::tools::NinjaLocation;
use crate::build::apple::clip::{app_clip_static_leaf_spec, merge_app_clip_features};
use crate::build::apple::ios_bundle::{
    ios_sim_app_cdylib_spec, ios_sim_app_clip_cdylib_spec, ios_sim_cmake_configure_args,
    ios_sim_host_cache_dir, ios_sim_runtime_spec, IOS_SIM_CMAKE_TARGET, IOS_SIM_RUST_TARGET,
};
use crate::build::host_cache::{cmake_build_args, HostShell};
use crate::build::options::PlanRunOptions;
use crate::build::pipeline::{BuildTarget, ResolvedBuildPlan};
use crate::build::signing::android::resolve_android_signing;
use crate::build::signing::apple::{resolve_apple_signing, ApplePlatform};
use crate::build::signing::plan::{append_android_signing_plan, append_apple_signing_plan};
use crate::build::signing::OsEnv;
use crate::build::static_leaf::{
    static_leaf_artifact_spec, static_leaf_expected_archive_path, static_leaf_layout,
    StaticLeafSpec,
};
use crate::cargo_env::{AppContext, NvSdkRoot};

#[allow(clippy::too_many_arguments)]
pub(super) fn format_ios_sim_plan(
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
    let static_leaf = (!pair_only && plan.static_link).then(|| {
        let spec = if let (Some(clip), Some((ndf, feats))) = (clip_cfg, clip_merged.as_ref()) {
            app_clip_static_leaf_spec(
                app,
                plan.clip_crate.as_ref(),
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
        let layout = static_leaf_layout(&spec);
        (spec, layout)
    });

    if pair_only {
        out.push_str("[1/3] App cdylib\n  skip --pair-only (no embedded iOS app cdylib)\n\n");
    } else if let Some((ref leaf_spec, ref layout)) = static_leaf {
        let leaf_cmd = static_leaf_artifact_spec(leaf_spec, layout).cargo_args().join(" ");
        out.push_str(&format!(
            "[1/3] Unified static runtime+app archive ({IOS_SIM_RUST_TARGET})\n  leaf {}\n  cmd  cargo {leaf_cmd}\n\n",
            layout.crate_dir.display(),
        ));
    } else if let Some(clip) = clip_cfg {
        let app_cmd = ios_sim_app_clip_cdylib_spec(
            app,
            plan.clip_crate.as_ref(),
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

    let static_app_key = static_leaf.as_ref().map(|(_, l)| l.cache_key.as_str());
    let build_dir = ios_sim_host_cache_dir(
        &app.target_directory,
        plan.profile,
        plan.wire_enabled,
        static_app_key,
        min_ios,
        &app.host_modules,
    );
    let rt_lib = if let Some((ref leaf_spec, ref layout)) = static_leaf {
        static_leaf_expected_archive_path(leaf_spec, layout)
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
        static_app_key.is_some(),
        min_ios,
        true,
    );
    let bld = cmake_build_args(&build_dir, IOS_SIM_CMAKE_TARGET, plan.profile, false);
    if static_app_key.is_some() {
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
pub(super) fn format_android_plan(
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
    let static_leaf = (plan.static_link && !pair_only).then(|| {
        let spec = StaticLeafSpec::for_app(
            app,
            sdk_root.path(),
            plan.wire_enabled,
            plan.feature_selection(),
            plan.profile,
            Some(ANDROID_RUST_TARGET),
            BTreeMap::new(),
            false,
        );
        let layout = static_leaf_layout(&spec);
        (spec, layout)
    });
    let static_app_key = static_leaf.as_ref().map(|(_, l)| l.cache_key.as_str());
    let rt_cmd = if let Some((ref leaf_spec, ref layout)) = static_leaf {
        static_leaf_artifact_spec(leaf_spec, layout).cargo_args().join(" ")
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
    } else if static_app_key.is_some() {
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
        static_app_key,
        &app.host_modules,
    );
    let rt_lib = if let Some((ref leaf_spec, ref layout)) = static_leaf {
        static_leaf_expected_archive_path(leaf_spec, layout)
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
        static_app_key.is_some(),
        &img_lib,
        &NinjaLocation::OnPath,
    );
    let ks = android_debug_keystore(&app.target_directory);
    let signing = resolve_android_signing(
        manifest,
        &plan.signing,
        ks.clone(),
        plan.release,
        &app.manifest_dir,
        &OsEnv,
    )?;
    let apk_path =
        android_apk_output_path_for_signing(&plan.out_dir, &app.lib_name, plan.release, &signing);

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
            let libs = if pair_only || static_app_key.is_some() {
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
                out, manifest, &plan.signing, &ks, &apk_path, plan.release, &app.manifest_dir, &OsEnv,
            )?;
        }
        AndroidShell::Compose => {
            let proj = compose_project_dir(&app.target_directory, &app.lib_name);
            let gradlew = sdk_root.path().join("packages/backends/compose/gradlew");
            let (task, _) = android_compose_gradle_task(plan.release, &signing);
            let has_camera = app.host_modules.iter().any(|m| m == "camera");
            let deps = if has_camera {
                "io.github.nativeview:nativeview-standard-android, io.github.nativeview:camera"
            } else {
                "io.github.nativeview:nativeview-standard-android"
            };
            let libs = if pair_only || static_app_key.is_some() {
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
                out, manifest, &plan.signing, &ks, &apk_path, plan.release, &app.manifest_dir, &OsEnv,
            )?;
        }
    }

    if let Some(run) = run_opts {
        if plan.target == BuildTarget::AndroidSim {
            let args = apksim_launch_args_with_route(
                &apk_path,
                run.device,
                run.headless,
                run.pair_uri,
                run.route,
                run.shell_args,
            )
            .join(" ");
            out.push_str(&format!("\n[run]\n  cmd  {APKSIM_ENV_VAR}=1 android {args}\n"));
        } else {
            let serial = run.device.unwrap_or("<first-online-adb-device>");
            let component = android_launch_component(&app_id, shell);
            let reverse_line = run
                .pair_uri
                .and_then(extract_pair_ws_port)
                .map(|p| format!("  cmd  adb -s {serial} reverse tcp:{p} tcp:{p}\n"))
                .unwrap_or_default();
            let am_cmd =
                android_am_start_args(serial, &component, run.pair_uri, run.route).join(" ");
            out.push_str(&format!(
                "\n[run]\n  cmd  adb -s {serial} install -r {}\n{reverse_line}  cmd  adb {am_cmd}\n",
                apk_path.display(),
            ));
        }
    }
    Ok(())
}
