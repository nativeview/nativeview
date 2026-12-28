//! Universal multi-ABI (`arm64-v8a`, `x86_64`, `armeabi-v7a`, `x86`) Android NDK compilation,
//! CMake JNI (`libnv_android_shell.so`) orchestration, and `jniLibs/<abi>/` + `libc++_shared.so`
//! staging shared by all NativeView Android apps and Companion builds.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_cli::manifest::NvManifest;

use super::bundle::{
    android_image_cabi_rustc_args, android_image_cabi_spec_for_target,
    android_runtime_spec_for_target, copy_if_changed, run_checked, ANDROID_JNI_CMAKE_DIR,
};
use super::tools::{
    detect_ninja_for_android, locate_ndk_clang_in, AndroidToolchain, NdkTools, NinjaLocation,
};
use crate::build::host_cache::{
    cmake_build_type, host_variant_suffix, modules_cache_key, push_cmake_dead_strip_args,
    CmakeDeadStripTarget,
};
use crate::build::options::AppFeatureSelection;
use crate::build::static_leaf::{build_static_app_lib, StaticLeafSpec};
use crate::cargo_env::{
    build_artifact, build_artifact_with_rustc_args, AppContext, ArtifactKind, BuildArtifactSpec,
    BuildProfile, NvSdkRoot,
};

/// All Android ABIs supported by Native View Engine's multi-ABI packager.
pub(crate) const SUPPORTED_ANDROID_ABIS: &[&str] = &["arm64-v8a", "x86_64", "armeabi-v7a", "x86"];

/// Native shared libraries built for a single Android ABI ready to stage into `jniLibs/<abi>/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AndroidAbiNativeLibs {
    pub abi: String,
    pub shell_so: PathBuf,
    pub image_so: PathBuf,
    /// Optional per-app (`"libnv_app.so"`) or Companion (`"libnv_companion_android.so"`) `.so`.
    pub payload_so: Option<(String, PathBuf)>,
    pub libcxx_shared: PathBuf,
}

/// Maps an Android ABI name to its Rust target triple.
pub(crate) fn android_abi_rust_triple(abi: &str) -> Option<&'static str> {
    match abi {
        "arm64-v8a" => Some("aarch64-linux-android"),
        "x86_64" => Some("x86_64-linux-android"),
        "armeabi-v7a" => Some("armv7-linux-androideabi"),
        "x86" => Some("i686-linux-android"),
        _ => None,
    }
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

/// Resolves and validates target Android ABIs from an optional CLI `--abis` override or
/// `[android].abis` (defaulting to `["arm64-v8a"]`), deduplicating while preserving order.
pub(crate) fn resolve_android_abis(
    manifest: &NvManifest,
    cli_abis: Option<&[String]>,
) -> Result<Vec<String>, String> {
    let raw: Vec<String> = match cli_abis {
        Some(list) if !list.is_empty() => list.to_vec(),
        _ => manifest.android.resolved_abis(),
    };
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        let trimmed = item.trim();
        if android_abi_rust_triple(trimmed).is_none() {
            return Err(format!(
                "unsupported Android ABI '{trimmed}' (expected one of: {})",
                SUPPORTED_ANDROID_ABIS.join(", ")
            ));
        }
        if !out.iter().any(|existing: &String| existing == trimmed) {
            out.push(trimmed.to_owned());
        }
    }
    if out.is_empty() {
        out.push("arm64-v8a".to_owned());
    }
    Ok(out)
}

