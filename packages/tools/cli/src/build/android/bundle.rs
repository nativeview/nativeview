//! Android APK builder orchestration for `nv build/run -t android` (`--shell view` and
//! `--shell compose`).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_cli::manifest::{AndroidShell, NvManifest};

use super::compose::{compose_project_dir, synthesize_compose_project};
use super::tools::{
    apply_jdk_env, detect_ninja_for_android, AndroidToolchain, JdkRequirement, NdkTools,
    NinjaLocation,
};
use super::view::build_android_view_apk;
use crate::build::host_cache::{
    cmake_build_type, expected_cmake_generator, host_variant_suffix, modules_cache_key,
    push_cmake_dead_strip_args, reset_stale_cmake_cache, CmakeDeadStripTarget,
};
use crate::build::options::AppFeatureSelection;
use crate::build::signing::android::{
    apply_gradle_signing_env, resolve_android_signing, ResolvedAndroidSigning,
};
use crate::build::signing::{OsEnv, SigningCliArgs};
use crate::build::static_leaf::{build_static_app_lib, StaticLeafSpec};
use crate::build::web_bundle::copy_file_ensuring_parent;
use crate::cargo_env::{
    build_artifact, build_artifact_with_rustc_args, AppContext, ArtifactKind, BuildArtifactSpec,
    BuildProfile, NvSdkRoot,
};

pub(crate) const ANDROID_RUST_TARGET: &str = "aarch64-linux-android";

/// Relative SDK path to the shared Android/JVM JNI runtime CMake project (`libnv_android_shell`).
pub(crate) const ANDROID_JNI_CMAKE_DIR: &str = "packages/core/host-java/jni";

/// Built Android APK metadata returned by [`build_android_apk`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BuiltAndroidApk {
    pub apk_path: PathBuf,
    pub app_id: String,
    pub shell: AndroidShell,
}

/// Shared native Android arm64-v8a artifacts used by both `view` and `compose` shells.
pub(crate) struct AndroidNativeLibs {
    pub shell_so: PathBuf,
    pub image_so: PathBuf,
    pub app_so: Option<PathBuf>,
    pub libcxx_shared: PathBuf,
}

/// Shared CMake build cache dir for `libnv_android_shell.so`:
/// `<target_dir>/nv-hosts/android-shell-arm64-v8a-api<min_sdk>-<profile>[-nowire][-size][-static-<key>][-<modules_key>]/`.
pub(crate) fn android_shell_cache_dir(
    target_dir: &Path,
    min_sdk: u32,
    profile: BuildProfile,
    wire_enabled: bool,
    static_app_key: Option<&str>,
    modules: &[String],
) -> PathBuf {
    let prof = if profile.is_release() { "release" } else { "debug" };
    let variant = host_variant_suffix(wire_enabled, profile.is_size_opt(), static_app_key);
    let mod_suffix = if modules.is_empty() {
        String::new()
    } else {
        format!("-{}", modules_cache_key(modules))
    };
    target_dir
        .join("nv-hosts")
        .join(format!("android-shell-arm64-v8a-api{min_sdk}-{prof}{variant}{mod_suffix}"))
}

/// Cached debug signing keystore path: `<target_dir>/nv-hosts/debug.keystore`.
pub(crate) fn android_debug_keystore(target_dir: &Path) -> PathBuf {
    target_dir.join("nv-hosts").join("debug.keystore")
}

/// Final APK output path: `<out_dir>/<lib_name>-<profile>.apk`.
pub(crate) fn android_apk_output_path(out_dir: &Path, lib_name: &str, release: bool) -> PathBuf {
    let profile = if release { "release" } else { "debug" };
    out_dir.join(format!("{lib_name}-{profile}.apk"))
}

/// Final APK output path resolved for the active signing mode so View, Compose, and dry-run plans
/// share identical naming (`*-release.apk`, `*-debug.apk`, `*-release-unsigned.apk`, `*-debug-unsigned.apk`).
pub(crate) fn android_apk_output_path_for_signing(
    out_dir: &Path,
    lib_name: &str,
    release: bool,
    signing: &ResolvedAndroidSigning,
) -> PathBuf {
    match signing {
        ResolvedAndroidSigning::Release(_) => android_apk_output_path(out_dir, lib_name, true),
        ResolvedAndroidSigning::Debug { .. } => android_apk_output_path(out_dir, lib_name, false),
        ResolvedAndroidSigning::Disabled => out_dir.join(format!(
            "{lib_name}-{}-unsigned.apk",
            if release { "release" } else { "debug" }
        )),
    }
}

