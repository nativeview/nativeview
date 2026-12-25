//! Live multi-ABI Android (`arm64-v8a` + `x86_64`) `.apk` + `.aab` Companion packaging,
//! delegating multi-ABI NDK compilation, `jniLibs` staging, and Gradle packaging to
//! `build/android/multi_abi.rs` and `build/package/android.rs`.

use std::fs;
use std::path::Path;

use nativeview_cli::manifest::{AndroidShell, ManifestAppInfo, NvManifest};

use super::{companion_android_lib_spec, COMPANION_ANDROID_LIB_FILE};
use crate::build::android::bundle::android_debug_keystore;
use crate::build::android::compose::{
    compose_project_dir, escape_kotlin_str, escape_properties_path, render_compose_build_gradle,
    render_compose_gradle_properties, render_compose_settings_gradle, SynthesizedComposeProject,
};
#[cfg(test)]
pub(crate) use crate::build::android::multi_abi::{
    ndk_clang_prefix_for_triple, ndk_sysroot_lib_dir_for_triple,
};
#[cfg(test)]
use crate::build::android::multi_abi::android_multi_abi_cmake_args;
use crate::build::android::multi_abi::{
    compile_multi_abi_android_companion_libs, resolve_android_abis, stage_multi_abi_jnilibs,
};
use crate::build::android::resources::{sync_android_resources, write_if_changed};
#[cfg(test)]
use crate::build::android::tools::NinjaLocation;
use crate::build::android::tools::{AndroidToolchain, JdkRequirement};
use crate::build::package::android::execute_compose_gradle_packaging;
use crate::build::package::PackageFormat;
use crate::build::signing::android::{resolve_android_signing, ResolvedAndroidSigning};
use crate::build::signing::OsEnv;
use crate::build::target::{BuildTarget, BuiltAppArtifact, ResolvedBuildPlan};
#[cfg(test)]
use crate::cargo_env::BuildProfile;
use crate::cargo_env::{AppContext, NvSdkRoot};

/// Rustc linker arguments embedding `DT_SONAME=libnv_companion_android.so` so Android's dynamic
/// linker resolves `libnv_android_shell.so`'s `DT_NEEDED` entry by soname rather than build path.
pub(crate) fn companion_android_lib_rustc_args() -> Vec<String> {
    vec![
        "-C".to_owned(),
        format!("link-arg=-Wl,-soname,{COMPANION_ANDROID_LIB_FILE}"),
    ]
}

/// Renders the Android Companion app `AndroidManifest.xml`, declaring `.MainActivity` with
/// `launchMode="singleTask"` and removing the library's `NvCompanionActivity` entry via
/// `tools:node="remove"` so AGP manifest merging never produces duplicate deep-link activities.
pub(crate) fn render_companion_android_manifest(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
) -> Result<String, String> {
    let base = manifest
        .emit_android_manifest_xml_for(info, AndroidShell::Compose)
        .map_err(|e| e.to_string())?;
    let with_tools_ns = base.replacen(
        "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">",
        "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\"\n    xmlns:tools=\"http://schemas.android.com/tools\">",
        1,
    );
    Ok(with_tools_ns.replacen(
        "    </application>",
        "        <activity\n\
         \x20           android:name=\"io.github.nativeview.companion.NvCompanionActivity\"\n\
         \x20           tools:node=\"remove\" />\n\
         \x20   </application>",
        1,
    ))
}

/// Renders `settings.gradle.kts` for the Android Companion Compose application, including
/// `packages/framework/companion/android` and its Android capability module builds.
pub(crate) fn render_companion_compose_settings_gradle(
    sdk_root: &Path,
    lib_name: &str,
) -> Result<String, String> {
    let mut out = render_compose_settings_gradle(sdk_root, lib_name, false)?;
    let extra_builds = [
        ("packages/modules/camera/android", "nativeview-camera-android"),
        ("packages/modules/media-picker/android", "nativeview-media-picker-android"),
        ("packages/modules/notifications/android", "nativeview-notifications-android"),
        ("packages/framework/companion/android", "nativeview-companion-android"),
    ];
    out.push('\n');
    for (rel, build_name) in extra_builds {
        let dir = escape_kotlin_str(&sdk_root.join(rel).display().to_string());
        out.push_str(&format!("includeBuild(\"{dir}\") {{ name = \"{build_name}\" }}\n"));
    }
    Ok(out)
}

