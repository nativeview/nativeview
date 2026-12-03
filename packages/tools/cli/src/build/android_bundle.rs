//! Android APK builder & `adb` launcher for `nve build/run -t android` (`--shell view` and
//! `--shell compose`).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nve_cli::manifest::{AndroidShell, NveManifest};

use super::android_compose::{compose_project_dir, synthesize_compose_project};
use super::android_tools::{
    apply_jdk_env, detect_adb, detect_android_sdk_root, AndroidToolchain, JdkRequirement, NdkTools,
};
use super::host_cache::{cmake_build_type, expected_cmake_generator, reset_stale_cmake_cache};
use super::web_bundle::copy_file_ensuring_parent;
use crate::cargo_env::{
    build_artifact, AppContext, ArtifactKind, BuildArtifactSpec, NveSdkRoot,
};

pub(crate) const ANDROID_RUST_TARGET: &str = "aarch64-linux-android";

/// Built Android APK metadata returned by [`build_android_apk`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BuiltAndroidApk {
    pub apk_path: PathBuf,
    pub app_id: String,
    pub shell: AndroidShell,
}

/// Shared native Android arm64-v8a artifacts used by both `view` and `compose` shells.
struct AndroidNativeLibs {
    shell_so: PathBuf,
    app_so: PathBuf,
    libcxx_shared: PathBuf,
}

/// Shared CMake build cache dir for `libnve_android_shell.so`:
/// `<target_dir>/nve-hosts/android-shell-arm64-v8a-<profile>/`.
pub(crate) fn android_shell_cache_dir(target_dir: &Path, release: bool) -> PathBuf {
    let profile = if release { "release" } else { "debug" };
    target_dir.join("nve-hosts").join(format!("android-shell-arm64-v8a-{profile}"))
}

/// Cached debug signing keystore path: `<target_dir>/nve-hosts/debug.keystore`.
pub(crate) fn android_debug_keystore(target_dir: &Path) -> PathBuf {
    target_dir.join("nve-hosts").join("debug.keystore")
}

/// Final APK output path: `<out_dir>/<lib_name>-<profile>.apk`.
pub(crate) fn android_apk_output_path(out_dir: &Path, lib_name: &str, release: bool) -> PathBuf {
    let profile = if release { "release" } else { "debug" };
    out_dir.join(format!("{lib_name}-{profile}.apk"))
}

