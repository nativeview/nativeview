//! Unified Native View Companion Shell build & 5-OS packaging (`nv build --companion`).
//!
//! Links the single unified `nativeview-companion-runtime` staticlib (or
//! `libnv_companion_android.so` on Android) with `-DNV_ENABLE_COMPANION=ON` instead of compiling
//! a per-app `cdylib`, and packages signed (or gracefully unsigned/ad-hoc fallback) deliverables
//! for macOS (`.app` + `.dmg`), iOS (`.ipa` or `ios-sim` `.app.zip`), Android (multi-ABI
//! `arm64-v8a` + `x86_64` `.apk` + `.aab`), Windows (`.msix` + portable `.zip`), and Linux
//! (AppDir + `.AppImage` + `.desktop`).

pub(crate) mod android;
pub(crate) mod apple;
pub(crate) mod cache;
pub(crate) mod commands;
pub(crate) mod desktop;
pub(crate) mod plan;
#[cfg(test)]
mod android_tests;
#[cfg(test)]
mod tests;

pub(crate) use cache::{
    companion_cmake_configure_args, companion_host_cache_dir, companion_ios_sim_cache_dir,
    companion_ios_sim_cmake_configure_args, companion_ios_static_cache_dir,
    companion_ios_static_cmake_configure_args,
};

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{AndroidAppLink, LinkMode, NvManifest};

use crate::build::apple::ios_bundle::ios_cargo_env;
use crate::build::host_cache::{staticlib_suffix_for_windows_msvc, HostShell};
use crate::build::target::{
    format_built_app_summary, resolved_out_dir, AppBuildOptions, BuildTarget, ResolvedBuildPlan,
};
use crate::cargo_env::sdk::{default_sdk_cache_dir, CLI_VERSION};
use crate::cargo_env::{
    absolutize_path_from, is_nv_sdk_root, AppContext, AppSelector, ArtifactKind,
    BuildArtifactSpec, BuildProfile, NvSdkRoot,
};

/// Cargo package providing the unified Companion staticlib (re-exporting `nv_runtime_*` + `nv_companion_*`).
pub(crate) const COMPANION_RUNTIME_PACKAGE: &str = "nativeview-companion-runtime";
/// Staticlib artifact stem produced by [`COMPANION_RUNTIME_PACKAGE`].
pub(crate) const COMPANION_RUNTIME_ARTIFACT: &str = "nv_companion_runtime";
/// Cargo package producing the Android JNI shared library `libnv_companion_android.so`.
pub(crate) const COMPANION_ANDROID_PACKAGE: &str = "nativeview-companion-android";
/// Shared library artifact stem produced for Android Companion builds.
pub(crate) const COMPANION_ANDROID_ARTIFACT: &str = "nv_companion_android";
/// Filename of the Android Companion JNI library packaged into `jniLibs/<abi>/`.
pub(crate) const COMPANION_ANDROID_LIB_FILE: &str = "libnv_companion_android.so";
/// CMake option enabling Companion hooks in native OS host shells.
pub(crate) const CMAKE_ENABLE_COMPANION_FLAG: &str = "-DNV_ENABLE_COMPANION=ON";

/// Canonical module set linked into Companion native host shells across all 5 OSes.
pub(crate) const COMPANION_HOST_MODULES: &[&str] = &[
    "blur",
    "button",
    "camera",
    "canvas",
    "charts",
    "checkbox",
    "color-picker",
    "date-picker",
    "date-text",
    "gauge",
    "gpu-canvas",
    "image",
    "native-component",
    "notifications",
    "progress",
    "segmented-control",
    "select",
    "shader",
    "share",
    "slider",
    "splash",
    "stepper",
    "svg",
    "text-input",
    "time-picker",
    "toggle",
    "video",
    "web-auth",
    "webview",
];

/// Default multi-ABI pairs `(android_abi, rust_target_triple)` for Android Companion builds.
pub(crate) const COMPANION_ANDROID_ABIS: &[(&str, &str)] = &[
    ("arm64-v8a", "aarch64-linux-android"),
    ("x86_64", "x86_64-linux-android"),
];

/// Maps an Android ABI name to its Rust target triple.
pub(crate) use crate::build::android::multi_abi::android_abi_rust_triple;

