//! Xcode Run Script build phase (`Scripts/build-rust-app.sh`), shared `.xcscheme` emitter,
//! and `--dry-run` plan formatter for physical iPhone (`--target ios`) builds.

use std::path::{Path, PathBuf};

use nativeview_abi::xxh64;
use nativeview_cli::manifest::NvManifest;
use nativeview_codegen::xml_escape;

use super::ios_bundle::{
    ios_runtime_staticlib_spec, ios_sim_app_cdylib_spec, ios_sim_cmake_configure_args,
    ios_sim_host_cache_dir, ios_sim_runtime_spec, IOS_SIM_CMAKE_TARGET, IOS_SIM_RUST_TARGET,
};
use super::ios_device::{
    ios_device_app_cdylib_spec, ios_static_host_cache_dir, ios_static_host_cmake_configure_args,
    IosDeviceBuildOptions, IOS_STATIC_HOST_CMAKE_TARGET, NV_APP_FRAMEWORK_NAME,
};
use crate::build::export_pkg::native_libs::{ios_dynamic_framework_rustc_args, IOS_DEVICE_RUST_TARGET};
use crate::build::host_cache::cmake_build_args;
use crate::build::options::PlanRunOptions;
use crate::build::pipeline::ResolvedBuildPlan;
use crate::build::signing::apple::{resolve_apple_signing, ApplePlatform};
use crate::build::signing::plan::append_apple_signing_plan;
use crate::build::signing::OsEnv;
use crate::cargo_env::{AppContext, NvSdkRoot};

const PBX_ID_SEED_LO: u64 = 0x4E56_5843_4F44_4531;
const PBX_ID_SEED_HI: u64 = 0x4E56_5843_4F44_4532;

/// Inputs required to emit a ready-to-open iOS Xcode project under `out_dir`.
#[derive(Debug, Clone)]
pub(crate) struct IosXcodeProjectSpec<'a> {
    pub out_dir: &'a Path,
    pub executable: &'a str,
    pub display_name: &'a str,
    pub bundle_id: &'a str,
    pub version: &'a str,
    pub min_ios: &'a str,
    pub team_id: Option<&'a str>,
    pub info_plist_xml: &'a str,
    pub entitlements_xml: Option<&'a str>,
    pub pair_only: bool,
    pub frameworks: &'a [String],
    pub link_flags: &'a [String],
    pub app_manifest_path: &'a Path,
    pub app_package_name: &'a str,
    pub app_lib_name: &'a str,
    pub cargo_target_dir: &'a Path,
    pub framework_bundle_id: &'a str,
    pub has_assets_catalog: bool,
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
    let manifest_q = sh_single_quote(&spec.app_manifest_path.display().to_string());
    let pkg_q = sh_single_quote(spec.app_package_name);
    let lib_q = sh_single_quote(spec.app_lib_name);
    let target_dir_q = sh_single_quote(&spec.cargo_target_dir.display().to_string());
    let fw_id_xml = xml_escape(spec.framework_bundle_id);
    let version_xml = xml_escape(spec.version);
    let min_ios_xml = xml_escape(spec.min_ios);
    let min_ios_q = sh_single_quote(spec.min_ios);

    format!(
        r#"#!/bin/sh
set -eu

# Skipped when `cargo nv build/run -t ios` already built Frameworks/NvApp.framework.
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

HOST_LIB="$PROJECT_DIR/HostLibs/$PLATFORM/libnv_ios_host.a"
if [ ! -f "$HOST_LIB" ]; then
  echo "error: missing prebuilt host archive '$HOST_LIB' for platform '$PLATFORM'. Run 'cargo nv build -t ios' (or select your physical iPhone destination)." >&2
  exit 1
fi

PROFILE="debug"
CARGO_PROFILE_FLAG=""
STRIP_ARGS=""
if [ "${{CONFIGURATION:-Debug}}" = "Release" ]; then
  PROFILE="release"
  CARGO_PROFILE_FLAG="--release"
  STRIP_ARGS="-C strip=debuginfo"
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
  $CARGO_PROFILE_FLAG \
  -- \
  -C link-arg=-Wl,-install_name,@rpath/NvApp.framework/NvApp \
  $STRIP_ARGS

BUILT_DYLIB="$TARGET_DIR/$RUST_TRIPLE/$PROFILE/lib${{LIB_NAME}}.dylib"
if [ ! -f "$BUILT_DYLIB" ]; then
  echo "error: expected Rust dylib at '$BUILT_DYLIB'" >&2
  exit 1
fi

FW_DIR="$PROJECT_DIR/Frameworks/NvApp.framework"
mkdir -p "$FW_DIR"
cp "$BUILT_DYLIB" "$FW_DIR/NvApp"
chmod 755 "$FW_DIR/NvApp"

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
  <string>{version_xml}</string>
  <key>MinimumOSVersion</key>
  <string>{min_ios_xml}</string>
</dict>
</plist>
EOF
"#
    )
}

