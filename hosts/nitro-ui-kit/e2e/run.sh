#!/usr/bin/env bash
# Headless iOS Simulator E2E runner for `hosts/nitro-ui-kit` (`@nativeview/nitro-ui`).
# Builds (or reuses via `--skip-build`) the shared kit runtime (`NvRuntime.xcframework` +
# SwiftPM host products) and thin `examples/embed-card` NitroUI package (`NvEmbedCardCore.xcframework` +
# `NvExportAnchor.m`), links them into a real iOS Simulator `.app` bundle, boots an available
# iPhone Simulator (never shutting down a user-booted simulator), verifies dynamic framework
# loading, live UIKit rendering, `BinWriter`/`BinReader` props & events, intrinsic sizing,
# `hitTest`, `NvAppleNodePressRecognizer`, tap dispatch, `reset_count`, and ARC teardown.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
# shellcheck source=scripts/lib/ios-sim-e2e.sh
source "$REPO_ROOT/scripts/lib/ios-sim-e2e.sh"

KIT_DIR="$REPO_ROOT/hosts/nitro-ui-kit"
CARGO_TARGET_ROOT="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
PKG_DIR="$CARGO_TARGET_ROOT/embed-card-nitro-ui-pkg"
SKIP_BUILD=0

while [ $# -gt 0 ]; do
  case "$1" in
    --skip-build) SKIP_BUILD=1; shift ;;
    --pkg-dir)
      if [ $# -lt 2 ]; then
        echo "error: --pkg-dir requires a path argument" >&2
        exit 2
      fi
      PKG_DIR="$2"
      shift 2
      ;;
    -h|--help)
      echo "usage: $0 [--skip-build] [--pkg-dir <path>]"
      exit 0
      ;;
    *)
      echo "error: unknown option '$1'" >&2
      exit 2
      ;;
  esac
done

BUNDLE_ID="io.github.nativeview.nitro-ui-kit-e2e"
TIMEOUT_SEC="${NV_NITRO_E2E_TIMEOUT_SEC:-60}"
BOOT_TIMEOUT_SEC="${NV_NITRO_E2E_BOOT_TIMEOUT_SEC:-120}"

if [ "$SKIP_BUILD" -eq 0 ]; then
  RUSTC_WRAPPER='' CARGO_INCREMENTAL=0 \
    cargo run --locked -p nativeview-cli -- build --kit nitro-ui --platforms ios-sim
  RUSTC_WRAPPER='' CARGO_INCREMENTAL=0 \
    cargo run --locked -p nativeview-cli -- build "$REPO_ROOT/examples/embed-card" \
      --target nitro-ui-pkg --platforms ios-sim --out "$PKG_DIR"
fi

RUNTIME_FW="$(nv_ios_sim_find_framework "$KIT_DIR/ios/NvRuntime.xcframework" 'NvRuntime.framework')"
CARD_FW="$(nv_ios_sim_find_framework "$PKG_DIR/ios/NvEmbedCardCore.xcframework" 'NvEmbedCardCore.framework')"
ANCHOR_M="$PKG_DIR/ios/anchor/NvExportAnchor.m"
ANCHOR_H="$PKG_DIR/ios/anchor/include/NvExportAnchor.h"

for req in "$RUNTIME_FW" "$CARD_FW" "$ANCHOR_M" "$ANCHOR_H"; do
  if [ -z "$req" ] || [ ! -e "$req" ]; then
    echo "error: missing required build artifact '$req' (run without --skip-build)" >&2
    exit 1
  fi
done

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/nv-nitro-ui-e2e.XXXXXX")"
PROBE_PKG="$TMP_DIR/probe-pkg"
DERIVED_DATA="$TMP_DIR/dd"
APP_BUNDLE="$TMP_DIR/NvNitroUiKitE2E.app"
RESULT_FILE="$TMP_DIR/result.json"
APP_LOG="$TMP_DIR/app.log"
BUILD_LOG="$TMP_DIR/build.log"
nv_ios_sim_register_traps
nv_ios_sim_discover

nv_ios_sim_log_device "NitroUI Kit iOS Simulator E2E"

# 1. Stage ephemeral SwiftPM executable package linking the checked-in `hosts/nitro-ui-kit`
#    products (`NativeViewHost`, `NativeViewAppleHost`) + generated `NvExportAnchor`.
mkdir -p "$PROBE_PKG/Sources/NvEmbedCardAnchor/include" "$PROBE_PKG/Sources/NvNitroUiKitE2E"
cp "$ANCHOR_H" "$PROBE_PKG/Sources/NvEmbedCardAnchor/include/NvExportAnchor.h"
cp "$ANCHOR_M" "$PROBE_PKG/Sources/NvEmbedCardAnchor/NvExportAnchor.m"
cp "$KIT_DIR/e2e/probe.swift" "$PROBE_PKG/Sources/NvNitroUiKitE2E/main.swift"

cat >"$PROBE_PKG/Package.swift" <<EOF
// swift-tools-version: 6.0
import PackageDescription