/// Validates target and flag combinations for `nv build --companion`.
pub(crate) fn validate_companion_flags(
    target: BuildTarget,
    shell: Option<HostShell>,
    opts: &AppBuildOptions,
) -> Result<(), String> {
    if !matches!(
        target,
        BuildTarget::Macos
            | BuildTarget::Ios
            | BuildTarget::IosSim
            | BuildTarget::Android
            | BuildTarget::Windows
            | BuildTarget::Linux
    ) {
        return Err(format!(
            "--companion is only supported for native OS targets (macos, ios, ios-sim, android, windows, linux); got --target {}",
            target.as_str()
        ));
    }
    if opts.platforms.is_some() {
        return Err("--platforms cannot be combined with --companion".to_owned());
    }
    if opts.pair_only {
        return Err(
            "--pair-only cannot be combined with --companion (the Companion shell embeds the unified runtime directly)"
                .to_owned(),
        );
    }
    if (opts.xcode_only || opts.open) && target != BuildTarget::Ios {
        return Err(format!(
            "--xcode-only and --open are only supported with --target ios (got --target {})",
            target.as_str()
        ));
    }
    if opts.profile_args.internal_only {
        if target != BuildTarget::Ios {
            return Err(format!(
                "--internal-only is only supported with --target ios (got --target {})",
                target.as_str()
            ));
        }
        if opts.xcode_only {
            return Err("--xcode-only cannot be combined with --internal-only".to_owned());
        }
        if opts.submit {
            return Err("--submit cannot be combined with --internal-only".to_owned());
        }
    }
    if opts.team.is_some()
        && !matches!(target, BuildTarget::Ios | BuildTarget::Macos | BuildTarget::IosSim)
    {
        return Err(format!(
            "--team is only supported with Apple targets ios, ios-sim, or macos (got --target {})",
            target.as_str()
        ));
    }
    match (target, shell) {
        (BuildTarget::Macos, Some(HostShell::Macos))
        | (BuildTarget::Linux, Some(HostShell::Gtk))
        | (BuildTarget::Windows, Some(HostShell::Windows))
        | (BuildTarget::Android, Some(HostShell::Compose))
        | (BuildTarget::Ios | BuildTarget::IosSim, None) => Ok(()),
        (t, Some(s)) => Err(format!(
            "--companion requires the native OS shell for --target {} (got --shell '{}')",
            t.as_str(),
            s.as_str()
        )),
        (t, None) => Err(format!("missing native host shell for --companion --target {}", t.as_str())),
    }
}

/// Resolves the native host shell for a `--companion` build (always defaulting to the native OS
/// shell: `macos`, `gtk`, `windows`, `compose`, or `None` on iOS).
pub(crate) fn resolve_companion_shell(
    target: BuildTarget,
    explicit_shell: Option<&str>,
    manifest: &NvManifest,
) -> Result<Option<HostShell>, String> {
    let explicit = explicit_shell.map(HostShell::parse).transpose()?;
    match target {
        BuildTarget::Macos => Ok(Some(
            explicit
                .or(manifest.app.shell.macos.as_deref().map(HostShell::parse).transpose()?)
                .unwrap_or(HostShell::Macos),
        )),
        BuildTarget::Linux => Ok(Some(
            explicit
                .or(manifest.app.shell.linux.as_deref().map(HostShell::parse).transpose()?)
                .unwrap_or(HostShell::Gtk),
        )),
        BuildTarget::Windows => Ok(Some(
            explicit
                .or(manifest.app.shell.windows.as_deref().map(HostShell::parse).transpose()?)
                .unwrap_or(HostShell::Windows),
        )),
        BuildTarget::Android => Ok(Some(explicit.unwrap_or(HostShell::Compose))),
        BuildTarget::Ios | BuildTarget::IosSim => {
            if let Some(s) = explicit {
                return Err(format!(
                    "--shell '{}' is not applicable for --target {}",
                    s.as_str(),
                    target.as_str()
                ));
            }
            Ok(None)
        }
        _ => Ok(explicit),
    }
}

