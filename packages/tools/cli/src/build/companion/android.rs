//! Live multi-ABI Android (`arm64-v8a` + `x86_64`) `.apk` + `.aab` Companion packaging.

use std::collections::BTreeMap;
use std::fs;
use std::process::Command;

use nativeview_cli::manifest::NvManifest;

use super::commands::{android_companion_aab_path, android_companion_apk_path};
use super::{android_abi_rust_triple, companion_android_lib_spec, COMPANION_ANDROID_LIB_FILE};
use crate::build::android::bundle::{
    android_debug_keystore, android_image_cabi_rustc_args, android_image_cabi_spec_for_target,
    copy_if_changed, find_gradle_apk, run_checked as run_android_checked,
};
use crate::build::android::compose::{compose_project_dir, synthesize_compose_project};
use crate::build::android::tools::{
    apply_jdk_env, locate_ndk_clang_in, AndroidToolchain, JdkRequirement,
};
use crate::build::signing::android::{
    gradle_release_signing_env, resolve_android_signing, ResolvedAndroidSigning,
};
use crate::build::signing::OsEnv;
use crate::build::target::{BuildTarget, BuiltAppArtifact, ResolvedBuildPlan};
use crate::build::web_bundle::copy_file_ensuring_parent;
use crate::cargo_env::{build_artifact, build_artifact_with_rustc_args, AppContext, NvSdkRoot};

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

    let project_dir = compose_project_dir(&app.target_directory, &app.lib_name);
    let proj = synthesize_compose_project(
        &project_dir,
        &app.manifest_dir,
        sdk_root.path(),
        &toolchain.sdk_root,
        manifest,
        &info,
        &app.host_modules,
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
            let prefix = match triple {
                "x86_64-linux-android" => "x86_64-linux-android",
                "armv7-linux-androideabi" => "armv7a-linux-androideabi",
                "i686-linux-android" => "i686-linux-android",
                _ => triple,
            };
            let suffix = if cfg!(windows) { "-clang.cmd" } else { "-clang" };
            let exact = prebuilt_bin.join(format!("{prefix}{}{suffix}", manifest.android.min_sdk));
            if exact.is_file() {
                exact
            } else {
                locate_ndk_clang_in(prebuilt_bin, manifest.android.min_sdk, cfg!(windows))?
            }
        };
        let triple_upper = triple.to_ascii_uppercase().replace('-', "_");
        let triple_under = triple.replace('-', "_");
        let env_map = BTreeMap::from([
            (format!("CARGO_TARGET_{triple_upper}_LINKER"), clang.display().to_string()),
            (format!("CC_{triple_under}"), clang.display().to_string()),
            (format!("AR_{triple_under}"), toolchain.ndk.ar.display().to_string()),
        ]);
        let comp_so = build_artifact(&companion_android_lib_spec(
            sdk_root.path(),
            &app.target_directory,
            triple,
            plan.release,
            env_map.clone(),
        ))?;
        let img_so = build_artifact_with_rustc_args(
            &android_image_cabi_spec_for_target(
                sdk_root.path(),
                &app.target_directory,
                triple,
                plan.release,
                env_map,
            ),
            &android_image_cabi_rustc_args(),
        )?;
        let abi_dir = proj.project_dir.join("src/main/jniLibs").join(abi);
        fs::create_dir_all(&abi_dir)
            .map_err(|e| format!("failed to create '{}': {e}", abi_dir.display()))?;
        copy_if_changed(&comp_so, &abi_dir.join(COMPANION_ANDROID_LIB_FILE))?;
        copy_if_changed(&img_so, &abi_dir.join("libnativeview_image.so"))?;
        let libcxx = sysroot_lib.join(triple).join("libc++_shared.so");
        if libcxx.is_file() {
            copy_if_changed(&libcxx, &abi_dir.join("libc++_shared.so"))?;
        }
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
