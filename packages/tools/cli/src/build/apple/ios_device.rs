//! Physical iPhone (`iphoneos` / `aarch64-apple-ios`) static host builder, `NvApp.framework`
//! packager, `.xcodeproj` driver, and `xcodebuild -allowProvisioningUpdates` integration.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::UNIX_EPOCH;

use nativeview_abi::xxh64;
use nativeview_cli::manifest::NvManifest;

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
    modules_cache_key, push_apple_clang_pins, reset_stale_cmake_cache,
};
use crate::cargo_env::{
    build_artifact, build_artifact_with_rustc_args, AppContext, ArtifactKind, BuildArtifactSpec,
    NvSdkRoot,
};

pub(crate) const IOS_STATIC_HOST_CMAKE_TARGET: &str = "nv_ios_shell_core";
pub(crate) const NV_APP_FRAMEWORK_NAME: &str = "NvApp";
const MERGED_HOST_STAMP_SEED: u64 = 0x4E56_494F_5348_4F53;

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
}

/// Output produced by [`build_ios_device_app`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IosDeviceBuildOutput {
    pub xcodeproj_dir: PathBuf,
    pub app_bundle: Option<PathBuf>,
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
/// `<target_dir>/nv-hosts/ios-host-<sdk>-<profile>-ios<min_ios>-<modules_key>/`.
pub(crate) fn ios_static_host_cache_dir(
    target_dir: &Path,
    sdk_name: &str,
    release: bool,
    min_ios: &str,
    modules: &[String],
) -> PathBuf {
    let profile = if release { "release" } else { "debug" };
    let key = modules_cache_key(modules);
    target_dir
        .join("nv-hosts")
        .join(format!("ios-host-{sdk_name}-{profile}-ios{min_ios}-{key}"))
}

/// Cargo spec to cross-compile the app's `cdylib` for `aarch64-apple-ios`.
pub(crate) fn ios_device_app_cdylib_spec(
    app: &AppContext,
    release: bool,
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
        no_default_features: false,
        features: Vec::new(),
        release,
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
    release: bool,
    sdkroot: Option<&str>,
    min_ios: &str,
) -> BuildArtifactSpec {
    let mut spec = ios_device_app_cdylib_spec(app, release, sdkroot, min_ios);
    if let Some(pkg) = &clip.package {
        spec.package = pkg.clone();
        spec.package_id = String::new();
        spec.artifact_name = pkg.replace('-', "_");
    }
    spec.no_default_features = clip.no_default_features;
    spec.features = clip.features.clone();
    spec
}