/// Ensures Companion deep-link, Universal Link / App Link, and multi-ABI defaults are present in
/// the resolved manifest even if a custom manifest omitted them.
pub(crate) fn apply_companion_manifest_defaults(base: &NvManifest) -> NvManifest {
    let mut m = base.clone();
    for list in [
        &mut m.app.url_schemes,
        &mut m.apple.url_schemes,
        &mut m.android.url_schemes,
        &mut m.windows.url_schemes,
        &mut m.linux.url_schemes,
    ] {
        if !list.iter().any(|s| s.eq_ignore_ascii_case("nv")) {
            list.push("nv".to_owned());
        }
    }
    const APPLINK_VAL: &str = "applinks:nativeview.org";
    if !m.apple.associated_domains.iter().any(|v| v == APPLINK_VAL) {
        m.apple.associated_domains.push(APPLINK_VAL.to_owned());
    }
    if !m
        .android
        .app_links
        .iter()
        .any(|l| l.scheme.eq_ignore_ascii_case("https") && l.host.eq_ignore_ascii_case("nativeview.org"))
    {
        m.android.app_links.push(AndroidAppLink {
            scheme: "https".to_owned(),
            host: "nativeview.org".to_owned(),
            path_prefix: None,
            auto_verify: true,
        });
    }
    if m.android.abis.is_empty() {
        m.android.abis = COMPANION_ANDROID_ABIS.iter().map(|(abi, _)| (*abi).to_owned()).collect();
    }
    m
}

fn resolve_companion_sdk_root(
    sdk_override: Option<&Path>,
    start_hint: Option<&Path>,
    cwd: &Path,
) -> Result<NvSdkRoot, String> {
    if let Some(explicit) = sdk_override {
        let abs = absolutize_path_from(explicit, cwd);
        return if is_nv_sdk_root(&abs) {
            Ok(NvSdkRoot(abs))
        } else {
            Err(format!("--sdk-root '{}' is not a valid NV SDK root", abs.display()))
        };
    }
    if let Ok(env_val) = env::var("NV_SDK_ROOT")
        && !env_val.trim().is_empty()
    {
        let abs = absolutize_path_from(Path::new(env_val.trim()), cwd);
        return if is_nv_sdk_root(&abs) {
            Ok(NvSdkRoot(abs))
        } else {
            Err(format!("NV_SDK_ROOT '{}' is not a valid NV SDK root", abs.display()))
        };
    }
    for hint in start_hint.into_iter().chain(std::iter::once(cwd)) {
        if let Some(root) = hint.ancestors().find(|d| is_nv_sdk_root(d)) {
            return Ok(NvSdkRoot(root.to_path_buf()));
        }
    }
    let cached = default_sdk_cache_dir(CLI_VERSION);
    if is_nv_sdk_root(&cached) {
        return Ok(NvSdkRoot(cached));
    }
    let compile_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("..");
    if let Ok(canon) = fs::canonicalize(&compile_root)
        && is_nv_sdk_root(&canon)
    {
        return Ok(NvSdkRoot(canon));
    }
    Err(
        "could not locate NV SDK root for --companion build; pass --sdk-root <DIR> or set NV_SDK_ROOT"
            .to_owned(),
    )
}

fn read_workspace_version(sdk_root: &Path) -> String {
    let cargo_toml = sdk_root.join("Cargo.toml");
    let Ok(raw) = fs::read_to_string(&cargo_toml) else {
        return CLI_VERSION.to_owned();
    };
    let Ok(doc) = raw.parse::<toml::Value>() else {
        return CLI_VERSION.to_owned();
    };
    doc.get("workspace")
        .and_then(|w| w.get("package"))
        .and_then(|p| p.get("version"))
        .and_then(toml::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| CLI_VERSION.to_owned(), str::to_owned)
}

