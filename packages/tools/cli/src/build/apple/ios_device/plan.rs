//! Deterministic `--dry-run` plan formatter for physical iPhone (`--target ios`) builds.

use std::collections::BTreeMap;

use nativeview_cli::manifest::NvManifest;

use super::super::clip::{
    app_clip_has_distinct_rust_config, app_clip_static_leaf_spec, merge_app_clip_features,
};
use super::super::ios_bundle::ios_runtime_staticlib_spec;
use super::config::IosExportMethod;
use super::host::{
    ios_device_app_cdylib_spec, ios_device_app_clip_cdylib_spec, ios_device_app_clip_rustc_args,
    ios_static_host_cache_dir, ios_static_host_cmake_configure_args, IOS_STATIC_HOST_CMAKE_TARGET,
    NV_APP_FRAMEWORK_NAME,
};
use super::IosDeviceBuildOptions;
use crate::build::export_pkg::native_libs::{ios_dynamic_framework_rustc_args, IOS_DEVICE_RUST_TARGET};
use crate::build::host_cache::cmake_build_args;
use crate::build::options::PlanRunOptions;
use crate::build::pipeline::ResolvedBuildPlan;
use crate::build::static_leaf::{
    static_leaf_artifact_spec, static_leaf_expected_archive_path, static_leaf_layout,
    StaticLeafSpec,
};
use crate::cargo_env::{AppContext, NvSdkRoot};