/// Resolves the Compose Gradle assemble task and output variant directory for `release` + `signing`.
pub(crate) fn android_compose_gradle_task(
    release: bool,
    signing: &ResolvedAndroidSigning,
) -> (&'static str, &'static str) {
    let use_release = match signing {
        ResolvedAndroidSigning::Release(_) => true,
        ResolvedAndroidSigning::Disabled => release,
        ResolvedAndroidSigning::Debug { .. } => false,
    };
    if use_release { ("assembleRelease", "release") } else { ("assembleDebug", "debug") }
}

pub(crate) fn ndk_cargo_env(ndk: &NdkTools) -> BTreeMap<String, String> {
    let clang = ndk.clang_aa64.display().to_string();
    let ar = ndk.ar.display().to_string();
    BTreeMap::from([
        ("CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER".to_owned(), clang.clone()),
        ("CC_aarch64_linux_android".to_owned(), clang),
        ("AR_aarch64_linux_android".to_owned(), ar),
    ])
}

pub(crate) fn android_runtime_spec_for_target(
    sdk_root: &Path,
    target_dir: &Path,
    target_triple: &str,
    profile: BuildProfile,
    wire_enabled: bool,
    env: BTreeMap<String, String>,
) -> BuildArtifactSpec {
    BuildArtifactSpec {
        manifest_path: Some(sdk_root.join("Cargo.toml")),
        working_dir: sdk_root.to_path_buf(),
        package: "nativeview-runtime".to_owned(),
        package_id: String::new(),
        artifact_name: "nv_runtime".to_owned(),
        kind: ArtifactKind::Staticlib,
        crate_type_override: Some("staticlib"),
        target_triple: Some(target_triple.to_owned()),
        no_default_features: !wire_enabled,
        features: Vec::new(),
        profile,
        custom_profile: None,
        locked: sdk_root.join("Cargo.lock").is_file(),
        target_dir: Some(target_dir.to_path_buf()),
        env,
        expected_suffix: ".a".to_owned(),
    }
}

pub(crate) fn android_runtime_spec(
    sdk_root: &Path, target_dir: &Path, profile: BuildProfile, wire_enabled: bool, env: BTreeMap<String, String>,
) -> BuildArtifactSpec {
    android_runtime_spec_for_target(sdk_root, target_dir, ANDROID_RUST_TARGET, profile, wire_enabled, env)
}

pub(crate) fn android_image_cabi_spec_for_target(
    sdk_root: &Path,
    target_dir: &Path,
    target_triple: &str,
    profile: BuildProfile,
    env: BTreeMap<String, String>,
) -> BuildArtifactSpec {
    BuildArtifactSpec {
        manifest_path: Some(sdk_root.join("Cargo.toml")),
        working_dir: sdk_root.to_path_buf(),
        package: "nativeview-image".to_owned(),
        package_id: String::new(),
        artifact_name: "nativeview_image".to_owned(),
        kind: ArtifactKind::Cdylib,
        crate_type_override: Some("cdylib"),
        target_triple: Some(target_triple.to_owned()),
        no_default_features: false,
        features: vec!["c-api".to_owned()],
        profile,
        custom_profile: None,
        locked: sdk_root.join("Cargo.lock").is_file(),
        target_dir: Some(target_dir.to_path_buf()),
        env,
        expected_suffix: ".so".to_owned(),
    }
}

pub(crate) fn android_image_cabi_rustc_args() -> Vec<String> {
    vec!["-C".to_owned(), "link-arg=-Wl,-soname,libnativeview_image.so".to_owned()]
}