/// Resolves the Rust target triple and Cargo/CC/AR NDK environment variables for `abi`.
pub(crate) fn ndk_cargo_env_for_abi(
    ndk: &NdkTools,
    abi: &str,
    min_sdk: u32,
    is_windows: bool,
) -> Result<(&'static str, BTreeMap<String, String>), String> {
    let triple = android_abi_rust_triple(abi)
        .ok_or_else(|| format!("unsupported Android ABI '{abi}'"))?;
    let prebuilt_bin = ndk.clang_aa64.parent().unwrap_or(&ndk.ndk_dir);
    let clang = if abi == "arm64-v8a" {
        ndk.clang_aa64.clone()
    } else {
        let prefix = ndk_clang_prefix_for_triple(triple);
        locate_ndk_clang_in(prebuilt_bin, prefix, min_sdk, is_windows)?
    };
    let triple_upper = triple.to_ascii_uppercase().replace('-', "_");
    let triple_under = triple.replace('-', "_");
    let env_map = BTreeMap::from([
        (format!("CARGO_TARGET_{triple_upper}_LINKER"), clang.display().to_string()),
        (format!("CC_{triple_under}"), clang.display().to_string()),
        (format!("AR_{triple_under}"), ndk.ar.display().to_string()),
    ]);
    Ok((triple, env_map))
}

/// Resolves the NDK `sysroot/usr/lib/<triple>/libc++_shared.so` path for any supported ABI.
pub(crate) fn ndk_libcxx_shared_for_abi(ndk: &NdkTools, abi: &str) -> Result<PathBuf, String> {
    let triple = android_abi_rust_triple(abi)
        .ok_or_else(|| format!("unsupported Android ABI '{abi}'"))?;
    if abi == "arm64-v8a" && ndk.libcxx_shared.is_file() {
        return Ok(ndk.libcxx_shared.clone());
    }
    let prebuilt_bin = ndk.clang_aa64.parent().unwrap_or(&ndk.ndk_dir);
    let sysroot_lib = prebuilt_bin.parent().unwrap_or(prebuilt_bin).join("sysroot/usr/lib");
    let libcxx = sysroot_lib
        .join(ndk_sysroot_lib_dir_for_triple(triple))
        .join("libc++_shared.so");
    if !libcxx.is_file() {
        return Err(format!(
            "NDK libc++_shared.so not found for ABI '{abi}' at '{}'",
            libcxx.display()
        ));
    }
    Ok(libcxx)
}

/// Cargo build spec for an app `cdylib` cross-compiled to any Android ABI target triple.
pub(crate) fn android_app_cdylib_spec_for_target(
    app: &AppContext,
    target_triple: &str,
    profile: BuildProfile,
    features: AppFeatureSelection<'_>,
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
        target_triple: Some(target_triple.to_owned()),
        no_default_features: features.no_default_features,
        features: features.features.to_vec(),
        profile,
        custom_profile: None,
        locked: app.has_lockfile,
        target_dir: Some(app.target_directory.clone()),
        env,
        expected_suffix: ".so".to_owned(),
    }
}

/// Shared CMake build cache directory for `libnv_android_shell.so` for any ABI.
#[allow(clippy::too_many_arguments)]
pub(crate) fn android_jni_cache_dir_for_abi(
    target_dir: &Path,
    abi: &str,
    min_sdk: u32,
    profile: BuildProfile,
    wire_enabled: bool,
    static_app_key: Option<&str>,
    modules: &[String],
    companion: bool,
) -> PathBuf {
    let prof = if profile.is_release() { "release" } else { "debug" };
    if companion {
        return target_dir
            .join("nv-hosts")
            .join("android-companion-jni")
            .join(format!("{abi}-api{min_sdk}-{prof}"));
    }
    let variant = host_variant_suffix(wire_enabled, profile.is_size_opt(), static_app_key);
    let mod_suffix = if modules.is_empty() {
        String::new()
    } else {
        format!("-{}", modules_cache_key(modules))
    };
    target_dir
        .join("nv-hosts")
        .join(format!("android-shell-{abi}-api{min_sdk}-{prof}{variant}{mod_suffix}"))
}

