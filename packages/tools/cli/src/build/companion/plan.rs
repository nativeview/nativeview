//! Deterministic `--dry-run` build plan formatter for `nv build --companion`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use nativeview_cli::manifest::{EntitlementValue, NvManifest, WindowsArch};

use super::android::companion_android_lib_rustc_args;
use super::commands::{
    build_appimagetool_command, build_makeappx_command, linux_appimage_path,
    resolve_ios_companion_mode, windows_msix_path, windows_portable_zip_path,
    IosCompanionPackageMode,
};
use crate::build::package::android::{
    android_package_aab_path_for, android_package_apk_path_for, resolve_gradle_package_tasks,
};
use crate::build::package::PackageFormat;
use crate::build::apple::macos_dmg::{
    build_macos_dmg_convert_command, build_macos_dmg_create_command, resolved_dmg_volume_name,
    should_enable_dmg_auto_install,
};
use crate::build::package::ios::{
    build_ios_archive_command, build_ios_export_archive_command, build_ios_sim_zip_command,
    ios_ipa_path, ios_sim_zip_path,
};
use crate::build::package::macos::{macos_arch_label, macos_dmg_path};
use super::{
    android_abi_rust_triple, companion_android_lib_spec, companion_cmake_configure_args,
    companion_host_cache_dir, companion_ios_runtime_spec, companion_ios_sim_cache_dir,
    companion_ios_sim_cmake_configure_args, companion_ios_static_cache_dir,
    companion_ios_static_cmake_configure_args, companion_runtime_spec,
    COMPANION_ANDROID_LIB_FILE, COMPANION_RUNTIME_PACKAGE,
};
use crate::build::android::bundle::{
    android_debug_keystore, android_image_cabi_rustc_args, android_image_cabi_spec_for_target,
};
use crate::build::android::compose::compose_project_dir;
use crate::build::apple::ios_bundle::{IOS_SIM_CMAKE_TARGET, IOS_SIM_RUST_TARGET};
use crate::build::apple::ios_device::IOS_STATIC_HOST_CMAKE_TARGET;
use crate::build::export_pkg::native_libs::IOS_DEVICE_RUST_TARGET;
use crate::build::host_cache::{
    cmake_build_args, modules_cache_key, prebuild_win_a11y_spec, HostShell,
};
use crate::build::signing::android::{resolve_android_signing, ResolvedAndroidSigning};
use crate::build::signing::apple::{resolve_apple_signing, ApplePlatform, ResolvedAppleMode};
use crate::build::signing::linux::{resolve_linux_signing, ResolvedLinuxSigning};
use crate::build::signing::plan::{
    append_android_signing_plan, append_apple_signing_plan, append_linux_signing_plan,
    append_windows_signing_plan,
};
use crate::build::signing::windows::{resolve_windows_signing, ResolvedWindowsSigning};
use crate::build::signing::{EnvLookup, OsEnv};
use crate::build::target::{BuildTarget, ResolvedBuildPlan};
use crate::cargo_env::{AppContext, NvSdkRoot};

/// Formats the deterministic `--dry-run` plan for `nv build --companion` using the live OS env.
pub(crate) fn format_companion_plan(
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
    team_opt: Option<&str>,
    xcode_only: bool,
) -> Result<String, String> {
    format_companion_plan_with_env(app, sdk_root, manifest, plan, team_opt, xcode_only, &OsEnv)
}