/// Resolves the Companion manifest directory, SDK root, and synthetic [`AppContext`] without
/// requiring a per-app `Cargo.toml` `cdylib` crate.
pub(crate) fn resolve_companion_context(
    selector: &AppSelector,
    sdk_root_opt: Option<&Path>,
    cwd: &Path,
) -> Result<(AppContext, NvSdkRoot, NvManifest), String> {
    let explicit_hint = selector.app_path.as_deref().map(|p| absolutize_path_from(p, cwd));
    let sdk_root = resolve_companion_sdk_root(sdk_root_opt, explicit_hint.as_deref(), cwd)?;

    let manifest_dir = if let Some(ref hint) = explicit_hint {
        if hint.is_file() {
            hint.parent()
                .ok_or_else(|| format!("invalid companion manifest path '{}'", hint.display()))?
                .to_path_buf()
        } else if hint.is_dir() {
            hint.clone()
        } else {
            return Err(format!("companion manifest path does not exist: '{}'", hint.display()));
        }
    } else if cwd.join("nativeview.toml").is_file() {
        cwd.to_path_buf()
    } else {
        sdk_root.path().join("examples").join("companion")
    };

    let manifest_file = manifest_dir.join("nativeview.toml");
    if !manifest_file.is_file() {
        return Err(format!(
            "missing companion manifest at '{}' (expected examples/companion/nativeview.toml)",
            manifest_file.display()
        ));
    }
    let loaded = NvManifest::load_file(&manifest_file).map_err(|e| e.to_string())?;
    let manifest = apply_companion_manifest_defaults(&loaded);

    let target_directory = env::var_os("CARGO_TARGET_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| sdk_root.path().join("target"));
    let version = read_workspace_version(sdk_root.path());
    let host_modules: Vec<String> = COMPANION_HOST_MODULES.iter().map(|m| (*m).to_owned()).collect();

    let ctx = AppContext {
        manifest_path: manifest_file,
        manifest_dir,
        workspace_root: sdk_root.path().to_path_buf(),
        target_directory,
        package_id: COMPANION_RUNTIME_PACKAGE.to_owned(),
        package_name: selector
            .package
            .clone()
            .unwrap_or_else(|| "nativeview-companion".to_owned()),
        package_version: version,
        lib_name: "nv_companion".to_owned(),
        has_rlib: false,
        has_web_feature: false,
        has_wasm_guest_feature: false,
        dev_features: Vec::new(),
        dev_feature_packages: Vec::new(),
        has_lockfile: sdk_root.path().join("Cargo.lock").is_file(),
        host_modules,
        // `examples/companion/nativeview.toml` declares every permission its modules need.
        module_permissions: Vec::new(),
        path_deps: Vec::new(),
        library_roots: Vec::new(),
    };
    Ok((ctx, sdk_root, manifest))
}

/// Cargo build spec for the unified Companion staticlib (`nativeview-companion-runtime`).
pub(crate) fn companion_runtime_spec(
    sdk_root: &Path,
    target_dir: &Path,
    target_triple: Option<&str>,
    release: bool,
    is_windows_msvc: bool,
    env: BTreeMap<String, String>,
) -> BuildArtifactSpec {
    BuildArtifactSpec {
        manifest_path: Some(sdk_root.join("Cargo.toml")),
        working_dir: sdk_root.to_path_buf(),
        package: COMPANION_RUNTIME_PACKAGE.to_owned(),
        package_id: String::new(),
        artifact_name: COMPANION_RUNTIME_ARTIFACT.to_owned(),
        kind: ArtifactKind::Staticlib,
        crate_type_override: Some("staticlib"),
        target_triple: target_triple.map(str::to_owned),
        no_default_features: false,
        features: Vec::new(),
        profile: BuildProfile::from_release(release, false),
        custom_profile: None,
        locked: sdk_root.join("Cargo.lock").is_file(),
        target_dir: Some(target_dir.to_path_buf()),
        env,
        expected_suffix: staticlib_suffix_for_windows_msvc(is_windows_msvc).to_owned(),
    }
}

/// Cargo build spec for the unified Android Companion JNI shared library (`libnv_companion_android.so`).
pub(crate) fn companion_android_lib_spec(
    sdk_root: &Path,
    target_dir: &Path,
    target_triple: &str,
    release: bool,
    env: BTreeMap<String, String>,
) -> BuildArtifactSpec {
    BuildArtifactSpec {
        manifest_path: Some(sdk_root.join("Cargo.toml")),
        working_dir: sdk_root.to_path_buf(),
        package: COMPANION_ANDROID_PACKAGE.to_owned(),
        package_id: String::new(),
        artifact_name: COMPANION_ANDROID_ARTIFACT.to_owned(),
        kind: ArtifactKind::Cdylib,
        crate_type_override: Some("cdylib"),
        target_triple: Some(target_triple.to_owned()),
        no_default_features: false,
        features: Vec::new(),
        profile: BuildProfile::from_release(release, false),
        custom_profile: None,
        locked: sdk_root.join("Cargo.lock").is_file(),
        target_dir: Some(target_dir.to_path_buf()),
        env,
        expected_suffix: ".so".to_owned(),
    }
}

/// Cargo spec for iOS Companion unified runtime staticlib.
pub(crate) fn companion_ios_runtime_spec(
    sdk_root: &Path,
    target_dir: &Path,
    rust_triple: &str,
    release: bool,
    sdkroot: Option<&str>,
    min_ios: &str,
) -> BuildArtifactSpec {
    companion_runtime_spec(
        sdk_root,
        target_dir,
        Some(rust_triple),
        release,
        false,
        ios_cargo_env(sdkroot, min_ios),
    )
}

/// Entrypoint for `nv build --companion`.
pub(crate) fn run_companion_build(opts: AppBuildOptions, cwd: &Path) -> Result<String, String> {
    let target = match opts.target.as_deref() {
        Some(raw) => BuildTarget::parse(raw)?,
        None => BuildTarget::host_default()?,
    };
    let selector = AppSelector { app_path: opts.app_path.clone(), package: opts.package.clone() };
    let (app, sdk_root, mut manifest) =
        resolve_companion_context(&selector, opts.sdk_root.as_deref(), cwd)?;
    let shell = resolve_companion_shell(target, opts.shell.as_deref(), &manifest)?;
    validate_companion_flags(target, shell, &opts)?;
    if opts.profile_args.internal_only {
        if manifest.package.ios.export_method != nativeview_cli::manifest::IosExportMethod::AppStoreConnect {
            return Err(format!(
                "--internal-only requires [package.ios].export_method = \"app-store-connect\" (got \"{}\")",
                manifest.package.ios.export_method.as_str()
            ));
        }
        manifest.apple.testflight_internal_only = true;
    }
    if opts.submit && manifest.resolved_testflight_internal_only() {
        return Err("--submit cannot be combined with testflight_internal_only = true".to_owned());
    }

    if target == BuildTarget::Android {
        manifest.resolved_android_id(&app.manifest_app_info()).map_err(|e| e.to_string())?;
    }

    let out_dir = resolved_out_dir(
        &app.target_directory,
        &app.lib_name,
        target,
        shell,
        opts.out.as_deref(),
        cwd,
    );
    let plan_cfg = ResolvedBuildPlan {
        target,
        shell,
        web_engine: nativeview_cli::manifest::WebEngine::Wasm,
        out_dir,
        release: opts.release,
        profile: BuildProfile::from_release(opts.release, false),
        clip_profile: None,
        wire_enabled: true,
        link_mode: LinkMode::Auto,
        static_link: false,
        no_default_features: false,
        features: Vec::new(),
        clip_crate: None,
        companion: true,
        dmg: false,
        signing: opts.signing.clone(),
    };

    if opts.dry_run {
        return plan::format_companion_plan(
            &app,
            &sdk_root,
            &manifest,
            &plan_cfg,
            opts.team.as_deref(),
            opts.xcode_only,
        );
    }

    let built = match plan_cfg.target {
        BuildTarget::Macos => {
            apple::build_macos_companion(&app, &sdk_root, &manifest, &plan_cfg, opts.team.as_deref())?
        }
        BuildTarget::IosSim => apple::build_ios_sim_companion(&app, &sdk_root, &manifest, &plan_cfg)?,
        BuildTarget::Ios => apple::build_ios_companion(
            &app,
            &sdk_root,
            &manifest,
            &plan_cfg,
            opts.team.as_deref(),
            opts.xcode_only,
            opts.open,
        )?,
        BuildTarget::Android => android::build_android_companion(&app, &sdk_root, &manifest, &plan_cfg)?,
        BuildTarget::Windows => desktop::build_windows_companion(&app, &sdk_root, &manifest, &plan_cfg)?,
        BuildTarget::Linux => desktop::build_linux_companion(&app, &sdk_root, &manifest, &plan_cfg)?,
        other => return Err(format!("unsupported --companion target '{}'", other.as_str())),
    };
    Ok(format_built_app_summary(&built))
}