pub(crate) fn android_app_cdylib_spec(
    app: &AppContext,
    profile: BuildProfile,
    features: AppFeatureSelection<'_>,
    env: BTreeMap<String, String>,
) -> BuildArtifactSpec {
    super::multi_abi::android_app_cdylib_spec_for_target(app, ANDROID_RUST_TARGET, profile, features, env)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn android_cmake_configure_args(
    source_dir: &Path,
    build_dir: &Path,
    toolchain_cmake: &Path,
    min_sdk: u32,
    profile: BuildProfile,
    modules: &[String],
    prebuilt_runtime_lib: &Path,
    static_app: bool,
    prebuilt_image_lib: &Path,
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
    args.push("-DANDROID_ABI=arm64-v8a".to_owned());
    args.push(format!("-DANDROID_PLATFORM=android-{min_sdk}"));
    args.push("-DANDROID_STL=c++_shared".to_owned());
    args.push(format!("-DCMAKE_BUILD_TYPE={}", cmake_build_type(profile)));
    args.push("-DNV_SKIP_CODEGEN=ON".to_owned());
    args.push(format!("-DNV_RUNTIME_PREBUILT_LIB={}", prebuilt_runtime_lib.display()));
    if static_app {
        args.push("-DNV_STATIC_APP=1".to_owned());
    }
    args.push(format!("-DNV_IMAGE_CACHE_PREBUILT_LIB={}", prebuilt_image_lib.display()));
    args.push(format!("-DNV_MODULES={}", modules.join(";")));
    if profile.is_size_opt() {
        push_cmake_dead_strip_args(&mut args, CmakeDeadStripTarget::LinuxOrAndroid);
    }
    args
}

fn paths_same_or_canonical(a: &Path, b: &Path) -> bool {
    a == b || matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(ca), Ok(cb)) if ca == cb)
}

fn reset_stale_android_cmake_cache(
    build_dir: &Path,
    source_dir: &Path,
    expected_gen: Option<&str>,
    min_sdk: u32,
    toolchain_cmake: &Path,
) -> Result<(), String> {
    if reset_stale_cmake_cache(build_dir, source_dir, expected_gen)? {
        return Ok(());
    }
    let cache = build_dir.join("CMakeCache.txt");
    if !cache.is_file() {
        return Ok(());
    }
    let text = fs::read_to_string(&cache)
        .map_err(|e| format!("failed to read '{}': {e}", cache.display()))?;
    let expected_platform = format!("android-{min_sdk}");
    let cached_platform = text
        .lines()
        .find_map(|l| {
            l.strip_prefix("ANDROID_PLATFORM:STRING=")
                .or_else(|| l.strip_prefix("ANDROID_PLATFORM:UNINITIALIZED="))
        })
        .map(str::trim);
    let cached_tc = text
        .lines()
        .find_map(|l| {
            l.strip_prefix("CMAKE_TOOLCHAIN_FILE:FILEPATH=")
                .or_else(|| l.strip_prefix("CMAKE_TOOLCHAIN_FILE:UNINITIALIZED="))
        })
        .map(str::trim);
    let platform_mismatch = cached_platform.is_some_and(|v| v != expected_platform);
    let tc_mismatch = cached_tc.is_some_and(|v| !paths_same_or_canonical(Path::new(v), toolchain_cmake));
    if platform_mismatch || tc_mismatch {
        fs::remove_dir_all(build_dir).map_err(|e| {
            format!("failed to clear stale Android CMake cache '{}': {e}", build_dir.display())
        })?;
    }
    Ok(())
}

pub(crate) fn run_checked(cmd: &mut Command, label: &str) -> Result<(), String> {
    let status = cmd.status().map_err(|e| format!("failed to run `{label}`: {e}"))?;
    if !status.success() {
        return Err(format!("`{label}` failed with {status}"));
    }
    Ok(())
}

/// Copies `src` to `dst` only when `dst` is missing or differs in length/bytes (preserving mtimes
/// for Gradle's up-to-date fingerprinting).
pub(crate) fn copy_if_changed(src: &Path, dst: &Path) -> Result<bool, String> {
    if !src.is_file() {
        return Err(format!("required asset not found: '{}'", src.display()));
    }
    if let (Ok(sm), Ok(dm)) = (fs::metadata(src), fs::metadata(dst))
        && sm.len() == dm.len()
        && fs::read(src).ok() == fs::read(dst).ok()
    {
        return Ok(false);
    }
    copy_file_ensuring_parent(src, dst)?;
    Ok(true)
}

