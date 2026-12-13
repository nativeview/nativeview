//! Physical iPhone (`iphoneos` / `aarch64-apple-ios`) static host builder, `NvApp.framework`
//! packager, `.xcodeproj` driver, and `xcodebuild -allowProvisioningUpdates` integration.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::UNIX_EPOCH;

use nativeview_abi::xxh64;
use nativeview_cli::manifest::NvManifest;
use nativeview_codegen::xml_escape;

use super::asc_api::{submit_ios_build_to_app_store, AscSubmitRequest};
use super::clip::{
    app_clip_has_distinct_rust_config, app_clip_static_leaf_spec, merge_app_clip_features,
    resolve_app_clip_host_modules, ResolvedAppClipCrate,
};
use super::devicectl::resolve_apple_team_id;
use super::ios_bundle::{
    ios_cargo_env, ios_runtime_staticlib_spec, report_app_clip_size, resolve_apple_sdk,
};
use super::macos_bundle::run_checked;
use super::xcode_proj::emit_ios_xcode_project;
use super::xcode_script::{IosAppClipXcodeSpec, IosXcodeProjectSpec};
use crate::build::export_pkg::native_libs::{
    assemble_ios_framework_slice, has_rust_target_installed, ios_dynamic_framework_rustc_args,
    IOS_DEVICE_RUST_TARGET,
};
use crate::build::host_cache::{
    cmake_build_args, cmake_build_type, expected_cmake_generator, has_ninja_on_path,
    host_variant_suffix, modules_cache_key, push_apple_clang_pins, push_cmake_dead_strip_args,
    reset_stale_cmake_cache, CmakeDeadStripTarget,
};
use crate::build::options::AppFeatureSelection;
use crate::build::signing::{resolve_first_env, EnvLookup, OsEnv};
use crate::build::static_leaf::{build_static_app_lib, BuiltStaticAppLib, StaticLeafSpec};
use crate::build::target::BuildTarget;
use crate::cargo_env::{
    build_artifact, build_artifact_with_rustc_args, AppContext, ArtifactKind, BuildArtifactSpec,
    BuildProfile, NvSdkRoot,
};

pub(crate) const IOS_STATIC_HOST_CMAKE_TARGET: &str = "nv_ios_shell_core";
pub(crate) const NV_APP_FRAMEWORK_NAME: &str = "NvApp";
const MERGED_HOST_STAMP_SEED: u64 = 0x4E56_494F_5348_4F53;

/// Supported `xcodebuild -exportArchive` distribution methods for `--export <METHOD>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IosExportMethod {
    AppStoreConnect,
    AdHoc,
    Development,
    Enterprise,
}

impl IosExportMethod {
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        match trimmed.to_ascii_lowercase().as_str() {
            "app-store-connect" => Ok(Self::AppStoreConnect),
            "ad-hoc" => Ok(Self::AdHoc),
            "development" => Ok(Self::Development),
            "enterprise" => Ok(Self::Enterprise),
            _ => Err(format!(
                "unknown --export method '{trimmed}' (expected one of: app-store-connect, ad-hoc, development, enterprise)"
            )),
        }
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::AppStoreConnect => "app-store-connect",
            Self::AdHoc => "ad-hoc",
            Self::Development => "development",
            Self::Enterprise => "enterprise",
        }
    }
}

/// App Store Connect API key credentials passed to `xcodebuild` (`-authenticationKey*`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AscAuthKey {
    pub key_path: PathBuf,
    pub key_id: String,
    pub issuer_id: String,
}

/// Validates `--build-number <STR>` as a non-empty dotted ASCII `[0-9.]` version string.
pub(crate) fn validate_build_number(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || !trimmed.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        || trimmed.starts_with('.')
        || trimmed.ends_with('.')
        || trimmed.contains("..")
    {
        return Err(format!(
            "invalid --build-number '{raw}': expected a non-empty ASCII [0-9.] value (e.g. '1', '42', or '1.2.3')"
        ));
    }
    Ok(trimmed.to_owned())
}

/// Resolves App Store Connect API credentials from CLI flags and environment fallbacks
/// (`NV_ASC_*` / `APP_STORE_CONNECT_*`), rejecting partial configurations (1 or 2 of 3 set).
pub(crate) fn resolve_asc_auth_from(
    cli_key_path: Option<&Path>,
    cli_key_id: Option<&str>,
    cli_issuer_id: Option<&str>,
    env: &dyn EnvLookup,
) -> Result<Option<AscAuthKey>, String> {
    let key_path = cli_key_path
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .or_else(|| {
            resolve_first_env(env, &["NV_ASC_KEY_PATH", "APP_STORE_CONNECT_KEY_PATH"])
                .map(|(_, v)| PathBuf::from(v))
        });
    let key_id = cli_key_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            resolve_first_env(env, &["NV_ASC_KEY_ID", "APP_STORE_CONNECT_KEY_ID"])
                .map(|(_, v)| v)
        });
    let issuer_id = cli_issuer_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            resolve_first_env(env, &["NV_ASC_ISSUER_ID", "APP_STORE_CONNECT_ISSUER_ID"])
                .map(|(_, v)| v)
        });

    match (key_path, key_id, issuer_id) {
        (None, None, None) => Ok(None),
        (Some(key_path), Some(key_id), Some(issuer_id)) => {
            Ok(Some(AscAuthKey { key_path, key_id, issuer_id }))
        }
        (kp, ki, ii) => {
            let mut missing = Vec::new();
            if kp.is_none() {
                missing.push("--asc-key-path (or NV_ASC_KEY_PATH / APP_STORE_CONNECT_KEY_PATH)");
            }
            if ki.is_none() {
                missing.push("--asc-key-id (or NV_ASC_KEY_ID / APP_STORE_CONNECT_KEY_ID)");
            }
            if ii.is_none() {
                missing.push("--asc-issuer-id (or NV_ASC_ISSUER_ID / APP_STORE_CONNECT_ISSUER_ID)");
            }
            Err(format!(
                "incomplete App Store Connect API credentials; all 3 values are required, missing: {}",
                missing.join(", ")
            ))
        }
    }
}

/// Resolves App Store Connect API credentials using process environment variables.
pub(crate) fn resolve_asc_auth(
    cli_key_path: Option<&Path>,
    cli_key_id: Option<&str>,
    cli_issuer_id: Option<&str>,
) -> Result<Option<AscAuthKey>, String> {
    resolve_asc_auth_from(cli_key_path, cli_key_id, cli_issuer_id, &OsEnv)
}

/// Replaces `<key>CFBundleVersion</key><string>...</string>` in an Apple XML plist when
/// `build_number` is `Some(...)`.
pub(crate) fn apply_plist_build_number(plist_xml: &str, build_number: Option<&str>) -> String {
    let Some(bn) = build_number.map(str::trim).filter(|s| !s.is_empty()) else {
        return plist_xml.to_owned();
    };
    const KEY: &str = "<key>CFBundleVersion</key>";
    let Some(key_pos) = plist_xml.find(KEY) else {
        return plist_xml.to_owned();
    };
    let after_key = &plist_xml[key_pos + KEY.len()..];
    let Some(open_rel) = after_key.find("<string>") else {
        return plist_xml.to_owned();
    };
    let val_start = key_pos + KEY.len() + open_rel + "<string>".len();
    let Some(close_rel) = plist_xml[val_start..].find("</string>") else {
        return plist_xml.to_owned();
    };
    let val_end = val_start + close_rel;
    let escaped = xml_escape(bn);
    let mut out = String::with_capacity(plist_xml.len() + escaped.len());
    out.push_str(&plist_xml[..val_start]);
    out.push_str(&escaped);
    out.push_str(&plist_xml[val_end..]);
    out
}