/// Renders the shared `.xcscheme` so `xcodebuild -scheme <Executable>` and Xcode GUI work immediately.
pub(crate) fn render_xcscheme(executable: &str, target_id: &str) -> String {
    let exe_xml = xml_escape(executable);
    let container = format!("container:{exe_xml}.xcodeproj");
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
   </LaunchAction>
   <ArchiveAction
      buildConfiguration = "Release"
      revealArchiveInOrganizer = "YES">
   </ArchiveAction>
</Scheme>
"#
    )
}

/// Formats the deterministic `--dry-run` plan for `--target ios-sim`.
pub(crate) fn format_ios_sim_plan(
    out: &mut String,
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
    run_opts: Option<PlanRunOptions<'_>>,
    pair_only_flag: bool,
) -> Result<(), String> {
    let profile = plan.profile.dir_name();
    let info = app.manifest_app_info();
    let min_ios = manifest.apple.min_ios.as_str();
    let pair_only = pair_only_flag || run_opts.is_some_and(|r| r.pair_only || r.pair_uri.is_some());
    if pair_only {
        out.push_str("[1/3] App cdylib\n  skip --pair-only (no embedded iOS app cdylib)\n\n");
    } else {
        let app_cmd =
            ios_sim_app_cdylib_spec(app, plan.profile, plan.feature_selection(), None, min_ios)
                .cargo_args()
                .join(" ");
        out.push_str(&format!("[1/3] App cdylib ({IOS_SIM_RUST_TARGET})\n  cmd  cargo {app_cmd}\n\n"));
    }

    let build_dir = ios_sim_host_cache_dir(
        &app.target_directory,
        plan.profile,
        plan.wire_enabled,
        min_ios,
        &app.host_modules,
    );
    let rt_lib = if sdk_root.is_packaged_sdk() {
        sdk_root.path().join("lib").join(IOS_SIM_RUST_TARGET).join("libnv_runtime.a")
    } else {
        app.target_directory.join(IOS_SIM_RUST_TARGET).join(profile).join("libnv_runtime.a")
    };
    let cfg = ios_sim_cmake_configure_args(
        &sdk_root.path().join("hosts").join("ios-shell"),
        &build_dir,
        plan.profile,
        &app.host_modules,
        &rt_lib,
        min_ios,
        true,
    );
    let bld = cmake_build_args(&build_dir, IOS_SIM_CMAKE_TARGET, plan.profile, false);
    if sdk_root.is_packaged_sdk() {
        out.push_str(&format!(
            "[2/3] iOS Simulator host shell (packaged SDK prebuilt runtime)\n  prebuilt libnv_runtime.a ({IOS_SIM_RUST_TARGET})\n  cache {}\n  cmd  cmake {}\n  cmd  cmake {}\n\n",
            build_dir.display(), cfg.join(" "), bld.join(" "),
        ));
    } else {
        let rt_spec = ios_sim_runtime_spec(
            sdk_root.path(), &app.target_directory, plan.profile, plan.wire_enabled, None, min_ios,
        );
        out.push_str(&format!(
            "[2/3] iOS Simulator host shell\n  cmd  cargo {}\n  cache {}\n  cmd  cmake {}\n  cmd  cmake {}\n\n",
            rt_spec.cargo_args().join(" "), build_dir.display(), cfg.join(" "), bld.join(" "),
        ));
    }

    let exe = manifest.resolved_executable(&info);
    let bundle_id = manifest.resolved_id(&info);
    let bundle = plan.out_dir.join(format!("{exe}.app"));
    let binary = bundle.join(&exe);
    out.push_str(&format!(
        "[3/3] iOS Simulator .app bundle\n  bundle    {}\n  bundle_id {bundle_id}\n  binary    {}\n",
        bundle.display(), binary.display(),
    ));
    let sim_dylib = (!pair_only).then(|| bundle.join("libnv_app.dylib"));
    if let Some(ref d) = sim_dylib {
        out.push_str(&format!("  dylib     {}\n", d.display()));
    }
    let sim_signing = resolve_apple_signing(
        manifest, &plan.signing, None, ApplePlatform::IosSim, plan.release, &app.manifest_dir, &OsEnv,
    )?;
    append_apple_signing_plan(
        out,
        &sim_signing,
        &bundle,
        &bundle_id,
        sim_dylib.as_deref(),
        manifest.emit_ios_entitlements_plist_with_team(sim_signing.team_id.as_deref()).is_some(),
    );

    if let Some(run) = run_opts {
        let dev = run.device.unwrap_or("<auto-booted-or-newest-iPhone>");
        let extra = if run.shell_args.is_empty() {
            String::new()
        } else {
            format!(" {}", run.shell_args.join(" "))
        };
        let env_prefix = match run.pair_uri {
            Some(uri) => format!("SIMCTL_CHILD_NV_PAIR_CONNECT={uri} "),
            None => String::new(),
        };
        out.push_str(&format!(
            "\n[run]\n  device   {dev} (headless={})\n  cmd  xcrun simctl install {dev} {}\n  cmd  {env_prefix}xcrun simctl launch {dev} {bundle_id}{extra}\n",
            run.headless, bundle.display(),
        ));
    }
    Ok(())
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
    if pair_only {
        out.push_str("[1/4] App framework\n  skip --pair-only (no embedded NvApp.framework)\n\n");
    } else {
        let rustc = ios_dynamic_framework_rustc_args(NV_APP_FRAMEWORK_NAME, plan.release);
        let app_cmd = ios_device_app_cdylib_spec(app, plan.profile, plan.feature_selection(), None, min_ios)
            .cargo_args_with_rustc(&rustc)
            .join(" ");
        out.push_str(&format!(
            "[1/4] App framework ({IOS_DEVICE_RUST_TARGET} -> Frameworks/{NV_APP_FRAMEWORK_NAME}.framework)\n  cmd  cargo {app_cmd}\n\n"
        ));
    }

    let build_dir = ios_static_host_cache_dir(
        &app.target_directory,
        "iphoneos",
        plan.profile,
        plan.wire_enabled,
        min_ios,
        &app.host_modules,
    );
    let rt_lib = if sdk_root.is_packaged_sdk() {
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
        min_ios,
        true,
    );
    let bld = cmake_build_args(&build_dir, IOS_STATIC_HOST_CMAKE_TARGET, plan.profile, false);
    if sdk_root.is_packaged_sdk() {
        out.push_str(&format!(
            "[2/4] Physical iOS static host archive (packaged SDK prebuilt runtime)\n  cache {}\n  cmd  cmake {}\n  cmd  cmake {}\n  merge xcrun libtool -static -o {}/libnv_ios_host.a <manifest libs>\n\n",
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
            "[2/4] Physical iOS static host archive\n  cmd  cargo {}\n  cache {}\n  cmd  cmake {}\n  cmd  cmake {}\n  merge xcrun libtool -static -o {}/libnv_ios_host.a <manifest libs>\n\n",
            rt_spec.cargo_args().join(" "),
            build_dir.display(),
            cfg.join(" "),
            bld.join(" "),
            build_dir.display(),
        ));
    }

    let exe = manifest.resolved_executable(&info);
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
        .join(format!("{exe}.app"));
    out.push_str(&format!(
        "[3/4] Xcode project\n  xcodeproj {}\n  bundle_id {bundle_id}\n  team_id   {team_display}\n",
        xcodeproj.display(),
    ));
    if !pair_only {
        out.push_str(&format!(
            "  framework {}/Frameworks/{NV_APP_FRAMEWORK_NAME}.framework\n",
            plan.out_dir.display()
        ));
    }
    if ios_opts.xcode_only {
        out.push_str("\n[4/4] xcodebuild\n  skip --xcode-only (open .xcodeproj in Xcode to sign & run)\n");
    } else {
        out.push_str(&format!(
            "\n[4/4] xcodebuild (Automatic Signing)\n  cmd  xcodebuild -project {} -scheme {exe} -configuration {config} -sdk iphoneos -destination generic/platform=iOS -derivedDataPath {}/DerivedData -allowProvisioningUpdates DEVELOPMENT_TEAM={team_display} NV_SKIP_CARGO_PHASE=1 build\n  bundle    {}\n",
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