#[allow(clippy::too_many_arguments)]
fn build_shared_android_native_libs(
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    min_sdk: u32,
    profile: BuildProfile,
    wire_enabled: bool,
    static_link: bool,
    features: AppFeatureSelection<'_>,
    pair_only: bool,
    toolchain: &AndroidToolchain,
    jni_modules: &[String],
) -> Result<AndroidNativeLibs, String> {
    if !pair_only {
        crate::web_shell::ensure_rustup_target(&app.manifest_dir, ANDROID_RUST_TARGET)?;
    }
    if !sdk_root.is_packaged_sdk() && (pair_only || sdk_root.path() != app.manifest_dir) {
        crate::web_shell::ensure_rustup_target(sdk_root.path(), ANDROID_RUST_TARGET)?;
    }

    println!("==> Generating NV host ABI bindings...");
    crate::codegen::ensure_sdk_abi_headers(sdk_root)?;

    let env = ndk_cargo_env(&toolchain.ndk);

    let app_so = if pair_only {
        println!("==> Skipping Android app cdylib (--pair-only thin pairing shell)...");
        None
    } else if static_link {
        None
    } else {
        println!("==> Cross-compiling app cdylib '{}' ({ANDROID_RUST_TARGET})...", app.package_name);
        let mut rargs = Vec::new();
        crate::build::hygiene::elf_align::push_android_16kb_rustc_args(&mut rargs, ANDROID_RUST_TARGET);
        Some(build_artifact_with_rustc_args(&android_app_cdylib_spec(app, profile, features, env.clone()), &rargs)?)
    };

    if sdk_root.is_packaged_sdk() {
        let prebuilt_dir = crate::cargo_env::sdk::resolve_prebuilt_android_runtime(sdk_root)?
            .ok_or_else(|| {
                format!(
                    "packaged SDK at '{}' does not provide a prebuilt Android runtime (`runtime[\"android-all\"]`); reinstall with `nv sdk install --force`",
                    sdk_root.path().display()
                )
            })?;
        let shell_so = prebuilt_dir.join("jniLibs/arm64-v8a/libnv_android_shell.so");
        if !shell_so.is_file() {
            return Err(format!(
                "packaged SDK Android runtime at '{}' is missing `jniLibs/arm64-v8a/libnv_android_shell.so` (reinstall with `nv sdk install --force`)",
                prebuilt_dir.display()
            ));
        }
        let image_so = prebuilt_dir.join("jniLibs/arm64-v8a/libnativeview_image.so");
        if !image_so.is_file() {
            return Err(format!(
                "packaged SDK Android runtime at '{}' is missing `jniLibs/arm64-v8a/libnativeview_image.so` (reinstall with `nv sdk install --force`)",
                prebuilt_dir.display()
            ));
        }
        return Ok(AndroidNativeLibs {
            shell_so,
            image_so,
            app_so,
            libcxx_shared: toolchain.ndk.libcxx_shared.clone(),
        });
    }

    let (runtime_lib, static_app_key) = if static_link && !pair_only {
        let leaf_spec = StaticLeafSpec::for_app(
            app,
            sdk_root.path(),
            wire_enabled,
            features,
            profile,
            Some(ANDROID_RUST_TARGET),
            env.clone(),
            false,
        );
        println!(
            "==> Building unified static runtime+app archive '{}' ({ANDROID_RUST_TARGET})...",
            app.package_name
        );
        let built = build_static_app_lib(&leaf_spec)?;
        (built.archive_path, Some(built.cache_key))
    } else {
        println!("==> Prebuilding nativeview-runtime staticlib ({ANDROID_RUST_TARGET})...");
        let rt = build_artifact(&android_runtime_spec(
            sdk_root.path(),
            &app.target_directory,
            profile,
            wire_enabled,
            env.clone(),
        ))?;
        (rt, None)
    };

    println!("==> Prebuilding nativeview-image c-api cdylib ({ANDROID_RUST_TARGET})...");
    let mut img_args = android_image_cabi_rustc_args();
    crate::build::hygiene::elf_align::push_android_16kb_rustc_args(&mut img_args, ANDROID_RUST_TARGET);
    let image_so = build_artifact_with_rustc_args(
        &android_image_cabi_spec_for_target(sdk_root.path(), &app.target_directory, ANDROID_RUST_TARGET, profile, env),
        &img_args,
    )?;

    let source_dir = sdk_root.path().join(ANDROID_JNI_CMAKE_DIR);
    if !source_dir.join("CMakeLists.txt").is_file() {
        return Err(format!("missing Android JNI CMakeLists.txt at '{}'", source_dir.display()));
    }
    let ninja = detect_ninja_for_android(&toolchain.sdk_root);
    if cfg!(windows) && ninja == NinjaLocation::Missing {
        return Err(
            "Ninja is required for Android NDK CMake builds on Windows (Visual Studio generator rejects android.toolchain.cmake); install Ninja on PATH or install Android SDK CMake (`sdkmanager \"cmake;3.22.1\"`)"
                .to_owned(),
        );
    }
    let use_ninja = ninja != NinjaLocation::Missing;
    let cache_dir = android_shell_cache_dir(
        &app.target_directory,
        min_sdk,
        profile,
        wire_enabled,
        static_app_key.as_deref(),
        jni_modules,
    );
    reset_stale_android_cmake_cache(
        &cache_dir,
        &source_dir,
        expected_cmake_generator(use_ninja),
        min_sdk,
        &toolchain.ndk.toolchain_cmake,
    )?;

    let cfg_args = android_cmake_configure_args(
        &source_dir,
        &cache_dir,
        &toolchain.ndk.toolchain_cmake,
        min_sdk,
        profile,
        jni_modules,
        &runtime_lib,
        static_app_key.is_some(),
        &image_so,
        &ninja,
    );
    println!("==> Configuring libnv_android_shell.so (arm64-v8a, android-{min_sdk})...");
    run_checked(Command::new("cmake").args(&cfg_args), "cmake configure nv_android_shell")?;

    println!("==> Building libnv_android_shell.so...");
    run_checked(
        Command::new("cmake")
            .args(["--build"])
            .arg(&cache_dir)
            .args(["--target", "nv_android_shell", "--parallel"]),
        "cmake --build nv_android_shell",
    )?;

    let shell_so = cache_dir.join("libnv_android_shell.so");
    if !shell_so.is_file() {
        return Err(format!("CMake build succeeded but '{}' was not found", shell_so.display()));
    }
    Ok(AndroidNativeLibs { shell_so, image_so, app_so, libcxx_shared: toolchain.ndk.libcxx_shared.clone() })
}

