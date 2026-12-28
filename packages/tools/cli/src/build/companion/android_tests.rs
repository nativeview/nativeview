//! Android Companion Compose synthesis, JNI CMake arguments, and signing dry-run parity tests.

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{LinkMode, NvManifest};

use super::android::{
    android_companion_jni_cmake_args, companion_android_lib_rustc_args,
    ndk_clang_prefix_for_triple, ndk_sysroot_lib_dir_for_triple,
    synthesize_companion_compose_project,
};
use super::plan::format_companion_plan_with_env;
use super::resolve_companion_context;
use crate::build::android::tools::NinjaLocation;
use crate::build::host_cache::HostShell;
use crate::build::signing::{MapEnv, SigningCliArgs};
use crate::build::target::{BuildTarget, ResolvedBuildPlan};
use crate::cargo_env::{AppSelector, BuildProfile};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn companion_dir() -> PathBuf {
    repo_root().join("examples/companion")
}

#[test]
fn android_companion_compose_synthesis_and_jni_cmake_args() {
    assert!(companion_android_lib_rustc_args().iter().any(|a| a == "link-arg=-Wl,-soname,libnv_companion_android.so"));
    assert_eq!(ndk_clang_prefix_for_triple("armv7-linux-androideabi"), "armv7a-linux-androideabi");
    assert_eq!(ndk_sysroot_lib_dir_for_triple("armv7-linux-androideabi"), "arm-linux-androideabi");
    assert_eq!(ndk_sysroot_lib_dir_for_triple("x86_64-linux-android"), "x86_64-linux-android");

    let tmp = tempfile::tempdir().expect("tempdir");
    let manifest = NvManifest::load_file(&companion_dir().join("nativeview.toml")).unwrap();
    let info = nativeview_cli::manifest::ManifestAppInfo::new(
        "nativeview-companion",
        "0.1.0",
        "nv_companion",
    );
    let proj_dir = tmp.path().join("android-companion");
    let proj = synthesize_companion_compose_project(
        &proj_dir,
        &companion_dir(),
        &repo_root(),
        Path::new("/opt/android-sdk"),
        &manifest,
        &info,
        true,
    )
    .expect("synthesize companion compose project");

    let settings = fs::read_to_string(&proj.settings_gradle).unwrap();
    assert!(settings.contains("packages/framework/companion/android"));
    assert!(settings.contains("nativeview-companion-android"));
    assert!(settings.contains("packages/modules/camera/android"));
    assert!(settings.contains("packages/modules/media-picker/android"));
    assert!(settings.contains("packages/modules/notifications/android"));
    assert!(settings.contains("packages/modules/gpu-canvas/android"));
    assert!(settings.contains("packages/modules/video/android"));
    assert!(settings.contains("packages/modules/webview/android"));

    let build_kts = fs::read_to_string(&proj.build_gradle).unwrap();
    assert!(build_kts.contains("io.github.nativeview:nativeview-companion-android"));
    assert!(build_kts.contains("\"arm64-v8a\", \"x86_64\""));
    assert!(proj.project_dir.join("proguard-rules.pro").is_file());

    let main_kt = fs::read_to_string(&proj.main_activity_kt).unwrap();
    assert!(main_kt.contains("class MainActivity : NvCompanionActivity()"));
    assert!(main_kt.contains("override fun defaultAllowLocalDev(): Boolean = false"));

    let xml = fs::read_to_string(&proj.manifest_xml).unwrap();
    assert!(xml.contains("android:launchMode=\"singleTask\""));
    assert!(xml.contains("android:name=\"io.github.nativeview.companion.NvCompanionActivity\""));
    assert!(xml.contains("tools:node=\"remove\""));
    assert!(xml.contains("android:scheme=\"nv\""));
    assert!(xml.contains("android:autoVerify=\"true\""));
    roxmltree::Document::parse(&xml).expect("Companion AndroidManifest.xml must be valid XML");

    let args = android_companion_jni_cmake_args(
        Path::new("/sdk/packages/core/host-java/jni"),
        Path::new("/cache/x86_64"),
        Path::new("/ndk/build/cmake/android.toolchain.cmake"),
        "x86_64",
        24,
        true,
        Path::new("/target/x86_64-linux-android/release/libnv_companion_android.so"),
        Path::new("/target/x86_64-linux-android/release/libnativeview_image.so"),
        &NinjaLocation::OnPath,
    );
    assert!(args.iter().any(|a| a == "-DANDROID_ABI=x86_64"));
    assert!(args.iter().any(|a| a == "-DNV_ENABLE_COMPANION=ON"));
    assert!(args.iter().any(|a| a.contains("libnv_companion_android.so")));
    assert!(args.iter().any(|a| a.contains("libnativeview_image.so")));
}

#[test]
fn android_companion_disabled_release_plan_matches_gradle_execution() {
    let root = repo_root();
    let selector = AppSelector { app_path: Some(companion_dir()), package: None };
    let (app, sdk, manifest) = resolve_companion_context(&selector, Some(&root), &root).unwrap();
    let empty_env = MapEnv::default();

    let disabled_plan = ResolvedBuildPlan {
        target: BuildTarget::Android,
        shell: Some(HostShell::Compose),
        web_engine: nativeview_cli::manifest::WebEngine::Wasm,
        out_dir: PathBuf::from("/tmp/nv-companion-out/android"),
        release: true,
        profile: BuildProfile::Release,
        clip_profile: None,
        wire_enabled: true,
        link_mode: LinkMode::Auto,
        static_link: false,
        no_default_features: false,
        features: Vec::new(),
        clip_crate: None,
        companion: true,
        dmg: false,
        signing: SigningCliArgs { sign_mode: Some("disabled".to_owned()), ..Default::default() },
    };
    let out = format_companion_plan_with_env(
        &app, &sdk, &manifest, &disabled_plan, None, false, &empty_env,
    )
    .expect("android disabled release plan");
    assert!(out.contains("assembleRelease --no-daemon"), "{out}");
    assert!(out.contains("-unsigned.apk"), "{out}");
    assert!(out.contains("unsigned multi-ABI .apk"), "{out}");

    // Release without credentials and without explicit sign_mode must fail (no silent debug fallback).
    let mut strict_plan = disabled_plan;
    strict_plan.signing = SigningCliArgs::default();
    let err = format_companion_plan_with_env(
        &app, &sdk, &manifest, &strict_plan, None, false, &empty_env,
    )
    .expect_err("release companion without credentials must not fall back to debug");
    assert!(err.contains("refusing to fall back to debug"), "{err}");
}
