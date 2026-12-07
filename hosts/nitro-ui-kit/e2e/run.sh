#!/usr/bin/env bash
# Headless iOS Simulator E2E runner for `hosts/nitro-ui-kit` (`@nativeview/nitro-ui`).
# Builds (or reuses via `--skip-build`) the shared kit runtime (`NvRuntime.xcframework` +
# SwiftPM host products) and thin `examples/embed-card` NitroUI package (`NvEmbedCardCore.xcframework` +
# `NvExportAnchor.m`), links them into a real iOS Simulator `.app` bundle, boots an available
# iPhone Simulator (never shutting down a user-booted simulator), verifies dynamic framework
# loading, live UIKit rendering, `BinWriter`/`BinReader` props & events, intrinsic sizing,
# `hitTest`, tap dispatch, `reset_count`, and clean teardown, then cleans up deterministically.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
KIT_DIR="$REPO_ROOT/hosts/nitro-ui-kit"
CARGO_TARGET_ROOT="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
PKG_DIR="$CARGO_TARGET_ROOT/embed-card-nitro-ui-pkg"
SKIP_BUILD=0

while [ $# -gt 0 ]; do
  case "$1" in
    --skip-build) SKIP_BUILD=1; shift ;;
    --pkg-dir) PKG_DIR="$2"; shift 2 ;;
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
  RUSTC_WRAPPER= CARGO_INCREMENTAL=0 \
    cargo run --locked -p nativeview-cli -- build --kit nitro-ui --platforms ios-sim
  RUSTC_WRAPPER= CARGO_INCREMENTAL=0 \
    cargo run --locked -p nativeview-cli -- build "$REPO_ROOT/examples/embed-card" \
      --target nitro-ui-pkg --platforms ios-sim --out "$PKG_DIR"
fi

RUNTIME_FW="$(find "$KIT_DIR/ios/NvRuntime.xcframework" -maxdepth 2 -name 'NvRuntime.framework' -path '*simulator*' | head -n 1)"
CARD_FW="$(find "$PKG_DIR/ios/NvEmbedCardCore.xcframework" -maxdepth 2 -name 'NvEmbedCardCore.framework' -path '*simulator*' | head -n 1)"
ANCHOR_M="$PKG_DIR/ios/anchor/NvExportAnchor.m"
ANCHOR_H="$PKG_DIR/ios/anchor/include/NvExportAnchor.h"

for req in "$RUNTIME_FW" "$CARD_FW" "$ANCHOR_M" "$ANCHOR_H"; do
  if [ -z "$req" ] || [ ! -e "$req" ]; then
    echo "error: missing required build artifact '$req' (run without --skip-build)" >&2
    exit 1
  fi
done