/// Renders `build.gradle.kts` for the Android Companion Compose application depending on
/// `io.github.nativeview:nativeview-companion-android`.
pub(crate) fn render_companion_compose_build_gradle(
    android_id: &str,
    manifest: &NvManifest,
    info: &ManifestAppInfo,
) -> String {
    render_compose_build_gradle(android_id, manifest, info, false).replace(
        "implementation(\"io.github.nativeview:nativeview-standard-android\")",
        "implementation(\"io.github.nativeview:nativeview-companion-android\")",
    )
}

/// Renders `MainActivity.kt` extending `NvCompanionActivity` (which hosts `libnv_companion_android.so`,
/// deep links, shake-to-open Dev Sheet, and full Companion module wiring).
pub(crate) fn render_companion_compose_main_activity(android_id: &str, release: bool) -> String {
    let allow_local_dev = if release { "false" } else { "true" };
    format!(
        "package {android_id}\n\
         \n\
         import io.github.nativeview.companion.NvCompanionActivity\n\
         \n\
         class MainActivity : NvCompanionActivity() {{\n\
         \x20   override fun defaultAllowLocalDev(): Boolean = {allow_local_dev}\n\
         }}\n"
    )
}

/// Synthesizes or updates the cached Android Companion Compose Gradle project on disk.
pub(crate) fn synthesize_companion_compose_project(
    project_dir: &Path,
    manifest_dir: &Path,
    sdk_root: &Path,
    android_sdk_root: &Path,
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    release: bool,
) -> Result<SynthesizedComposeProject, String> {
    let android_id = manifest.resolved_android_id(info).map_err(|e| e.to_string())?;
    let compile_sdk = manifest.android.target_sdk.max(36);

    let settings_gradle = project_dir.join("settings.gradle.kts");
    let build_gradle = project_dir.join("build.gradle.kts");
    let gradle_properties = project_dir.join("gradle.properties");
    let local_properties = project_dir.join("local.properties");
    let manifest_xml = project_dir.join("src/main/AndroidManifest.xml");
    let mut pkg_dir = project_dir.join("src/main/kotlin");
    for seg in android_id.split('.') {
        pkg_dir.push(seg);
    }
    let main_activity_kt = pkg_dir.join("MainActivity.kt");
    let jni_arm64_dir = project_dir.join("src/main/jniLibs/arm64-v8a");

    write_if_changed(
        &settings_gradle,
        &render_companion_compose_settings_gradle(sdk_root, &info.lib_name)?,
    )?;
    write_if_changed(
        &build_gradle,
        &render_companion_compose_build_gradle(&android_id, manifest, info),
    )?;
    write_if_changed(&gradle_properties, &render_compose_gradle_properties(compile_sdk))?;
    write_if_changed(
        &local_properties,
        &format!("sdk.dir={}\n", escape_properties_path(android_sdk_root)),
    )?;
    let rendered_manifest = render_companion_android_manifest(manifest, info)?;
    write_if_changed(&manifest_xml, &rendered_manifest)?;
    sync_android_resources(manifest_dir, &manifest.app, &project_dir.join("src/main/res"))?;
    write_if_changed(
        &main_activity_kt,
        &render_companion_compose_main_activity(&android_id, release),
    )?;
    fs::create_dir_all(&jni_arm64_dir)
        .map_err(|e| format!("failed to create '{}': {e}", jni_arm64_dir.display()))?;

    Ok(SynthesizedComposeProject {
        project_dir: project_dir.to_path_buf(),
        settings_gradle,
        build_gradle,
        gradle_properties,
        local_properties,
        manifest_xml,
        main_activity_kt,
        jni_arm64_dir,
    })
}