/// Locates the assembled APK in Gradle's output directory, preferring AGP's `output-metadata.json`
/// (`elements[0].outputFile`) and falling back to non-unsigned `.apk` files.
pub(crate) fn find_gradle_apk(apk_dir: &Path) -> Result<PathBuf, String> {
    let meta_path = apk_dir.join("output-metadata.json");
    if let Ok(raw) = fs::read_to_string(&meta_path)
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
        && let Some(file) = val
            .pointer("/elements/0/outputFile")
            .and_then(serde_json::Value::as_str)
            .filter(|s| !s.is_empty())
    {
        let cand = apk_dir.join(file);
        if cand.is_file() {
            return Ok(cand);
        }
    }

    let mut apks: Vec<PathBuf> = fs::read_dir(apk_dir)
        .map_err(|e| format!("failed to read Gradle APK output dir '{}': {e}", apk_dir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("apk") && p.is_file())
        .collect();
    apks.sort();
    if let Some(signed) = apks.iter().find(|p| {
        !p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with("-unsigned.apk"))
    }) {
        return Ok(signed.clone());
    }
    apks.into_iter().next().ok_or_else(|| {
        format!("Gradle build succeeded but no .apk file was found in '{}'", apk_dir.display())
    })
}

#[allow(clippy::too_many_arguments)]
fn build_android_compose_apk(
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    out_dir: &Path,
    release: bool,
    toolchain: &AndroidToolchain,
    libs: &AndroidNativeLibs,
    signing: &ResolvedAndroidSigning,
) -> Result<PathBuf, String> {
    let gradlew = sdk_root.path().join(if cfg!(windows) { "packages/backends/compose/gradlew.bat" } else { "packages/backends/compose/gradlew" });
    if !gradlew.is_file() {
        return Err(format!("missing Compose Gradle wrapper at '{}'", gradlew.display()));
    }

    let project_dir = compose_project_dir(&app.target_directory, &app.lib_name);
    let info = app.manifest_app_info();
    println!("==> Synthesizing cached Android Compose project in {}...", project_dir.display());
    let proj = synthesize_compose_project(&project_dir, &app.manifest_dir, sdk_root.path(), &toolchain.sdk_root, manifest, &info, &app.host_modules)?;

    copy_if_changed(&libs.shell_so, &proj.jni_arm64_dir.join("libnv_android_shell.so"))?;
    copy_if_changed(&libs.image_so, &proj.jni_arm64_dir.join("libnativeview_image.so"))?;
    let dst_app_so = proj.jni_arm64_dir.join("libnv_app.so");
    if let Some(app_so) = &libs.app_so { copy_if_changed(app_so, &dst_app_so)?; } else if dst_app_so.exists() { let _ = fs::remove_file(&dst_app_so); }
    copy_if_changed(&libs.libcxx_shared, &proj.jni_arm64_dir.join("libc++_shared.so"))?;
    let compose_assets_dir = proj.project_dir.join("src/main/assets");
    crate::build::assets_stage::stage_assets(&crate::build::assets_stage::AssetStageSpec {
        manifest_dir: &app.manifest_dir, bundle_root: &compose_assets_dir, cdn_out_dir: out_dir, assets: &manifest.assets, bundle_is_assets_dir: true,
    })?;
    let abi = manifest.android.abis.first().map(String::as_str).or(Some("arm64-v8a"));
    crate::build::package::updater_config::stage_updater_config_if_needed(manifest, &info, Some("android"), abi, &app.host_modules, &compose_assets_dir)?;

    let (task, variant_dir) = android_compose_gradle_task(release, signing);
    println!("==> Assembling Android Compose APK via gradlew ({task}, signing: {})...", signing.mode_summary());
    let mut cmd = Command::new(&gradlew);
    apply_jdk_env(&mut cmd, &toolchain.jdk);
    apply_gradle_signing_env(&mut cmd, signing);
    cmd.env("ANDROID_HOME", &toolchain.sdk_root).env("ANDROID_SDK_ROOT", &toolchain.sdk_root)
        .arg("-p").arg(&proj.project_dir).arg(task).arg("--no-daemon");
    run_checked(&mut cmd, &format!("gradlew {task}"))?;
    let gradle_apk = find_gradle_apk(&proj.project_dir.join("build/outputs/apk").join(variant_dir))?;
    let final_apk = android_apk_output_path_for_signing(out_dir, &app.lib_name, release, signing);
    copy_file_ensuring_parent(&gradle_apk, &final_apk)?;
    crate::build::hygiene::elf_align::verify_android_archive_16kb(&final_apk, false)?;
    Ok(final_apk)
}