/// Deterministic CMake configure args for `hosts/ios-shell` static host archive (`iphoneos` / `iphonesimulator`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn ios_static_host_cmake_configure_args(
    source_dir: &Path,
    build_dir: &Path,
    sdk_name: &str,
    release: bool,
    modules: &[String],
    prebuilt_runtime_lib: &Path,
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
    args.push(format!("-DCMAKE_BUILD_TYPE={}", cmake_build_type(release)));
    args.push("-DNV_SKIP_CODEGEN=ON".to_owned());
    args.push("-DNV_IOS_BUILD_STATIC_HOST=ON".to_owned());
    args.push(format!("-DNV_RUNTIME_PREBUILT_LIB={}", prebuilt_runtime_lib.display()));
    args.push("-DNV_HOST_SANITIZE=OFF".to_owned());
    args.push(format!("-DNV_MODULES={}", modules.join(";")));
    push_apple_clang_pins(&mut args);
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
    release: bool,
    modules: &[String],
    min_ios: &str,
    sdkroot: &str,
) -> Result<(PathBuf, IosLinkManifest), String> {
    let source_dir = sdk_root.path().join("hosts").join("ios-shell");
    if !source_dir.join("CMakeLists.txt").is_file() {
        return Err(format!("missing iOS shell CMakeLists.txt at '{}'", source_dir.display()));
    }

    println!("==> Ensuring generated ABI headers...");
    crate::codegen::ensure_sdk_abi_headers(sdk_root)?;

    let runtime_lib = if sdk_root.is_packaged_sdk() {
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
            release,
            Some(sdkroot),
            min_ios,
        );
        build_artifact(&rt_spec)?
    };

    let build_dir = ios_static_host_cache_dir(target_dir, sdk_name, release, min_ios, modules);
    let use_ninja = has_ninja_on_path();
    reset_stale_cmake_cache(&build_dir, &source_dir, expected_cmake_generator(use_ninja))?;

    let cfg_args = ios_static_host_cmake_configure_args(
        &source_dir,
        &build_dir,
        sdk_name,
        release,
        modules,
        &runtime_lib,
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
    let build_args = cmake_build_args(&build_dir, IOS_STATIC_HOST_CMAKE_TARGET, release, false);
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
pub(crate) fn build_ios_device_app(
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    out_dir: &Path,
    release: bool,
    opts: &IosDeviceBuildOptions,
) -> Result<IosDeviceBuildOutput, String> {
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

    let clip_distinct_fw = manifest.apple.app_clip.as_ref().is_some_and(|c| {
        c.package.is_some() || c.no_default_features || !c.features.is_empty()
    });
    let framework_dir = if opts.pair_only {
        println!(
            "==> Skipping iOS (aarch64-apple-ios) app cross-compile (live-pairing thin client; Rust app runs on Mac)."
        );
        None
    } else {
        println!(
            "==> Building app cdylib '{}' ({IOS_DEVICE_RUST_TARGET}, min_ios={min_ios})...",
            app.package_name
        );
        let rustc_args = ios_dynamic_framework_rustc_args(NV_APP_FRAMEWORK_NAME, release);
        let dylib = build_artifact_with_rustc_args(
            &ios_device_app_cdylib_spec(app, release, Some(&sdkroot), min_ios),
            &rustc_args,
        )?;
        let fw_root = out_dir.join("Frameworks");
        let fw = assemble_ios_framework_slice(
            &fw_root,
            NV_APP_FRAMEWORK_NAME,
            &framework_bundle_id,
            &info.package_version,
            min_ios,
            "iPhoneOS",
            &dylib,
        )?;
        if let Some(clip) = manifest.apple.app_clip.as_ref()
            && clip_distinct_fw
        {
            let clip_spec = ios_device_app_clip_cdylib_spec(app, clip, release, Some(&sdkroot), min_ios);
            println!(
                "==> Building App Clip cdylib '{}' ({IOS_DEVICE_RUST_TARGET}, min_ios={min_ios})...",
                clip_spec.package
            );
            let clip_dylib = build_artifact_with_rustc_args(&clip_spec, &rustc_args)?;
            let clip_fw_root = out_dir.join("ClipFrameworks");
            let clip_fw_id = format!("{}.nvapp", manifest.resolved_app_clip_id(&info));
            let _ = assemble_ios_framework_slice(
                &clip_fw_root,
                NV_APP_FRAMEWORK_NAME,
                &clip_fw_id,
                &info.package_version,
                min_ios,
                "iPhoneOS",
                &clip_dylib,
            )?;
        }
        Some(fw)
    };

    let (merged_host_lib, link_manifest) = ensure_ios_static_host(
        sdk_root,
        &app.target_directory,
        "iphoneos",
        IOS_DEVICE_RUST_TARGET,
        release,
        &app.host_modules,
        min_ios,
        &sdkroot,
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
        release,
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
        if !release || opts.pair_only {
            manifest.emit_ios_app_clip_sim_info_plist(&info)
        } else {
            manifest.emit_ios_app_clip_info_plist(&info)
        }
    });
    let clip_ent = manifest
        .emit_ios_app_clip_entitlements_plist_with_team(&info, team_id.as_deref());
    let app_clip_spec = manifest.apple.app_clip.as_ref().map(|clip| IosAppClipXcodeSpec {
        executable: clip_exe.as_deref().unwrap(),
        display_name: clip_disp.as_deref().unwrap(),
        bundle_id: clip_bid.as_deref().unwrap(),
        info_plist_xml: clip_plist.as_deref().unwrap(),
        entitlements_xml: clip_ent.as_deref().unwrap(),
        invocation_url: opts.clip_url.as_deref().or(clip.invocation_url.as_deref()),
        app_package_name: clip_pkg.as_deref().unwrap(),
        app_lib_name: clip_lib.as_deref().unwrap(),
        no_default_features: clip.no_default_features,
        features: &clip.features,
        distinct_framework: clip_distinct_fw,
        framework_bundle_id: clip_fw_bid.as_deref().unwrap(),
    });

    println!("==> Generating {executable}.xcodeproj...");
    let xcode_out = emit_ios_xcode_project(&IosXcodeProjectSpec {
        out_dir,
        executable: &executable,
        display_name: &display_name,
        bundle_id: &bundle_id,
        version: &info.package_version,
        min_ios,
        team_id: team_id.as_deref(),
        info_plist_xml: &info_plist_xml,
        entitlements_xml: entitlements_xml.as_deref(),
        pair_only: opts.pair_only,
        frameworks: &link_manifest.frameworks,
        link_flags: &link_manifest.link_flags,
        app_manifest_path: &app.manifest_path,
        app_package_name: &app.package_name,
        app_lib_name: &app.lib_name,
        cargo_target_dir: &app.target_directory,
        framework_bundle_id: &framework_bundle_id,
        app: &manifest.app,
        app_clip: app_clip_spec,
    })?;

    if opts.open_xcode {
        println!("==> Opening {} in Xcode...", xcode_out.xcodeproj_dir.display());
        let _ = Command::new("open").arg(&xcode_out.xcodeproj_dir).status();
    }

    if opts.xcode_only {
        return Ok(IosDeviceBuildOutput {
            xcodeproj_dir: xcode_out.xcodeproj_dir,
            app_bundle: None,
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
    let result_bundle_id = if opts.app_clip {
        clip_bid.unwrap_or(bundle_id)
    } else {
        bundle_id
    };
    let config = if release { "Release" } else { "Debug" };
    let derived_data = out_dir.join("DerivedData");
    println!(
        "==> Building & signing {scheme_name}.app via xcodebuild ({config}, team={resolved_team})..."
    );
    let status = Command::new("xcodebuild")
        .args([
            "-project",
            &xcode_out.xcodeproj_dir.display().to_string(),
            "-scheme",
            scheme_name,
            "-configuration",
            config,
            "-sdk",
            "iphoneos",
            "-destination",
            "generic/platform=iOS",
            "-derivedDataPath",
            &derived_data.display().to_string(),
            "-allowProvisioningUpdates",
            &format!("DEVELOPMENT_TEAM={resolved_team}"),
            "NV_SKIP_CARGO_PHASE=1",
            "build",
        ])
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
        framework_dir,
        bundle_id: result_bundle_id,
        team_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