/// Formats the deterministic `--dry-run` plan for `--target ios`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn format_ios_device_plan(
    out: &mut String,
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
    profile: &str,
    run_opts: Option<PlanRunOptions<'_>>,
    ios_opts: &IosDeviceBuildOptions,
) {
    let info = app.manifest_app_info();
    let min_ios = manifest.apple.min_ios.as_str();
    let pair_only = ios_opts.pair_only || run_opts.is_some_and(|r| r.pair_only || r.pair_uri.is_some());
    let effective_upload = ios_opts.upload || ios_opts.submit;
    let effective_archive = ios_opts.archive || ios_opts.export_method.is_some() || effective_upload;
    let effective_export_method = if effective_upload {
        Some(IosExportMethod::AppStoreConnect)
    } else {
        ios_opts.export_method
    };
    let total_steps = if ios_opts.submit {
        6
    } else if effective_export_method.is_some() {
        5
    } else {
        4
    };

    let clip_profile = plan.clip_profile.unwrap_or(plan.profile);
    let clip_merged = manifest
        .apple
        .app_clip
        .as_ref()
        .map(|c| merge_app_clip_features(c, plan.feature_selection()));
    let clip_distinct_fw = manifest.apple.app_clip.as_ref().is_some_and(|c| {
        app_clip_has_distinct_rust_config(c, plan.feature_selection())
            || clip_profile != plan.profile
    });

    let static_leaf = (!pair_only && plan.static_link).then(|| {
        let spec = StaticLeafSpec::for_app(
            app,
            sdk_root.path(),
            plan.wire_enabled,
            plan.feature_selection(),
            plan.profile,
            Some(IOS_DEVICE_RUST_TARGET),
            BTreeMap::new(),
            false,
        );
        let layout = static_leaf_layout(&spec);
        (spec, layout)
    });
    let clip_static_leaf = if !pair_only
        && plan.static_link
        && clip_distinct_fw
        && let (Some(clip), Some((clip_ndf, clip_feats))) =
            (manifest.apple.app_clip.as_ref(), clip_merged.as_ref())
    {
        let spec = app_clip_static_leaf_spec(
            app,
            plan.clip_crate.as_ref(),
            sdk_root.path(),
            clip,
            plan.wire_enabled,
            *clip_ndf,
            clip_feats,
            clip_profile,
            IOS_DEVICE_RUST_TARGET,
            BTreeMap::new(),
        );
        let layout = static_leaf_layout(&spec);
        Some((spec, layout))
    } else {
        None
    };

    if pair_only {
        out.push_str(&format!("[1/{total_steps}] App framework\n  skip --pair-only (no embedded NvApp.framework)\n\n"));
    } else if let Some((ref leaf_spec, ref layout)) = static_leaf {
        let leaf_cmd = static_leaf_artifact_spec(leaf_spec, layout).cargo_args().join(" ");
        out.push_str(&format!(
            "[1/{total_steps}] Unified static runtime+app archive ({IOS_DEVICE_RUST_TARGET}, no NvApp.framework)\n  leaf {}\n  cmd  cargo {leaf_cmd}\n",
            layout.crate_dir.display(),
        ));
        if let Some((ref clip_spec, ref clip_layout)) = clip_static_leaf {
            let clip_cmd = static_leaf_artifact_spec(clip_spec, clip_layout).cargo_args().join(" ");
            out.push_str(&format!(
                "  clip_leaf {}\n  clip_cmd  cargo {clip_cmd}\n",
                clip_layout.crate_dir.display(),
            ));
        }
        out.push('\n');
    } else {
        let rustc = ios_dynamic_framework_rustc_args(NV_APP_FRAMEWORK_NAME, plan.release);
        let app_cmd =
            ios_device_app_cdylib_spec(app, plan.profile, plan.feature_selection(), None, min_ios)
                .cargo_args_with_rustc(&rustc)
                .join(" ");
        out.push_str(&format!(
            "[1/{total_steps}] App framework ({IOS_DEVICE_RUST_TARGET} -> Frameworks/{NV_APP_FRAMEWORK_NAME}.framework)\n  cmd  cargo {app_cmd}\n"
        ));
        if clip_distinct_fw && let Some(clip) = manifest.apple.app_clip.as_ref() {
            let clip_rustc = if clip_profile.is_size_opt() {
                ios_dynamic_framework_rustc_args(NV_APP_FRAMEWORK_NAME, plan.release)
            } else {
                ios_device_app_clip_rustc_args(NV_APP_FRAMEWORK_NAME, clip, plan.release)
            };
            let clip_cmd = ios_device_app_clip_cdylib_spec(
                app,
                plan.clip_crate.as_ref(),
                clip,
                clip_profile,
                plan.feature_selection(),
                None,
                min_ios,
            )
            .cargo_args_with_rustc(&clip_rustc)
            .join(" ");
            out.push_str(&format!("  clip_cmd  cargo {clip_cmd}\n"));
        }
        out.push('\n');
    }

    let static_app_key = static_leaf.as_ref().map(|(_, layout)| layout.cache_key.as_str());
    let build_dir = ios_static_host_cache_dir(
        &app.target_directory,
        "iphoneos",
        plan.profile,
        plan.wire_enabled,
        static_app_key,
        min_ios,
        &app.host_modules,
    );
    let rt_lib = if let Some((ref leaf_spec, ref layout)) = static_leaf {
        static_leaf_expected_archive_path(leaf_spec, layout)
    } else if sdk_root.is_packaged_sdk() {
        sdk_root.path().join("NvRuntime.xcframework/ios-arm64/libnv_runtime.a")
    } else {
        app.target_directory
            .join(IOS_DEVICE_RUST_TARGET)
            .join(profile)
            .join("libnv_runtime.a")
    };
    let cfg = ios_static_host_cmake_configure_args(
        &sdk_root.path().join("hosts").join("ios-shell"),
        &build_dir,
        "iphoneos",
        plan.profile,
        &app.host_modules,
        &rt_lib,
        static_app_key.is_some(),
        min_ios,
        true,
    );
    let bld = cmake_build_args(&build_dir, IOS_STATIC_HOST_CMAKE_TARGET, plan.profile, false);
    if static_app_key.is_some() {
        out.push_str(&format!(
            "[2/{total_steps}] Physical iOS static host archive (static app)\n  cache {}\n  cmd  cmake {}\n  cmd  cmake {}\n  merge xcrun libtool -static -o {}/libnv_ios_host.a <manifest libs>\n",
            build_dir.display(),
            cfg.join(" "),
            bld.join(" "),
            build_dir.display(),
        ));
    } else if sdk_root.is_packaged_sdk() {
        out.push_str(&format!(
            "[2/{total_steps}] Physical iOS static host archive (packaged SDK prebuilt runtime)\n  cache {}\n  cmd  cmake {}\n  cmd  cmake {}\n  merge xcrun libtool -static -o {}/libnv_ios_host.a <manifest libs>\n",
            build_dir.display(),
            cfg.join(" "),
            bld.join(" "),
            build_dir.display(),
        ));
    } else {
        let rt_spec = ios_runtime_staticlib_spec(
            sdk_root.path(),
            &app.target_directory,
            IOS_DEVICE_RUST_TARGET,
            plan.profile,
            plan.wire_enabled,
            None,
            min_ios,
        );
        out.push_str(&format!(
            "[2/{total_steps}] Physical iOS static host archive\n  cmd  cargo {}\n  cache {}\n  cmd  cmake {}\n  cmd  cmake {}\n  merge xcrun libtool -static -o {}/libnv_ios_host.a <manifest libs>\n",
            rt_spec.cargo_args().join(" "),
            build_dir.display(),
            cfg.join(" "),
            bld.join(" "),
            build_dir.display(),
        ));
    }

    let clip_mods: &[String] = plan
        .clip_crate
        .as_ref()
        .map(|cc| cc.host_modules.as_slice())
        .or_else(|| manifest.apple.app_clip.as_ref().and_then(|c| c.modules.as_deref()))
        .unwrap_or(&app.host_modules);
    let clip_needs_distinct_host = manifest.apple.app_clip.is_some()
        && (clip_mods != app.host_modules.as_slice()
            || clip_static_leaf.is_some()
            || clip_profile != plan.profile);
    if clip_needs_distinct_host {
        let eff_clip_leaf = clip_static_leaf.as_ref().or(static_leaf.as_ref());
        let eff_clip_key = eff_clip_leaf.map(|(_, layout)| layout.cache_key.as_str());
        let clip_build_dir = ios_static_host_cache_dir(
            &app.target_directory,
            "iphoneos",
            clip_profile,
            plan.wire_enabled,
            eff_clip_key,
            min_ios,
            clip_mods,
        );
        let clip_rt_lib = if let Some((leaf_spec, layout)) = eff_clip_leaf {
            static_leaf_expected_archive_path(leaf_spec, layout)
        } else if sdk_root.is_packaged_sdk() {
            sdk_root.path().join("NvRuntime.xcframework/ios-arm64/libnv_runtime.a")
        } else {
            app.target_directory
                .join(IOS_DEVICE_RUST_TARGET)
                .join(clip_profile.dir_name())
                .join("libnv_runtime.a")
        };
        let clip_cfg = ios_static_host_cmake_configure_args(
            &sdk_root.path().join("hosts").join("ios-shell"),
            &clip_build_dir,
            "iphoneos",
            clip_profile,
            clip_mods,
            &clip_rt_lib,
            eff_clip_key.is_some(),
            min_ios,
            true,
        );
        let clip_bld =
            cmake_build_args(&clip_build_dir, IOS_STATIC_HOST_CMAKE_TARGET, clip_profile, false);
        out.push_str(&format!(
            "  clip_cache {}\n  clip_cmd   cmake {}\n  clip_cmd   cmake {}\n  clip_merge xcrun libtool -static -o {}/libnv_ios_clip_host.a <manifest libs>\n",
            clip_build_dir.display(),
            clip_cfg.join(" "),
            clip_bld.join(" "),
            clip_build_dir.display(),
        ));
    }
    out.push('\n');

    let exe = manifest.resolved_executable(&info);
    let scheme_name = if ios_opts.app_clip && manifest.apple.app_clip.is_some() {
        manifest.resolved_app_clip_executable(&info)
    } else {
        exe.clone()
    };
    let parent_bundle_id = manifest.resolved_id(&info);
    let bundle_id = if ios_opts.app_clip && manifest.apple.app_clip.is_some() {
        manifest.resolved_app_clip_id(&info)
    } else {
        parent_bundle_id.clone()
    };
    let xcodeproj = plan.out_dir.join(format!("{exe}.xcodeproj"));
    let team_display = ios_opts
        .team_id
        .as_deref()
        .or(manifest.signing.apple.team_id.as_deref())
        .or(manifest.apple.team_id.as_deref())
        .unwrap_or("<auto-detect-from-keychain>");
    let config = if plan.release { "Release" } else { "Debug" };
    let app_bundle = plan
        .out_dir
        .join("DerivedData/Build/Products")
        .join(format!("{config}-iphoneos"))
        .join(format!("{scheme_name}.app"));
    let asc_flags = match &ios_opts.asc_auth {
        Some(auth) => format!(
            " -authenticationKeyPath {} -authenticationKeyID {} -authenticationKeyIssuerID {}",
            auth.key_path.display(),
            auth.key_id,
            auth.issuer_id,
        ),
        None => String::new(),
    };
    out.push_str(&format!(
        "[3/{total_steps}] Xcode project\n  xcodeproj {}\n  bundle_id {bundle_id}\n  team_id   {team_display}\n",
        xcodeproj.display(),
    ));
    if let Some(bn) = ios_opts.build_number.as_deref() {
        out.push_str(&format!("  build_num {bn}\n"));
    }
    if !pair_only && !plan.static_link {
        out.push_str(&format!(
            "  framework {}/Frameworks/{NV_APP_FRAMEWORK_NAME}.framework\n",
            plan.out_dir.display()
        ));
    }
    if ios_opts.xcode_only {
        out.push_str(&format!(
            "\n[4/{total_steps}] xcodebuild\n  skip --xcode-only (open .xcodeproj in Xcode to sign & run)\n"
        ));
    } else if effective_archive {
        let archive_path = plan.out_dir.join(format!("{scheme_name}.xcarchive"));
        let skip_install_flag = if ios_opts.app_clip { " SKIP_INSTALL=NO" } else { "" };
        out.push_str(&format!(
            "\n[4/{total_steps}] xcodebuild archive (Automatic Signing)\n  cmd  xcodebuild -project {} -scheme {scheme_name} -configuration {config} -sdk iphoneos -destination generic/platform=iOS -derivedDataPath {}/DerivedData -archivePath {} -allowProvisioningUpdates{asc_flags}{skip_install_flag} DEVELOPMENT_TEAM={team_display} NV_SKIP_CARGO_PHASE=1 archive\n  archive   {}\n",
            xcodeproj.display(),
            plan.out_dir.display(),
            archive_path.display(),
            archive_path.display(),
        ));
        if let Some(method) = effective_export_method {
            let export_plist = plan.out_dir.join("ExportOptions.plist");
            let internal_tag = if method == IosExportMethod::AppStoreConnect
                && manifest.resolved_testflight_internal_only()
            {
                ", testFlightInternalTestingOnly=true"
            } else {
                ""
            };
            if effective_upload {
                out.push_str(&format!(
                    "\n[5/{total_steps}] xcodebuild -exportArchive (upload -> App Store Connect)\n  plist     {} (method={}, destination=upload{internal_tag})\n  cmd  xcodebuild -exportArchive -archivePath {} -exportOptionsPlist {} -allowProvisioningUpdates{asc_flags}\n",
                    export_plist.display(),
                    method.as_str(),
                    archive_path.display(),
                    export_plist.display(),
                ));
            } else {
                let export_dir = plan.out_dir.join("export");
                out.push_str(&format!(
                    "\n[5/{total_steps}] xcodebuild -exportArchive (method={})\n  plist     {} (method={}, destination=export{internal_tag})\n  cmd  xcodebuild -exportArchive -archivePath {} -exportOptionsPlist {} -exportPath {} -allowProvisioningUpdates{asc_flags}\n  export    {}\n",
                    method.as_str(),
                    export_plist.display(),
                    method.as_str(),
                    archive_path.display(),
                    export_plist.display(),
                    export_dir.display(),
                    export_dir.display(),
                ));
            }
            if ios_opts.submit {
                let eff_build_num = ios_opts
                    .build_number
                    .as_deref()
                    .unwrap_or(&info.package_version);
                let app_ref = manifest
                    .apple
                    .app_store_id
                    .as_deref()
                    .unwrap_or(&parent_bundle_id);
                out.push_str(&format!(
                    "\n[6/{total_steps}] App Store Connect API review submission\n  app       {app_ref} (version={}, build={eff_build_num})\n  steps     poll build VALID -> find/create appStoreVersion -> attach build -> submit reviewSubmission\n",
                    info.package_version,
                ));
            }
        }
    } else {
        out.push_str(&format!(
            "\n[4/{total_steps}] xcodebuild (Automatic Signing)\n  cmd  xcodebuild -project {} -scheme {scheme_name} -configuration {config} -sdk iphoneos -destination generic/platform=iOS -derivedDataPath {}/DerivedData -allowProvisioningUpdates{asc_flags} DEVELOPMENT_TEAM={team_display} NV_SKIP_CARGO_PHASE=1 build\n  bundle    {}\n",
            xcodeproj.display(),
            plan.out_dir.display(),
            app_bundle.display(),
        ));
    }
    if let Some(run) = run_opts {
        let dev = run.device.unwrap_or("<auto-connected-iPhone>");
        let env_arg = match run.pair_uri {
            Some(uri) => format!(" --environment-variables '{{\"NV_PAIR_CONNECT\":\"{uri}\"}}'"),
            None => String::new(),
        };
        let extra = if run.shell_args.is_empty() {
            String::new()
        } else {
            format!(" -- {}", run.shell_args.join(" "))
        };
        out.push_str(&format!(
            "\n[run]\n  device   {dev}\n  cmd  xcrun devicectl device install app --device {dev} {}\n  cmd  xcrun devicectl device process launch --terminate-existing --device {dev}{env_arg} {bundle_id}{extra}\n",
            app_bundle.display(),
        ));
    }
}