/// Renders an Apple `ExportOptions.plist` for `xcodebuild -exportArchive`.
pub(crate) fn render_export_options_plist(
    method: IosExportMethod,
    upload: bool,
    team_id: Option<&str>,
) -> String {
    let destination = if upload { "upload" } else { "export" };
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         \x20 <key>destination</key>\n\
         \x20 <string>{destination}</string>\n\
         \x20 <key>method</key>\n\
         \x20 <string>{}</string>\n\
         \x20 <key>signingStyle</key>\n\
         \x20 <string>automatic</string>\n\
         \x20 <key>stripSwiftSymbols</key>\n\
         \x20 <true/>\n",
        xml_escape(method.as_str()),
    );
    if let Some(tid) = team_id.map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str(&format!(
            "  <key>teamID</key>\n  <string>{}</string>\n",
            xml_escape(tid),
        ));
    }
    if method == IosExportMethod::AppStoreConnect {
        out.push_str(
            "  <key>manageAppVersionAndBuildNumber</key>\n\
             \x20 <false/>\n\
             \x20 <key>uploadSymbols</key>\n\
             \x20 <true/>\n",
        );
    }
    out.push_str("</dict>\n</plist>\n");
    out
}

/// Options controlling `nv build/run -t ios`.
#[derive(Debug, Clone, Default)]
pub(crate) struct IosDeviceBuildOptions {
    pub pair_only: bool,
    pub pair_uri: Option<String>,
    pub team_id: Option<String>,
    pub xcode_only: bool,
    pub open_xcode: bool,
    pub app_clip: bool,
    pub clip_url: Option<String>,
    pub build_number: Option<String>,
    pub archive: bool,
    pub export_method: Option<IosExportMethod>,
    pub upload: bool,
    pub submit: bool,
    pub asc_auth: Option<AscAuthKey>,
}

/// Output produced by [`build_ios_device_app`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IosDeviceBuildOutput {
    pub xcodeproj_dir: PathBuf,
    pub app_bundle: Option<PathBuf>,
    pub archive_path: Option<PathBuf>,
    pub export_dir: Option<PathBuf>,
    pub ipa_path: Option<PathBuf>,
    pub uploaded: bool,
    pub submission_id: Option<String>,
    pub framework_dir: Option<PathBuf>,
    pub bundle_id: String,
    pub team_id: Option<String>,
}

/// Parsed transitive link manifest emitted by `nv_write_ios_link_manifest` in `hosts/ios-shell`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct IosLinkManifest {
    pub libs: Vec<PathBuf>,
    pub frameworks: Vec<String>,
    pub link_flags: Vec<String>,
}

/// Shared static iOS host CMake build directory:
/// `<target_dir>/nv-hosts/ios-host-<sdk>-<profile>[-nowire][-size][-static-<key>]-ios<min_ios>-<modules_key>/`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ios_static_host_cache_dir(
    target_dir: &Path,
    sdk_name: &str,
    profile: BuildProfile,
    wire_enabled: bool,
    static_app_key: Option<&str>,
    min_ios: &str,
    modules: &[String],
) -> PathBuf {
    let prof = if profile.is_release() { "release" } else { "debug" };
    let variant = host_variant_suffix(wire_enabled, profile.is_size_opt(), static_app_key);
    let key = modules_cache_key(modules);
    target_dir
        .join("nv-hosts")
        .join(format!("ios-host-{sdk_name}-{prof}{variant}-ios{min_ios}-{key}"))
}

/// Cargo spec to cross-compile the app's `cdylib` for `aarch64-apple-ios`.
pub(crate) fn ios_device_app_cdylib_spec(
    app: &AppContext,
    profile: BuildProfile,
    features: AppFeatureSelection<'_>,
    sdkroot: Option<&str>,
    min_ios: &str,
) -> BuildArtifactSpec {
    BuildArtifactSpec {
        manifest_path: Some(app.manifest_path.clone()),
        working_dir: app.manifest_dir.clone(),
        package: app.package_name.clone(),
        package_id: app.package_id.clone(),
        artifact_name: app.lib_name.clone(),
        kind: ArtifactKind::Cdylib,
        crate_type_override: Some("cdylib"),
        target_triple: Some(IOS_DEVICE_RUST_TARGET.to_owned()),
        no_default_features: features.no_default_features,
        features: features.features.to_vec(),
        profile,
        custom_profile: None,
        locked: app.has_lockfile,
        target_dir: Some(app.target_directory.clone()),
        env: ios_cargo_env(sdkroot, min_ios),
        expected_suffix: ".dylib".to_owned(),
    }
}

/// Cargo spec to cross-compile an App Clip `cdylib` for `aarch64-apple-ios`.
pub(crate) fn ios_device_app_clip_cdylib_spec(
    app: &AppContext,
    clip: &nativeview_cli::manifest::AppleAppClipSection,
    profile: BuildProfile,
    cli_features: AppFeatureSelection<'_>,
    sdkroot: Option<&str>,
    min_ios: &str,
) -> BuildArtifactSpec {
    let (no_default_features, merged_features) = merge_app_clip_features(clip, cli_features);
    let mut spec = ios_device_app_cdylib_spec(
        app,
        profile,
        AppFeatureSelection { no_default_features, features: &merged_features },
        sdkroot,
        min_ios,
    );
    if let Some(pkg) = &clip.package {
        spec.package = pkg.clone();
        spec.package_id = String::new();
        spec.artifact_name = pkg.replace('-', "_");
    }
    spec.custom_profile = clip.profile.clone();
    spec
}

/// Rustc args for compiling an iOS device App Clip dynamic framework (`NvApp.framework/NvApp`).
/// When `release` is true and no custom `[apple.app_clip].profile` is set, adds
/// `-C strip=symbols -C opt-level=s` for App Clip binary size reduction.
pub(crate) fn ios_device_app_clip_rustc_args(
    framework_name: &str,
    clip: &nativeview_cli::manifest::AppleAppClipSection,
    release: bool,
) -> Vec<String> {
    let mut args = vec![
        "-C".to_owned(),
        format!("link-arg=-Wl,-install_name,@rpath/{framework_name}.framework/{framework_name}"),
    ];
    if release && clip.profile.is_none() {
        args.push("-C".to_owned());
        args.push("strip=symbols".to_owned());
        args.push("-C".to_owned());
        args.push("opt-level=s".to_owned());
    }
    args
}

/// Deterministic CMake configure args for `hosts/ios-shell` static host archive (`iphoneos` / `iphonesimulator`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn ios_static_host_cmake_configure_args(
    source_dir: &Path,
    build_dir: &Path,
    sdk_name: &str,
    profile: BuildProfile,
    modules: &[String],
    prebuilt_runtime_lib: &Path,
    static_app: bool,
    min_ios: &str,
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
    args.push("-DCMAKE_SYSTEM_NAME=iOS".to_owned());
    args.push(format!("-DCMAKE_OSX_SYSROOT={sdk_name}"));
    args.push("-DCMAKE_OSX_ARCHITECTURES=arm64".to_owned());
    args.push(format!("-DCMAKE_OSX_DEPLOYMENT_TARGET={min_ios}"));
    args.push(format!("-DCMAKE_BUILD_TYPE={}", cmake_build_type(profile)));
    args.push("-DNV_SKIP_CODEGEN=ON".to_owned());
    args.push("-DNV_IOS_BUILD_STATIC_HOST=ON".to_owned());
    args.push(format!("-DNV_RUNTIME_PREBUILT_LIB={}", prebuilt_runtime_lib.display()));
    if static_app {
        args.push("-DNV_STATIC_APP=1".to_owned());
    }
    args.push("-DNV_HOST_SANITIZE=OFF".to_owned());
    args.push(format!("-DNV_MODULES={}", modules.join(";")));
    push_apple_clang_pins(&mut args);
    if profile.is_size_opt() {
        push_cmake_dead_strip_args(&mut args, CmakeDeadStripTarget::Apple);
    }
    args
}

/// Parses `nv_ios_link_manifest.txt` produced by `nv_write_ios_link_manifest`.
pub(crate) fn parse_ios_link_manifest(text: &str) -> IosLinkManifest {
    let mut out = IosLinkManifest::default();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(p) = line.strip_prefix("LIB:") {
            let pb = PathBuf::from(p.trim());
            if !pb.as_os_str().is_empty() && !out.libs.contains(&pb) {
                out.libs.push(pb);
            }
        } else if let Some(fw) = line.strip_prefix("FRAMEWORK:") {
            let fw = fw.trim().to_owned();
            if !fw.is_empty() && !out.frameworks.contains(&fw) {
                out.frameworks.push(fw);
            }
        } else if let Some(fl) = line.strip_prefix("LINKFLAG:") {
            let fl = fl.trim().to_owned();
            if !fl.is_empty() && !out.link_flags.contains(&fl) {
                out.link_flags.push(fl);
            }
        }
    }
    out
}

