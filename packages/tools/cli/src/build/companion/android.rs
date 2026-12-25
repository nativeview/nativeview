//! Live multi-ABI Android (`arm64-v8a` + `x86_64`) `.apk` + `.aab` Companion packaging.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_cli::manifest::{AndroidShell, ManifestAppInfo, NvManifest};

use super::commands::{android_companion_aab_path, android_companion_apk_path};
use super::{android_abi_rust_triple, companion_android_lib_spec, COMPANION_ANDROID_LIB_FILE};
use crate::build::android::bundle::{
    android_debug_keystore, android_image_cabi_rustc_args, android_image_cabi_spec_for_target,
    copy_if_changed, find_gradle_apk, run_checked as run_android_checked, ANDROID_JNI_CMAKE_DIR,
};
use crate::build::android::compose::{
    compose_project_dir, escape_kotlin_str, escape_properties_path, render_compose_build_gradle,
    render_compose_gradle_properties, render_compose_settings_gradle,
    SynthesizedComposeProject,
};
use crate::build::android::resources::{sync_android_resources, write_if_changed};
use crate::build::android::tools::{
    apply_jdk_env, detect_ninja_for_android, locate_ndk_clang_in, AndroidToolchain,
    JdkRequirement, NinjaLocation,
};
use crate::build::host_cache::cmake_build_type;
use crate::build::signing::android::{
    gradle_release_signing_env, resolve_android_signing, ResolvedAndroidSigning,
};
use crate::build::signing::OsEnv;
use crate::build::target::{BuildTarget, BuiltAppArtifact, ResolvedBuildPlan};
use crate::build::web_bundle::copy_file_ensuring_parent;
use crate::cargo_env::{build_artifact_with_rustc_args, AppContext, NvSdkRoot};

/// Rustc linker arguments embedding `DT_SONAME=libnv_companion_android.so` so Android's dynamic
/// linker resolves `libnv_android_shell.so`'s `DT_NEEDED` entry by soname rather than build path.
pub(crate) fn companion_android_lib_rustc_args() -> Vec<String> {
    vec![
        "-C".to_owned(),
        format!("link-arg=-Wl,-soname,{COMPANION_ANDROID_LIB_FILE}"),
    ]
}

/// Maps a Rust Android target triple to its NDK LLVM `<prefix><api>-clang` wrapper prefix.
pub(crate) fn ndk_clang_prefix_for_triple(triple: &str) -> &str {
    match triple {
        "x86_64-linux-android" => "x86_64-linux-android",
        "armv7-linux-androideabi" => "armv7a-linux-androideabi",
        "i686-linux-android" => "i686-linux-android",
        other => other,
    }
}