/// Pure, env-injected companion dry-run plan formatter (deterministic for unit tests).
pub(crate) fn format_companion_plan_with_env(
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
    team_opt: Option<&str>,
    xcode_only: bool,
    env: &dyn EnvLookup,
) -> Result<String, String> {
    let profile = if plan.release { "release" } else { "debug" };
    let info = app.manifest_app_info();
    let mut out = format!(
        "Native View Engine — Companion Build Plan\n\
         \x20 app:       {} ({})\n\
         \x20 id:        {}\n\
         \x20 manifest:  {}\n\
         \x20 sdk_root:  {}\n\
         \x20 target:    {}{}\n\
         \x20 profile:   {profile}\n\
         \x20 companion: true (unified runtime, zero per-app dylib)\n\
         \x20 modules:   {}\n\
         \x20 out_dir:   {}\n\n",
        manifest.resolved_name(&info),
        info.package_version,
        manifest.resolved_id(&info),
        app.manifest_path.display(),
        sdk_root.path().display(),
        plan.target.as_str(),
        plan.shell.map(|s| format!(" (shell={})", s.as_str())).unwrap_or_default(),
        modules_cache_key(&app.host_modules),
        plan.out_dir.display(),
    );

    match plan.target {
        BuildTarget::Macos => {
            format_macos_plan(&mut out, app, sdk_root, manifest, plan, profile, team_opt, env)?;
        }
        BuildTarget::IosSim => {
            format_ios_sim_plan(&mut out, app, sdk_root, manifest, plan, profile, env)?;
        }
        BuildTarget::Ios => {
            format_ios_plan(&mut out, app, sdk_root, manifest, plan, profile, team_opt, xcode_only, env)?;
        }
        BuildTarget::Android => format_android_plan(&mut out, app, sdk_root, manifest, plan, env)?,
        BuildTarget::Windows => format_windows_plan(&mut out, app, sdk_root, manifest, plan, profile, env)?,
        BuildTarget::Linux => format_linux_plan(&mut out, app, sdk_root, manifest, plan, profile, env)?,
        other => return Err(format!("unsupported --companion target '{}'", other.as_str())),
    }
    Ok(out)
}

fn associated_domains_summary(manifest: &NvManifest, include_ios: bool) -> String {
    let mut domains = match manifest.apple.entitlements.get("com.apple.developer.associated-domains") {
        Some(EntitlementValue::Array(items)) => items.iter().map(String::as_str).collect(),
        _ => Vec::new(),
    };
    if include_ios {
        for domain in &manifest.apple.associated_domains {
            if !domains.contains(&domain.as_str()) {
                domains.push(domain);
            }
        }
    }
    if domains.is_empty() { "<none>".to_owned() } else { domains.join(", ") }
}

fn push_desktop_steps(
    out: &mut String,
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    plan: &ResolvedBuildPlan,
    shell: HostShell,
    profile: &str,
    label: &str,
) {
    let is_win = shell == HostShell::Windows;
    let host_dir = shell.cmake_host_dir().unwrap_or("macos-shell");
    let target = shell.cmake_target_name().unwrap_or("nv_macos_shell");
    let rt_spec = companion_runtime_spec(
        sdk_root.path(),
        &app.target_directory,
        None,
        plan.release,
        is_win,
        BTreeMap::new(),
    );
    let rt_name = if is_win { "nv_companion_runtime.lib" } else { "libnv_companion_runtime.a" };
    let rt_lib = app.target_directory.join(profile).join(rt_name);
    let win_a11y = is_win.then(|| {
        (
            app.target_directory.join(profile).join("nativeview_accessibility_windows.dll"),
            app.target_directory.join(profile).join("nativeview_accessibility_windows.dll.lib"),
        )
    });
    let build_dir = companion_host_cache_dir(&app.target_directory, shell, plan.release, &app.host_modules);
    let cfg = companion_cmake_configure_args(
        &sdk_root.path().join("hosts").join(host_dir),
        &build_dir,
        shell,
        plan.release,
        &app.host_modules,
        &rt_lib,
        win_a11y.as_ref().map(|(d, i)| (d.as_path(), i.as_path())),
        !is_win,
        shell == HostShell::Macos,
    );
    let bld = cmake_build_args(&build_dir, target, plan.profile, is_win);

    out.push_str(&format!(
        "[1/3] Unified Companion runtime ({COMPANION_RUNTIME_PACKAGE})\n  cmd  cargo {}\n",
        rt_spec.cargo_args().join(" "),
    ));
    if is_win {
        let a11y = prebuild_win_a11y_spec(sdk_root.path(), &app.target_directory, plan.profile);
        out.push_str(&format!("  cmd  cargo {}\n", a11y.cargo_args().join(" ")));
    }
    out.push_str(&format!(
        "\n[2/3] {label} Companion host shell (-DNV_ENABLE_COMPANION=ON)\n\
         \x20 cache {}\n\
         \x20 cmd   cmake {}\n\
         \x20 cmd   cmake {}\n\n",
        build_dir.display(),
        cfg.join(" "),
        bld.join(" "),
    ));
}