fn compute_libs_stamp(libs: &[PathBuf]) -> Result<String, String> {
    let mut buf = Vec::with_capacity(libs.len() * 64);
    for p in libs {
        let meta = fs::metadata(p)
            .map_err(|e| format!("missing static library '{}': {e}", p.display()))?;
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0u128, |d| d.as_nanos());
        let s = p.display().to_string();
        buf.extend_from_slice(&(s.len() as u64).to_le_bytes());
        buf.extend_from_slice(s.as_bytes());
        buf.extend_from_slice(&meta.len().to_le_bytes());
        buf.extend_from_slice(&mtime.to_le_bytes());
    }
    Ok(format!("{:016x}", xxh64(&buf, MERGED_HOST_STAMP_SEED)))
}

fn merge_static_libs(libs: &[PathBuf], output: &Path) -> Result<(), String> {
    if libs.is_empty() {
        return Err("iOS link manifest contained zero static libraries".to_owned());
    }
    let stamp = compute_libs_stamp(libs)?;
    let stamp_path = output.with_extension("a.stamp");
    if output.is_file()
        && fs::read_to_string(&stamp_path)
            .ok()
            .is_some_and(|s| s.trim() == stamp)
    {
        return Ok(());
    }
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    let mut args = vec![
        "libtool".to_owned(),
        "-static".to_owned(),
        "-no_warning_for_no_symbols".to_owned(),
        "-o".to_owned(),
        output.display().to_string(),
    ];
    for lib in libs {
        args.push(lib.display().to_string());
    }
    run_checked("xcrun", &args)?;
    fs::write(&stamp_path, format!("{stamp}\n"))
        .map_err(|e| format!("failed to write '{}': {e}", stamp_path.display()))?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn ensure_ios_static_host(
    sdk_root: &NvSdkRoot,
    target_dir: &Path,
    sdk_name: &str,
    rust_triple: &str,
    profile: BuildProfile,
    wire_enabled: bool,
    modules: &[String],
    min_ios: &str,
    sdkroot: &str,
    static_app: Option<(&Path, &str)>,
) -> Result<(PathBuf, IosLinkManifest), String> {
    let source_dir = sdk_root.path().join("hosts").join("ios-shell");
    if !source_dir.join("CMakeLists.txt").is_file() {
        return Err(format!("missing iOS shell CMakeLists.txt at '{}'", source_dir.display()));
    }

    println!("==> Ensuring generated ABI headers...");
    crate::codegen::ensure_sdk_abi_headers(sdk_root)?;

    let static_app_key = static_app.map(|(_, key)| key);
    let runtime_lib = if let Some((lib, _)) = static_app {
        lib.to_path_buf()
    } else if sdk_root.is_packaged_sdk() {
        let xcf = crate::cargo_env::sdk::resolve_prebuilt_xcframework(sdk_root)?
            .ok_or_else(|| "packaged SDK missing NvRuntime.xcframework".to_owned())?;
        let slice = if sdk_name == "iphoneos" {
            "ios-arm64/libnv_runtime.a"
        } else {
            "ios-arm64_x86_64-simulator/libnv_runtime.a"
        };
        let lib = xcf.join(slice);
        if lib.is_file() {
            lib
        } else {
            return Err(format!(
                "prebuilt NvRuntime.xcframework at '{}' missing {slice}",
                xcf.display()
            ));
        }
    } else {
        println!("==> Prebuilding nativeview-runtime staticlib ({rust_triple})...");
        let rt_spec = ios_runtime_staticlib_spec(
            sdk_root.path(),
            target_dir,
            rust_triple,
            profile,
            wire_enabled,
            Some(sdkroot),
            min_ios,
        );
        build_artifact(&rt_spec)?
    };

    let build_dir = ios_static_host_cache_dir(
        target_dir,
        sdk_name,
        profile,
        wire_enabled,
        static_app_key,
        min_ios,
        modules,
    );
    let use_ninja = has_ninja_on_path();
    reset_stale_cmake_cache(&build_dir, &source_dir, expected_cmake_generator(use_ninja))?;

    let cfg_args = ios_static_host_cmake_configure_args(
        &source_dir,
        &build_dir,
        sdk_name,
        profile,
        modules,
        &runtime_lib,
        static_app_key.is_some(),
        min_ios,
        use_ninja,
    );
    println!(
        "==> Configuring '{IOS_STATIC_HOST_CMAKE_TARGET}' ({sdk_name}, modules={}, min_ios={min_ios})...",
        modules_cache_key(modules)
    );
    let cfg_status = Command::new("cmake")
        .args(&cfg_args)
        .status()
        .map_err(|e| format!("failed to run `cmake` configure: {e}"))?;
    if !cfg_status.success() {
        return Err(format!(
            "`cmake` configure for '{IOS_STATIC_HOST_CMAKE_TARGET}' failed with {cfg_status}"
        ));
    }

    println!("==> Building '{IOS_STATIC_HOST_CMAKE_TARGET}' ({sdk_name})...");
    let build_args = cmake_build_args(&build_dir, IOS_STATIC_HOST_CMAKE_TARGET, profile, false);
    let build_status = Command::new("cmake")
        .args(&build_args)
        .status()
        .map_err(|e| format!("failed to run `cmake --build`: {e}"))?;
    if !build_status.success() {
        return Err(format!(
            "`cmake --build` for '{IOS_STATIC_HOST_CMAKE_TARGET}' failed with {build_status}"
        ));
    }

    let manifest_path = build_dir.join("nv_ios_link_manifest.txt");
    let raw_manifest = fs::read_to_string(&manifest_path).map_err(|e| {
        format!(
            "CMake build succeeded but '{}' was missing: {e}",
            manifest_path.display()
        )
    })?;
    let link_manifest = parse_ios_link_manifest(&raw_manifest);
    let merged_lib = build_dir.join("libnv_ios_host.a");
    println!("==> Merging static iOS host archive ({} libs)...", link_manifest.libs.len());
    merge_static_libs(&link_manifest.libs, &merged_lib)?;
    Ok((merged_lib, link_manifest))
}

/// Full physical iPhone build: builds `NvApp.framework` (unless `pair_only`), cached `libnv_ios_host.a`,
/// emits `<Executable>.xcodeproj`, and optionally builds & signs via `xcodebuild -allowProvisioningUpdates`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_ios_device_app(
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    out_dir: &Path,
    profile: BuildProfile,
    wire_enabled: bool,
    static_link: bool,
    features: AppFeatureSelection<'_>,
    clip_crate: Option<&ResolvedAppClipCrate>,
    opts: &IosDeviceBuildOptions,
) -> Result<IosDeviceBuildOutput, String> {
    let release = profile.is_release();
    if opts.app_clip && manifest.apple.app_clip.is_none() {
        return Err(
            "--app-clip requires an `[apple.app_clip]` section in nativeview.toml".to_owned(),
        );
    }
    if !has_rust_target_installed(IOS_DEVICE_RUST_TARGET, &app.workspace_root) {
        return Err(format!(
            "Rust target '{IOS_DEVICE_RUST_TARGET}' is not installed. Run: rustup target add {IOS_DEVICE_RUST_TARGET}"
        ));
    }
    let sdkroot = resolve_apple_sdk("iphoneos")?;
    let min_ios = manifest.apple.min_ios.as_str();
    let info = app.manifest_app_info();
    let executable = manifest.resolved_executable(&info);
    let display_name = manifest.resolved_name(&info);
    let bundle_id = manifest.resolved_id(&info);
    let framework_bundle_id = format!("{bundle_id}.nvapp");

    fs::create_dir_all(out_dir)
        .map_err(|e| format!("failed to create '{}': {e}", out_dir.display()))?;

    let clip_merged_features = manifest
        .apple
        .app_clip
        .as_ref()
        .map(|c| merge_app_clip_features(c, features));
    let clip_distinct_fw = manifest
        .apple
        .app_clip
        .as_ref()
        .is_some_and(|c| app_clip_has_distinct_rust_config(c, features));
    let (framework_dir, static_app_lib, clip_static_app_lib): (
        Option<PathBuf>,
        Option<BuiltStaticAppLib>,
        Option<BuiltStaticAppLib>,
    ) = if opts.pair_only {
        println!(
            "==> Skipping iOS (aarch64-apple-ios) app cross-compile (live-pairing thin client; Rust app runs on Mac)."
        );
        (None, None, None)
    } else if static_link {
        let env = ios_cargo_env(Some(&sdkroot), min_ios);
        let leaf_spec = StaticLeafSpec::for_app(
            app,
            sdk_root.path(),
            wire_enabled,
            features,
            profile,
            Some(IOS_DEVICE_RUST_TARGET),
            env.clone(),
            false,
        );
        println!(
            "==> Building unified static runtime+app archive '{}' ({IOS_DEVICE_RUST_TARGET}, min_ios={min_ios})...",
            app.package_name
        );
        let main_static_lib = build_static_app_lib(&leaf_spec)?;
        let clip_static_lib = if let Some(clip) = manifest.apple.app_clip.as_ref()
            && clip_distinct_fw
        {
            let (clip_ndf, clip_feats) = clip_merged_features.as_ref().unwrap();
            let clip_leaf = app_clip_static_leaf_spec(
                app,
                clip_crate,
                sdk_root.path(),
                clip,
                wire_enabled,
                *clip_ndf,
                clip_feats,
                profile,
                IOS_DEVICE_RUST_TARGET,
                env,
            );
            println!(
                "==> Building unified static App Clip archive '{}' ({IOS_DEVICE_RUST_TARGET}, min_ios={min_ios})...",
                clip_leaf.app_package_name
            );
            Some(build_static_app_lib(&clip_leaf)?)
        } else {
            None
        };
        (None, Some(main_static_lib), clip_static_lib)
    } else {
        println!(
            "==> Building app cdylib '{}' ({IOS_DEVICE_RUST_TARGET}, min_ios={min_ios})...",
            app.package_name
        );
        let rustc_args = ios_dynamic_framework_rustc_args(NV_APP_FRAMEWORK_NAME, release);
        let dylib = build_artifact_with_rustc_args(
            &ios_device_app_cdylib_spec(app, profile, features, Some(&sdkroot), min_ios),
            &rustc_args,
        )?;
        let fw_root = out_dir.join("Frameworks");
        let fw = assemble_ios_framework_slice(
            &fw_root,
            NV_APP_FRAMEWORK_NAME,
            &framework_bundle_id,
            &info.package_version,
            opts.build_number.as_deref(),
            min_ios,
            "iPhoneOS",
            &dylib,
        )?;
        if let Some(clip) = manifest.apple.app_clip.as_ref()
            && clip_distinct_fw
        {
            let clip_spec = ios_device_app_clip_cdylib_spec(
                app,
                clip,
                profile,
                features,
                Some(&sdkroot),
                min_ios,
            );
            let clip_rustc_args = if profile.is_size_opt() {
                ios_dynamic_framework_rustc_args(NV_APP_FRAMEWORK_NAME, false)
            } else {
                ios_device_app_clip_rustc_args(NV_APP_FRAMEWORK_NAME, clip, release)
            };
            println!(
                "==> Building App Clip cdylib '{}' ({IOS_DEVICE_RUST_TARGET}, min_ios={min_ios})...",
                clip_spec.package
            );
            let clip_dylib = build_artifact_with_rustc_args(&clip_spec, &clip_rustc_args)?;
            let clip_fw_root = out_dir.join("ClipFrameworks");
            let clip_fw_id = format!("{}.nvapp", manifest.resolved_app_clip_id(&info));
            let clip_fw = assemble_ios_framework_slice(
                &clip_fw_root,
                NV_APP_FRAMEWORK_NAME,
                &clip_fw_id,
                &info.package_version,
                opts.build_number.as_deref(),
                min_ios,
                "iPhoneOS",
                &clip_dylib,
            )?;
            if release && cfg!(target_os = "macos") {
                run_checked(
                    "strip",
                    &["-x".to_owned(), clip_fw.join(NV_APP_FRAMEWORK_NAME).display().to_string()],
                )?;
            }
        }
        (Some(fw), None, None)
    };

    let (merged_host_lib, link_manifest) = ensure_ios_static_host(
        sdk_root,
        &app.target_directory,
        "iphoneos",
        IOS_DEVICE_RUST_TARGET,
        profile,
        wire_enabled,
        &app.host_modules,
        min_ios,
        &sdkroot,
        static_app_lib.as_ref().map(BuiltStaticAppLib::as_cache_input),
    )?;

    let host_lib_dest = out_dir.join("HostLibs").join("iphoneos").join("libnv_ios_host.a");
    if let Some(p) = host_lib_dest.parent() {
        fs::create_dir_all(p).map_err(|e| format!("failed to create '{}': {e}", p.display()))?;
    }
    fs::copy(&merged_host_lib, &host_lib_dest).map_err(|e| {
        format!("failed to copy '{}' -> '{}': {e}", merged_host_lib.display(), host_lib_dest.display())
    })?;

    let sim_cached = ios_static_host_cache_dir(
        &app.target_directory,
        "iphonesimulator",
        profile,
        wire_enabled,
        static_app_lib.as_ref().map(|s| s.cache_key.as_str()),
        min_ios,
        &app.host_modules,
    )
    .join("libnv_ios_host.a");
    if sim_cached.is_file() {
        let sim_dest = out_dir.join("HostLibs").join("iphonesimulator").join("libnv_ios_host.a");
        if let Some(p) = sim_dest.parent() {
            let _ = fs::create_dir_all(p);
        }
        let _ = fs::copy(&sim_cached, &sim_dest);
    }

    let resolved_clip_mods = match (clip_crate, manifest.apple.app_clip.as_ref()) {
        (Some(cc), _) => Some(cc.host_modules.clone()),
        (None, Some(clip)) => Some(resolve_app_clip_host_modules(
            app,
            manifest,
            clip,
            BuildTarget::Ios,
            features,
            Some(sdk_root.path()),
            &app.manifest_dir,
        )?),
        (None, None) => None,
    };
    let clip_needs_distinct_host = resolved_clip_mods
        .as_deref()
        .is_some_and(|mods| mods != app.host_modules.as_slice())
        || clip_static_app_lib.is_some();
    let clip_link_manifest = if clip_needs_distinct_host {
        let clip_mods = resolved_clip_mods.as_deref().unwrap_or(&app.host_modules);
        let eff_clip_static = clip_static_app_lib.as_ref().or(static_app_lib.as_ref());
        let (clip_merged_lib, clip_manifest) = ensure_ios_static_host(
            sdk_root,
            &app.target_directory,
            "iphoneos",
            IOS_DEVICE_RUST_TARGET,
            profile,
            wire_enabled,
            clip_mods,
            min_ios,
            &sdkroot,
            eff_clip_static.map(BuiltStaticAppLib::as_cache_input),
        )?;
        let clip_host_dest = out_dir
            .join("HostLibs")
            .join("iphoneos")
            .join("libnv_ios_clip_host.a");
        if let Some(p) = clip_host_dest.parent() {
            fs::create_dir_all(p)
                .map_err(|e| format!("failed to create '{}': {e}", p.display()))?;
        }
        fs::copy(&clip_merged_lib, &clip_host_dest).map_err(|e| {
            format!(
                "failed to copy '{}' -> '{}': {e}",
                clip_merged_lib.display(),
                clip_host_dest.display()
            )
        })?;
        let clip_sim_cached = ios_static_host_cache_dir(
            &app.target_directory,
            "iphonesimulator",
            profile,
            wire_enabled,
            eff_clip_static.map(|s| s.cache_key.as_str()),
            min_ios,
            clip_mods,
        )
        .join("libnv_ios_host.a");
        if clip_sim_cached.is_file() {
            let sim_dest = out_dir
                .join("HostLibs")
                .join("iphonesimulator")
                .join("libnv_ios_clip_host.a");
            if let Some(p) = sim_dest.parent() {
                let _ = fs::create_dir_all(p);
            }
            let _ = fs::copy(&clip_sim_cached, &sim_dest);
        }
        Some(clip_manifest)
    } else {
        None
    };

    let env_team = env::var("NV_SIGN_APPLE_TEAM_ID")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| env::var("NV_APPLE_TEAM_ID").ok());
    let manifest_team = manifest
        .signing
        .apple
        .team_id
        .as_deref()
        .or(manifest.apple.team_id.as_deref());
    let (team_id, discovered_teams) = resolve_apple_team_id(
        opts.team_id.as_deref(),
        env_team.as_deref(),
        manifest_team,
        true,
    )?;

    let mut info_plist_xml = if !release || opts.pair_only {
        manifest.emit_ios_sim_info_plist(&info)
    } else {
        manifest.emit_ios_info_plist(&info)
    };
    info_plist_xml = apply_plist_build_number(&info_plist_xml, opts.build_number.as_deref());
    if let Some(uri) = opts.pair_uri.as_deref().map(str::trim).filter(|s| !s.is_empty())
        && let Some(pos) = info_plist_xml.rfind("</dict>")
    {
        let escaped = nativeview_codegen::xml_escape(uri);
        info_plist_xml.insert_str(
            pos,
            &format!("  <key>NvPairURI</key>\n  <string>{escaped}</string>\n"),
        );
    }
    let entitlements_xml = manifest.emit_ios_entitlements_plist_with_team(team_id.as_deref());

    let clip_exe = manifest.apple.app_clip.as_ref().map(|_| manifest.resolved_app_clip_executable(&info));
    let clip_disp = manifest.apple.app_clip.as_ref().map(|_| manifest.resolved_app_clip_name(&info));
    let clip_bid = manifest.apple.app_clip.as_ref().map(|_| manifest.resolved_app_clip_id(&info));
    let clip_fw_bid = clip_bid.as_deref().map(|id| format!("{id}.nvapp"));
    let clip_pkg = manifest.apple.app_clip.as_ref().map(|c| {
        c.package.clone().unwrap_or_else(|| app.package_name.clone())
    });
    let clip_lib = manifest.apple.app_clip.as_ref().map(|c| {
        c.package.as_deref().map(|p| p.replace('-', "_")).unwrap_or_else(|| app.lib_name.clone())
    });
    let clip_plist = manifest.apple.app_clip.as_ref().and_then(|_| {
        let raw = if !release || opts.pair_only {
            manifest.emit_ios_app_clip_sim_info_plist(&info)
        } else {
            manifest.emit_ios_app_clip_info_plist(&info)
        };
        raw.map(|xml| apply_plist_build_number(&xml, opts.build_number.as_deref()))
    });
    let clip_ent = manifest.emit_ios_app_clip_entitlements_plist_for_xcode(&info);
    let app_clip_spec = manifest.apple.app_clip.as_ref().map(|clip| {
        let (clip_host_lib_name, clip_fws, clip_flags) = match clip_link_manifest.as_ref() {
            Some(cm) => ("libnv_ios_clip_host.a", cm.frameworks.as_slice(), cm.link_flags.as_slice()),
            None => ("libnv_ios_host.a", link_manifest.frameworks.as_slice(), link_manifest.link_flags.as_slice()),
        };
        let (clip_ndf, clip_feats) = clip_merged_features.as_ref().unwrap();
        IosAppClipXcodeSpec {
            executable: clip_exe.as_deref().unwrap(),
            display_name: clip_disp.as_deref().unwrap(),
            bundle_id: clip_bid.as_deref().unwrap(),
            info_plist_xml: clip_plist.as_deref().unwrap(),
            entitlements_xml: clip_ent.as_deref().unwrap(),
            invocation_url: opts.clip_url.as_deref().or(clip.invocation_url.as_deref()),
            app_package_name: clip_pkg.as_deref().unwrap(),
            app_lib_name: clip_lib.as_deref().unwrap(),
            no_default_features: *clip_ndf,
            features: clip_feats,
            profile: clip.profile.as_deref(),
            distinct_framework: clip_distinct_fw,
            framework_bundle_id: clip_fw_bid.as_deref().unwrap(),
            host_lib_name: clip_host_lib_name,
            frameworks: clip_fws,
            link_flags: clip_flags,
        }
    });

    let resolved_assets = manifest.resolved_assets(opts.app_clip);
    crate::build::assets_stage::stage_assets(&crate::build::assets_stage::AssetStageSpec {
        manifest_dir: &app.manifest_dir,
        bundle_root: out_dir,
        cdn_out_dir: out_dir,
        assets: &resolved_assets,
        bundle_is_assets_dir: false,
    })?;

    println!("==> Generating {executable}.xcodeproj...");
    let xcode_out = emit_ios_xcode_project(&IosXcodeProjectSpec {
        out_dir,
        executable: &executable,
        display_name: &display_name,
        bundle_id: &bundle_id,
        version: &info.package_version,
        build_number: opts.build_number.as_deref(),
        min_ios,
        team_id: team_id.as_deref(),
        info_plist_xml: &info_plist_xml,
        entitlements_xml: entitlements_xml.as_deref(),
        pair_only: opts.pair_only,
        static_app: static_link,
        frameworks: &link_manifest.frameworks,
        link_flags: &link_manifest.link_flags,
        app_manifest_path: &app.manifest_path,
        app_package_name: &app.package_name,
        app_lib_name: &app.lib_name,
        cargo_target_dir: &app.target_directory,
        framework_bundle_id: &framework_bundle_id,
        app: &manifest.app,
        app_clip: app_clip_spec,
        size_opt: profile.is_size_opt(),
    })?;

    if opts.open_xcode {
        println!("==> Opening {} in Xcode...", xcode_out.xcodeproj_dir.display());
        let _ = Command::new("open").arg(&xcode_out.xcodeproj_dir).status();
    }

    if opts.xcode_only {
        return Ok(IosDeviceBuildOutput {
            xcodeproj_dir: xcode_out.xcodeproj_dir,
            app_bundle: None,
            archive_path: None,
            export_dir: None,
            ipa_path: None,
            uploaded: false,
            submission_id: None,
            framework_dir,
            bundle_id: if opts.app_clip { clip_bid.unwrap_or(bundle_id) } else { bundle_id },
            team_id,
        });
    }

    let Some(resolved_team) = team_id.as_deref() else {
        let hint = if discovered_teams.len() > 1 {
            format!(
                "multiple Apple signing teams found in keychain ({}); pass `--team <TEAM_ID>`, set `NV_APPLE_TEAM_ID`, or add `[apple] team_id = \"...\"` to `nativeview.toml`",
                discovered_teams.join(", ")
            )
        } else {
            "no Apple Development signing team found; sign in via Xcode -> Settings -> Accounts and pass `--team <TEAM_ID>` (or set `[apple] team_id` in `nativeview.toml`)".to_owned()
        };
        return Err(format!(
            "cannot sign physical iOS app without an Apple Team ID: {hint}.\n\
             Xcode project generated at: {}\n\
             Tip: run `open {}` (or pass `--xcode-only --open`) to pick your Team in Xcode -> Signing & Capabilities and press Cmd+R.",
            xcode_out.xcodeproj_dir.display(),
            xcode_out.xcodeproj_dir.display(),
        ));
    };

    let scheme_name = if opts.app_clip {
        clip_exe.as_deref().unwrap_or(&executable)
    } else {
        &executable
    };
    let parent_bundle_id = bundle_id.clone();
    let result_bundle_id = if opts.app_clip {
        clip_bid.unwrap_or(bundle_id)
    } else {
        bundle_id
    };
    let config = if release { "Release" } else { "Debug" };
    let derived_data = out_dir.join("DerivedData");
    let effective_upload = opts.upload || opts.submit;
    let effective_archive = opts.archive || opts.export_method.is_some() || effective_upload;
    let effective_export_method = if effective_upload {
        Some(IosExportMethod::AppStoreConnect)
    } else {
        opts.export_method
    };

    if effective_archive {
        let archive_path = out_dir.join(format!("{scheme_name}.xcarchive"));
        if archive_path.exists() {
            fs::remove_dir_all(&archive_path).map_err(|e| {
                format!("failed to clean previous archive '{}': {e}", archive_path.display())
            })?;
        }
        println!(
            "==> Archiving {scheme_name}.xcarchive via xcodebuild ({config}, team={resolved_team})..."
        );
        let mut archive_args = vec![
            "-project".to_owned(),
            xcode_out.xcodeproj_dir.display().to_string(),
            "-scheme".to_owned(),
            scheme_name.to_owned(),
            "-configuration".to_owned(),
            config.to_owned(),
            "-sdk".to_owned(),
            "iphoneos".to_owned(),
            "-destination".to_owned(),
            "generic/platform=iOS".to_owned(),
            "-derivedDataPath".to_owned(),
            derived_data.display().to_string(),
            "-archivePath".to_owned(),
            archive_path.display().to_string(),
            "-allowProvisioningUpdates".to_owned(),
        ];
        push_asc_auth_args(&mut archive_args, opts.asc_auth.as_ref());
        archive_args.push(format!("DEVELOPMENT_TEAM={resolved_team}"));
        archive_args.push("NV_SKIP_CARGO_PHASE=1".to_owned());
        archive_args.push("archive".to_owned());

        let status = Command::new("xcodebuild")
            .args(&archive_args)
            .status()
            .map_err(|e| format!("failed to run `xcodebuild archive`: {e}"))?;
        if !status.success() {
            return Err(format!(
                "`xcodebuild archive` failed with {status}.\n\
                 Tip: open '{}' in Xcode to inspect signing/provisioning or verify your Apple Team & Bundle ID ('{result_bundle_id}').",
                xcode_out.xcodeproj_dir.display()
            ));
        }

        if !archive_path.is_dir() {
            return Err(format!(
                "`xcodebuild archive` succeeded but expected archive was not found at '{}'",
                archive_path.display()
            ));
        }
        let archived_app = archive_path
            .join("Products")
            .join("Applications")
            .join(format!("{scheme_name}.app"));
        if !archived_app.is_dir() {
            return Err(format!(
                "`xcodebuild archive` succeeded but expected app bundle was not found at '{}'",
                archived_app.display()
            ));
        }
        if let Some(cexe) = clip_exe.as_deref() {
            let clip_bundle = if opts.app_clip {
                archived_app.clone()
            } else {
                archived_app.join("AppClips").join(format!("{cexe}.app"))
            };
            if clip_bundle.is_dir() {
                report_app_clip_size(&clip_bundle);
            }
        }

        let mut export_dir_out = None;
        let mut ipa_path_out = None;
        let mut uploaded = false;
        let mut submission_id = None;
        if let Some(method) = effective_export_method {
            let export_plist = out_dir.join("ExportOptions.plist");
            let plist_xml = render_export_options_plist(method, effective_upload, Some(resolved_team));
            fs::write(&export_plist, plist_xml)
                .map_err(|e| format!("failed to write '{}': {e}", export_plist.display()))?;
            if cfg!(target_os = "macos") {
                run_checked("plutil", &["-lint".to_owned(), export_plist.display().to_string()])?;
            }

            let mut export_args = vec![
                "-exportArchive".to_owned(),
                "-archivePath".to_owned(),
                archive_path.display().to_string(),
                "-exportOptionsPlist".to_owned(),
                export_plist.display().to_string(),
            ];
            let export_dir = out_dir.join("export");
            if effective_upload {
                println!("==> Uploading {scheme_name}.xcarchive to App Store Connect via xcodebuild -exportArchive...");
            } else {
                if export_dir.exists() {
                    fs::remove_dir_all(&export_dir).map_err(|e| {
                        format!("failed to clean previous export '{}': {e}", export_dir.display())
                    })?;
                }
                println!(
                    "==> Exporting {scheme_name}.xcarchive (method={}) to {}...",
                    method.as_str(),
                    export_dir.display()
                );
                export_args.push("-exportPath".to_owned());
                export_args.push(export_dir.display().to_string());
            }
            export_args.push("-allowProvisioningUpdates".to_owned());
            push_asc_auth_args(&mut export_args, opts.asc_auth.as_ref());

            let exp_status = Command::new("xcodebuild")
                .args(&export_args)
                .status()
                .map_err(|e| format!("failed to run `xcodebuild -exportArchive`: {e}"))?;
            if !exp_status.success() {
                return Err(format!(
                    "`xcodebuild -exportArchive` failed with {exp_status} (ExportOptions: '{}').",
                    export_plist.display()
                ));
            }
            if effective_upload {
                uploaded = true;
            } else {
                ipa_path_out = find_exported_ipa_optional(&export_dir, scheme_name);
                export_dir_out = Some(export_dir);
            }
            if opts.submit {
                let auth = opts.asc_auth.as_ref().ok_or_else(|| {
                    "--submit requires App Store Connect API credentials (--asc-key-path, --asc-key-id, --asc-issuer-id or NV_ASC_* / APP_STORE_CONNECT_* env vars)".to_owned()
                })?;
                let effective_build_num =
                    opts.build_number.as_deref().unwrap_or(&info.package_version);
                let req = AscSubmitRequest::new(
                    parent_bundle_id,
                    manifest.apple.app_store_id.clone(),
                    info.package_version.clone(),
                    effective_build_num.to_owned(),
                );
                let outcome = submit_ios_build_to_app_store(auth, &req)?;
                submission_id = Some(outcome.submission_id);
            }
        }

        return Ok(IosDeviceBuildOutput {
            xcodeproj_dir: xcode_out.xcodeproj_dir,
            app_bundle: Some(archived_app),
            archive_path: Some(archive_path),
            export_dir: export_dir_out,
            ipa_path: ipa_path_out,
            uploaded,
            submission_id,
            framework_dir,
            bundle_id: result_bundle_id,
            team_id,
        });
    }

    println!(
        "==> Building & signing {scheme_name}.app via xcodebuild ({config}, team={resolved_team})..."
    );
    let mut build_args = vec![
        "-project".to_owned(),
        xcode_out.xcodeproj_dir.display().to_string(),
        "-scheme".to_owned(),
        scheme_name.to_owned(),
        "-configuration".to_owned(),
        config.to_owned(),
        "-sdk".to_owned(),
        "iphoneos".to_owned(),
        "-destination".to_owned(),
        "generic/platform=iOS".to_owned(),
        "-derivedDataPath".to_owned(),
        derived_data.display().to_string(),
        "-allowProvisioningUpdates".to_owned(),
    ];
    push_asc_auth_args(&mut build_args, opts.asc_auth.as_ref());
    build_args.push(format!("DEVELOPMENT_TEAM={resolved_team}"));
    build_args.push("NV_SKIP_CARGO_PHASE=1".to_owned());
    build_args.push("build".to_owned());

    let status = Command::new("xcodebuild")
        .args(&build_args)
        .status()
        .map_err(|e| format!("failed to run `xcodebuild`: {e}"))?;
    if !status.success() {
        return Err(format!(
            "`xcodebuild` failed with {status}.\n\
             Tip: open '{}' in Xcode to inspect signing/provisioning or verify your Apple Team & Bundle ID ('{result_bundle_id}').",
            xcode_out.xcodeproj_dir.display()
        ));
    }

    let products_dir = derived_data
        .join("Build")
        .join("Products")
        .join(format!("{config}-iphoneos"));
    let app_bundle = products_dir.join(format!("{scheme_name}.app"));
    if !app_bundle.is_dir() {
        return Err(format!(
            "`xcodebuild` succeeded but expected app bundle was not found at '{}'",
            app_bundle.display()
        ));
    }
    if let Some(cexe) = clip_exe.as_deref() {
        let clip_bundle = if opts.app_clip {
            app_bundle.clone()
        } else {
            app_bundle.join("AppClips").join(format!("{cexe}.app"))
        };
        if clip_bundle.is_dir() {
            report_app_clip_size(&clip_bundle);
        }
    }

    Ok(IosDeviceBuildOutput {
        xcodeproj_dir: xcode_out.xcodeproj_dir,
        app_bundle: Some(app_bundle),
        archive_path: None,
        export_dir: None,
        ipa_path: None,
        uploaded: false,
        submission_id: None,
        framework_dir,
        bundle_id: result_bundle_id,
        team_id,
    })
}

