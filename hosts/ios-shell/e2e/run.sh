#!/usr/bin/env bash
# Headless iOS Simulator runtime E2E runner for `hosts/ios-shell` (`nv_ios_shell`).
# Packages `nv_ios_shell` into an ad-hoc signed `.app` bundle, boots an available iPhone
# Simulator (never shutting down a user-booted simulator), launches `NV_IOS_E2E_PROBE=1`,
# asserts the structured JSON pass marker and clean exit, and cleans up deterministically.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
# shellcheck source=scripts/lib/ios-sim-e2e.sh
source "$REPO_ROOT/scripts/lib/ios-sim-e2e.sh"

BIN="${1:-}"
if [ -z "$BIN" ] || [ ! -x "$BIN" ]; then
  echo "usage: $0 <path/to/nv_ios_shell>" >&2
  exit 1
fi

BUNDLE_ID="io.github.nativeview.ios-shell-e2e"
TIMEOUT_SEC="${NV_IOS_E2E_TIMEOUT_SEC:-60}"
BOOT_TIMEOUT_SEC="${NV_IOS_E2E_BOOT_TIMEOUT_SEC:-120}"

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/nv-ios-e2e.XXXXXX")"
APP_BUNDLE="$TMP_DIR/NvIosShellE2E.app"
RESULT_FILE="$TMP_DIR/result.json"
APP_LOG="$TMP_DIR/app.log"
nv_ios_sim_register_traps
nv_ios_sim_discover

nv_ios_sim_log_device "iOS Simulator E2E"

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

# 2. Boot simulator, install, and launch E2E probe synchronously under hard timeouts.
nv_ios_sim_boot "$BOOT_TIMEOUT_SEC"
nv_ios_sim_install_and_launch "$APP_BUNDLE" "$TIMEOUT_SEC" "$RESULT_FILE" "$APP_LOG" \
  SIMCTL_CHILD_NV_IOS_E2E_PROBE=1 \
  SIMCTL_CHILD_NV_IOS_E2E_RESULT_PATH="$RESULT_FILE"

echo "iOS Simulator E2E result: $(cat "$RESULT_FILE")"

jq -e --arg allow_no_glass "${NV_IOS_E2E_ALLOW_NO_GLASS:-0}" --arg allow_no_nc "${NV_IOS_E2E_ALLOW_NO_NATIVE_COMPONENT:-0}" '
  .status == "PASS"
  and .node_count == 5
  and .hit_test_passed == true
  and (if $allow_no_glass == "1" then (.glass_uikit_passed == .glass_uikit_enabled)
       else (.glass_uikit_enabled == true and .glass_uikit_passed == true) end)
  and (if $allow_no_nc == "1" then (.native_component_uikit_passed == .native_component_uikit_enabled)
       else (.native_component_uikit_enabled == true and .native_component_uikit_passed == true) end)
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
