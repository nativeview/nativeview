//! Xcode Run Script build phase (`Scripts/build-rust-app.sh`) and shared `.xcscheme` emitter
//! for physical iPhone (`--target ios`) builds.

use std::path::{Path, PathBuf};

use nativeview_abi::xxh64;
use nativeview_cli::manifest::AppSection;
use nativeview_codegen::xml_escape;

pub(crate) use super::ios_device::format_ios_device_plan;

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
    pub app_manifest_path: &'a Path,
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
    /// Explicit extra `.framework` bundle names staged under `ClipFrameworks/` for the Clip target.
    pub extra_framework_bundles: &'a [String],
    /// Optional target-specific `PrivacyInfo.xcprivacy` XML emitted into `clip-privacy/PrivacyInfo.xcprivacy`.
    pub privacy_manifest_xml: Option<&'a str>,
    /// Relative staging subdir under `out_dir` (e.g. `"clip-assets-stage"`) when
    /// `[apple.app_clip.assets]` overrides the main app's `[assets]` delivery config.
    pub assets_stage_rel_dir: Option<&'a str>,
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
    /// Explicit extra `.framework` bundle names staged under `Frameworks/` for the main app target.
    pub extra_framework_bundles: &'a [String],
    /// Optional target-specific `PrivacyInfo.xcprivacy` XML emitted into `PrivacyInfo.xcprivacy`.
    pub privacy_manifest_xml: Option<&'a str>,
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
        spec.size_opt.then_some("nv-size"),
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
        clip.app_manifest_path,
        clip.app_package_name,
        clip.app_lib_name,
        spec.cargo_target_dir,
        clip.framework_bundle_id,
        spec.version,
        spec.build_number.unwrap_or(spec.version),
        spec.min_ios,
        clip.no_default_features,
        clip.features,
        clip.profile.or_else(|| spec.size_opt.then_some("nv-size")),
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
    let release_block = if release_profile == Some("nv-size") {
        concat!(
            "  PROFILE=\"nv-size\"\n",
            "  CARGO_PROFILE_FLAG=\"--profile nv-size ",
            "--config profile.nv-size.inherits=\\\"release\\\" ",
            "--config profile.nv-size.opt-level=\\\"z\\\" ",
            "--config profile.nv-size.lto=\\\"fat\\\" ",
            "--config profile.nv-size.codegen-units=1 ",
            "--config profile.nv-size.panic=\\\"abort\\\" ",
            "--config profile.nv-size.debug=2 ",
            "--config profile.nv-size.strip=\\\"none\\\"\"\n",
            "  STRIP_ARGS=\"-C debuginfo=2 -C strip=none\""
        )
        .to_owned()
    } else if let Some(prof) = release_profile {
        format!(
            "  PROFILE={}\n  CARGO_PROFILE_FLAG=\"--profile $PROFILE\"\n  STRIP_ARGS=\"-C debuginfo=2 -C strip=none\"",
            sh_single_quote(prof),
        )
    } else if is_app_clip {
        "  PROFILE=\"release\"\n  CARGO_PROFILE_FLAG=\"--release\"\n  STRIP_ARGS=\"-C debuginfo=2 -C strip=none -C opt-level=s\"".to_owned()
    } else {
        "  PROFILE=\"release\"\n  CARGO_PROFILE_FLAG=\"--release\"\n  STRIP_ARGS=\"-C debuginfo=2 -C strip=none\"".to_owned()
    };
    let dsym_parent_dir =
        if fw_parent_dir == "ClipFrameworks" { "ClipFrameworkDSYMs" } else { "FrameworkDSYMs" };
    let xcode_dsym_name = if fw_parent_dir == "ClipFrameworks" {
        "NvAppClip.framework.dSYM"
    } else {
        "NvApp.framework.dSYM"
    };
    let post_copy_strip = format!(
        "\nif [ \"${{CONFIGURATION:-Debug}}\" = \"Release\" ]; then\n  DSYM_OUT=\"$PROJECT_DIR/{dsym_parent_dir}/NvApp.framework.dSYM\"\n  mkdir -p \"$PROJECT_DIR/{dsym_parent_dir}\"\n  rm -rf \"$DSYM_OUT\"\n  dsymutil \"$FW_DIR/NvApp\" -o \"$DSYM_OUT\"\n  if [ -n \"${{DWARF_DSYM_FOLDER_PATH:-}}\" ]; then\n    mkdir -p \"$DWARF_DSYM_FOLDER_PATH\"\n    rm -rf \"$DWARF_DSYM_FOLDER_PATH/{xcode_dsym_name}\"\n    cp -R \"$DSYM_OUT\" \"$DWARF_DSYM_FOLDER_PATH/{xcode_dsym_name}\"\n  fi\n  strip -x \"$FW_DIR/NvApp\"\nfi"
    );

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