/// Android `am start -n` component name for `view` vs `compose`.
pub(crate) fn android_launch_component(app_id: &str, shell: AndroidShell) -> String {
    match shell {
        AndroidShell::Compose => format!("{app_id}/.MainActivity"),
        AndroidShell::View => format!("{app_id}/dev.nve.android.NveMainActivity"),
    }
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

pub(crate) fn android_runtime_spec(
    sdk_root: &Path,
    target_dir: &Path,
    release: bool,
    env: BTreeMap<String, String>,
) -> BuildArtifactSpec {
    BuildArtifactSpec {
        manifest_path: Some(sdk_root.join("Cargo.toml")),
        working_dir: sdk_root.to_path_buf(),
        package: "nve-runtime".to_owned(),
        package_id: String::new(),
        artifact_name: "nve_runtime".to_owned(),
        kind: ArtifactKind::Staticlib,
        crate_type_override: Some("staticlib"),
        target_triple: Some(ANDROID_RUST_TARGET.to_owned()),
        no_default_features: false,
        features: Vec::new(),
        release,
        locked: sdk_root.join("Cargo.lock").is_file(),
        target_dir: Some(target_dir.to_path_buf()),
        env,
        expected_suffix: ".a".to_owned(),
    }
}

pub(crate) fn android_app_cdylib_spec(
    app: &AppContext,
    release: bool,
    env: BTreeMap<String, String>,
) -> BuildArtifactSpec {
    BuildArtifactSpec {
        manifest_path: Some(app.manifest_path.clone()),
        working_dir: app.manifest_dir.clone(),
        package: app.package_name.clone(),
        package_id: app.package_id.clone(),
        artifact_name: app.lib_name.clone(),
        kind: ArtifactKind::Cdylib,
        crate_type_override: None,
        target_triple: Some(ANDROID_RUST_TARGET.to_owned()),
        no_default_features: false,
        features: Vec::new(),
        release,
        locked: app.has_lockfile,
        target_dir: Some(app.target_directory.clone()),
        env,
        expected_suffix: ".so".to_owned(),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn android_cmake_configure_args(
    source_dir: &Path,
    build_dir: &Path,
    toolchain_cmake: &Path,
    min_sdk: u32,
    release: bool,
    prebuilt_runtime_lib: &Path,
    use_ninja: bool,
) -> Vec<String> {
    let mut args = vec![
        "-S".to_owned(),
        source_dir.display().to_string(),
        "-B".to_owned(),
        build_dir.display().to_string(),
    ];
    if use_ninja {
        args.push("-G".to_owned());
        args.push("Ninja".to_owned());
    }
    args.push(format!("-DCMAKE_TOOLCHAIN_FILE={}", toolchain_cmake.display()));
    args.push("-DANDROID_ABI=arm64-v8a".to_owned());
    args.push(format!("-DANDROID_PLATFORM=android-{min_sdk}"));
    args.push("-DANDROID_STL=c++_shared".to_owned());
    args.push(format!("-DCMAKE_BUILD_TYPE={}", cmake_build_type(release)));
    args.push("-DNVE_SKIP_CODEGEN=ON".to_owned());
    args.push(format!("-DNVE_RUNTIME_PREBUILT_LIB={}", prebuilt_runtime_lib.display()));
    args
}

fn has_ninja() -> bool {
    Command::new("ninja").arg("--version").output().is_ok_and(|o| o.status.success())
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
        .find_map(|l| l.strip_prefix("ANDROID_PLATFORM:STRING=").or_else(|| l.strip_prefix("ANDROID_PLATFORM:UNINITIALIZED=")))
        .map(str::trim);
    let cached_tc = text
        .lines()
        .find_map(|l| l.strip_prefix("CMAKE_TOOLCHAIN_FILE:FILEPATH=").or_else(|| l.strip_prefix("CMAKE_TOOLCHAIN_FILE:UNINITIALIZED=")))
        .map(str::trim);
    let platform_mismatch = cached_platform.is_some_and(|v| v != expected_platform);
    let tc_mismatch = cached_tc.is_some_and(|v| Path::new(v) != toolchain_cmake);
    if platform_mismatch || tc_mismatch {
        fs::remove_dir_all(build_dir).map_err(|e| {
            format!("failed to clear stale Android CMake cache '{}': {e}", build_dir.display())
        })?;
    }
    Ok(())
}

fn run_checked(cmd: &mut Command, label: &str) -> Result<(), String> {
    let status = cmd.status().map_err(|e| format!("failed to run `{label}`: {e}"))?;
    if !status.success() {
        return Err(format!("`{label}` failed with {status}"));
    }
    Ok(())
}

fn build_shared_android_native_libs(
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    min_sdk: u32,
    release: bool,
    toolchain: &AndroidToolchain,
) -> Result<AndroidNativeLibs, String> {
    println!("==> Generating NVE host ABI bindings...");
    crate::codegen::run_codegen_abi(sdk_root.path(), false)?;

    let env = ndk_cargo_env(&toolchain.ndk);

    println!("==> Prebuilding nve-runtime staticlib ({ANDROID_RUST_TARGET})...");
    let runtime_lib = build_artifact(&android_runtime_spec(
        sdk_root.path(),
        &app.target_directory,
        release,
        env.clone(),
    ))?;

    println!("==> Cross-compiling app cdylib '{}' ({ANDROID_RUST_TARGET})...", app.package_name);
    let app_so = build_artifact(&android_app_cdylib_spec(app, release, env))?;

    let source_dir = sdk_root.path().join("hosts/android-shell");
    if !source_dir.join("CMakeLists.txt").is_file() {
        return Err(format!("missing Android shell CMakeLists.txt at '{}'", source_dir.display()));
    }
    let cache_dir = android_shell_cache_dir(&app.target_directory, release);
    let use_ninja = has_ninja();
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
        release,
        &runtime_lib,
        use_ninja,
    );
    println!("==> Configuring libnve_android_shell.so (arm64-v8a, android-{min_sdk})...");
    run_checked(Command::new("cmake").args(&cfg_args), "cmake configure nve_android_shell")?;

    println!("==> Building libnve_android_shell.so...");
    run_checked(
        Command::new("cmake")
            .args(["--build"])
            .arg(&cache_dir)
            .args(["--target", "nve_android_shell", "--parallel"]),
        "cmake --build nve_android_shell",
    )?;

    let shell_so = cache_dir.join("libnve_android_shell.so");
    if !shell_so.is_file() {
        return Err(format!(
            "CMake build succeeded but '{}' was not found",
            shell_so.display()
        ));
    }
    Ok(AndroidNativeLibs {
        shell_so,
        app_so,
        libcxx_shared: toolchain.ndk.libcxx_shared.clone(),
    })
}

fn collect_files_with_ext(roots: &[PathBuf], ext: &str) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    for root in roots {
        if !root.is_dir() {
            return Err(format!("expected source directory missing: '{}'", root.display()));
        }
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            let entries = fs::read_dir(&dir)
                .map_err(|e| format!("failed to read '{}': {e}", dir.display()))?;
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().and_then(|s| s.to_str()) == Some(ext) {
                    out.push(p);
                }
            }
        }
    }
    out.sort();
    Ok(out)
}