/// Builds CMake configure arguments for `libnv_android_shell.so` for any Android ABI (both
/// regular NativeView apps and Companion mode).
#[allow(clippy::too_many_arguments)]
pub(crate) fn android_multi_abi_cmake_args(
    source_dir: &Path,
    build_dir: &Path,
    toolchain_cmake: &Path,
    abi: &str,
    min_sdk: u32,
    profile: BuildProfile,
    modules: &[String],
    prebuilt_runtime_lib: &Path,
    static_app: bool,
    companion: bool,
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
    args.push(format!("-DANDROID_ABI={abi}"));
    args.push(format!("-DANDROID_PLATFORM=android-{min_sdk}"));
    args.push("-DANDROID_STL=c++_shared".to_owned());
    args.push(format!("-DCMAKE_BUILD_TYPE={}", cmake_build_type(profile)));
    if companion {
        args.push("-DBUILD_TESTING=OFF".to_owned());
    }
    args.push("-DNV_SKIP_CODEGEN=ON".to_owned());
    if companion {
        args.push("-DNV_ENABLE_COMPANION=ON".to_owned());
    }
    args.push(format!("-DNV_RUNTIME_PREBUILT_LIB={}", prebuilt_runtime_lib.display()));
    if static_app && !companion {
        args.push("-DNV_STATIC_APP=1".to_owned());
    }
    args.push(format!("-DNV_IMAGE_CACHE_PREBUILT_LIB={}", prebuilt_image_lib.display()));
    if !companion {
        args.push(format!("-DNV_MODULES={}", modules.join(";")));
    }
    if profile.is_size_opt() {
        push_cmake_dead_strip_args(&mut args, CmakeDeadStripTarget::LinuxOrAndroid);
    }
    args
}

/// Stages all compiled multi-ABI native libraries + `libc++_shared.so` into
/// `<jni_libs_root>/<abi>/` using `copy_if_changed`, pruning stale ABI subdirectories and stale
/// `libnv_app.so` files when switching link modes or ABI sets.
pub(crate) fn stage_multi_abi_jnilibs(
    jni_libs_root: &Path,
    built_abis: &[AndroidAbiNativeLibs],
) -> Result<Vec<PathBuf>, String> {
    fs::create_dir_all(jni_libs_root)
        .map_err(|e| format!("failed to create '{}': {e}", jni_libs_root.display()))?;

    let active_abis: Vec<&str> = built_abis.iter().map(|b| b.abi.as_str()).collect();
    if let Ok(entries) = fs::read_dir(jni_libs_root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir()
                && let Some(name) = path.file_name().and_then(|n| n.to_str())
                && SUPPORTED_ANDROID_ABIS.contains(&name)
                && !active_abis.contains(&name)
            {
                let _ = fs::remove_dir_all(&path);
            }
        }
    }

    let mut staged_dirs = Vec::with_capacity(built_abis.len());
    for item in built_abis {
        let abi_dir = jni_libs_root.join(&item.abi);
        fs::create_dir_all(&abi_dir)
            .map_err(|e| format!("failed to create '{}': {e}", abi_dir.display()))?;
        copy_if_changed(&item.shell_so, &abi_dir.join("libnv_android_shell.so"))?;
        copy_if_changed(&item.image_so, &abi_dir.join("libnativeview_image.so"))?;
        copy_if_changed(&item.libcxx_shared, &abi_dir.join("libc++_shared.so"))?;
        if let Some((ref filename, ref src)) = item.payload_so {
            copy_if_changed(src, &abi_dir.join(filename))?;
        } else {
            let stale_app = abi_dir.join("libnv_app.so");
            if stale_app.exists() {
                let _ = fs::remove_file(&stale_app);
            }
        }
        staged_dirs.push(abi_dir);
    }
    Ok(staged_dirs)
}

fn require_jni_cmake_and_ninja(
    sdk_root: &NvSdkRoot,
    toolchain: &AndroidToolchain,
) -> Result<(PathBuf, NinjaLocation), String> {
    let source_dir = sdk_root.path().join(ANDROID_JNI_CMAKE_DIR);
    if !source_dir.join("CMakeLists.txt").is_file() {
        return Err(format!("missing Android JNI CMakeLists.txt at '{}'", source_dir.display()));
    }
    let ninja = detect_ninja_for_android(&toolchain.sdk_root);
    if cfg!(windows) && ninja == NinjaLocation::Missing {
        return Err(
            "Ninja is required for Android NDK CMake builds on Windows; install Ninja on PATH or via Android SDK CMake"
                .to_owned(),
        );
    }
    Ok((source_dir, ninja))
}

