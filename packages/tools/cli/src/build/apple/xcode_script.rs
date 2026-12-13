//! Xcode Run Script build phase (`Scripts/build-rust-app.sh`), shared `.xcscheme` emitter,
//! and `--dry-run` plan formatter for physical iPhone (`--target ios`) builds.

use std::path::{Path, PathBuf};

use nativeview_abi::xxh64;
use nativeview_cli::manifest::{AppSection, NvManifest};
use nativeview_codegen::xml_escape;

use super::ios_bundle::ios_runtime_staticlib_spec;
use super::ios_device::{
    ios_device_app_cdylib_spec, ios_static_host_cache_dir, ios_static_host_cmake_configure_args,
    IosDeviceBuildOptions, IosExportMethod, IOS_STATIC_HOST_CMAKE_TARGET, NV_APP_FRAMEWORK_NAME,
};
use crate::build::export_pkg::native_libs::{ios_dynamic_framework_rustc_args, IOS_DEVICE_RUST_TARGET};
use crate::build::host_cache::cmake_build_args;
use crate::build::options::PlanRunOptions;
use crate::build::pipeline::ResolvedBuildPlan;
use crate::build::static_leaf::{
    static_leaf_artifact_spec, static_leaf_expected_archive_path, static_leaf_layout,
    StaticLeafSpec,
};
use crate::cargo_env::{AppContext, NvSdkRoot};

const PBX_ID_SEED_LO: u64 = 0x4E56_5843_4F44_4531;
const PBX_ID_SEED_HI: u64 = 0x4E56_5843_4F44_4532;

/// Optional iOS App Clip target specification embedded inside [`IosXcodeProjectSpec`].
#[derive(Debug, Clone)]
pub(crate) struct IosAppClipXcodeSpec<'a> {
    pub executable: &'a str,
    pub display_name: &'a str,
    pub bundle_id: &'a str,
    pub info_plist_xml: &'a str,
    pub entitlements_xml: &'a str,
    pub invocation_url: Option<&'a str>,
    pub app_package_name: &'a str,
    pub app_lib_name: &'a str,
    pub no_default_features: bool,
    pub features: &'a [String],
    pub profile: Option<&'a str>,
    pub distinct_framework: bool,
    pub framework_bundle_id: &'a str,
    pub host_lib_name: &'a str,
    pub frameworks: &'a [String],
    pub link_flags: &'a [String],
}

/// Inputs required to emit a ready-to-open iOS Xcode project under `out_dir`.
#[derive(Debug, Clone)]
pub(crate) struct IosXcodeProjectSpec<'a> {
    pub out_dir: &'a Path,
    pub executable: &'a str,
    pub display_name: &'a str,
    pub bundle_id: &'a str,
    pub version: &'a str,
    pub build_number: Option<&'a str>,
    pub min_ios: &'a str,
    pub team_id: Option<&'a str>,
    pub info_plist_xml: &'a str,
    pub entitlements_xml: Option<&'a str>,
    pub pair_only: bool,
    pub static_app: bool,
    pub frameworks: &'a [String],
    pub link_flags: &'a [String],
    pub app_manifest_path: &'a Path,
    pub app_package_name: &'a str,
    pub app_lib_name: &'a str,
    pub cargo_target_dir: &'a Path,
    pub framework_bundle_id: &'a str,
    pub app: &'a AppSection,
    pub app_clip: Option<IosAppClipXcodeSpec<'a>>,
    pub size_opt: bool,
}

/// Files emitted by [`super::xcode_proj::emit_ios_xcode_project`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IosXcodeProjectOutput {
    pub xcodeproj_dir: PathBuf,
    pub pbxproj_path: PathBuf,
    pub scheme_path: PathBuf,
    pub info_plist_path: PathBuf,
    pub entitlements_path: Option<PathBuf>,
    pub main_m_path: PathBuf,
    pub build_script_path: Option<PathBuf>,
    pub clip_scheme_path: Option<PathBuf>,
    pub clip_info_plist_path: Option<PathBuf>,
    pub clip_entitlements_path: Option<PathBuf>,
    pub clip_build_script_path: Option<PathBuf>,
}

/// Deterministic 24-uppercase-hex Xcode object identifier derived via `xxh64`.
pub(crate) fn pbx_id(salt: &str) -> String {
    let hi = xxh64(salt.as_bytes(), PBX_ID_SEED_HI);
    let lo = xxh64(salt.as_bytes(), PBX_ID_SEED_LO);
    format!("{hi:016X}{:08X}", (lo >> 32) as u32)
}