#[allow(clippy::too_many_arguments)]
fn format_macos_plan(
    out: &mut String,
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
    profile: &str,
    team_opt: Option<&str>,
    env: &dyn EnvLookup,
) -> Result<(), String> {
    push_desktop_steps(out, app, sdk_root, plan, HostShell::Macos, profile, "macOS");
    let info = app.manifest_app_info();
    let exe = manifest.resolved_executable(&info);
    let bundle_id = manifest.resolved_id(&info);
    let bundle = plan.out_dir.join(format!("{exe}.app"));
    let signing = resolve_apple_signing(
        manifest,
        &plan.signing,
        team_opt,
        ApplePlatform::Macos,
        plan.release,
        &app.manifest_dir,
        env,
    )?;
    let unsigned = !matches!(signing.mode, ResolvedAppleMode::Certificate { .. });
    let prebuilt_bin = env
        .get_var("NV_COMPANION_PREBUILT_SHELL_BIN")
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let arch_label = macos_arch_label(prebuilt_bin.as_deref());
    let dmg = macos_dmg_path(&plan.out_dir, &exe, &info.package_version, arch_label, unsigned);
    let vol = resolved_dmg_volume_name(manifest, &info);
    let auto_install = should_enable_dmg_auto_install(manifest);
    let rw_dmg = plan.out_dir.join(".dmg-work/rw.dmg");
    let dmg_create =
        build_macos_dmg_create_command(&plan.out_dir.join(".dmg-work/stage"), &vol, &rw_dmg);
    let dmg_convert = build_macos_dmg_convert_command(&rw_dmg, &dmg);

    out.push_str(&format!(
        "[3/3] macOS Companion .app + .dmg\n\
         \x20 bundle    {}\n\
         \x20 bundle_id {bundle_id}\n\
         \x20 schemes   {}\n\
         \x20 domains   {}\n\
         \x20 dmg       {} (auto_install={auto_install})\n\
         \x20 cmd       {}\n\
         \x20 cmd       {}\n",
        bundle.display(),
        manifest.apple.url_schemes.join(", "),
        associated_domains_summary(manifest, false),
        dmg.display(),
        dmg_create.format_redacted(),
        dmg_convert.format_redacted(),
    ));
    if unsigned {
        out.push_str("  fallback  ad-hoc unsigned fallback (set APPLE_DEV_ID_CERT_P12 / NV_SIGN_APPLE_IDENTITY for Developer ID + notarytool)\n");
    }
    append_apple_signing_plan(
        out,
        &signing,
        &bundle,
        &bundle_id,
        None,
        manifest.emit_apple_entitlements_plist_with_team(signing.team_id.as_deref()).is_some(),
    );
    Ok(())
}