fn build_jni_shell_for_abi(
    cfg_args: &[String],
    cache_dir: &Path,
    abi: &str,
) -> Result<PathBuf, String> {
    run_checked(
        Command::new("cmake").args(cfg_args),
        &format!("cmake configure nv_android_shell ({abi})"),
    )?;
    run_checked(
        Command::new("cmake")
            .args(["--build"])
            .arg(cache_dir)
            .args(["--target", "nv_android_shell", "--parallel"]),
        &format!("cmake --build nv_android_shell ({abi})"),
    )?;
    let shell_so = cache_dir.join("libnv_android_shell.so");
    if !shell_so.is_file() {
        return Err(format!(
            "CMake build succeeded but '{}' was not found",
            shell_so.display()
        ));
    }
    Ok(shell_so)
}

/// Cross-compiles a standard NativeView Android app's native libraries (`libnv_app.so` or static archive,
/// `libnativeview_image.so`, `libnv_android_shell.so`, and NDK `libc++_shared.so`) across every
/// ABI in `abis`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn compile_multi_abi_android_app_libs(
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    abis: &[String],
    min_sdk: u32,
    profile: BuildProfile,
    wire_enabled: bool,
    static_link: bool,
    features: AppFeatureSelection<'_>,
    pair_only: bool,
    toolchain: &AndroidToolchain,
    jni_modules: &[String],
) -> Result<Vec<AndroidAbiNativeLibs>, String> {
    crate::codegen::ensure_sdk_abi_headers(sdk_root)?;
    let (jni_source_dir, ninja) = require_jni_cmake_and_ninja(sdk_root, toolchain)?;

    let mut out = Vec::with_capacity(abis.len());
    for abi in abis {
        let (triple, env_map) = ndk_cargo_env_for_abi(&toolchain.ndk, abi, min_sdk, cfg!(windows))?;
        if !pair_only {
            crate::web_shell::ensure_rustup_target(&app.manifest_dir, triple)?;
        }
        if !sdk_root.is_packaged_sdk() && (pair_only || sdk_root.path() != app.manifest_dir) {
            crate::web_shell::ensure_rustup_target(sdk_root.path(), triple)?;
        }

        let payload_so = if pair_only || static_link {
            None
        } else {
            let mut app_args = Vec::new();
            crate::build::hygiene::elf_align::push_android_16kb_rustc_args(&mut app_args, triple);
            let app_so = build_artifact_with_rustc_args(
                &android_app_cdylib_spec_for_target(app, triple, profile, features, env_map.clone()),
                &app_args,
            )?;
            Some(("libnv_app.so".to_owned(), app_so))
        };

        let (runtime_lib, static_app_key) = if static_link && !pair_only {
            let leaf_spec = StaticLeafSpec::for_app(
                app,
                sdk_root.path(),
                wire_enabled,
                features,
                profile,
                Some(triple),
                env_map.clone(),
                false,
            );
            let built = build_static_app_lib(&leaf_spec)?;
            (built.archive_path, Some(built.cache_key))
        } else {
            let rt = build_artifact(&android_runtime_spec_for_target(
                sdk_root.path(),
                &app.target_directory,
                triple,
                profile,
                wire_enabled,
                env_map.clone(),
            ))?;
            (rt, None)
        };

        let mut img_args = android_image_cabi_rustc_args();
        crate::build::hygiene::elf_align::push_android_16kb_rustc_args(&mut img_args, triple);
        let image_so = build_artifact_with_rustc_args(
            &android_image_cabi_spec_for_target(
                sdk_root.path(),
                &app.target_directory,
                triple,
                profile,
                env_map,
            ),
            &img_args,
        )?;

        let cache_dir = android_jni_cache_dir_for_abi(
            &app.target_directory,
            abi,
            min_sdk,
            profile,
            wire_enabled,
            static_app_key.as_deref(),
            jni_modules,
            false,
        );
        let cfg_args = android_multi_abi_cmake_args(
            &jni_source_dir,
            &cache_dir,
            &toolchain.ndk.toolchain_cmake,
            abi,
            min_sdk,
            profile,
            jni_modules,
            &runtime_lib,
            static_app_key.is_some(),
            false,
            &image_so,
            &ninja,
        );
        let shell_so = build_jni_shell_for_abi(&cfg_args, &cache_dir, abi)?;
        let libcxx_shared = ndk_libcxx_shared_for_abi(&toolchain.ndk, abi)?;
        let mut abi_sos: Vec<(&str, &Path)> = vec![
            (abi.as_str(), shell_so.as_path()),
            (abi.as_str(), image_so.as_path()),
            (abi.as_str(), libcxx_shared.as_path()),
        ];
        if let Some((_, ref app_so)) = payload_so {
            abi_sos.push((abi.as_str(), app_so.as_path()));
        }
        crate::build::hygiene::elf_align::verify_android_so_list_16kb(abi_sos)?;

        out.push(AndroidAbiNativeLibs {
            abi: abi.clone(),
            shell_so,
            image_so,
            payload_so,
            libcxx_shared,
        });
    }
    Ok(out)
}

