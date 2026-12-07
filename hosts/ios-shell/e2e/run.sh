#!/usr/bin/env bash
# Headless iOS Simulator runtime E2E runner for `hosts/ios-shell` (`nv_ios_shell`).
# Packages `nv_ios_shell` into an ad-hoc signed `.app` bundle, boots an available iPhone
# Simulator (never shutting down a user-booted simulator), launches `NV_IOS_E2E_PROBE=1`,
# asserts the structured JSON pass marker, and cleans up deterministically on exit.
set -euo pipefail

BIN="${1:-}"
if [ -z "$BIN" ] || [ ! -x "$BIN" ]; then
  echo "usage: $0 <path/to/nv_ios_shell>" >&2
  exit 1
fi

BUNDLE_ID="io.github.nativeview.ios-shell-e2e"
TIMEOUT_SEC="${NV_IOS_E2E_TIMEOUT_SEC:-60}"

# Discover available iOS Simulator devices (prefer an already-booted iPhone, else newest iPhone).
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
  if [ -n "${CI:-}" ]; then
    echo "skip: no available iOS Simulator runtime installed on CI" >&2
    exit 0
  fi
  echo "error: no available iPhone iOS Simulator device found (check 'xcrun simctl list devices available')" >&2
  exit 1
fi

IFS=$'\t' read -r SIM_UDID SIM_INITIAL_STATE SIM_NAME SIM_RUNTIME <<<"$SIM_INFO"
WE_BOOTED_SIM=0
TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/nv-ios-e2e.XXXXXX")"
APP_BUNDLE="$TMP_DIR/NvIosShellE2E.app"
RESULT_FILE="$TMP_DIR/result.json"
APP_LOG="$TMP_DIR/app.log"
APP_PID=""

cleanup() {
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

echo "iOS Simulator E2E: device='$SIM_NAME' udid=$SIM_UDID runtime=$SIM_RUNTIME (initial=$SIM_INITIAL_STATE)"

# 1. Assemble minimal canonical .app bundle matching `nv build -t ios-sim`.
mkdir -p "$APP_BUNDLE"
cp "$BIN" "$APP_BUNDLE/nv_ios_shell"
chmod +x "$APP_BUNDLE/nv_ios_shell"
cat >"$APP_BUNDLE/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>NvIosShellE2E</string>
  <key>CFBundleExecutable</key>
  <string>nv_ios_shell</string>
  <key>CFBundleIdentifier</key>
  <string>$BUNDLE_ID</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>NvIosShellE2E</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>0.1.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>LSRequiresIPhoneOS</key>
  <true/>
  <key>MinimumOSVersion</key>
  <string>17.0</string>
  <key>UILaunchScreen</key>
  <dict/>
  <key>UIDeviceFamily</key>
  <array>
    <integer>1</integer>
    <integer>2</integer>
  </array>
  <key>UIApplicationSupportsIndirectInputEvents</key>
  <true/>
  <key>UISupportedInterfaceOrientations</key>
  <array>
    <string>UIInterfaceOrientationPortrait</string>
  </array>
  <key>UIViewControllerBasedStatusBarAppearance</key>
  <true/>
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
          <string>NvIosSceneDelegate</string>
        </dict>
      </array>
    </dict>
  </dict>
</dict>
</plist>
EOF
codesign --force --sign - "$APP_BUNDLE" >/dev/null 2>&1

# 2. Boot simulator headlessly (if not already booted) and wait for SpringBoard readiness.
if [ "$SIM_INITIAL_STATE" != "Booted" ]; then
  xcrun simctl boot "$SIM_UDID" >/dev/null 2>&1 || true
  WE_BOOTED_SIM=1
fi
xcrun simctl bootstatus "$SIM_UDID" -b >/dev/null

# 3. Install and launch the E2E probe app synchronously with `--console`, guarded by a hard timeout.
xcrun simctl install "$SIM_UDID" "$APP_BUNDLE"

set +e
SIMCTL_CHILD_NV_IOS_E2E_PROBE=1 \
SIMCTL_CHILD_NV_IOS_E2E_RESULT_PATH="$RESULT_FILE" \
  xcrun simctl launch --console --terminate-running-process "$SIM_UDID" "$BUNDLE_ID" >"$APP_LOG" 2>&1 &
LAUNCH_PID=$!
ELAPSED=0
TIMED_OUT=0
while kill -0 "$LAUNCH_PID" 2>/dev/null; do
  if [ "$ELAPSED" -ge "$TIMEOUT_SEC" ]; then
    TIMED_OUT=1
    kill -9 "$LAUNCH_PID" 2>/dev/null || true
    xcrun simctl terminate "$SIM_UDID" "$BUNDLE_ID" >/dev/null 2>&1 || true
    break
  fi
  sleep 1
  ELAPSED=$((ELAPSED + 1))
done
wait "$LAUNCH_PID"
LAUNCH_RC=$?
if [ "$TIMED_OUT" -eq 1 ]; then
  echo "error: iOS Simulator E2E timed out after ${TIMEOUT_SEC}s" >&2
  LAUNCH_RC=124
fi
set -e

if [ ! -f "$RESULT_FILE" ]; then
  echo "error: iOS Simulator E2E produced no result marker (exit=$LAUNCH_RC)" >&2
  if [ -s "$APP_LOG" ]; then
    echo "--- app console log ---" >&2
    cat "$APP_LOG" >&2
  fi
  exit 1
fi

echo "iOS Simulator E2E result: $(cat "$RESULT_FILE")"

jq -e '
  .status == "PASS"
  and .node_count == 5
  and .initial_label == "Clicks: 0"
  and .post_props_title == "NV iOS Sim E2E"
  and .post_tap_label == "Clicks: 2"
  and .emitted_events >= 2
  and (.button_frame[2] > 0)
  and ((.button_frame[3] - 44.0) | fabs <= 1.0)
' "$RESULT_FILE" >/dev/null || {
  echo "error: iOS Simulator E2E assertion failed: $(cat "$RESULT_FILE")" >&2
  exit 1
}