/// Quotes a string for NeXTSTEP / OpenStep `.pbxproj` syntax.
pub(crate) fn pbx_quote(s: &str) -> String {
    let escaped = s
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\t', "\\t");
    format!("\"{escaped}\"")
}

fn sh_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Renders `Scripts/build-rust-app.sh` so hitting ⌘R or Archive in Xcode automatically rebuilds
/// the Rust app crate for `$PLATFORM_NAME` (`iphoneos` or `iphonesimulator`) into `Frameworks/NvApp.framework`.
pub(crate) fn render_xcode_rust_build_script(spec: &IosXcodeProjectSpec<'_>) -> String {
    render_xcode_rust_build_script_for(
        spec.app_manifest_path,
        spec.app_package_name,
        spec.app_lib_name,
        spec.cargo_target_dir,
        spec.framework_bundle_id,
        spec.version,
        spec.build_number.unwrap_or(spec.version),
        spec.min_ios,
        false,
        &[],
        None,
        false,
        "libnv_ios_host.a",
        "Frameworks",
    )
}

/// Renders `Scripts/build-rust-app-clip.sh` for an App Clip target with its own Cargo package/features/profile.
pub(crate) fn render_xcode_rust_clip_build_script(
    spec: &IosXcodeProjectSpec<'_>,
    clip: &IosAppClipXcodeSpec<'_>,
) -> String {
    render_xcode_rust_build_script_for(
        spec.app_manifest_path,
        clip.app_package_name,
        clip.app_lib_name,
        spec.cargo_target_dir,
        clip.framework_bundle_id,
        spec.version,
        spec.build_number.unwrap_or(spec.version),
        spec.min_ios,
        clip.no_default_features,
        clip.features,
        clip.profile,
        true,
        clip.host_lib_name,
        "ClipFrameworks",
    )
}