/// Cross-compiles Companion's unified Android native libraries (`libnv_companion_android.so`,
/// `libnativeview_image.so`, `libnv_android_shell.so`, and NDK `libc++_shared.so`) across every
/// ABI in `abis`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn compile_multi_abi_android_companion_libs(
    sdk_root: &NvSdkRoot,
    target_dir: &Path,
    abis: &[String],
    min_sdk: u32,
    profile: BuildProfile,
    toolchain: &AndroidToolchain,
    companion_spec_fn: impl Fn(&str, BTreeMap<String, String>) -> BuildArtifactSpec,
    companion_rustc_args: &[String],
    companion_so_filename: &str,
) -> Result<Vec<AndroidAbiNativeLibs>, String> {
    crate::codegen::ensure_sdk_abi_headers(sdk_root)?;
    let (jni_source_dir, ninja) = require_jni_cmake_and_ninja(sdk_root, toolchain)?;

    let mut out = Vec::with_capacity(abis.len());
    for abi in abis {
        let (triple, env_map) = ndk_cargo_env_for_abi(&toolchain.ndk, abi, min_sdk, cfg!(windows))?;
        crate::web_shell::ensure_rustup_target(sdk_root.path(), triple)?;

        let mut comp_args = companion_rustc_args.to_vec();
        crate::build::hygiene::elf_align::push_android_16kb_rustc_args(&mut comp_args, triple);
        let comp_so = build_artifact_with_rustc_args(
            &companion_spec_fn(triple, env_map.clone()),
            &comp_args,
        )?;
        let mut img_args = android_image_cabi_rustc_args();
        crate::build::hygiene::elf_align::push_android_16kb_rustc_args(&mut img_args, triple);
        let img_so = build_artifact_with_rustc_args(
            &android_image_cabi_spec_for_target(
                sdk_root.path(),
                target_dir,
                triple,
                profile,
                env_map,
            ),
            &img_args,
        )?;

        let cache_dir = android_jni_cache_dir_for_abi(
            target_dir, abi, min_sdk, profile, true, None, &[], true,
        );
        let cfg_args = android_multi_abi_cmake_args(
            &jni_source_dir,
            &cache_dir,
            &toolchain.ndk.toolchain_cmake,
            abi,
            min_sdk,
            profile,
            &[],
            &comp_so,
            false,
            true,
            &img_so,
            &ninja,
        );
        let shell_so = build_jni_shell_for_abi(&cfg_args, &cache_dir, abi)?;
        let libcxx_shared = ndk_libcxx_shared_for_abi(&toolchain.ndk, abi)?;
        crate::build::hygiene::elf_align::verify_android_so_list_16kb([
            (abi.as_str(), shell_so.as_path()),
            (abi.as_str(), img_so.as_path()),
            (abi.as_str(), comp_so.as_path()),
            (abi.as_str(), libcxx_shared.as_path()),
        ])?;

        out.push(AndroidAbiNativeLibs {
            abi: abi.clone(),
            shell_so,
            image_so: img_so,
            payload_so: Some((companion_so_filename.to_owned(), comp_so)),
            libcxx_shared,
        });
    }
    Ok(out)
}