fn format_ios_sim_plan(
    out: &mut String,
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
    profile: &str,
    env: &dyn EnvLookup,
) -> Result<(), String> {
    let info = app.manifest_app_info();
    let exe = manifest.resolved_executable(&info);
    let bundle_id = manifest.resolved_id(&info);
    let min_ios = manifest.apple.min_ios.as_str();
    let rt_spec = companion_ios_runtime_spec(
        sdk_root.path(),
        &app.target_directory,
        IOS_SIM_RUST_TARGET,
        plan.release,
        None,
        min_ios,
    );
    let rt_lib = app.target_directory.join(IOS_SIM_RUST_TARGET).join(profile).join("libnv_companion_runtime.a");
    let build_dir = companion_ios_sim_cache_dir(&app.target_directory, plan.release, min_ios, &app.host_modules);
    let cfg = companion_ios_sim_cmake_configure_args(
        &sdk_root.path().join("hosts/ios-shell"),
        &build_dir,
        plan.release,
        &app.host_modules,
        &rt_lib,
        min_ios,
        true,
    );
    let bld = cmake_build_args(&build_dir, IOS_SIM_CMAKE_TARGET, plan.profile, false);
    let bundle = plan.out_dir.join(format!("{exe}.app"));
    let zip = ios_sim_zip_path(&plan.out_dir, &exe, &info.package_version);
    let signing = resolve_apple_signing(
        manifest,
        &plan.signing,
        None,
        ApplePlatform::IosSim,
        plan.release,
        &app.manifest_dir,
        env,
    )?;

    out.push_str(&format!(
        "[1/3] Unified Companion runtime ({IOS_SIM_RUST_TARGET})\n  cmd  cargo {}\n\n\
         [2/3] iOS Simulator Companion host shell (-DNV_ENABLE_COMPANION=ON)\n\
         \x20 cache {}\n  cmd   cmake {}\n  cmd   cmake {}\n\n\
         [3/3] iOS Simulator .app + .app.zip\n\
         \x20 bundle    {}\n  bundle_id {bundle_id}\n  schemes   {}\n  domains   {}\n\
         \x20 zip       {}\n  cmd       {}\n",
        rt_spec.cargo_args().join(" "),
        build_dir.display(),
        cfg.join(" "),
        bld.join(" "),
        bundle.display(),
        manifest.apple.url_schemes.join(", "),
        associated_domains_summary(manifest, true),
        zip.display(),
        build_ios_sim_zip_command(&bundle, &zip).format_redacted(),
    ));
    append_apple_signing_plan(
        out,
        &signing,
        &bundle,
        &bundle_id,
        None,
        manifest.emit_ios_entitlements_plist_with_team(signing.team_id.as_deref()).is_some(),
    );
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn format_ios_plan(
    out: &mut String,
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
    profile: &str,
    team_opt: Option<&str>,
    xcode_only: bool,
    env: &dyn EnvLookup,
) -> Result<(), String> {
    let mode = resolve_ios_companion_mode(manifest, plan, team_opt, env)?;
    if let IosCompanionPackageMode::SimulatorZipFallback { ref reason } = mode
        && !xcode_only
    {
        out.push_str(&format!("[fallback] {reason}\n\n"));
        return format_ios_sim_plan(out, app, sdk_root, manifest, plan, profile, env);
    }

    let info = app.manifest_app_info();
    let exe = manifest.resolved_executable(&info);
    let bundle_id = manifest.resolved_id(&info);
    let min_ios = manifest.apple.min_ios.as_str();
    let rt_spec = companion_ios_runtime_spec(
        sdk_root.path(),
        &app.target_directory,
        IOS_DEVICE_RUST_TARGET,
        plan.release,
        None,
        min_ios,
    );
    let rt_lib = app.target_directory.join(IOS_DEVICE_RUST_TARGET).join(profile).join("libnv_companion_runtime.a");
    let build_dir = companion_ios_static_cache_dir(
        &app.target_directory,
        "iphoneos",
        plan.release,
        min_ios,
        &app.host_modules,
    );
    let cfg = companion_ios_static_cmake_configure_args(
        &sdk_root.path().join("hosts/ios-shell"),
        &build_dir,
        "iphoneos",
        plan.release,
        &app.host_modules,
        &rt_lib,
        min_ios,
        true,
    );
    let bld = cmake_build_args(&build_dir, IOS_STATIC_HOST_CMAKE_TARGET, plan.profile, false);
    let xcodeproj = plan.out_dir.join(format!("{exe}.xcodeproj"));
    let archive = plan.out_dir.join(format!("{exe}.xcarchive"));
    let ipa = ios_ipa_path(&plan.out_dir, &exe, &info.package_version);

    out.push_str(&format!(
        "[1/3] Unified Companion runtime ({IOS_DEVICE_RUST_TARGET})\n  cmd  cargo {}\n\n\
         [2/3] iOS Companion static host archive (-DNV_ENABLE_COMPANION=ON)\n\
         \x20 cache {}\n  cmd   cmake {}\n  cmd   cmake {}\n\n\
         [3/3] iOS Companion .xcodeproj + xcodebuild archive / -exportArchive .ipa\n\
         \x20 xcodeproj {}\n  bundle_id {bundle_id}\n  schemes   {}\n  domains   {}\n  ipa       {}\n",
        rt_spec.cargo_args().join(" "),
        build_dir.display(),
        cfg.join(" "),
        bld.join(" "),
        xcodeproj.display(),
        manifest.apple.url_schemes.join(", "),
        associated_domains_summary(manifest, true),
        ipa.display(),
    ));
    if xcode_only {
        out.push_str("  skip      --xcode-only\n");
    } else if let IosCompanionPackageMode::SignedIpa(ref ios_signing) = mode {
        let arch = build_ios_archive_command(
            &xcodeproj,
            &exe,
            "Release",
            None,
            &archive,
            ios_signing,
        );
        let export_dir = plan.out_dir.join("ipa-export");
        let exp = build_ios_export_archive_command(
            &archive,
            &plan.out_dir.join("ExportOptions.plist"),
            Some(&export_dir),
            ios_signing,
        );
        let style = if ios_signing.provisioning_profile_specifier.is_some() {
            "manual"
        } else {
            "automatic"
        };
        let internal = if manifest.resolved_testflight_internal_only() {
            ", internal_only=true"
        } else {
            ""
        };
        out.push_str(&format!(
            "  signing   team={}, method={}, style={style}{internal}\n  cmd       {}\n  cmd       {}\n",
            ios_signing.team_id,
            ios_signing.export_method.as_str(),
            arch.format_redacted(),
            exp.format_redacted(),
        ));
    }
    Ok(())
}

fn format_android_plan(
    out: &mut String,
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
    env: &dyn EnvLookup,
) -> Result<(), String> {
    let info = app.manifest_app_info();
    let exe = manifest.resolved_executable(&info);
    let app_id = manifest.resolved_android_id(&info).unwrap_or_else(|_| manifest.resolved_id(&info));
    let abis = manifest.android.resolved_abis();
    let ks = android_debug_keystore(&app.target_directory);
    let signing = resolve_android_signing(manifest, &plan.signing, ks.clone(), plan.release, &app.manifest_dir, env)?;
    let is_release_signed = matches!(signing, ResolvedAndroidSigning::Release(_));

    out.push_str(&format!(
        "[1/3] Unified Android Companion libraries ({COMPANION_ANDROID_LIB_FILE}, abis={})\n",
        abis.join(", ")
    ));
    for abi in &abis {
        let triple = android_abi_rust_triple(abi).unwrap_or("aarch64-linux-android");
        let comp = companion_android_lib_spec(sdk_root.path(), &app.target_directory, triple, plan.release, BTreeMap::new());
        let img = android_image_cabi_spec_for_target(sdk_root.path(), &app.target_directory, triple, plan.profile, BTreeMap::new());
        out.push_str(&format!(
            "  [{abi}] cmd cargo {}\n  [{abi}] cmd cargo {}\n  [{abi}] jni libnv_android_shell.so (-DNV_ENABLE_COMPANION=ON, links {COMPANION_ANDROID_LIB_FILE})\n",
            comp.cargo_args_with_rustc(&companion_android_lib_rustc_args()).join(" "),
            img.cargo_args_with_rustc(&android_image_cabi_rustc_args()).join(" "),
        ));
    }

    let proj = compose_project_dir(&app.target_directory, &app.lib_name);
    let gradlew = sdk_root.path().join("packages/backends/compose/gradlew");
    let formats: &[PackageFormat] = if is_release_signed {
        &[PackageFormat::Apk, PackageFormat::Aab]
    } else {
        &[PackageFormat::Apk]
    };
    let tasks = resolve_gradle_package_tasks(formats, &signing, plan.release).join(" ");
    let apk = android_package_apk_path_for(&plan.out_dir, &exe, &info.package_version, &signing);
    let aab = android_package_aab_path_for(&plan.out_dir, &exe, &info.package_version, &signing);
    let links: Vec<String> = manifest
        .android
        .app_links
        .iter()
        .map(|l| format!("{}://{} (autoVerify={})", l.scheme, l.host, l.auto_verify))
        .collect();

    out.push_str(&format!(
        "\n[2/3] Synthesize Android Compose Companion project (NvCompanionActivity)\n\
         \x20 dir       {}\n  abis      {}\n  schemes   {}\n  app_links {}\n\n\
         [3/3] Package multi-ABI Android Companion (.apk{})\n\
         \x20 cmd   {} -p {} {tasks} --no-daemon\n  apk   {}\n",
        proj.display(),
        abis.join(", "),
        manifest.android.url_schemes.join(", "),
        links.join(", "),
        if is_release_signed { " + .aab" } else { "" },
        gradlew.display(),
        proj.display(),
        apk.display(),
    ));
    match &signing {
        ResolvedAndroidSigning::Release(_) => out.push_str(&format!("  aab   {}\n", aab.display())),
        ResolvedAndroidSigning::Debug { .. } => out.push_str("  fallback  debug-signed multi-ABI .apk fallback (set ANDROID_KEYSTORE_BASE64 / NV_SIGN_ANDROID_KEYSTORE for signed .apk + .aab)\n"),
        ResolvedAndroidSigning::Disabled => out.push_str("  fallback  unsigned multi-ABI .apk (explicit --sign-mode disabled; set ANDROID_KEYSTORE_BASE64 / NV_SIGN_ANDROID_KEYSTORE for signed .apk + .aab)\n"),
    }
    out.push_str(&format!("  id    {app_id}\n"));
    append_android_signing_plan(out, manifest, &plan.signing, &ks, &apk, plan.release, &app.manifest_dir, env)
}

fn format_windows_plan(
    out: &mut String,
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
    profile: &str,
    env: &dyn EnvLookup,
) -> Result<(), String> {
    push_desktop_steps(out, app, sdk_root, plan, HostShell::Windows, profile, "Windows");
    let info = app.manifest_app_info();
    let exe = manifest.resolved_executable(&info);
    let signing = resolve_windows_signing(manifest, &plan.signing, &app.manifest_dir, env)?;
    let unsigned = matches!(signing, ResolvedWindowsSigning::Disabled);
    let arch = WindowsArch::X64;
    let stage_dir = plan.out_dir.join("msix-stage");
    let staged_exe = stage_dir.join(format!("{exe}.exe"));
    let msix = windows_msix_path(&plan.out_dir, &exe, &info.package_version, arch, unsigned);
    let zip = windows_portable_zip_path(&plan.out_dir, &exe, &info.package_version, arch);

    out.push_str(&format!(
        "[3/3] Windows Companion MSIX + portable .zip\n\
         \x20 manifest  {} (uap:Protocol Name=\"{}\")\n\
         \x20 msix      {}\n  portable  {}\n  cmd       {}\n",
        stage_dir.join(crate::build::pipeline::WINDOWS_MANIFEST_FILENAME).display(),
        manifest.windows.url_schemes.join(","),
        msix.display(),
        zip.display(),
        build_makeappx_command(&stage_dir, &msix).format_redacted(),
    ));
    if unsigned {
        out.push_str("  fallback  unsigned .msix + portable .zip fallback (set WINDOWS_SIGN_PFX_BASE64 / NV_SIGN_WINDOWS_PFX for signtool Authenticode)\n");
    }
    append_windows_signing_plan(out, manifest, &plan.signing, &[staged_exe.as_path(), msix.as_path()], &app.manifest_dir, env)
}

fn format_linux_plan(
    out: &mut String,
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
    profile: &str,
    env: &dyn EnvLookup,
) -> Result<(), String> {
    push_desktop_steps(out, app, sdk_root, plan, HostShell::Gtk, profile, "Linux GTK4");
    let info = app.manifest_app_info();
    let exe = manifest.resolved_executable(&info);
    let app_id = manifest.resolved_id(&info);
    let appdir = plan.out_dir.join(format!("{exe}.AppDir"));
    let appimage =
        linux_appimage_path(&plan.out_dir, &exe, &info.package_version, std::env::consts::ARCH);
    let signing = resolve_linux_signing(manifest, &plan.signing, &app.manifest_dir, env)?;
    let unsigned = matches!(signing, ResolvedLinuxSigning::Disabled);
    let mimes: Vec<String> =
        manifest.linux.url_schemes.iter().map(|s| format!("x-scheme-handler/{s};")).collect();

    out.push_str(&format!(
        "[3/3] Linux AppDir + .AppImage\n\
         \x20 appdir    {}\n  desktop   {app_id}.desktop (MimeType={})\n\
         \x20 appimage  {}\n  cmd       {}\n",
        appdir.display(),
        mimes.join(""),
        appimage.display(),
        build_appimagetool_command(&appdir, &appimage).format_redacted(),
    ));
    if unsigned {
        out.push_str("  fallback  unsigned .AppImage fallback (set GPG_SIGNING_KEY / NV_SIGN_LINUX_GPG_KEY for detached .asc signature)\n");
    }
    append_linux_signing_plan(out, manifest, &plan.signing, &[appimage.as_path()], &app.manifest_dir, env)
}