#[allow(clippy::too_many_arguments)]
fn render_xcode_rust_build_script_for(
    app_manifest_path: &Path,
    app_package_name: &str,
    app_lib_name: &str,
    cargo_target_dir: &Path,
    framework_bundle_id: &str,
    version: &str,
    build_version: &str,
    min_ios: &str,
    no_default_features: bool,
    features: &[String],
    release_profile: Option<&str>,
    is_app_clip: bool,
    host_lib_name: &str,
    fw_parent_dir: &str,
) -> String {
    let manifest_q = sh_single_quote(&app_manifest_path.display().to_string());
    let pkg_q = sh_single_quote(app_package_name);
    let lib_q = sh_single_quote(app_lib_name);
    let target_dir_q = sh_single_quote(&cargo_target_dir.display().to_string());
    let fw_id_xml = xml_escape(framework_bundle_id);
    let version_xml = xml_escape(version);
    let build_version_xml = xml_escape(build_version);
    let min_ios_xml = xml_escape(min_ios);
    let min_ios_q = sh_single_quote(min_ios);
    let mut feature_flags = String::new();
    if no_default_features {
        feature_flags.push_str("  --no-default-features \\\n");
    }
    if !features.is_empty() {
        let joined = sh_single_quote(&features.join(","));
        feature_flags.push_str(&format!("  --features {joined} \\\n"));
    }
    let release_block = if let Some(prof) = release_profile {
        format!(
            "  PROFILE={}\n  CARGO_PROFILE_FLAG=\"--profile {}\"\n  STRIP_ARGS=\"\"",
            sh_single_quote(prof),
            prof,
        )
    } else if is_app_clip {
        "  PROFILE=\"release\"\n  CARGO_PROFILE_FLAG=\"--release\"\n  STRIP_ARGS=\"-C strip=symbols -C opt-level=s\"".to_owned()
    } else {
        "  PROFILE=\"release\"\n  CARGO_PROFILE_FLAG=\"--release\"\n  STRIP_ARGS=\"-C strip=debuginfo\"".to_owned()
    };
    let post_copy_strip = if is_app_clip {
        "\nif [ \"${CONFIGURATION:-Debug}\" = \"Release\" ]; then\n  strip -x \"$FW_DIR/NvApp\"\nfi"
    } else {
        ""
    };

    format!(
        r#"#!/bin/sh
set -eu

# Skipped when `cargo nv build/run -t ios` already built {fw_parent_dir}/NvApp.framework.
if [ "${{NV_SKIP_CARGO_PHASE:-0}}" = "1" ]; then
  exit 0
fi

export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
if ! command -v cargo >/dev/null 2>&1; then
  echo "error: cargo not found in PATH ($PATH). Install Rust via https://rustup.rs" >&2
  exit 1
fi

PLATFORM="${{PLATFORM_NAME:-iphoneos}}"
if [ "$PLATFORM" = "iphonesimulator" ]; then
  RUST_TRIPLE="aarch64-apple-ios-sim"
  SUPPORTED_PLATFORM="iPhoneSimulator"
  SDK_NAME="iphonesimulator"
else
  RUST_TRIPLE="aarch64-apple-ios"
  SUPPORTED_PLATFORM="iPhoneOS"
  SDK_NAME="iphoneos"
fi

HOST_LIB="$PROJECT_DIR/HostLibs/$PLATFORM/{host_lib_name}"
if [ ! -f "$HOST_LIB" ]; then
  echo "error: missing prebuilt host archive '$HOST_LIB' for platform '$PLATFORM'. Run 'cargo nv build -t ios' (or select your physical iPhone destination)." >&2
  exit 1
fi

PROFILE="debug"
CARGO_PROFILE_FLAG=""
STRIP_ARGS=""
if [ "${{CONFIGURATION:-Debug}}" = "Release" ]; then
{release_block}
fi

MANIFEST_PATH={manifest_q}
PACKAGE_NAME={pkg_q}
LIB_NAME={lib_q}
TARGET_DIR={target_dir_q}

export SDKROOT="$(xcrun --sdk "$SDK_NAME" --show-sdk-path)"
export IPHONEOS_DEPLOYMENT_TARGET="${{IPHONEOS_DEPLOYMENT_TARGET:-{min_ios_q}}}"

echo "==> [NV] Building Rust app '$PACKAGE_NAME' ($RUST_TRIPLE, $PROFILE)..."
# shellcheck disable=SC2086
cargo rustc \
  --manifest-path "$MANIFEST_PATH" \
  -p "$PACKAGE_NAME" \
  --lib \
  --crate-type cdylib \
  --target "$RUST_TRIPLE" \
  --target-dir "$TARGET_DIR" \
{feature_flags}  $CARGO_PROFILE_FLAG \
  -- \
  -C link-arg=-Wl,-install_name,@rpath/NvApp.framework/NvApp \
  $STRIP_ARGS

BUILT_DYLIB="$TARGET_DIR/$RUST_TRIPLE/$PROFILE/lib${{LIB_NAME}}.dylib"
if [ ! -f "$BUILT_DYLIB" ]; then
  echo "error: expected Rust dylib at '$BUILT_DYLIB'" >&2
  exit 1
fi

FW_DIR="$PROJECT_DIR/{fw_parent_dir}/NvApp.framework"
mkdir -p "$FW_DIR"
cp "$BUILT_DYLIB" "$FW_DIR/NvApp"
chmod 755 "$FW_DIR/NvApp"{post_copy_strip}

cat > "$FW_DIR/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleExecutable</key>
  <string>NvApp</string>
  <key>CFBundleIdentifier</key>
  <string>{fw_id_xml}</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>NvApp</string>
  <key>CFBundlePackageType</key>
  <string>FMWK</string>
  <key>CFBundleShortVersionString</key>
  <string>{version_xml}</string>
  <key>CFBundleSupportedPlatforms</key>
  <array>
    <string>$SUPPORTED_PLATFORM</string>
  </array>
  <key>CFBundleVersion</key>
  <string>{build_version_xml}</string>
  <key>MinimumOSVersion</key>
  <string>{min_ios_xml}</string>
</dict>
</plist>
EOF
"#
    )
}

/// Renders a shared `.xcscheme` so `xcodebuild -scheme <target>` and Xcode GUI work immediately.
pub(crate) fn render_xcscheme(project_name: &str, executable: &str, target_id: &str) -> String {
    render_xcscheme_with_env(project_name, executable, target_id, &[])
}