/// Builds CMake configure arguments for `libnv_android_shell.so` in Companion mode for `abi`,
/// delegating to [`android_multi_abi_cmake_args`].
#[allow(clippy::too_many_arguments)]
#[cfg(test)]
pub(crate) fn android_companion_jni_cmake_args(
    source_dir: &Path,
    build_dir: &Path,
    toolchain_cmake: &Path,
    abi: &str,
    min_sdk: u32,
    release: bool,
    prebuilt_companion_so: &Path,
    prebuilt_image_so: &Path,
    ninja: &NinjaLocation,
) -> Vec<String> {
    android_multi_abi_cmake_args(
        source_dir,
        build_dir,
        toolchain_cmake,
        abi,
        min_sdk,
        BuildProfile::from_release(release, false),
        &[],
        prebuilt_companion_so,
        false,
        true,
        prebuilt_image_so,
        ninja,
    )
}

pub(crate) fn build_android_companion(
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
) -> Result<BuiltAppArtifact, String> {
    let info = app.manifest_app_info();
    let executable = manifest.resolved_executable(&info);
    let debug_ks = android_debug_keystore(&app.target_directory);
    let signing = resolve_android_signing(
        manifest,
        &plan.signing,
        debug_ks,
        plan.release,
        &app.manifest_dir,
        &OsEnv,
    )?;
    let toolchain =
        AndroidToolchain::discover(manifest.android.min_sdk, false, JdkRequirement::HotSpotGradle)?;

    let project_dir = compose_project_dir(&app.target_directory, &app.lib_name);
    let proj = synthesize_companion_compose_project(
        &project_dir,
        &app.manifest_dir,
        sdk_root.path(),
        &toolchain.sdk_root,
        manifest,
        &info,
        plan.release,
    )?;

    let abis = resolve_android_abis(manifest, None)?;
    let rustc_args = companion_android_lib_rustc_args();
    let built_abis = compile_multi_abi_android_companion_libs(
        sdk_root,
        &app.target_directory,
        &abis,
        manifest.android.min_sdk,
        plan.profile,
        &toolchain,
        |triple, env_map| {
            companion_android_lib_spec(
                sdk_root.path(),
                &app.target_directory,
                triple,
                plan.release,
                env_map,
            )
        },
        &rustc_args,
        COMPANION_ANDROID_LIB_FILE,
    )?;
    stage_multi_abi_jnilibs(&proj.project_dir.join("src/main/jniLibs"), &built_abis)?;

    let is_release_signed = matches!(signing, ResolvedAndroidSigning::Release(_));
    let formats: &[PackageFormat] = if is_release_signed {
        &[PackageFormat::Apk, PackageFormat::Aab]
    } else {
        &[PackageFormat::Apk]
    };
    let artifacts = execute_compose_gradle_packaging(
        sdk_root,
        &proj.project_dir,
        &toolchain,
        &signing,
        formats,
        plan.release,
        &plan.out_dir,
        &executable,
        &info.package_version,
        &abis,
    )?;

    let primary_artifact = artifacts
        .iter()
        .find(|a| a.format == PackageFormat::Apk)
        .map(|a| a.path.clone())
        .ok_or_else(|| "Android Companion packaging did not produce an .apk".to_owned())?;
    let secondary_artifacts: Vec<_> = artifacts
        .into_iter()
        .filter(|a| a.format != PackageFormat::Apk)
        .map(|a| a.path)
        .collect();

    Ok(BuiltAppArtifact::CompanionPackage {
        target: BuildTarget::Android,
        primary_artifact,
        secondary_artifacts,
        signed: is_release_signed,
        signing_summary: signing.mode_summary(),
    })
}