/// Maps a Rust Android target triple to its NDK `sysroot/usr/lib/<dir>` subdirectory.
pub(crate) fn ndk_sysroot_lib_dir_for_triple(triple: &str) -> &str {
    match triple {
        "armv7-linux-androideabi" => "arm-linux-androideabi",
        other => other,
    }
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
pub(crate) fn render_companion_compose_settings_gradle(sdk_root: &Path, lib_name: &str) -> Result<String, String> {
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
    write_if_changed(&main_activity_kt, &render_companion_compose_main_activity(&android_id, release))?;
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
/// linking dynamically against `libnv_companion_android.so` via `NV_RUNTIME_PREBUILT_LIB`.
#[allow(clippy::too_many_arguments)]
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
    let mut args = vec![
        "-S".to_owned(),
        source_dir.display().to_string(),
        "-B".to_owned(),
        build_dir.display().to_string(),
    ];
    match ninja {
        NinjaLocation::OnPath => {
            args.push("-G".to_owned());
            args.push("Ninja".to_owned());
        }
        NinjaLocation::Bundled(path) => {
            args.push("-G".to_owned());
            args.push("Ninja".to_owned());
            args.push(format!("-DCMAKE_MAKE_PROGRAM={}", path.display()));
        }
        NinjaLocation::Missing => {}
    }
    args.push(format!("-DCMAKE_TOOLCHAIN_FILE={}", toolchain_cmake.display()));
    args.push(format!("-DANDROID_ABI={abi}"));
    args.push(format!("-DANDROID_PLATFORM=android-{min_sdk}"));
    args.push("-DANDROID_STL=c++_shared".to_owned());
    args.push(format!("-DCMAKE_BUILD_TYPE={}", cmake_build_type(crate::cargo_env::BuildProfile::from_release(release, false))));
    args.push("-DBUILD_TESTING=OFF".to_owned());
    args.push("-DNV_SKIP_CODEGEN=ON".to_owned());
    args.push("-DNV_ENABLE_COMPANION=ON".to_owned());
    args.push(format!("-DNV_RUNTIME_PREBUILT_LIB={}", prebuilt_companion_so.display()));
    args.push(format!("-DNV_IMAGE_CACHE_PREBUILT_LIB={}", prebuilt_image_so.display()));
    args
}

fn companion_jni_cache_dir(target_dir: &Path, abi: &str, min_sdk: u32, release: bool) -> PathBuf {
    let profile = if release { "release" } else { "debug" };
    target_dir
        .join("nv-hosts")
        .join("android-companion-jni")
        .join(format!("{abi}-api{min_sdk}-{profile}"))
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
    crate::codegen::ensure_sdk_abi_headers(sdk_root)?;

    let jni_source_dir = sdk_root.path().join(ANDROID_JNI_CMAKE_DIR);
    if !jni_source_dir.join("CMakeLists.txt").is_file() {
        return Err(format!(
            "missing Android JNI CMakeLists.txt at '{}'",
            jni_source_dir.display()
        ));
    }
    let ninja = detect_ninja_for_android(&toolchain.sdk_root);
    if cfg!(windows) && ninja == NinjaLocation::Missing {
        return Err(
            "Ninja is required for Android NDK CMake builds on Windows; install Ninja on PATH or via Android SDK CMake"
                .to_owned(),
        );
    }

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

    let abis = manifest.android.resolved_abis();
    let prebuilt_bin = toolchain.ndk.clang_aa64.parent().unwrap_or(&toolchain.ndk.ndk_dir);
    let sysroot_lib = prebuilt_bin.parent().unwrap_or(prebuilt_bin).join("sysroot/usr/lib");

    for abi in &abis {
        let triple = android_abi_rust_triple(abi)
            .ok_or_else(|| format!("unsupported Android ABI '{abi}'"))?;
        crate::web_shell::ensure_rustup_target(sdk_root.path(), triple)?;
        let clang = if abi == "arm64-v8a" {
            toolchain.ndk.clang_aa64.clone()
        } else {
            let prefix = ndk_clang_prefix_for_triple(triple);
            locate_ndk_clang_in(prebuilt_bin, prefix, manifest.android.min_sdk, cfg!(windows))?
        };
        let triple_upper = triple.to_ascii_uppercase().replace('-', "_");
        let triple_under = triple.replace('-', "_");
        let env_map = BTreeMap::from([
            (format!("CARGO_TARGET_{triple_upper}_LINKER"), clang.display().to_string()),
            (format!("CC_{triple_under}"), clang.display().to_string()),
            (format!("AR_{triple_under}"), toolchain.ndk.ar.display().to_string()),
        ]);
        let comp_so = build_artifact_with_rustc_args(
            &companion_android_lib_spec(
                sdk_root.path(),
                &app.target_directory,
                triple,
                plan.release,
                env_map.clone(),
            ),
            &companion_android_lib_rustc_args(),
        )?;
        let img_so = build_artifact_with_rustc_args(
            &android_image_cabi_spec_for_target(
                sdk_root.path(),
                &app.target_directory,
                triple,
                plan.profile,
                env_map,
            ),
            &android_image_cabi_rustc_args(),
        )?;

        let jni_cache = companion_jni_cache_dir(
            &app.target_directory,
            abi,
            manifest.android.min_sdk,
            plan.release,
        );
        let cfg_args = android_companion_jni_cmake_args(
            &jni_source_dir,
            &jni_cache,
            &toolchain.ndk.toolchain_cmake,
            abi,
            manifest.android.min_sdk,
            plan.release,
            &comp_so,
            &img_so,
            &ninja,
        );
        run_android_checked(
            Command::new("cmake").args(&cfg_args),
            &format!("cmake configure nv_android_shell ({abi})"),
        )?;
        run_android_checked(
            Command::new("cmake")
                .args(["--build"])
                .arg(&jni_cache)
                .args(["--target", "nv_android_shell", "--parallel"]),
            &format!("cmake --build nv_android_shell ({abi})"),
        )?;
        let shell_so = jni_cache.join("libnv_android_shell.so");
        if !shell_so.is_file() {
            return Err(format!(
                "CMake build succeeded but '{}' was not found",
                shell_so.display()
            ));
        }

        let abi_dir = proj.project_dir.join("src/main/jniLibs").join(abi);
        fs::create_dir_all(&abi_dir)
            .map_err(|e| format!("failed to create '{}': {e}", abi_dir.display()))?;
        copy_if_changed(&comp_so, &abi_dir.join(COMPANION_ANDROID_LIB_FILE))?;
        copy_if_changed(&shell_so, &abi_dir.join("libnv_android_shell.so"))?;
        copy_if_changed(&img_so, &abi_dir.join("libnativeview_image.so"))?;
        let libcxx = sysroot_lib
            .join(ndk_sysroot_lib_dir_for_triple(triple))
            .join("libc++_shared.so");
        if !libcxx.is_file() {
            return Err(format!(
                "NDK libc++_shared.so not found for ABI '{abi}' at '{}'",
                libcxx.display()
            ));
        }
        copy_if_changed(&libcxx, &abi_dir.join("libc++_shared.so"))?;
    }

    let gradlew = sdk_root.path().join(if cfg!(windows) {
        "packages/backends/compose/gradlew.bat"
    } else {
        "packages/backends/compose/gradlew"
    });
    let is_release_signed = matches!(signing, ResolvedAndroidSigning::Release(_));
    let tasks: &[&str] =
        if is_release_signed { &["assembleRelease", "bundleRelease"] } else { &["assembleDebug"] };

    let mut cmd = Command::new(&gradlew);
    apply_jdk_env(&mut cmd, &toolchain.jdk);
    for (k, v) in gradle_release_signing_env(&signing) {
        cmd.env(k, v);
    }
    cmd.env("ANDROID_HOME", &toolchain.sdk_root)
        .env("ANDROID_SDK_ROOT", &toolchain.sdk_root)
        .arg("-p")
        .arg(&proj.project_dir)
        .args(tasks)
        .arg("--no-daemon");
    run_android_checked(&mut cmd, &format!("gradlew {}", tasks.join(" ")))?;

    let variant = if is_release_signed { "release" } else { "debug" };
    let built_apk = find_gradle_apk(&proj.project_dir.join("build/outputs/apk").join(variant))?;
    let final_apk = android_companion_apk_path(
        &plan.out_dir,
        &executable,
        &info.package_version,
        !is_release_signed,
    );
    copy_file_ensuring_parent(&built_apk, &final_apk)?;

    let mut secondary = Vec::new();
    if is_release_signed {
        let aab_dir = proj.project_dir.join("build/outputs/bundle/release");
        if let Ok(entries) = fs::read_dir(&aab_dir)
            && let Some(aab) = entries
                .flatten()
                .map(|e| e.path())
                .find(|p| p.extension().and_then(|e| e.to_str()) == Some("aab"))
        {
            let final_aab = android_companion_aab_path(&plan.out_dir, &executable, &info.package_version);
            copy_file_ensuring_parent(&aab, &final_aab)?;
            secondary.push(final_aab);
        }
    }

    Ok(BuiltAppArtifact::CompanionPackage {
        target: BuildTarget::Android,
        primary_artifact: final_apk,
        secondary_artifacts: secondary,
        signed: is_release_signed,
        signing_summary: signing.mode_summary(),
    })
}