/// Renders a shared `.xcscheme` with optional launch environment variables (e.g. `_XCAppClipURL`).
pub(crate) fn render_xcscheme_with_env(
    project_name: &str,
    executable: &str,
    target_id: &str,
    env_vars: &[(&str, &str)],
) -> String {
    let proj_xml = xml_escape(project_name);
    let exe_xml = xml_escape(executable);
    let container = format!("container:{proj_xml}.xcodeproj");
    let env_block = if env_vars.is_empty() {
        String::new()
    } else {
        let mut s = String::from("      <EnvironmentVariables>\n");
        for (k, v) in env_vars {
            s.push_str(&format!(
                "         <EnvironmentVariable\n            key = \"{}\"\n            value = \"{}\"\n            isEnabled = \"YES\">\n         </EnvironmentVariable>\n",
                xml_escape(k),
                xml_escape(v)
            ));
        }
        s.push_str("      </EnvironmentVariables>\n");
        s
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Scheme
   LastUpgradeVersion = "1600"
   version = "1.7">
   <BuildAction
      parallelizeBuildables = "YES"
      buildImplicitDependencies = "YES">
      <BuildActionEntries>
         <BuildActionEntry
            buildForTesting = "YES"
            buildForRunning = "YES"
            buildForProfiling = "YES"
            buildForArchiving = "YES"
            buildForAnalyzing = "YES">
            <BuildableReference
               BuildableIdentifier = "primary"
               BlueprintIdentifier = "{target_id}"
               BuildableName = "{exe_xml}.app"
               BlueprintName = "{exe_xml}"
               ReferencedContainer = "{container}">
            </BuildableReference>
         </BuildActionEntry>
      </BuildActionEntries>
   </BuildAction>
   <LaunchAction
      buildConfiguration = "Debug"
      selectedDebuggerIdentifier = "Xcode.DebuggerFoundation.Debugger.LLDB"
      selectedLauncherIdentifier = "Xcode.DebuggerFoundation.Launcher.LLDB"
      launchStyle = "0"
      useCustomWorkingDirectory = "NO"
      ignoresPersistentStateOnLaunch = "NO"
      debugDocumentVersioning = "YES"
      debugServiceExtension = "internal"
      allowLocationSimulation = "YES">
      <BuildableProductRunnable
         runnableDebuggingMode = "0">
         <BuildableReference
            BuildableIdentifier = "primary"
            BlueprintIdentifier = "{target_id}"
            BuildableName = "{exe_xml}.app"
            BlueprintName = "{exe_xml}"
            ReferencedContainer = "{container}">
         </BuildableReference>
      </BuildableProductRunnable>
{env_block}   </LaunchAction>
   <ArchiveAction
      buildConfiguration = "Release"
      revealArchiveInOrganizer = "YES">
   </ArchiveAction>
</Scheme>
"#
    )
}