fn ensure_debug_keystore(keystore: &Path, toolchain: &AndroidToolchain) -> Result<(), String> {
    if keystore.is_file() {
        return Ok(());
    }
    if let Some(parent) = keystore.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    println!("==> Generating cached debug keystore at {}...", keystore.display());
    let mut cmd = Command::new("keytool");
    apply_jdk_env(&mut cmd, &toolchain.jdk);
    cmd.args([
        "-genkeypair", "-noprompt", "-keystore",
    ])
    .arg(keystore)
    .args([
        "-storepass", "android", "-alias", "androiddebugkey", "-keypass", "android",
        "-keyalg", "RSA", "-keysize", "2048", "-validity", "10000",
        "-dname", "CN=Android Debug,O=Android,C=US",
    ]);
    run_checked(&mut cmd, "keytool -genkeypair")
}

fn build_android_view_apk(
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    manifest: &NveManifest,
    out_dir: &Path,
    release: bool,
    toolchain: &AndroidToolchain,
    libs: &AndroidNativeLibs,
) -> Result<PathBuf, String> {
    let bt = toolchain
        .build_tools
        .as_ref()
        .ok_or_else(|| "Android build-tools missing".to_owned())?;
    let android_jar = toolchain
        .android_jar
        .as_ref()
        .ok_or_else(|| "Android android.jar missing".to_owned())?;

    let work_dir = out_dir.join(".view-work");
    if work_dir.exists() {
        fs::remove_dir_all(&work_dir)
            .map_err(|e| format!("failed to clean '{}': {e}", work_dir.display()))?;
    }
    let classes_dir = work_dir.join("classes");
    let dex_dir = work_dir.join("dex");
    let stage_dir = work_dir.join("apk-stage");
    let stage_arm64 = stage_dir.join("lib/arm64-v8a");
    for d in [&classes_dir, &dex_dir, &stage_arm64] {
        fs::create_dir_all(d).map_err(|e| format!("failed to create '{}': {e}", d.display()))?;
    }

    let info = app.manifest_app_info();
    let manifest_path = work_dir.join("AndroidManifest.xml");
    fs::write(&manifest_path, manifest.emit_android_manifest_xml_for(&info, AndroidShell::View))
        .map_err(|e| format!("failed to write '{}': {e}", manifest_path.display()))?;

    let sdk = sdk_root.path();
    let java_roots = [
        sdk.join("packages/core/host-java/src/main/java"),
        sdk.join("packages/core/host-android/src/main/java"),
        sdk.join("packages/modules/linking/android/src/main/java"),
        sdk.join("hosts/android-shell/android-app/src"),
    ];
    let java_sources = collect_files_with_ext(&java_roots, "java")?;
    if java_sources.is_empty() {
        return Err("no Java sources found for Android view host".to_owned());
    }

    println!("==> Compiling Android View host Java sources (javac --release 11)...");
    let mut javac = Command::new("javac");
    apply_jdk_env(&mut javac, &toolchain.jdk);
    javac
        .args(["--release", "11", "-Xlint:all", "-Werror", "-cp"])
        .arg(android_jar)
        .arg("-d")
        .arg(&classes_dir)
        .args(&java_sources);
    run_checked(&mut javac, "javac --release 11")?;

    let class_files = collect_files_with_ext(std::slice::from_ref(&classes_dir), "class")?;
    println!("==> Dexing Android View host classes (d8)...");
    let mut d8 = Command::new(&bt.d8);
    apply_jdk_env(&mut d8, &toolchain.jdk);
    d8.args(["--min-api", &manifest.android.min_sdk.to_string(), "--lib"])
        .arg(android_jar)
        .arg("--output")
        .arg(&dex_dir)
        .args(&class_files);
    run_checked(&mut d8, "d8")?;

    let unsigned_apk = work_dir.join("unsigned-unaligned.apk");
    let aligned_apk = work_dir.join("unsigned-aligned.apk");
    println!("==> Linking AndroidManifest.xml and packing APK (aapt2 + zip + zipalign)...");
    run_checked(
        Command::new(&bt.aapt2)
            .arg("link")
            .arg("-I")
            .arg(android_jar)
            .arg("--manifest")
            .arg(&manifest_path)
            .args([
                "--min-sdk-version",
                &manifest.android.min_sdk.to_string(),
                "--target-sdk-version",
                &manifest.android.target_sdk.to_string(),
                "-o",
            ])
            .arg(&unsigned_apk),
        "aapt2 link",
    )?;

    copy_file_ensuring_parent(&dex_dir.join("classes.dex"), &stage_dir.join("classes.dex"))?;
    copy_file_ensuring_parent(&libs.shell_so, &stage_arm64.join("libnve_android_shell.so"))?;
    copy_file_ensuring_parent(&libs.app_so, &stage_arm64.join("libnve_app.so"))?;
    copy_file_ensuring_parent(&libs.libcxx_shared, &stage_arm64.join("libc++_shared.so"))?;

    let abs_unsigned = fs::canonicalize(&unsigned_apk).unwrap_or_else(|_| unsigned_apk.clone());
    run_checked(
        Command::new("zip").current_dir(&stage_dir).arg("-q").arg(&abs_unsigned).arg("classes.dex"),
        "zip classes.dex",
    )?;
    run_checked(
        Command::new("zip")
            .current_dir(&stage_dir)
            .args(["-q", "-0", "-r"])
            .arg(&abs_unsigned)
            .arg("lib"),
        "zip -0 lib",
    )?;

    run_checked(
        Command::new(&bt.zipalign)
            .args(["-p", "-f", "4"])
            .arg(&unsigned_apk)
            .arg(&aligned_apk),
        "zipalign",
    )?;

    let keystore = android_debug_keystore(&app.target_directory);
    ensure_debug_keystore(&keystore, toolchain)?;
    let final_apk = android_apk_output_path(out_dir, &app.lib_name, release);
    if let Some(parent) = final_apk.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }

    println!("==> Signing and verifying APK (apksigner)...");
    let mut sign = Command::new(&bt.apksigner);
    apply_jdk_env(&mut sign, &toolchain.jdk);
    sign.arg("sign")
        .arg("--ks")
        .arg(&keystore)
        .args([
            "--ks-key-alias", "androiddebugkey",
            "--ks-pass", "pass:android",
            "--key-pass", "pass:android",
            "--out",
        ])
        .arg(&final_apk)
        .arg(&aligned_apk);
    run_checked(&mut sign, "apksigner sign")?;

    let mut verify = Command::new(&bt.apksigner);
    apply_jdk_env(&mut verify, &toolchain.jdk);
    verify.args(["verify", "--print-certs"]).arg(&final_apk);
    run_checked(&mut verify, "apksigner verify")?;

    Ok(final_apk)
}