fn push_asc_auth_args(args: &mut Vec<String>, auth: Option<&AscAuthKey>) {
    if let Some(auth) = auth {
        args.push("-authenticationKeyPath".to_owned());
        args.push(auth.key_path.display().to_string());
        args.push("-authenticationKeyID".to_owned());
        args.push(auth.key_id.clone());
        args.push("-authenticationKeyIssuerID".to_owned());
        args.push(auth.issuer_id.clone());
    }
}

fn find_exported_ipa_optional(export_dir: &Path, scheme_name: &str) -> Option<PathBuf> {
    let preferred = export_dir.join(format!("{scheme_name}.ipa"));
    if preferred.is_file() {
        return Some(preferred);
    }
    let mut ipas: Vec<PathBuf> = fs::read_dir(export_dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("ipa"))
        .collect();
    ipas.sort();
    ipas.into_iter().next()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::SystemTime;

    use super::*;
    use crate::build::target::{
        format_built_app_summary, validate_build_target_flags_with_env, AppBuildOptions,
        BuildTarget, BuiltAppArtifact,
    };

    #[derive(Default)]
    struct MapEnv(BTreeMap<String, String>);

    impl MapEnv {
        fn with(pairs: &[(&str, &str)]) -> Self {
            Self(pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect())
        }
    }

    impl EnvLookup for MapEnv {
        fn get_var(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }
    }

    #[test]
    fn parses_ios_link_manifest_deduplicating_libs_frameworks_and_flags() {
        let raw = "\
LIB:/tmp/a/libnv_ios_shell_core.a
LIB:/tmp/a/libnv_runtime.a
LIB:/tmp/a/libnv_runtime.a
FRAMEWORK:UIKit
FRAMEWORK:Foundation
FRAMEWORK:UIKit
FRAMEWORK:Security
LINKFLAG:-liconv
LINKFLAG:-liconv
";
        let m = parse_ios_link_manifest(raw);
        assert_eq!(
            m.libs,
            vec![PathBuf::from("/tmp/a/libnv_ios_shell_core.a"), PathBuf::from("/tmp/a/libnv_runtime.a")]
        );
        assert_eq!(m.frameworks, vec!["UIKit", "Foundation", "Security"]);
        assert_eq!(m.link_flags, vec!["-liconv"]);
    }

    #[test]
    fn export_options_plist_covers_all_methods_upload_export_and_plutil_lint() {
        let asc_upload = render_export_options_plist(
            IosExportMethod::AppStoreConnect,
            true,
            Some("A1B2C3D4E5"),
        );
        assert!(asc_upload.contains("<key>destination</key>\n  <string>upload</string>"));
        assert!(asc_upload.contains("<key>method</key>\n  <string>app-store-connect</string>"));
        assert!(asc_upload.contains("<key>signingStyle</key>\n  <string>automatic</string>"));
        assert!(asc_upload.contains("<key>teamID</key>\n  <string>A1B2C3D4E5</string>"));
        assert!(asc_upload.contains("<key>manageAppVersionAndBuildNumber</key>\n  <false/>"));
        assert!(asc_upload.contains("<key>uploadSymbols</key>\n  <true/>"));

        let asc_export = render_export_options_plist(
            IosExportMethod::AppStoreConnect,
            false,
            Some("A1B2C3D4E5"),
        );
        assert!(asc_export.contains("<key>destination</key>\n  <string>export</string>"));
        assert!(asc_export.contains("<key>method</key>\n  <string>app-store-connect</string>"));
        assert!(asc_export.contains("<key>uploadSymbols</key>\n  <true/>"));

        let ad_hoc = render_export_options_plist(
            IosExportMethod::AdHoc,
            false,
            Some("A1B2C3D4E5"),
        );
        assert!(ad_hoc.contains("<key>destination</key>\n  <string>export</string>"));
        assert!(ad_hoc.contains("<key>method</key>\n  <string>ad-hoc</string>"));
        assert!(!ad_hoc.contains("uploadSymbols"));

        let dev = render_export_options_plist(IosExportMethod::Development, false, None);
        assert!(dev.contains("<key>destination</key>\n  <string>export</string>"));
        assert!(dev.contains("<key>method</key>\n  <string>development</string>"));
        assert!(!dev.contains("teamID"));

        let ent = render_export_options_plist(
            IosExportMethod::Enterprise,
            false,
            Some("TEAM999999"),
        );
        assert!(ent.contains("<key>method</key>\n  <string>enterprise</string>"));
        assert!(ent.contains("<key>teamID</key>\n  <string>TEAM999999</string>"));

        #[cfg(target_os = "macos")]
        {
            let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
            let tmp = env::temp_dir().join(format!("nv-export-options-lint-{nanos}"));
            fs::create_dir_all(&tmp).unwrap();
            for (name, xml) in [
                ("asc-upload.plist", &asc_upload),
                ("asc-export.plist", &asc_export),
                ("ad-hoc.plist", &ad_hoc),
                ("development.plist", &dev),
                ("enterprise.plist", &ent),
            ] {
                let p = tmp.join(name);
                fs::write(&p, xml).unwrap();
                run_checked("plutil", &["-lint".to_owned(), p.display().to_string()])
                    .unwrap_or_else(|e| panic!("plutil -lint failed for {name}: {e}"));
            }
            let _ = fs::remove_dir_all(&tmp);
        }
    }

    #[test]
    fn ios_build_number_validation_and_plist_override() {
        for ok in ["1", "42", "1.2.3", "20260416.1", " 7 "] {
            assert!(validate_build_number(ok).is_ok(), "expected valid build number: {ok:?}");
        }
        for bad in ["", "   ", "abc", "1.0-beta", ".1", "1.", "1..2", "1 2"] {
            assert!(validate_build_number(bad).is_err(), "expected invalid build number: {bad:?}");
        }

        let plist = "\
<?xml version=\"1.0\" encoding=\"UTF-8\"?>
<plist version=\"1.0\">
<dict>
  <key>CFBundleShortVersionString</key>
  <string>1.2.3</string>
  <key>CFBundleVersion</key>
  <string>1.2.3</string>
</dict>
</plist>
";
        let updated = apply_plist_build_number(plist, Some("20260416.1"));
        assert!(updated.contains("<key>CFBundleShortVersionString</key>\n  <string>1.2.3</string>"));
        assert!(updated.contains("<key>CFBundleVersion</key>\n  <string>20260416.1</string>"));
        assert_eq!(apply_plist_build_number(plist, None), plist);
    }

    #[test]
    fn ios_asc_auth_resolution_env_fallbacks_and_partial_errors() {
        let empty = MapEnv::default();
        assert_eq!(resolve_asc_auth_from(None, None, None, &empty).unwrap(), None);

        let full_cli = resolve_asc_auth_from(
            Some(Path::new("/keys/AuthKey.p8")),
            Some("KEY1234567"),
            Some("11111111-2222-3333-4444-555555555555"),
            &empty,
        )
        .unwrap()
        .unwrap();
        assert_eq!(full_cli.key_path, PathBuf::from("/keys/AuthKey.p8"));
        assert_eq!(full_cli.key_id, "KEY1234567");
        assert_eq!(full_cli.issuer_id, "11111111-2222-3333-4444-555555555555");

        let nv_env = MapEnv::with(&[
            ("NV_ASC_KEY_PATH", "/env/nv.p8"),
            ("NV_ASC_KEY_ID", "NVKEYID"),
            ("NV_ASC_ISSUER_ID", "nv-issuer-uuid"),
        ]);
        let from_nv = resolve_asc_auth_from(None, None, None, &nv_env).unwrap().unwrap();
        assert_eq!(from_nv.key_path, PathBuf::from("/env/nv.p8"));
        assert_eq!(from_nv.key_id, "NVKEYID");
        assert_eq!(from_nv.issuer_id, "nv-issuer-uuid");

        let asc_env = MapEnv::with(&[
            ("APP_STORE_CONNECT_KEY_PATH", "/env/asc.p8"),
            ("APP_STORE_CONNECT_KEY_ID", "ASCKEYID"),
            ("APP_STORE_CONNECT_ISSUER_ID", "asc-issuer-uuid"),
        ]);
        let from_asc = resolve_asc_auth_from(None, Some("CLIOVERRIDE"), None, &asc_env)
            .unwrap()
            .unwrap();
        assert_eq!(from_asc.key_path, PathBuf::from("/env/asc.p8"));
        assert_eq!(from_asc.key_id, "CLIOVERRIDE");
        assert_eq!(from_asc.issuer_id, "asc-issuer-uuid");

        // Partial credentials (1 of 3 or 2 of 3) must fail with a clear error.
        let err_one = resolve_asc_auth_from(Some(Path::new("/keys/AuthKey.p8")), None, None, &empty)
            .expect_err("1 of 3 ASC args must fail");
        assert!(err_one.contains("--asc-key-id") && err_one.contains("--asc-issuer-id"), "{err_one}");

        let err_two = resolve_asc_auth_from(
            Some(Path::new("/keys/AuthKey.p8")),
            Some("KEY1234567"),
            None,
            &empty,
        )
        .expect_err("2 of 3 ASC args must fail");
        assert!(err_two.contains("--asc-issuer-id") && !err_two.contains("--asc-key-id"), "{err_two}");
    }

    #[test]
    fn ios_archive_export_upload_and_build_number_flag_validation() {
        let empty = MapEnv::default();

        // --archive / --export / --upload / --asc-* require --target ios.
        for bad_target in [BuildTarget::Macos, BuildTarget::IosSim, BuildTarget::Android, BuildTarget::Web] {
            let err = validate_build_target_flags_with_env(
                bad_target,
                &AppBuildOptions { archive: true, ..Default::default() },
                &empty,
            )
            .expect_err("--archive must reject non-ios target");
            assert!(err.contains("--target ios"), "{err}");

            let err = validate_build_target_flags_with_env(
                bad_target,
                &AppBuildOptions { export: Some("ad-hoc".into()), ..Default::default() },
                &empty,
            )
            .expect_err("--export must reject non-ios target");
            assert!(err.contains("--target ios"), "{err}");

            let err = validate_build_target_flags_with_env(
                bad_target,
                &AppBuildOptions { upload: true, ..Default::default() },
                &empty,
            )
            .expect_err("--upload must reject non-ios target");
            assert!(err.contains("--target ios"), "{err}");

            let err = validate_build_target_flags_with_env(
                bad_target,
                &AppBuildOptions { asc_key_id: Some("ABC".into()), ..Default::default() },
                &empty,
            )
            .expect_err("--asc-* must reject non-ios target");
            assert!(err.contains("--target ios"), "{err}");
        }

        // --xcode-only conflicts with --archive, --export, --upload.
        for opts in [
            AppBuildOptions { xcode_only: true, archive: true, ..Default::default() },
            AppBuildOptions { xcode_only: true, export: Some("ad-hoc".into()), ..Default::default() },
            AppBuildOptions { xcode_only: true, upload: true, ..Default::default() },
        ] {
            let err = validate_build_target_flags_with_env(BuildTarget::Ios, &opts, &empty)
                .expect_err("--xcode-only must conflict with archive/export/upload");
            assert!(err.contains("--xcode-only"), "{err}");
        }

        // Invalid --export method rejected.
        let err = validate_build_target_flags_with_env(
            BuildTarget::Ios,
            &AppBuildOptions { export: Some("bogus".into()), ..Default::default() },
            &empty,
        )
        .expect_err("invalid --export method must fail");
        assert!(err.contains("app-store-connect"), "{err}");

        // --upload conflicts with non-app-store-connect --export.
        let err = validate_build_target_flags_with_env(
            BuildTarget::Ios,
            &AppBuildOptions { upload: true, export: Some("ad-hoc".into()), ..Default::default() },
            &empty,
        )
        .expect_err("--upload + --export ad-hoc must fail");
        assert!(err.contains("app-store-connect"), "{err}");

        // --upload implies archive + app-store-connect.
        let v_upload = validate_build_target_flags_with_env(
            BuildTarget::Ios,
            &AppBuildOptions { upload: true, ..Default::default() },
            &empty,
        )
        .unwrap();
        assert!(v_upload.archive);
        assert_eq!(v_upload.export_method, Some(IosExportMethod::AppStoreConnect));
        assert!(v_upload.upload);

        // --submit requires --target ios, conflicts with --xcode-only / non-ASC export, and requires ASC credentials.
        let err = validate_build_target_flags_with_env(
            BuildTarget::Macos,
            &AppBuildOptions { submit: true, ..Default::default() },
            &empty,
        )
        .expect_err("--submit must reject non-ios target");
        assert!(err.contains("--target ios"), "{err}");

        let err = validate_build_target_flags_with_env(
            BuildTarget::Ios,
            &AppBuildOptions { submit: true, ..Default::default() },
            &empty,
        )
        .expect_err("--submit without ASC credentials must fail");
        assert!(err.contains("App Store Connect API credentials"), "{err}");

        let asc_env = MapEnv::with(&[
            ("NV_ASC_KEY_PATH", "/keys/AuthKey.p8"),
            ("NV_ASC_KEY_ID", "KEY1234567"),
            ("NV_ASC_ISSUER_ID", "11111111-2222-3333-4444-555555555555"),
        ]);
        let v_submit = validate_build_target_flags_with_env(
            BuildTarget::Ios,
            &AppBuildOptions { submit: true, ..Default::default() },
            &asc_env,
        )
        .unwrap();
        assert!(v_submit.archive);
        assert_eq!(v_submit.export_method, Some(IosExportMethod::AppStoreConnect));
        assert!(v_submit.upload);
        assert!(v_submit.submit);
        assert!(v_submit.asc_auth.is_some());

        // --export ad-hoc implies archive.
        let v_export = validate_build_target_flags_with_env(
            BuildTarget::Ios,
            &AppBuildOptions { export: Some("ad-hoc".into()), ..Default::default() },
            &empty,
        )
        .unwrap();
        assert!(v_export.archive);
        assert_eq!(v_export.export_method, Some(IosExportMethod::AdHoc));
        assert!(!v_export.upload);

        // Partial ASC args rejected.
        let err = validate_build_target_flags_with_env(
            BuildTarget::Ios,
            &AppBuildOptions { asc_key_id: Some("K1".into()), ..Default::default() },
            &empty,
        )
        .expect_err("partial ASC credentials must fail");
        assert!(err.contains("incomplete App Store Connect API credentials"), "{err}");

        // --build-number allowed on Apple targets, rejected on non-Apple and invalid values.
        for apple in [BuildTarget::Ios, BuildTarget::IosSim, BuildTarget::Macos] {
            let v = validate_build_target_flags_with_env(
                apple,
                &AppBuildOptions { build_number: Some("100.2".into()), ..Default::default() },
                &empty,
            )
            .unwrap();
            assert_eq!(v.build_number.as_deref(), Some("100.2"));
        }
        let err = validate_build_target_flags_with_env(
            BuildTarget::Android,
            &AppBuildOptions { build_number: Some("100".into()), ..Default::default() },
            &empty,
        )
        .expect_err("--build-number on android must fail");
        assert!(err.contains("Apple targets"), "{err}");

        let err = validate_build_target_flags_with_env(
            BuildTarget::Ios,
            &AppBuildOptions { build_number: Some("1.0-rc1".into()), ..Default::default() },
            &empty,
        )
        .expect_err("invalid --build-number must fail");
        assert!(err.contains("invalid --build-number"), "{err}");
    }

    #[test]
    fn ios_archive_summary_includes_archive_export_ipa_and_upload() {
        let summary = format_built_app_summary(&BuiltAppArtifact::IosDeviceApp {
            xcodeproj_dir: PathBuf::from("/out/Demo.xcodeproj"),
            app_bundle: Some(PathBuf::from("/out/Demo.xcarchive/Products/Applications/Demo.app")),
            archive_path: Some(PathBuf::from("/out/Demo.xcarchive")),
            export_dir: Some(PathBuf::from("/out/export")),
            ipa_path: Some(PathBuf::from("/out/export/Demo.ipa")),
            uploaded: true,
            submission_id: Some("sub-123".to_owned()),
            framework_dir: Some(PathBuf::from("/out/Frameworks/NvApp.framework")),
            bundle_id: "io.example.demo".to_owned(),
            team_id: Some("A1B2C3D4E5".to_owned()),
        });
        assert!(summary.contains("archive:   /out/Demo.xcarchive"), "{summary}");
        assert!(summary.contains("export:    /out/export"), "{summary}");
        assert!(summary.contains("ipa:       /out/export/Demo.ipa"), "{summary}");
        assert!(summary.contains("upload:    App Store Connect (uploaded)"), "{summary}");
        assert!(summary.contains("submit:    App Store Review (submission sub-123)"), "{summary}");
    }
}