SIM_INFO="$(xcrun simctl list devices available -j | jq -r '
  [
    .devices | to_entries[]
    | select(.key | contains("iOS"))
    | .key as $rt
    | .value[]
    | select(.isAvailable == true and ((.name // "") | contains("iPhone")))
    | { rt: $rt, name: .name, udid: .udid, state: (.state // "") }
  ]
  | ([ .[] | select(.state == "Booted") ] | last)
    // (sort_by(.rt, .name) | last)
  | if . == null then empty else "\(.udid)\t\(.state)\t\(.name)\t\(.rt)" end
')" || SIM_INFO=""

if [ -z "$SIM_INFO" ]; then
  echo "error: no available iPhone iOS Simulator device found" >&2
  exit 1
fi

IFS=$'\t' read -r SIM_UDID SIM_INITIAL_STATE SIM_NAME SIM_RUNTIME <<<"$SIM_INFO"
WE_BOOTED_SIM=0
TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/nv-nitro-ui-e2e.XXXXXX")"
PROBE_PKG="$TMP_DIR/probe-pkg"
DERIVED_DATA="$TMP_DIR/dd"
APP_BUNDLE="$TMP_DIR/NvNitroUiKitE2E.app"
RESULT_FILE="$TMP_DIR/result.json"
APP_LOG="$TMP_DIR/app.log"
BUILD_LOG="$TMP_DIR/build.log"
ACTIVE_CHILD_PID=""

run_with_timeout() {
  local timeout_sec="$1"
  shift
  "$@" &
  ACTIVE_CHILD_PID=$!
  local elapsed=0
  while kill -0 "$ACTIVE_CHILD_PID" 2>/dev/null; do
    if [ "$elapsed" -ge "$timeout_sec" ]; then
      kill "$ACTIVE_CHILD_PID" 2>/dev/null || true
      sleep 1
      kill -9 "$ACTIVE_CHILD_PID" 2>/dev/null || true
      wait "$ACTIVE_CHILD_PID" 2>/dev/null || true
      ACTIVE_CHILD_PID=""
      return 124
    fi
    sleep 1
    elapsed=$((elapsed + 1))
  done
  local rc=0
  wait "$ACTIVE_CHILD_PID" || rc=$?
  ACTIVE_CHILD_PID=""
  return "$rc"
}

cleanup() {
  if [ -n "${ACTIVE_CHILD_PID:-}" ]; then
    kill -9 "$ACTIVE_CHILD_PID" 2>/dev/null || true
    wait "$ACTIVE_CHILD_PID" 2>/dev/null || true
    ACTIVE_CHILD_PID=""
  fi
  if [ -n "${SIM_UDID:-}" ]; then
    xcrun simctl terminate "$SIM_UDID" "$BUNDLE_ID" >/dev/null 2>&1 || true
    xcrun simctl uninstall "$SIM_UDID" "$BUNDLE_ID" >/dev/null 2>&1 || true
    if [ "$WE_BOOTED_SIM" -eq 1 ]; then
      xcrun simctl shutdown "$SIM_UDID" >/dev/null 2>&1 || true
    fi
  fi
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT

echo "NitroUI Kit iOS Simulator E2E: device='$SIM_NAME' udid=$SIM_UDID runtime=$SIM_RUNTIME (initial=$SIM_INITIAL_STATE)"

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

# 3. Boot simulator headlessly (if not already booted) and wait for SpringBoard readiness.
if [ "$SIM_INITIAL_STATE" != "Booted" ]; then
  xcrun simctl boot "$SIM_UDID" >/dev/null 2>&1 || true
  WE_BOOTED_SIM=1
fi
set +e
run_with_timeout "$BOOT_TIMEOUT_SEC" xcrun simctl bootstatus "$SIM_UDID" -b >/dev/null
BOOT_RC=$?
set -e
if [ "$BOOT_RC" -ne 0 ]; then
  echo "error: iOS Simulator bootstatus failed (exit=$BOOT_RC, udid=$SIM_UDID)" >&2
  exit 1
fi

# 4. Install and launch synchronously with `--console` under a hard timeout.
xcrun simctl install "$SIM_UDID" "$APP_BUNDLE"

set +e
SIMCTL_CHILD_NV_NITRO_E2E_RESULT_PATH="$RESULT_FILE" \
  xcrun simctl launch --console --terminate-running-process "$SIM_UDID" "$BUNDLE_ID" >"$APP_LOG" 2>&1 &
ACTIVE_CHILD_PID=$!
ELAPSED=0
TIMED_OUT=0
while kill -0 "$ACTIVE_CHILD_PID" 2>/dev/null; do
  if [ "$ELAPSED" -ge "$TIMEOUT_SEC" ]; then
    TIMED_OUT=1
    kill -9 "$ACTIVE_CHILD_PID" 2>/dev/null || true
    xcrun simctl terminate "$SIM_UDID" "$BUNDLE_ID" >/dev/null 2>&1 || true
    break
  fi
  sleep 1
  ELAPSED=$((ELAPSED + 1))
done
wait "$ACTIVE_CHILD_PID"
LAUNCH_RC=$?
ACTIVE_CHILD_PID=""
set -e

if [ "$TIMED_OUT" -ne 0 ] || [ "$LAUNCH_RC" -ne 0 ]; then
  echo "error: NitroUI Kit iOS Simulator E2E failed (timed_out=$TIMED_OUT exit=$LAUNCH_RC)" >&2
  [ -f "$RESULT_FILE" ] && cat "$RESULT_FILE" >&2
  [ -s "$APP_LOG" ] && cat "$APP_LOG" >&2
  exit 1
fi

if [ ! -f "$RESULT_FILE" ]; then
  echo "error: NitroUI Kit iOS Simulator E2E exited 0 without result marker" >&2
  [ -s "$APP_LOG" ] && cat "$APP_LOG" >&2
  exit 1
fi

echo "NitroUI Kit iOS Simulator E2E result: $(cat "$RESULT_FILE")"

jq -e '
  .status == "PASS"
  and .runtime_anchor_resolved == true
  and .node_count >= 5
  and .post_props_title == "Nitro Sim E2E"
  and .post_props_count == "Count: 4"
  and .post_props_badge == "LIVE"
  and .hit_test_passed == true
  and .post_tap_count == "Count: 5"
  and .post_reset_count == "Count: 0"
  and .tap_event_source == "button"
  and .reset_event_source == "reset"
  and .increment_event_count >= 2
  and ((.measured_size[0] - 340.0) | fabs <= 1.0)
  and ((.measured_size[1] - 172.0) | fabs <= 1.0)
' "$RESULT_FILE" >/dev/null || {
  echo "error: NitroUI Kit iOS Simulator E2E assertion failed: $(cat "$RESULT_FILE")" >&2
  exit 1
}