/// Builds a signed `arm64-v8a` Android APK for `--shell view` or `--shell compose`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_android_apk(
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    shell: AndroidShell,
    out_dir: &Path,
    profile: BuildProfile,
    wire_enabled: bool,
    static_link: bool,
    features: AppFeatureSelection<'_>,
    pair_only: bool,
    signing_cli: &SigningCliArgs,
) -> Result<BuiltAndroidApk, String> {
    let release = profile.is_release();
    let info = app.manifest_app_info();
    let app_id = manifest.resolved_android_id(&info).map_err(|e| e.to_string())?;
    let debug_ks = android_debug_keystore(&app.target_directory);
    let signing = resolve_android_signing(manifest, signing_cli, debug_ks, release, &app.manifest_dir, &OsEnv)?;

    let jdk_req = if shell == AndroidShell::View { JdkRequirement::HotSpotAny } else { JdkRequirement::HotSpotGradle };
    let toolchain = AndroidToolchain::discover(manifest.android.min_sdk, shell == AndroidShell::View, jdk_req)?;
    if toolchain.jdk.switched && let Some(home) = &toolchain.jdk.java_home {
        println!("==> Selected HotSpot JDK for Android ({} build): {}", shell.as_str(), home.display());
    }

    // View shell registers only app module leaves (pruned JNI); Compose shell registers the standard pack (full JNI).
    let jni_modules: &[String] = if shell == AndroidShell::View { &app.host_modules } else { &[] };
    let (pruned_manifest, prune_report) = crate::build::hygiene::permissions::prune_unreachable_permissions(
        manifest, &app.host_modules, &app.module_permissions, wire_enabled,
    );
    if let Some(msg) = prune_report.summary_line() { println!("==> Android packaging hygiene: {msg}"); }
    if !sdk_root.is_packaged_sdk() {
        crate::build::hygiene::r8_rules::verify_sdk_android_r8_keep_rules(sdk_root.path(), jni_modules)?;
    }
    let libs = build_shared_android_native_libs(
        app, sdk_root, pruned_manifest.android.min_sdk, profile, wire_enabled, static_link, features, pair_only, &toolchain, jni_modules,
    )?;
    let mut so_check: Vec<(&str, &Path)> = vec![("arm64-v8a", &libs.shell_so), ("arm64-v8a", &libs.image_so), ("arm64-v8a", &libs.libcxx_shared)];
    if let Some(ref app_so) = libs.app_so { so_check.push(("arm64-v8a", app_so.as_path())); }
    crate::build::hygiene::elf_align::verify_android_so_list_16kb(so_check)?;
    let apk_path = match shell {
        AndroidShell::View => build_android_view_apk(app, sdk_root, &pruned_manifest, out_dir, release, "arm64-v8a", &toolchain, &libs, &signing)?,
        AndroidShell::Compose => build_android_compose_apk(app, sdk_root, &pruned_manifest, out_dir, release, &toolchain, &libs, &signing)?,
    };
    Ok(BuiltAndroidApk { apk_path, app_id, shell })
}