fn find_gradle_apk(apk_dir: &Path) -> Result<PathBuf, String> {
    let mut apks: Vec<PathBuf> = fs::read_dir(apk_dir)
        .map_err(|e| format!("failed to read Gradle APK output dir '{}': {e}", apk_dir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("apk") && p.is_file())
        .collect();
    apks.sort();
    apks.into_iter().next().ok_or_else(|| {
        format!("Gradle build succeeded but no .apk file was found in '{}'", apk_dir.display())
    })
}

fn build_android_compose_apk(
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    manifest: &NveManifest,
    out_dir: &Path,
    release: bool,
    toolchain: &AndroidToolchain,
    libs: &AndroidNativeLibs,
) -> Result<PathBuf, String> {
    let gradlew = sdk_root.path().join(if cfg!(windows) {
        "hosts/compose-kit/gradlew.bat"
    } else {
        "hosts/compose-kit/gradlew"
    });
    if !gradlew.is_file() {
        return Err(format!("missing Compose Gradle wrapper at '{}'", gradlew.display()));
    }

    let project_dir = compose_project_dir(&app.target_directory, &app.lib_name);
    let info = app.manifest_app_info();
    println!("==> Synthesizing cached Android Compose project in {}...", project_dir.display());
    let proj = synthesize_compose_project(
        &project_dir,
        sdk_root.path(),
        &toolchain.sdk_root,
        manifest,
        &info,
        &app.host_modules,
    )?;

    copy_file_ensuring_parent(&libs.shell_so, &proj.jni_arm64_dir.join("libnve_android_shell.so"))?;
    copy_file_ensuring_parent(&libs.app_so, &proj.jni_arm64_dir.join("libnve_app.so"))?;
    copy_file_ensuring_parent(&libs.libcxx_shared, &proj.jni_arm64_dir.join("libc++_shared.so"))?;

    let (task, variant_dir) = if release {
        ("assembleRelease", "release")
    } else {
        ("assembleDebug", "debug")
    };
    println!("==> Assembling Android Compose APK via gradlew ({task})...");
    let mut cmd = Command::new(&gradlew);
    apply_jdk_env(&mut cmd, &toolchain.jdk);
    cmd.env("ANDROID_HOME", &toolchain.sdk_root)
        .env("ANDROID_SDK_ROOT", &toolchain.sdk_root)
        .arg("-p")
        .arg(&proj.project_dir)
        .arg("-PnveSkipCodegen")
        .arg(task)
        .arg("--no-daemon");
    run_checked(&mut cmd, &format!("gradlew {task}"))?;

    let gradle_apk = find_gradle_apk(&proj.project_dir.join("build/outputs/apk").join(variant_dir))?;
    let final_apk = android_apk_output_path(out_dir, &app.lib_name, release);
    copy_file_ensuring_parent(&gradle_apk, &final_apk)?;
    Ok(final_apk)
}

/// Builds a signed `arm64-v8a` Android APK for `--shell view` or `--shell compose`.
pub(crate) fn build_android_apk(
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    manifest: &NveManifest,
    shell: AndroidShell,
    out_dir: &Path,
    release: bool,
) -> Result<BuiltAndroidApk, String> {
    let jdk_req = match shell {
        AndroidShell::View => JdkRequirement::HotSpotAny,
        AndroidShell::Compose => JdkRequirement::HotSpotGradle,
    };
    let toolchain =
        AndroidToolchain::discover(manifest.android.min_sdk, shell == AndroidShell::View, jdk_req)?;
    if toolchain.jdk.switched
        && let Some(home) = &toolchain.jdk.java_home
    {
        println!(
            "==> Selected HotSpot JDK for Android ({} build): {}",
            shell.as_str(),
            home.display()
        );
    }

    let libs = build_shared_android_native_libs(
        app,
        sdk_root,
        manifest.android.min_sdk,
        release,
        &toolchain,
    )?;
    let apk_path = match shell {
        AndroidShell::View => {
            build_android_view_apk(app, sdk_root, manifest, out_dir, release, &toolchain, &libs)?
        }
        AndroidShell::Compose => {
            build_android_compose_apk(app, sdk_root, manifest, out_dir, release, &toolchain, &libs)?
        }
    };
    let info = app.manifest_app_info();
    Ok(BuiltAndroidApk {
        apk_path,
        app_id: manifest.resolved_android_id(&info),
        shell,
    })
}

fn first_online_adb_device(adb: &Path) -> Result<String, String> {
    let out = Command::new(adb)
        .arg("devices")
        .output()
        .map_err(|e| format!("failed to run `{} devices`: {e}", adb.display()))?;
    if !out.status.success() {
        return Err(format!("`{} devices` failed with {}", adb.display(), out.status));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    stdout
        .lines()
        .skip(1)
        .find_map(|line| {
            let mut cols = line.split_whitespace();
            let serial = cols.next()?;
            let state = cols.next()?;
            (state == "device").then(|| serial.to_owned())
        })
        .ok_or_else(|| {
            "no online Android device/emulator found via `adb devices`; start an emulator or pass --device <SERIAL>"
                .to_owned()
        })
}

/// Installs and launches a built Android APK via `adb`.
pub(crate) fn run_android_apk(
    apk_path: &Path,
    app_id: &str,
    shell: AndroidShell,
    device_serial: Option<&str>,
) -> Result<(), String> {
    let sdk_root = detect_android_sdk_root().ok();
    let adb = detect_adb(sdk_root.as_deref())?;
    let serial = match device_serial.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => s.to_owned(),
        None => first_online_adb_device(&adb)?,
    };
    let component = android_launch_component(app_id, shell);

    println!("==> Installing {} onto {serial}...", apk_path.display());
    run_checked(
        Command::new(&adb).args(["-s", &serial, "install", "-r"]).arg(apk_path),
        "adb install -r",
    )?;
    println!("==> Launching {component} on {serial}...");
    run_checked(
        Command::new(&adb).args(["-s", &serial, "shell", "am", "start", "-W", "-n", &component]),
        "adb shell am start",
    )?;
    Ok(())
}