/// Formats the deterministic `--dry-run` plan for `--target ios`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn format_ios_device_plan(
    out: &mut String,
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
    profile: &str,
    run_opts: Option<PlanRunOptions<'_>>,
    ios_opts: &IosDeviceBuildOptions,
) {
    let info = app.manifest_app_info();
    let min_ios = manifest.apple.min_ios.as_str();
    let pair_only = ios_opts.pair_only || run_opts.is_some_and(|r| r.pair_only || r.pair_uri.is_some());
    let effective_upload = ios_opts.upload || ios_opts.submit;
    let effective_archive = ios_opts.archive || ios_opts.export_method.is_some() || effective_upload;
    let effective_export_method = if effective_upload {
        Some(IosExportMethod::AppStoreConnect)
    } else {
        ios_opts.export_method
    };
    let total_steps = if ios_opts.submit {
        6
    } else if effective_export_method.is_some() {
        5
    } else {
        4
    };

    if pair_only {
        out.push_str(&format!("[1/{total_steps}] App framework\n  skip --pair-only (no embedded NvApp.framework)\n\n"));
    } else if plan.static_link {
        let leaf_spec = StaticLeafSpec::for_app(
            app,
            sdk_root.path(),
            plan.wire_enabled,
            plan.feature_selection(),
            plan.profile,
            Some(IOS_DEVICE_RUST_TARGET),
            std::collections::BTreeMap::new(),
            false,
        );
        let layout = static_leaf_layout(&leaf_spec);
        let leaf_cmd = static_leaf_artifact_spec(&leaf_spec, &layout).cargo_args().join(" ");
        out.push_str(&format!(
            "[1/{total_steps}] Unified static runtime+app archive ({IOS_DEVICE_RUST_TARGET}, no NvApp.framework)\n  leaf {}\n  cmd  cargo {leaf_cmd}\n\n",
            layout.crate_dir.display(),
        ));
    } else {
        let rustc = ios_dynamic_framework_rustc_args(NV_APP_FRAMEWORK_NAME, plan.release);
        let app_cmd =
            ios_device_app_cdylib_spec(app, plan.profile, plan.feature_selection(), None, min_ios)
                .cargo_args_with_rustc(&rustc)
                .join(" ");
        out.push_str(&format!(
            "[1/{total_steps}] App framework ({IOS_DEVICE_RUST_TARGET} -> Frameworks/{NV_APP_FRAMEWORK_NAME}.framework)\n  cmd  cargo {app_cmd}\n\n"
        ));
    }

    let build_dir = ios_static_host_cache_dir(
        &app.target_directory,
        "iphoneos",
        plan.profile,
        plan.wire_enabled,
        plan.static_link,
        min_ios,
        &app.host_modules,
    );
    let rt_lib = if plan.static_link {
        let leaf_spec = StaticLeafSpec::for_app(
            app,
            sdk_root.path(),
            plan.wire_enabled,
            plan.feature_selection(),
            plan.profile,
            Some(IOS_DEVICE_RUST_TARGET),
            std::collections::BTreeMap::new(),
            false,
        );
        static_leaf_expected_archive_path(&leaf_spec, &static_leaf_layout(&leaf_spec))
    } else if sdk_root.is_packaged_sdk() {
        sdk_root.path().join("NvRuntime.xcframework/ios-arm64/libnv_runtime.a")
    } else {
        app.target_directory
            .join(IOS_DEVICE_RUST_TARGET)
            .join(profile)
            .join("libnv_runtime.a")
    };
    let cfg = ios_static_host_cmake_configure_args(
        &sdk_root.path().join("hosts").join("ios-shell"),
        &build_dir,
        "iphoneos",
        plan.profile,
        &app.host_modules,
        &rt_lib,
        plan.static_link,
        min_ios,
        true,
    );
    let bld = cmake_build_args(&build_dir, IOS_STATIC_HOST_CMAKE_TARGET, plan.profile, false);
    if sdk_root.is_packaged_sdk() {
        out.push_str(&format!(
            "[2/{total_steps}] Physical iOS static host archive (packaged SDK prebuilt runtime)\n  cache {}\n  cmd  cmake {}\n  cmd  cmake {}\n  merge xcrun libtool -static -o {}/libnv_ios_host.a <manifest libs>\n\n",
            build_dir.display(),
            cfg.join(" "),
            bld.join(" "),
            build_dir.display(),
        ));
    } else {
        let rt_spec = ios_runtime_staticlib_spec(
            sdk_root.path(),
            &app.target_directory,
            IOS_DEVICE_RUST_TARGET,
            plan.profile,
            plan.wire_enabled,
            None,
            min_ios,
        );
        out.push_str(&format!(
            "[2/{total_steps}] Physical iOS static host archive\n  cmd  cargo {}\n  cache {}\n  cmd  cmake {}\n  cmd  cmake {}\n  merge xcrun libtool -static -o {}/libnv_ios_host.a <manifest libs>\n\n",
            rt_spec.cargo_args().join(" "),
            build_dir.display(),
            cfg.join(" "),
            bld.join(" "),
            build_dir.display(),
        ));
    }

    let exe = manifest.resolved_executable(&info);
    let scheme_name = if ios_opts.app_clip && manifest.apple.app_clip.is_some() {
        manifest.resolved_app_clip_executable(&info)
    } else {
        exe.clone()
    };
    let bundle_id = manifest.resolved_id(&info);
    let xcodeproj = plan.out_dir.join(format!("{exe}.xcodeproj"));
    let team_display = ios_opts
        .team_id
        .as_deref()
        .or(manifest.signing.apple.team_id.as_deref())
        .or(manifest.apple.team_id.as_deref())
        .unwrap_or("<auto-detect-from-keychain>");
    let config = if plan.release { "Release" } else { "Debug" };
    let app_bundle = plan
        .out_dir
        .join("DerivedData/Build/Products")
        .join(format!("{config}-iphoneos"))
        .join(format!("{scheme_name}.app"));
    let asc_flags = match &ios_opts.asc_auth {
        Some(auth) => format!(
            " -authenticationKeyPath {} -authenticationKeyID {} -authenticationKeyIssuerID {}",
            auth.key_path.display(),
            auth.key_id,
            auth.issuer_id,
        ),
        None => String::new(),
    };
    out.push_str(&format!(
        "[3/{total_steps}] Xcode project\n  xcodeproj {}\n  bundle_id {bundle_id}\n  team_id   {team_display}\n",
        xcodeproj.display(),
    ));
    if let Some(bn) = ios_opts.build_number.as_deref() {
        out.push_str(&format!("  build_num {bn}\n"));
    }
    if !pair_only && !plan.static_link {
        out.push_str(&format!(
            "  framework {}/Frameworks/{NV_APP_FRAMEWORK_NAME}.framework\n",
            plan.out_dir.display()
        ));
    }
    if ios_opts.xcode_only {
        out.push_str(&format!(
            "\n[4/{total_steps}] xcodebuild\n  skip --xcode-only (open .xcodeproj in Xcode to sign & run)\n"
        ));
    } else if effective_archive {
        let archive_path = plan.out_dir.join(format!("{scheme_name}.xcarchive"));
        out.push_str(&format!(
            "\n[4/{total_steps}] xcodebuild archive (Automatic Signing)\n  cmd  xcodebuild -project {} -scheme {scheme_name} -configuration {config} -sdk iphoneos -destination generic/platform=iOS -derivedDataPath {}/DerivedData -archivePath {} -allowProvisioningUpdates{asc_flags} DEVELOPMENT_TEAM={team_display} NV_SKIP_CARGO_PHASE=1 archive\n  archive   {}\n",
            xcodeproj.display(),
            plan.out_dir.display(),
            archive_path.display(),
            archive_path.display(),
        ));
        if let Some(method) = effective_export_method {
            let export_plist = plan.out_dir.join("ExportOptions.plist");
            if effective_upload {
                out.push_str(&format!(
                    "\n[5/{total_steps}] xcodebuild -exportArchive (upload -> App Store Connect)\n  plist     {} (method={}, destination=upload)\n  cmd  xcodebuild -exportArchive -archivePath {} -exportOptionsPlist {} -allowProvisioningUpdates{asc_flags}\n",
                    export_plist.display(),
                    method.as_str(),
                    archive_path.display(),
                    export_plist.display(),
                ));
            } else {
                let export_dir = plan.out_dir.join("export");
                out.push_str(&format!(
                    "\n[5/{total_steps}] xcodebuild -exportArchive (method={})\n  plist     {} (method={}, destination=export)\n  cmd  xcodebuild -exportArchive -archivePath {} -exportOptionsPlist {} -exportPath {} -allowProvisioningUpdates{asc_flags}\n  export    {}\n",
                    method.as_str(),
                    export_plist.display(),
                    method.as_str(),
                    archive_path.display(),
                    export_plist.display(),
                    export_dir.display(),
                    export_dir.display(),
                ));
            }
            if ios_opts.submit {
                let eff_build_num = ios_opts
                    .build_number
                    .as_deref()
                    .unwrap_or(&info.package_version);
                let app_ref = manifest
                    .apple
                    .app_store_id
                    .as_deref()
                    .unwrap_or(&bundle_id);
                out.push_str(&format!(
                    "\n[6/{total_steps}] App Store Connect API review submission\n  app       {app_ref} (version={}, build={eff_build_num})\n  steps     poll build VALID -> find/create appStoreVersion -> attach build -> submit reviewSubmission\n",
                    info.package_version,
                ));
            }
        }
    } else {
        out.push_str(&format!(
            "\n[4/{total_steps}] xcodebuild (Automatic Signing)\n  cmd  xcodebuild -project {} -scheme {scheme_name} -configuration {config} -sdk iphoneos -destination generic/platform=iOS -derivedDataPath {}/DerivedData -allowProvisioningUpdates{asc_flags} DEVELOPMENT_TEAM={team_display} NV_SKIP_CARGO_PHASE=1 build\n  bundle    {}\n",
            xcodeproj.display(),
            plan.out_dir.display(),
            app_bundle.display(),
        ));
    }
    if let Some(run) = run_opts {
        let dev = run.device.unwrap_or("<auto-connected-iPhone>");
        let env_arg = match run.pair_uri {
            Some(uri) => format!(" --environment-variables '{{\"NV_PAIR_CONNECT\":\"{uri}\"}}'"),
            None => String::new(),
        };
        let extra = if run.shell_args.is_empty() {
            String::new()
        } else {
            format!(" -- {}", run.shell_args.join(" "))
        };
        out.push_str(&format!(
            "\n[run]\n  device   {dev}\n  cmd  xcrun devicectl device install app --device {dev} {}\n  cmd  xcrun devicectl device process launch --terminate-existing --device {dev}{env_arg} {bundle_id}{extra}\n",
            app_bundle.display(),
        ));
    }
}