let package = Package(
  name: "NvNitroUiKitE2E",
  platforms: [.iOS(.v16)],
  dependencies: [
    .package(path: "$KIT_DIR"),
  ],
  targets: [
    .target(
      name: "NvEmbedCardAnchor",
      path: "Sources/NvEmbedCardAnchor",
      sources: ["NvExportAnchor.m"],
      publicHeadersPath: "include",
      cSettings: [.unsafeFlags(["-fobjc-arc"])]
    ),
    .executableTarget(
      name: "NvNitroUiKitE2E",
      dependencies: [
        "NvEmbedCardAnchor",
        .product(name: "NativeViewHost", package: "nitro-ui-kit"),
        .product(name: "NativeViewAppleHost", package: "nitro-ui-kit"),
      ],
      path: "Sources/NvNitroUiKitE2E",
      linkerSettings: [
        .linkedFramework("UIKit"),
        .unsafeFlags(["-Xlinker", "-rpath", "-Xlinker", "@executable_path/Frameworks"]),
      ]
    ),
  ],
  cxxLanguageStandard: .cxx20
)
EOF

echo "==> Building NvNitroUiKitE2E executable for iOS Simulator..."
if ! (
  cd "$PROBE_PKG"
  xcodebuild build \
    -scheme NvNitroUiKitE2E \
    -destination "platform=iOS Simulator,id=$SIM_UDID" \
    -derivedDataPath "$DERIVED_DATA" \
    CODE_SIGNING_ALLOWED=NO \
    >"$BUILD_LOG" 2>&1
); then
  echo "error: xcodebuild failed for NvNitroUiKitE2E" >&2
  tail -n 60 "$BUILD_LOG" >&2
  exit 1
fi

PROBE_BIN="$DERIVED_DATA/Build/Products/Debug-iphonesimulator/NvNitroUiKitE2E"
if [ ! -x "$PROBE_BIN" ]; then
  echo "error: built executable not found at $PROBE_BIN" >&2
  exit 1
fi

# 2. Assemble .app bundle embedding dynamic NvRuntime.framework + NvEmbedCardCore.framework.
mkdir -p "$APP_BUNDLE/Frameworks"
cp "$PROBE_BIN" "$APP_BUNDLE/NvNitroUiKitE2E"
chmod +x "$APP_BUNDLE/NvNitroUiKitE2E"
cp -R "$RUNTIME_FW" "$APP_BUNDLE/Frameworks/NvRuntime.framework"
cp -R "$CARD_FW" "$APP_BUNDLE/Frameworks/NvEmbedCardCore.framework"

cat >"$APP_BUNDLE/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>NvNitroUiKitE2E</string>
  <key>CFBundleExecutable</key>
  <string>NvNitroUiKitE2E</string>
  <key>CFBundleIdentifier</key>
  <string>$BUNDLE_ID</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>NvNitroUiKitE2E</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>0.1.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>LSRequiresIPhoneOS</key>
  <true/>
  <key>MinimumOSVersion</key>
  <string>16.0</string>
  <key>UILaunchScreen</key>
  <dict/>
  <key>UIDeviceFamily</key>
  <array>
    <integer>1</integer>
    <integer>2</integer>
  </array>
  <key>UIApplicationSceneManifest</key>
  <dict>
    <key>UIApplicationSupportsMultipleScenes</key>
    <false/>
    <key>UISceneConfigurations</key>
    <dict>
      <key>UIWindowSceneSessionRoleApplication</key>
      <array>
        <dict>
          <key>UISceneConfigurationName</key>
          <string>Default Configuration</string>
          <key>UISceneDelegateClassName</key>
          <string>NvNitroUiKitE2ESceneDelegate</string>
        </dict>
      </array>
    </dict>
  </dict>
</dict>
</plist>
EOF

codesign --force --sign - "$APP_BUNDLE/Frameworks/NvRuntime.framework" >/dev/null 2>&1
codesign --force --sign - "$APP_BUNDLE/Frameworks/NvEmbedCardCore.framework" >/dev/null 2>&1
codesign --force --sign - "$APP_BUNDLE" >/dev/null 2>&1

# 3. Boot simulator, install, and launch synchronously under hard timeouts.
nv_ios_sim_boot "$BOOT_TIMEOUT_SEC"
nv_ios_sim_install_and_launch "$APP_BUNDLE" "$TIMEOUT_SEC" "$RESULT_FILE" "$APP_LOG" \
  SIMCTL_CHILD_NV_NITRO_E2E_RESULT_PATH="$RESULT_FILE"

echo "NitroUI Kit iOS Simulator E2E result: $(cat "$RESULT_FILE")"

jq -e '
  .status == "PASS"
  and .runtime_anchor_resolved == true
  and .node_count >= 5
  and .post_props_title == "Nitro Sim E2E"
  and .post_props_count == "Count: 4"
  and .post_props_badge == "LIVE"
  and .press_recognizer_attached == true
  and .hit_test_passed == true
  and .post_tap_count == "Count: 5"
  and .post_reset_count == "Count: 0"
  and .tap_event_source == "button"
  and .reset_event_source == "reset"
  and .increment_event_count >= 2
  and .teardown_deallocated == true
  and ((.measured_size[0] - 340.0) | fabs <= 1.0)
  and ((.measured_size[1] - 172.0) | fabs <= 1.0)
' "$RESULT_FILE" >/dev/null || {
  echo "error: NitroUI Kit iOS Simulator E2E assertion failed: $(cat "$RESULT_FILE")" >&2
  exit 1
}
